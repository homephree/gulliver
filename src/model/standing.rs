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
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub struct Standing {
    cwd: PathBuf,
    flags: Vec<String>,
    also: Vec<String>,
    /// `None` while a command has it (see `Lease`).
    workspace: Option<Workspace>,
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
    /// Diagnostics on those ids that were already there before the load and are still there (a load is refused only
    /// for new ones, so a fix can be loaded while something else is still wrong).
    pub still_failing: Vec<String>,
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
            workspace: Some(workspace),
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
        self.workspace.as_mut().ok_or_else(in_use)
    }

    /// Takes the workspace for the length of one command (refreshed first); [`Standing::restore`] puts it back, and
    /// keeps whatever the command loaded into it, so the next command starts warm.
    pub fn take(&mut self) -> Result<Workspace, DiagnosticDocument> {
        self.refresh()?;
        self.workspace.take().ok_or_else(in_use)
    }

    pub fn restore(&mut self, workspace: Workspace) {
        self.workspace = Some(workspace);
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
        self.workspace = Some(rebuilt);
        self.files = now;
        self.generation += 1;
        report.generation = self.generation;
        Ok(report)
    }

    /// Adds `entries` (each a file, a directory or a glob) to the library, after what is there, and checks every id
    /// the new files touch. Atomic: on any failure nothing changes.
    pub fn load(&mut self, entries: &[String]) -> Result<Refresh, DiagnosticDocument> {
        self.add(entries, true)
    }

    /// `load` without the check: the entries join the library and the workspace is rebuilt, whatever the files say.
    /// A command that names a file or a glob uses it, so that the command itself reports what is wrong with it.
    pub fn add_entries(&mut self, entries: &[String]) -> Result<Refresh, DiagnosticDocument> {
        self.add(entries, false)
    }

    fn add(&mut self, entries: &[String], check: bool) -> Result<Refresh, DiagnosticDocument> {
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
        // A load may not make things worse, but it may leave alone what was already wrong: the file that fixes a
        // failing model or schema has to be loadable while that id still fails. So only diagnostics the old
        // workspace did not already give are refused; the ones that remain are reported.
        let touched_ids: Vec<(Kind, String)> =
            candidate.ids_declared_by(&touched).into_iter().collect();
        let mut known: HashSet<String> = HashSet::new();
        if check && let Some(old) = self.workspace.as_mut() {
            for (kind, id) in &touched_ids {
                if let Err(found) = check_id(old, *kind, id) {
                    known.extend(found.diagnostics.into_iter().map(|d| d.message));
                }
            }
        }
        let mut problems = DiagnosticDocument::default();
        let mut remaining = Vec::new();
        for (kind, id) in touched_ids.iter().filter(|_| check) {
            if let Err(found) = check_id(&mut candidate, *kind, id) {
                for diagnostic in found.diagnostics {
                    if known.contains(&diagnostic.message) {
                        remaining.push(diagnostic.message);
                    } else {
                        problems.extend([diagnostic]);
                    }
                }
            }
        }
        // A file that will not parse is a problem like any other: refused if this load made it one, reported if it
        // already was.
        let old_skipped: Vec<String> = self
            .workspace
            .as_ref()
            .map(|w| w.skipped().iter().map(|s| s.summary()).collect())
            .unwrap_or_default();
        for skipped in candidate.skipped() {
            if check && !old_skipped.contains(&skipped.summary()) {
                problems.extend(skipped.diagnostics.diagnostics.iter().cloned());
            } else {
                remaining.push(skipped.summary());
            }
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        report.still_failing = remaining;
        report.ids = ids_of(&candidate, &report);
        self.workspace = Some(candidate);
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

    /// Whether the library already names `entry` (so adding it again would change nothing).
    pub fn has_entry(&self, entry: &str) -> bool {
        self.also.iter().any(|e| e == entry)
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

fn check_id(workspace: &mut Workspace, kind: Kind, id: &str) -> Result<(), DiagnosticDocument> {
    match kind {
        Kind::Model => workspace.check_model_id(id, &[]).map(|_| ()),
        Kind::Schema => workspace.check_schema_id(id).map(|_| ()),
        Kind::Viewpoint => Ok(()),
    }
}

fn in_use() -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(
        "the standing workspace is in use by another command",
    )])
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
        still_failing: Vec::new(),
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

// ---- the workspace a REPL or an MCP server keeps ---------------------------------------------------------------------------------

static AMBIENT: std::sync::Mutex<Option<Standing>> = std::sync::Mutex::new(None);

/// Makes `standing` the workspace commands use when they name no library of their own (a REPL or an MCP server
/// installs one when it starts). The command line never does, so one-shot commands stay what they were.
pub fn install(standing: Standing) {
    *AMBIENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(standing);
}

pub fn uninstall() {
    *AMBIENT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Whether a standing workspace is installed.
pub fn installed() -> bool {
    with_installed(|_| ()).is_some()
}

/// Runs `f` on the installed standing workspace, if there is one.
pub fn with_installed<T>(f: impl FnOnce(&mut Standing) -> T) -> Option<T> {
    AMBIENT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .map(f)
}

/// A workspace for the length of one command: either its own, or the standing one on loan. The standing one goes back
/// (with whatever the command loaded into it) when the lease is dropped, however the command ends.
pub struct Lease {
    workspace: Option<Workspace>,
    standing: bool,
}

impl Lease {
    pub fn owned(workspace: Workspace) -> Self {
        Self {
            workspace: Some(workspace),
            standing: false,
        }
    }

    /// The installed standing workspace, refreshed, if one is installed and free. `Err` is a refresh that failed.
    pub fn standing() -> Option<Result<Self, DiagnosticDocument>> {
        with_installed(|standing| {
            standing.take().map(|workspace| Self {
                workspace: Some(workspace),
                standing: true,
            })
        })
    }
}

impl Lease {
    pub fn is_standing(&self) -> bool {
        self.standing
    }
}

impl std::ops::Deref for Lease {
    type Target = Workspace;
    fn deref(&self) -> &Workspace {
        self.workspace
            .as_ref()
            .expect("a lease holds its workspace")
    }
}

impl std::ops::DerefMut for Lease {
    fn deref_mut(&mut self) -> &mut Workspace {
        self.workspace
            .as_mut()
            .expect("a lease holds its workspace")
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if self.standing
            && let Some(workspace) = self.workspace.take()
        {
            with_installed(|standing| standing.restore(workspace));
        }
    }
}
