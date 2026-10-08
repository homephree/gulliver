//! What a command's argument names: a **file**, a **glob** of files, or an
//! **id** on the library path (`@hospital`, optionally `schema:@x`/`model:@x`
//! when the id exists as both kinds).
//!
//! A file is a *part* of the id it declares, so naming one means "that id" —
//! the same thing `@id` says without knowing where the files are. A glob is a
//! library entry like any other, and means every id any selected file
//! declares.

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use crate::model::files::{self, Kind};
use crate::model::workspace::Workspace;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    File(PathBuf),
    /// A pattern with `*`/`?`/`**` that names no existing file.
    Glob(String),
    Id {
        /// Set when written `schema:@x` / `model:@x`.
        kind: Option<Kind>,
        id: String,
    },
}

impl Target {
    pub fn parse(arg: &str) -> Target {
        // An IME or "smart" keyboard can turn `@` into the fullwidth `＠`
        // (U+FF20); it is never meant as part of a path.
        let normalised = arg.replace('\u{FF20}', "@");
        let arg = normalised.as_str();
        for (prefix, kind) in [
            ("schema:@", Kind::Schema),
            ("model:@", Kind::Model),
            ("viewpoint:@", Kind::Viewpoint),
        ] {
            if let Some(id) = arg.strip_prefix(prefix) {
                return Target::Id {
                    kind: Some(kind),
                    id: id.to_string(),
                };
            }
        }
        if let Some(id) = arg.strip_prefix('@') {
            return Target::Id {
                kind: None,
                id: id.to_string(),
            };
        }
        if arg.contains(['*', '?']) && !Path::new(arg).exists() {
            return Target::Glob(arg.to_string());
        }
        Target::File(PathBuf::from(arg))
    }
}

/// A workspace opened over what a target names, and the ids it resolved to.
pub struct Opened {
    pub workspace: Workspace,
    pub subjects: Vec<(Kind, String)>,
    library: Vec<String>,
    /// A glob target, which every later workspace must include too.
    also: Vec<String>,
}

impl Opened {
    /// A fresh workspace over the same library — each subject is checked in
    /// isolation, so what an earlier one loaded doesn't leak into the next.
    pub fn fresh_workspace(&self) -> Result<Workspace, DiagnosticDocument> {
        Workspace::open_with(None, &self.library, &self.also)
    }
}

/// Opens `arg` for a command. `hint` is the kind the command expects (`gulliver
/// schema` says schema); without one, a file's name says (falling back to
/// parsing it) and an id that is both kinds is an error asking which.
pub fn open(
    arg: &str,
    hint: Option<Kind>,
    library: &[String],
) -> Result<Opened, DiagnosticDocument> {
    match Target::parse(arg) {
        Target::File(path) => {
            // The command says what it expects (`gulliver model`), the filename says what the
            // file is: when they disagree, say so rather than parse a schema as a model.
            if let (Some(wanted), Some(named)) = (hint, files::kind_of(&path))
                && wanted != named
            {
                return Err(single(format!(
                    "{arg:?} is named like a {named} (`*.{named}.*`), but this command expects a \
                     {wanted}. Did you mean `gulliver {named} {arg}` (or just `gulliver check \
                     {arg}`)? If it came from `--library *.yaml`, the shell expanded the glob into \
                     several arguments: quote it, `--library '*.yaml'`",
                    named = named.word(),
                    wanted = wanted.word(),
                )));
            }
            let kind = hint.or_else(|| files::kind_of(&path)).unwrap_or_else(|| {
                if looks_like_schema(&path) {
                    Kind::Schema
                } else {
                    Kind::Model
                }
            });
            let mut workspace = Workspace::open(Some((&path, kind)), library)?;
            let id = workspace.id_of(&path, kind)?;
            Ok(Opened {
                workspace,
                subjects: vec![(kind, id)],
                // Later subjects (none, for a file) would start from the library alone.
                library: library.to_vec(),
                also: Vec::new(),
            })
        }
        Target::Glob(pattern) => {
            // The glob adds to the library; it does not replace the project file.
            let workspace = Workspace::open_with(None, library, std::slice::from_ref(&pattern))?;
            let subjects: Vec<(Kind, String)> = workspace
                .ids_selected_by(&pattern)
                .into_iter()
                .filter(|(kind, _)| hint.is_none_or(|h| h == *kind))
                .collect();
            if subjects.is_empty() {
                return Err(single(format!(
                    "{pattern:?} selects no schema or model ids"
                )));
            }
            Ok(Opened {
                workspace,
                subjects,
                library: library.to_vec(),
                also: vec![pattern],
            })
        }
        Target::Id { kind, id } => {
            let workspace = Workspace::open(None, library)?;
            let wanted = kind.or(hint);
            let kinds: Vec<Kind> = workspace
                .kinds_of(&id)
                .into_iter()
                .filter(|k| wanted.is_none_or(|w| w == *k))
                .collect();
            let kind = match kinds.as_slice() {
                [only] => *only,
                [] => {
                    return Err(single(format!(
                        "no file on the library path declares {}@{id} (see `gulliver \
                         list`; entries come from --library, a gulliver.yaml, or GULLIVER_LIBRARY)",
                        wanted.map_or(String::new(), |k| format!("{}:", k.word()))
                    )));
                }
                _ => {
                    return Err(single(format!(
                        "@{id} is both a schema and a model — say `schema:@{id}` or `model:@{id}`"
                    )));
                }
            };
            Ok(Opened {
                workspace,
                subjects: vec![(kind, id)],
                library: library.to_vec(),
                also: Vec::new(),
            })
        }
    }
}

/// Every distinct `(kind, id)` over several targets, in order.
pub fn open_all(
    args: &[String],
    hint: Option<Kind>,
    library: &[String],
) -> Result<Vec<Opened>, DiagnosticDocument> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for arg in args {
        let mut opened = open(arg, hint, library)?;
        opened
            .subjects
            .retain(|subject| seen.insert(subject.clone()));
        if !opened.subjects.is_empty() {
            out.push(opened);
        }
    }
    Ok(out)
}

/// Schema or model? The filename says (`*.schema.*` / `*.model.*`); only a file
/// named on the command line that carries neither infix falls back to whether
/// its YAML/JSON parses as a schema (see `files::kind_of`).
pub(crate) fn looks_like_schema(path: &Path) -> bool {
    match files::kind_of(path) {
        Some(kind) => kind == Kind::Schema,
        None => {
            matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("yaml" | "yml" | "json")
            ) && files::parse_schema_file(path).is_ok()
        }
    }
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_argument_is_a_file_a_glob_or_an_id() {
        assert_eq!(
            Target::parse("@uaf-1-3"),
            Target::Id {
                kind: None,
                id: "uaf-1-3".into()
            }
        );
        assert_eq!(
            Target::parse("\u{FF20}uaf-1-3"),
            Target::Id {
                kind: None,
                id: "uaf-1-3".into()
            },
            "a fullwidth at-sign is an at-sign"
        );
        assert_eq!(
            Target::parse("model:@hospital"),
            Target::Id {
                kind: Some(Kind::Model),
                id: "hospital".into()
            }
        );
        assert_eq!(
            Target::parse("schemas/uaf/*.schema.yaml"),
            Target::Glob("schemas/uaf/*.schema.yaml".into())
        );
        assert_eq!(
            Target::parse("a/b.model.yaml"),
            Target::File("a/b.model.yaml".into())
        );
    }
}
