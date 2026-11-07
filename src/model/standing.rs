//! A workspace that stays alive between commands (`dev_log/PHASE-13.md`, step 3).
//!
//! The REPL, the MCP server and a notebook run many commands against one library. A **standing** workspace keeps
//! what the last command built, so a command that finds the files unchanged costs nothing, and rebuilds when they
//! have changed. It is only ever a *cache of the files*: after any sequence of changes it must equal a workspace built
//! from the files on disc in library order (`tests/standing.rs` holds it to that, and `tests/replay.rs` defines
//! "equal"). So there is one code path: a rebuild is the cold path, and no state lives anywhere but in the files.
//!
//! * [`Standing::refresh`] re-expands the library, compares each file's content hash with what the workspace was
//!   built from, and rebuilds if a file was added, removed, changed or moved. A rebuild that fails (a file that does
//!   not parse) leaves the old workspace in place and reports the error, so the next refresh tries again.
//! * [`Standing::load`] adds library entries (a file, a directory, a glob) after those already there, and is
//!   **atomic**: the new workspace is built beside the old and every id the new files touch is checked; if any
//!   fails, the old workspace and the old entries stand and the error is returned. Loading what is already
//!   loaded changes nothing.

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use crate::model::files::Kind;
use crate::model::library::{Library, LibraryRequest};
use crate::model::workspace::{RetractionReport, Workspace, content_hash};
use serde::Serialize;
use std::path::{Path, PathBuf};

pub struct Standing {
    cwd: PathBuf,
    flags: Vec<String>,
    also: Vec<String>,
    workspace: Workspace,
    /// Every library file, in library order, with a hash of its content: what `workspace` was built from.
    files: Vec<(PathBuf, u64)>,
    generation: u64,
}

/// What a refresh or load found.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct Refresh {
    /// Whether the workspace was rebuilt.
    pub changed: bool,
    /// How many times it has been rebuilt since it opened.
    pub generation: u64,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub modified: Vec<String>,
    /// The files in common are in a different order from before.
    pub reordered: bool,
    /// The ids the added and modified files are parts of, as `kind id`.
    pub ids: Vec<String>,
}

impl Standing {
    /// Opens a standing workspace on the library `flags` name (or the project file, or the environment), relative to
    /// the working directory as it is now.
    pub fn open(flags: &[String]) -> Result<Self, DiagnosticDocument> {
        let cwd = std::env::current_dir().map_err(|e| {
            DiagnosticDocument::from_iter([Diagnostic::new(format!(
                "can't read the working directory: {e}"
            ))])
        })?;
        Self::open_in(&cwd, flags)
    }

    pub fn open_in(cwd: &Path, flags: &[String]) -> Result<Self, DiagnosticDocument> {
        let workspace = Workspace::open_in(cwd, None, flags, &[])?;
        let files = Self::read_files(cwd, flags, &[])?;
        Ok(Self {
            cwd: cwd.to_path_buf(),
            flags: flags.to_vec(),
            also: Vec::new(),
            workspace,
            files,
            generation: 0,
        })
    }

