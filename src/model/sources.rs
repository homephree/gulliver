//! Named sources: a place the library reads from, stated once in the project file and referred to by name
//! (`dev_log/Sources.md`).
//!
//! ```yaml
//! # gulliver.yaml
//! sources:
//!   phase: {path: ../phase}
//! library:
//!   - "phase:schemas/core/*.schema.yaml"
//! ```
//!
//! A library entry that starts with a declared source's name and a colon is a path inside that source; what
//! follows the colon is an entry like any other (a file, a directory or a glob), and it cannot leave the source.
//!
//! A source can be replaced, by name, without editing the shared project file: `gulliver.local.yaml` beside it
//! (not committed) may give the same name another `sources:` entry, and `GULLIVER_SOURCE_<NAME>=<directory>` in
//! the environment replaces it for one process. The environment wins over the local file, which wins over the
//! project file.

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use crate::loader;
use crate::model::turtle::is_valid_label;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// The uncommitted file beside the project file whose `sources:` replace the project's, by name.
pub const LOCAL_FILE: &str = "gulliver.local.yaml";
/// `GULLIVER_SOURCE_<NAME>=<directory>` replaces source `<name>` for this process.
pub const ENV_PREFIX: &str = "GULLIVER_SOURCE_";

/// One `sources:` entry as written.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceSpec {
    /// A directory, relative to the file that says so.
    pub path: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalFile {
    #[serde(default)]
    sources: BTreeMap<String, SourceSpec>,
}

/// Who said where a source is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceOrigin {
    ProjectFile,
    /// `gulliver.local.yaml`.
    LocalFile,
    /// `GULLIVER_SOURCE_<NAME>`.
    Environment,
}

/// A source, resolved to the directory its entries are read from.
#[derive(Debug, Clone, Serialize)]
pub struct Source {
    pub name: String,
    /// Where it is, as written (`../phase`).
    pub path: String,
    pub origin: SourceOrigin,
    /// The directory entries are resolved in.
    pub root: PathBuf,
}

/// The sources of one project, by name.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    by_name: BTreeMap<String, Source>,
}

impl Sources {
    /// Resolves the `sources:` of the project file at `project_file`, with the local file's and the
    /// environment's replacements. `cwd` is what a directory given in the environment is relative to.
    pub fn resolve(
        project_file: &Path,
        declared: &BTreeMap<String, SourceSpec>,
        cwd: &Path,
    ) -> Result<Sources, DiagnosticDocument> {
        let project_dir = project_file.parent().unwrap_or(Path::new(""));
        let mut problems = DiagnosticDocument::default();
        for name in declared.keys() {
            if !is_valid_label(name) || name.len() < 2 {
                problems.push(Diagnostic::new(format!(
                    "{}: source name {name:?} must be two or more characters: a letter or `_`, then \
                     letters, digits, `_` or `-`",
                    project_file.display()
                )));
            }
        }

        let local_file = project_dir.join(LOCAL_FILE);
        let local: BTreeMap<String, SourceSpec> = if local_file.is_file() {
            let file: LocalFile = loader::load_document(&local_file)
                .map_err(|e| single(format!("{}: {e}", local_file.display())))?;
            for name in file.sources.keys() {
                if !declared.contains_key(name) {
                    problems.push(Diagnostic::new(format!(
                        "{}: replaces source {name:?}, which {} does not declare",
                        local_file.display(),
                        project_file.display()
                    )));
                }
            }
            file.sources
        } else {
            BTreeMap::new()
        };

        let mut by_name = BTreeMap::new();
        for (name, spec) in declared {
            let (path, origin, base, said_by) = if let Some(directory) =
                std::env::var_os(env_name(name)).filter(|value| !value.is_empty())
            {
                (
                    directory.to_string_lossy().into_owned(),
                    SourceOrigin::Environment,
                    cwd,
                    env_name(name),
                )
            } else if let Some(spec) = local.get(name) {
                (
                    spec.path.clone(),
                    SourceOrigin::LocalFile,
                    project_dir,
                    local_file.display().to_string(),
                )
            } else {
                (
                    spec.path.clone(),
                    SourceOrigin::ProjectFile,
                    project_dir,
                    project_file.display().to_string(),
                )
            };
            let root = base.join(&path);
            if !root.is_dir() {
                problems.push(Diagnostic::new(format!(
                    "{said_by}: source {name:?} is at {path:?}, which is not a directory ({})",
                    root.display()
                )));
                continue;
            }
            by_name.insert(
                name.clone(),
                Source {
                    name: name.clone(),
                    path,
                    origin,
                    root,
                },
            );
        }
        if problems.is_empty() {
            Ok(Sources { by_name })
        } else {
            Err(problems)
        }
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Source> {
        self.by_name.values()
    }

    /// If `expression` is `<source>:<path>`, the source and the path inside it. An entry whose prefix looks
    /// like a source name that is not declared is an error, unless `literal` (the entry read as a plain path)
    /// exists, so a file whose name has a colon in it is still a file.
    pub fn split<'a>(
        &self,
        expression: &'a str,
        literal: &Path,
    ) -> Result<Option<(&Source, &'a str)>, DiagnosticDocument> {
        let Some((prefix, rest)) = expression.split_once(':') else {
            return Ok(None);
        };
        let Some(source) = self.by_name.get(prefix) else {
            // `C:\…` is a drive, `https://…` an address, and neither is a source.
            let could_be_a_name =
                prefix.len() >= 2 && is_valid_label(prefix) && !rest.starts_with("//");
            if !could_be_a_name || literal.exists() {
                return Ok(None);
            }
            let declared: Vec<&str> = self.by_name.keys().map(String::as_str).collect();
            return Err(single(format!(
                "library entry {expression:?} names the source {prefix:?}, which the project file's \
                 `sources:` does not declare ({})",
                if declared.is_empty() {
                    "it declares none".to_string()
                } else {
                    format!("declared: {}", declared.join(", "))
                }
            )));
        };
        if rest.is_empty() {
            return Err(single(format!(
                "library entry {expression:?} names the source and no path inside it"
            )));
        }
        let inside = Path::new(rest);
        if inside.is_absolute()
            || inside
                .components()
                .any(|part| matches!(part, Component::ParentDir | Component::Prefix(_)))
        {
            return Err(single(format!(
                "library entry {expression:?} must stay inside the source: write a path relative to \
                 its root, with no `..`"
            )));
        }
        Ok(Some((source, rest)))
    }
}

/// `phase-core` -> `GULLIVER_SOURCE_PHASE_CORE`.
pub fn env_name(source: &str) -> String {
    format!(
        "{ENV_PREFIX}{}",
        source.to_ascii_uppercase().replace('-', "_")
    )
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}
