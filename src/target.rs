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
use crate::model::standing::{self, Lease};
use crate::model::turtle::is_valid_label;
use crate::model::workspace::Workspace;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    File(PathBuf),
    /// A pattern with `*`/`?`/`**` that names no existing file.
    Glob(String),
    /// `@sys*`, `model:@acme-?`: every id on the library path the pattern matches (`*` is any run of characters, `?` one).
    IdGlob {
        kind: Option<Kind>,
        pattern: String,
    },
    Id {
        /// Set when written `schema:@x` / `model:@x`.
        kind: Option<Kind>,
        id: String,
    },
}

impl Target {
    /// What `@id` names: one id, or — when it holds `*` or `?` — every id the pattern matches.
    fn id(kind: Option<Kind>, id: &str) -> Target {
        if id.contains(['*', '?']) {
            Target::IdGlob {
                kind,
                pattern: id.to_string(),
            }
        } else {
            Target::Id {
                kind,
                id: id.to_string(),
            }
        }
    }

    /// What an argument names: `@id` or `kind:@id` (an id), a pattern with `*`/`?` (a glob), a bare word that is a valid id and no existing
    /// file (an id: `acme` for `@acme`), or otherwise a file. `@` is only needed to force an id where a file of that name exists.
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
                return Target::id(Some(kind), id);
            }
        }
        if let Some(id) = arg.strip_prefix('@') {
            return Target::id(None, id);
        }
        if arg.contains(['*', '?']) && !Path::new(arg).exists() {
            return Target::Glob(arg.to_string());
        }
        // A bare word that could only be an id (letters, digits, `_`, `-`: no `/`, `.`, `*`, `:`) and names no file here is the id
        // `@word`. `@id` stays the explicit form, and the way to say "an id, even though a file of that name exists".
        if is_valid_label(arg) && !Path::new(arg).exists() {
            return Target::Id {
                kind: None,
                id: arg.to_string(),
            };
        }
        Target::File(PathBuf::from(arg))
    }
}

/// What a command does about library files that would not parse. A command that only reads warns and carries on; one that
/// verifies (`check`, `test`) fails, so that a pass means the whole library was readable. `--strict` makes any command fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    Warn,
    Fail,
}