    /// The library entries added by `load`, in the order added.
    pub fn loaded_entries(&self) -> &[String] {
        &self.also
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Every library file, in library order.
    pub fn files(&self) -> Vec<PathBuf> {
        self.files.iter().map(|(path, _)| path.clone()).collect()
    }

    /// The workspace, brought up to date with the files first.
    pub fn workspace(&mut self) -> Result<&mut Workspace, DiagnosticDocument> {
        self.refresh()?;
        Ok(&mut self.workspace)
    }

    /// Rebuilds if any library file was added, removed, changed or moved since the last build.
    pub fn refresh(&mut self) -> Result<Refresh, DiagnosticDocument> {
        let now = Self::read_files(&self.cwd, &self.flags, &self.also)?;
        let mut report = diff(&self.files, &now, self.generation);
        if !report.changed {
            return Ok(report);
        }
        let rebuilt = Workspace::open_in(&self.cwd, None, &self.flags, &self.also)?;
        report.ids = ids_of(&rebuilt, &report);
        self.workspace = rebuilt;
        self.files = now;
        self.generation += 1;
        report.generation = self.generation;
        Ok(report)
    }

    /// Adds `entries` (each a file, a directory or a glob) to the library, after what is there, and checks every id
    /// the new files touch. Atomic: on any failure nothing changes.
    pub fn load(&mut self, entries: &[String]) -> Result<Refresh, DiagnosticDocument> {
        let mut also = self.also.clone();
        for entry in entries {
            if !also.contains(entry) {
                also.push(entry.clone());
            }
        }
        let now = Self::read_files(&self.cwd, &self.flags, &also)?;
        let mut report = diff(&self.files, &now, self.generation);
        if !report.changed && also == self.also {
            return Ok(report);
        }
        let mut candidate = Workspace::open_in(&self.cwd, None, &self.flags, &also)?;
        let touched: Vec<PathBuf> = report
            .added
            .iter()
            .chain(&report.modified)
            .map(PathBuf::from)
            .collect();
        let mut problems = DiagnosticDocument::default();
        for (kind, id) in candidate.ids_declared_by(&touched) {
            let checked = match kind {
                Kind::Model => candidate.check_model_id(&id, &[]).map(|_| ()),
                Kind::Schema => candidate.check_schema_id(&id).map(|_| ()),
                Kind::Viewpoint => Ok(()),
            };
            if let Err(found) = checked {
                problems.extend(found.diagnostics);
            }
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        report.ids = ids_of(&candidate, &report);
        self.workspace = candidate;
        self.also = also;
        self.files = now;
        self.generation += 1;
        report.changed = true;
        report.generation = self.generation;
        Ok(report)
    }

    /// The retractions in force, for every model id the library has.
    pub fn retractions(&mut self) -> Result<Vec<RetractionReport>, DiagnosticDocument> {
        self.workspace()?.retractions()
    }

    fn read_files(
        cwd: &Path,
        flags: &[String],
        also: &[String],
    ) -> Result<Vec<(PathBuf, u64)>, DiagnosticDocument> {
        let library = Library::resolve(
            &LibraryRequest {
                flags: flags.to_vec(),
                root_file: None,
                also: also.to_vec(),
            },
            cwd,
        )?;
        library
            .files()
            .into_iter()
            .map(|path| {
                let bytes = std::fs::read(&path).map_err(|e| {
                    DiagnosticDocument::from_iter([Diagnostic::new(format!(
                        "can't read {}: {e}",
                        path.display()
                    ))])
                })?;
                Ok((path, content_hash(&bytes)))
            })
            .collect()
    }
}

fn diff(old: &[(PathBuf, u64)], new: &[(PathBuf, u64)], generation: u64) -> Refresh {
    let name = |path: &PathBuf| path.display().to_string();
    let added: Vec<String> = new
        .iter()
        .filter(|(path, _)| !old.iter().any(|(p, _)| p == path))
        .map(|(path, _)| name(path))
        .collect();
    let removed: Vec<String> = old
        .iter()
        .filter(|(path, _)| !new.iter().any(|(p, _)| p == path))
        .map(|(path, _)| name(path))
        .collect();
    let modified: Vec<String> = new
        .iter()
        .filter(|(path, hash)| old.iter().any(|(p, h)| p == path && h != hash))
        .map(|(path, _)| name(path))
        .collect();
    let common_old: Vec<&PathBuf> = old
        .iter()
        .map(|(p, _)| p)
        .filter(|p| new.iter().any(|(q, _)| q == *p))
        .collect();
    let common_new: Vec<&PathBuf> = new
        .iter()
        .map(|(p, _)| p)
        .filter(|p| old.iter().any(|(q, _)| q == *p))
        .collect();
    let reordered = common_old != common_new;
    Refresh {
        changed: !added.is_empty() || !removed.is_empty() || !modified.is_empty() || reordered,
        generation,
        added,
        removed,
        modified,
        reordered,
        ids: Vec::new(),
    }
}

fn ids_of(workspace: &Workspace, report: &Refresh) -> Vec<String> {
    let touched: Vec<PathBuf> = report
        .added
        .iter()
        .chain(&report.modified)
        .map(PathBuf::from)
        .collect();
    workspace
        .ids_declared_by(&touched)
        .into_iter()
        .map(|(kind, id)| format!("{} {id}", kind.word()))
        .collect()
}