thread_local! {
    static FORCE_STRICT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// While the guard lives, every command on this thread fails on a skipped file (the `--strict` flag).
pub struct StrictGuard(bool);

pub fn force_strict(on: bool) -> StrictGuard {
    StrictGuard(FORCE_STRICT.with(|f| f.replace(on || f.get())))
}

impl Drop for StrictGuard {
    fn drop(&mut self) {
        FORCE_STRICT.with(|f| f.set(self.0));
    }
}

/// Whether `--strict` is in force for the command now running.
pub fn strict_forced() -> bool {
    FORCE_STRICT.with(std::cell::Cell::get)
}

fn settle(opened: Opened, policy: Policy) -> Result<Opened, DiagnosticDocument> {
    let skipped = opened.workspace.skipped();
    if skipped.is_empty() {
        return Ok(opened);
    }
    if policy == Policy::Fail || strict_forced() {
        opened.workspace.require_complete()?;
    }
    for file in skipped {
        crate::diagnostic::warn(file.summary());
    }
    Ok(opened)
}

/// A workspace opened over what a target names, and the ids it resolved to.
pub struct Opened {
    pub workspace: Lease,
    pub subjects: Vec<(Kind, String)>,
    library: Vec<String>,
    /// A glob target, which every later workspace must include too.
    also: Vec<String>,
}

impl Opened {
    /// The workspace to use for the subject at `index`. On the command line each subject after the first is checked
    /// in a fresh workspace, so what an earlier one loaded doesn't leak into the next (`None` means "use
    /// `self.workspace`"); the standing workspace of a REPL or server is one workspace, and scoping keeps
    /// subjects apart.
    pub fn isolated(&self, index: usize) -> Result<Option<Workspace>, DiagnosticDocument> {
        if index == 0 || self.workspace.is_standing() {
            return Ok(None);
        }
        Workspace::open_with(None, &self.library, &self.also).map(Some)
    }
}

/// The kind a file target is, given what the command expects and what the filename says.
fn file_kind(arg: &str, path: &Path, hint: Option<Kind>) -> Result<Kind, DiagnosticDocument> {
    // The command says what it expects (`gulliver model`), the filename says what the
    // file is: when they disagree, say so rather than parse a schema as a model.
    if let (Some(wanted), Some(named)) = (hint, files::kind_of(path))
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
    Ok(hint.or_else(|| files::kind_of(path)).unwrap_or_else(|| {
        if looks_like_schema(path) {
            Kind::Schema
        } else {
            Kind::Model
        }
    }))
}

/// The ids a glob selects, of the kind the command expects.
fn glob_subjects(
    workspace: &Workspace,
    pattern: &str,
    hint: Option<Kind>,
) -> Result<Vec<(Kind, String)>, DiagnosticDocument> {
    let subjects: Vec<(Kind, String)> = workspace
        .ids_selected_by(pattern)
        .into_iter()
        .filter(|(kind, _)| hint.is_none_or(|h| h == *kind))
        .collect();
    if subjects.is_empty() {
        return Err(single(format!(
            "{pattern:?} selects no schema or model ids"
        )));
    }
    Ok(subjects)
}

/// Whether `text` matches `pattern`, where `*` is any run of characters (including none) and `?` is any one.
fn wildcard_matches(pattern: &str, text: &str) -> bool {
    let (pattern, text): (Vec<char>, Vec<char>) =
        (pattern.chars().collect(), text.chars().collect());
    let (mut p, mut t, mut star, mut mark) = (0, 0, None, 0);
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            mark = t;
            p += 1;
        } else if let Some(s) = star {
            p = s + 1;
            mark += 1;
            t = mark;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// The ids an `@pattern` selects, of the kind written or the kind the command expects.
fn id_glob_subjects(
    workspace: &Workspace,
    pattern: &str,
    wanted: Option<Kind>,
) -> Result<Vec<(Kind, String)>, DiagnosticDocument> {
    let subjects: Vec<(Kind, String)> = workspace
        .ids_matching(&|id| wildcard_matches(pattern, id))
        .into_iter()
        .filter(|(kind, _)| wanted.is_none_or(|w| w == *kind))
        .collect();
    if subjects.is_empty() {
        return Err(single(format!(
            "no {}id on the library path matches @{pattern} (see `gulliver list`)",
            wanted.map_or(String::new(), |k| format!("{} ", k.word()))
        )));
    }
    Ok(subjects)
}

/// The one `(kind, id)` an `@id` names, which `wanted` narrows when the id is both kinds.
fn id_subject(
    workspace: &Workspace,
    id: &str,
    wanted: Option<Kind>,
) -> Result<(Kind, String), DiagnosticDocument> {
    let kinds: Vec<Kind> = workspace
        .kinds_of(id)
        .into_iter()
        .filter(|k| wanted.is_none_or(|w| w == *k))
        .collect();
    match kinds.as_slice() {
        [only] => Ok((*only, id.to_string())),
        [] => Err(single(format!(
            "no file on the library path declares {}@{id} (see `gulliver \
             list`; entries come from --library, a gulliver.yaml, or GULLIVER_LIBRARY)",
            wanted.map_or(String::new(), |k| format!("{}:", k.word()))
        ))),
        _ => Err(single(format!(
            "@{id} is both a schema and a model — say `schema:@{id}` or `model:@{id}`"
        ))),
    }
}

/// Opens `arg` for a command. `hint` is the kind the command expects (`gulliver
/// schema` says schema); without one, a file's name says (falling back to
/// parsing it) and an id that is both kinds is an error asking which.
///
/// When a REPL or server has installed a standing workspace, that is what the target is resolved in (a file or
/// a glob it names joins the library). Naming a `library` of your own is a one-off: a workspace of its own.
pub fn open(
    arg: &str,
    hint: Option<Kind>,
    library: &[String],
) -> Result<Opened, DiagnosticDocument> {
    open_with(arg, hint, library, Policy::Warn)
}

pub fn open_with(
    arg: &str,
    hint: Option<Kind>,
    library: &[String],
    policy: Policy,
) -> Result<Opened, DiagnosticDocument> {
    settle(open_unsettled(arg, hint, library)?, policy)
}

fn open_unsettled(
    arg: &str,
    hint: Option<Kind>,
    library: &[String],
) -> Result<Opened, DiagnosticDocument> {
    let target = Target::parse(arg);
    if library.is_empty()
        && let Some(opened) = open_standing(arg, &target, hint)
    {
        return opened;
    }
    match target {
        Target::File(path) => {
            let kind = file_kind(arg, &path, hint)?;
            let mut workspace = Workspace::open(Some((&path, kind)), library)?;
            let id = workspace.id_of(&path, kind)?;
            Ok(Opened {
                workspace: Lease::owned(workspace),
                subjects: vec![(kind, id)],
                // Later subjects (none, for a file) would start from the library alone.
                library: library.to_vec(),
                also: Vec::new(),
            })
        }
        Target::Glob(pattern) => {
            // The glob adds to the library; it does not replace the project file.
            let workspace = Workspace::open_with(None, library, std::slice::from_ref(&pattern))?;
            let subjects = glob_subjects(&workspace, &pattern, hint)?;
            Ok(Opened {
                workspace: Lease::owned(workspace),
                subjects,
                library: library.to_vec(),
                also: vec![pattern],
            })
        }
        Target::IdGlob { kind, pattern } => {
            let workspace = Workspace::open(None, library)?;
            let subjects = id_glob_subjects(&workspace, &pattern, kind.or(hint))?;
            Ok(Opened {
                workspace: Lease::owned(workspace),
                subjects,
                library: library.to_vec(),
                also: Vec::new(),
            })
        }
        Target::Id { kind, id } => {
            let workspace = Workspace::open(None, library)?;
            let subject = id_subject(&workspace, &id, kind.or(hint))?;
            Ok(Opened {
                workspace: Lease::owned(workspace),
                subjects: vec![subject],
                library: library.to_vec(),
                also: Vec::new(),
            })
        }
    }
}

/// `open` in the installed standing workspace, if there is one (and it is free).
fn open_standing(
    arg: &str,
    target: &Target,
    hint: Option<Kind>,
) -> Option<Result<Opened, DiagnosticDocument>> {
    // The entry a file or glob contributes to the library, and what the file is.
    let (entry, file) = match target {
        Target::File(path) => (Some(arg.to_string()), Some(path)),
        Target::Glob(pattern) => (Some(pattern.clone()), None),
        Target::Id { .. } | Target::IdGlob { .. } => (None, None),
    };
    let kind = match file.map(|path| file_kind(arg, path, hint)) {
        Some(Err(e)) => return standing::installed().then_some(Err(e)),
        Some(Ok(kind)) => Some(kind),
        None => None,
    };
    if let Some(entry) = entry {
        let added = standing::with_installed(|s| {
            if s.has_entry(&entry) {
                Ok(())
            } else {
                s.add_entries(&[entry]).map(|_| ())
            }
        })?;
        if let Err(e) = added {
            return Some(Err(e));
        }
    }
    let mut lease = match Lease::standing()? {
        Ok(lease) => lease,
        Err(e) => return Some(Err(e)),
    };
    let subjects = match (target, kind) {
        (Target::File(path), Some(kind)) => lease.id_of(path, kind).map(|id| vec![(kind, id)]),
        (Target::Glob(pattern), _) => glob_subjects(&lease, pattern, hint),
        (Target::IdGlob { kind, pattern }, _) => id_glob_subjects(&lease, pattern, kind.or(hint)),
        (Target::Id { kind, id }, _) => {
            id_subject(&lease, id, kind.or(hint)).map(|subject| vec![subject])
        }
        (Target::File(_), None) => unreachable!("a file target has a kind"),
    };
    Some(subjects.map(|subjects| Opened {
        workspace: lease,
        subjects,
        library: Vec::new(),
        also: Vec::new(),
    }))
}

/// Every distinct `(kind, id)` over several targets, in order.
pub fn open_all(
    args: &[String],
    hint: Option<Kind>,
    library: &[String],
) -> Result<Vec<Opened>, DiagnosticDocument> {
    open_all_with(args, hint, library, Policy::Warn)
}

pub fn open_all_with(
    args: &[String],
    hint: Option<Kind>,
    library: &[String],
    policy: Policy,
) -> Result<Vec<Opened>, DiagnosticDocument> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for arg in args {
        let mut opened = open_with(arg, hint, library, policy)?;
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

    #[test]
    fn a_bare_word_that_could_only_be_an_id_is_an_id_unless_a_file_has_that_name() {
        let expected = |id: &str| Target::Id {
            kind: None,
            id: id.into(),
        };
        assert_eq!(Target::parse("bowtie-asis"), expected("bowtie-asis"));
        assert_eq!(Target::parse("acme_2"), expected("acme_2"));
        // Anything with a path character, a dot or a colon is not a bare id.
        for not_an_id in ["a/b", "acme.yaml", "./acme", "C:acme", "a b", ""] {
            assert!(
                !matches!(Target::parse(not_an_id), Target::Id { .. }),
                "{not_an_id:?}"
            );
        }
    }
}
