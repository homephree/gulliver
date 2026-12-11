//! The library path: *which files* a model's imports may be found in
//! (`dev_log/PHASE-9.md`).
//!
//! An import names an **id**; the library path says where to look. It is an
//! ordered list of entries — a file, a directory, or a glob (`*`, `?`, `**`)
//! — and every file it selects is *read* (its header) to learn which id it
//! declares. Several files may declare one id: they are *parts* of it, and
//! the id is their union.
//!
//! Where the entries come from, first present wins (they replace one
//! another; they do not add): `--library` flags, else a `gulliver.yaml`
//! project file found at the nearest ancestor of the working directory
//! (its `library:` list, relative to itself), else `GULLIVER_LIBRARY` (a
//! path-list). The file named on the command line is itself always part of
//! the library — it is what you asked for — but **its directory is not**: what
//! else is on the path is exactly what the entries above say, so you cherry-pick
//! by naming files, directories or globs.
//!
//! Because parts union, entries never shadow one another and their order
//! carries no meaning for results — only for reports.

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use crate::loader;
use crate::model::files::{FileCache, Kind, ModelFile, SchemaFile, kind_of};
use crate::model::sources::{Source, SourceSpec, Sources};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// Name of the optional project file holding `library:`.
pub const PROJECT_FILE: &str = "gulliver.yaml";
/// The environment variable consulted when neither flags nor a project file
/// supply entries.
pub const ENV_VAR: &str = "GULLIVER_LIBRARY";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectFile {
    #[serde(default)]
    library: Vec<String>,
    /// Named places the library reads from; an entry `name:path` is a path inside one (`sources.rs`).
    #[serde(default)]
    sources: BTreeMap<String, SourceSpec>,
    /// Base of derived namespaces (`<base>/<kind>/<id>#`) — for ids that
    /// state none. Default: `workspace::DERIVED_NAMESPACE_BASE`.
    #[serde(default)]
    namespace_base: Option<String>,
}

/// Where a library entry came from — for reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Flag,
    ProjectFile,
    Environment,
    /// The file named on the command line — always included, whatever its name.
    CommandLine,
}

/// What the caller asks for: the `--library` flags it was given, and the file
/// named on the command line (which is itself always included, whatever its
/// name — but its directory is not).
#[derive(Debug, Clone, Default)]
pub struct LibraryRequest {
    pub flags: Vec<String>,
    pub root_file: Option<PathBuf>,
    /// Entries added to whatever the sources above supply, rather than
    /// replacing them — a glob named on the command line.
    pub also: Vec<String>,
}

/// One resolved entry: the expression as written, where it came from, and
/// the files it selected (sorted).
#[derive(Debug, Clone, Serialize)]
pub struct LibraryEntry {
    pub expression: String,
    pub origin: Origin,
    /// The source the entry reads from, when it is written `name:path`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub files: Vec<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct Library {
    pub entries: Vec<LibraryEntry>,
    /// From the project file's `namespace_base:`, if it has one.
    pub namespace_base: Option<String>,
    /// The project file's `sources:`, resolved.
    pub sources: Sources,
}

impl Library {
    /// Resolves the request against the filesystem, relative to `cwd`.
    pub fn resolve(request: &LibraryRequest, cwd: &Path) -> Result<Library, DiagnosticDocument> {
        let project = find_project_file(cwd)?;
        // Sources belong to the project, whoever supplies the entries: a `--library` flag may name one too.
        let sources = match &project {
            Some((path, file)) => Sources::resolve(path, &file.sources, cwd)?,
            None => Sources::default(),
        };
        let mut raw: Vec<(String, PathBuf, Origin)> = Vec::new();
        if !request.flags.is_empty() {
            for flag in &request.flags {
                raw.push((flag.clone(), cwd.to_path_buf(), Origin::Flag));
            }
        } else if let Some(entries) = project.as_ref().filter(|p| !p.1.library.is_empty()) {
            let base = entries.0.parent().unwrap_or(Path::new("")).to_path_buf();
            for entry in &entries.1.library {
                raw.push((entry.clone(), base.clone(), Origin::ProjectFile));
            }
        } else if let Some(value) = std::env::var_os(ENV_VAR) {
            for path in std::env::split_paths(&value) {
                if let Some(text) = path.to_str().filter(|text| !text.is_empty()) {
                    raw.push((text.to_string(), cwd.to_path_buf(), Origin::Environment));
                }
            }
        }
        for expression in &request.also {
            raw.push((expression.clone(), cwd.to_path_buf(), Origin::CommandLine));
        }
        let mut entries = Vec::new();
        for (expression, base, origin) in raw {
            let literal = absolute(Path::new(&expression), &base);
            let (source, files) = match sources.split(&expression, &literal)? {
                Some((source, "")) => (Some(source.name.clone()), own_library(source)?),
                Some((source, inside)) => (
                    Some(source.name.clone()),
                    expand_in(&expression, inside, &source.root)?,
                ),
                None => (None, expand(&expression, &base)?),
            };
            entries.push(LibraryEntry {
                expression,
                origin,
                source,
                files,
            });
        }
        if let Some(root) = &request.root_file {
            entries.push(LibraryEntry {
                expression: root.display().to_string(),
                origin: Origin::CommandLine,
                source: None,
                files: vec![absolute(root, cwd)],
            });
        }
        Ok(Library {
            entries,
            namespace_base: project.and_then(|(_, file)| file.namespace_base),
            sources,
        })
    }

    /// Every selected file once, in entry order then path order.
    pub fn files(&self) -> Vec<PathBuf> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for entry in &self.entries {
            for file in &entry.files {
                if seen.insert(crate::model::files::canonical(file)) {
                    out.push(file.clone());
                }
            }
        }
        out
    }
}

fn absolute(path: &Path, cwd: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    }
}

/// `gulliver fetch`: brings the repository sources of the project file found from `cwd` onto this machine
/// (`sources::fetch`). `only` names sources; empty means all of them.
pub fn fetch_sources(
    cwd: &Path,
    only: &[String],
    update: bool,
) -> Result<crate::model::sources::FetchReport, DiagnosticDocument> {
    let Some((path, project)) = find_project_file(cwd)? else {
        return Err(single(format!(
            "no {PROJECT_FILE} here or above: sources are declared in a project file"
        )));
    };
    crate::model::sources::fetch(&path, &project.sources, only, update)
}

/// `name:` alone: the files of the source's own library, as the `gulliver.yaml` at its root lists them. Its
/// entries must stay inside it, and its own `sources:` are not followed: an entry of its library that names
/// one is an error, since what that source is would be decided by a file this project does not control.
fn own_library(source: &Source) -> Result<Vec<PathBuf>, DiagnosticDocument> {
    let entry = format!("{}:", source.name);
    let file = source.root.join(PROJECT_FILE);
    if !file.is_file() {
        return Err(single(format!(
            "library entry {entry:?} asks for the source's own library, and the source has no \
             {PROJECT_FILE} at its root: name the paths wanted (`{entry}schemas/*.schema.yaml`)"
        )));
    }
    let project: ProjectFile =
        loader::load_document(&file).map_err(|e| single(format!("{}: {e}", file.display())))?;
    let mut files = Vec::new();
    for written in &project.library {
        let path = Path::new(written);
        let leaves = path.has_root()
            || written.starts_with(['/', '\\'])
            || path
                .components()
                .any(|part| matches!(part, Component::ParentDir | Component::Prefix(_)));
        let names_a_source = written
            .split_once(':')
            .is_some_and(|(prefix, _)| project.sources.contains_key(prefix));
        if leaves || names_a_source {
            return Err(single(format!(
                "library entry {entry:?}: the source's own library has the entry {written:?}, which {}; \
                 name the paths wanted from it instead (`{entry}schemas/*.schema.yaml`)",
                if leaves {
                    "is outside the source"
                } else {
                    "reads from a source of its own, and those are not followed"
                }
            )));
        }
        for found in expand_in(&format!("{entry}{written}"), written, &source.root)? {
            if !files.contains(&found) {
                files.push(found);
            }
        }
    }
    Ok(files)
}

/// Expands an entry written as a plain path, relative to `base` (see `expand_in`).
fn expand(expression: &str, base: &Path) -> Result<Vec<PathBuf>, DiagnosticDocument> {
    expand_in(expression, expression, base)
}

fn find_project_file(cwd: &Path) -> Result<Option<(PathBuf, ProjectFile)>, DiagnosticDocument> {
    for dir in cwd.ancestors() {
        let candidate = dir.join(PROJECT_FILE);
        if candidate.is_file() {
            let project: ProjectFile = loader::load_document(&candidate)
                .map_err(|e| single(format!("{}: {e}", candidate.display())))?;
            return Ok(Some((candidate, project)));
        }
    }
    Ok(None)
}

/// Expands one entry. A directory selects the kind-infixed files directly in
/// it; a glob selects what it matches; a file is itself. Anything an entry
/// *explicitly* selects must carry a kind infix — you asked for it by name,
/// so a file we can't classify is an error naming it. A glob or directory that
/// selects nothing is harmless (a library may list `profiles/**` before it has
/// any); `gulliver list` shows it with no files. A path that does not exist at
/// all is still an error: that is a typo.
///
/// `expression` is the entry as written (for messages); `written` is the path to expand, relative to `base`
/// (for an entry in a source, what follows `name:` and the source's root).
fn expand_in(
    expression: &str,
    written: &str,
    base: &Path,
) -> Result<Vec<PathBuf>, DiagnosticDocument> {
    let path = absolute(Path::new(written), base);
    let has_glob = written.contains(['*', '?']);
    let mut files = if has_glob {
        glob(&path)
    } else if path.is_dir() {
        directory_files(&path)
    } else if path.is_file() {
        vec![path.clone()]
    } else {
        return Err(single(format!(
            "library entry {expression:?} does not exist"
        )));
    };
    if has_glob || path.is_file() {
        for file in &files {
            if kind_of(file).is_none() {
                return Err(single(format!(
                    "library entry {expression:?} selects {}, which isn't named \
                     `*.schema.<ext>` or `*.model.<ext>` — say which it is by its name",
                    file.display()
                )));
            }
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

/// The kind-infixed files directly inside `dir` (not recursive).
fn directory_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && kind_of(path).is_some())
        .collect();
    files.sort();
    files
}

// ---------------------------------------------------------------------------
// Globbing — `*` (any run of characters within one path segment), `?` (one
// character), `**` (any number of directories, including none). A small
// matcher of our own rather than a crate: this is the whole feature.
// ---------------------------------------------------------------------------

/// Files matching `pattern` (an absolute path whose segments may contain
/// wildcards).
pub(crate) fn glob(pattern: &Path) -> Vec<PathBuf> {
    let mut root = PathBuf::new();
    let mut segments: Vec<String> = Vec::new();
    for component in pattern.components() {
        let text = component.as_os_str().to_string_lossy().into_owned();
        if segments.is_empty() && !text.contains(['*', '?']) {
            root.push(component);
        } else {
            segments.push(text);
        }
    }
    let mut out = Vec::new();
    walk(&root, &segments, &mut out);
    out
}

fn walk(dir: &Path, segments: &[String], out: &mut Vec<PathBuf>) {
    let Some((segment, rest)) = segments.split_first() else {
        return;
    };
    if segment == "**" {
        // Zero directories…
        walk(dir, rest, out);
        // …or descend into each subdirectory and keep going.
        for sub in children(dir).into_iter().filter(|p| p.is_dir()) {
            if !is_hidden(&sub) {
                walk(&sub, segments, out);
            }
        }
        return;
    }
    for child in children(dir) {
        let name = child.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !segment_matches(segment, name) {
            continue;
        }
        if rest.is_empty() {
            if child.is_file() {
                out.push(child);
            }
        } else if child.is_dir() {
            walk(&child, rest, out);
        }
    }
}

fn children(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        // `file_type` doesn't follow symlinks, so a link back up the tree
        // can't make `**` loop.
        .filter(|entry| entry.file_type().is_ok_and(|ty| !ty.is_symlink()))
        .map(|entry| entry.path())
        .collect()
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with('.'))
}

/// Does `name` match one segment `pattern`? Like a shell, a wildcard does
/// not match a leading `.` unless the pattern itself starts with one.
fn segment_matches(pattern: &str, name: &str) -> bool {
    if name.starts_with('.') && !pattern.starts_with('.') {
        return false;
    }
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let (mut pi, mut ni) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) && p[pi] != '*' {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

// ---------------------------------------------------------------------------
// The index
// ---------------------------------------------------------------------------

/// One file's header, as the index sees it.
#[derive(Debug, Clone, Serialize)]
pub struct Part {
    pub path: PathBuf,
    /// The namespace this file states, if it states one (a Turtle file has no
    /// header, so never does).
    pub namespace: Option<String>,
}

/// A library file that could not be read as a schema, model or viewpoint, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Skipped {
    pub path: PathBuf,
    pub diagnostics: DiagnosticDocument,
}

impl Skipped {
    /// One line for a warning or a listing: the file and the first line of the reason.
    pub fn summary(&self) -> String {
        let reason = self
            .diagnostics
            .diagnostics
            .first()
            .map_or("", |d| d.message.lines().next().unwrap_or(""));
        format!("skipped {}: {reason}", self.path.display())
    }
}

/// Every selected file, grouped by what it declares: `(kind, id)` → parts.
#[derive(Debug, Clone, Default)]
pub struct Index {
    parts: BTreeMap<(Kind, String), Vec<Part>>,
}

impl Index {
    /// Reads every file the library selects and groups them by id. A file
    /// that won't parse is an error naming it — you chose it. Parts of one
    /// id that state different namespaces are an error naming both.
    pub fn build(files: &mut FileCache, library: &Library) -> Result<Index, DiagnosticDocument> {
        let (index, skipped) = Self::build_tolerant(files, library)?;
        match skipped.into_iter().next() {
            Some(first) => Err(first.diagnostics),
            None => Ok(index),
        }
    }

    /// The same, except that a file that won't parse is set aside, with the reason, and the rest are indexed. Which
    /// id such a file belongs to cannot be known (its header is what failed), so callers decide what a skipped file
    /// means: a warning for a command that only reads, a failure for one that verifies.
    pub fn build_tolerant(
        files: &mut FileCache,
        library: &Library,
    ) -> Result<(Index, Vec<Skipped>), DiagnosticDocument> {
        let mut index = Index::default();
        let mut skipped = Vec::new();
        for path in library.files() {
            let Some(kind) = kind_of(&path) else {
                continue;
            };
            if let Err(diagnostics) = index.add(files, path.clone(), kind) {
                skipped.push(Skipped { path, diagnostics });
            }
        }
        index.check_agreement()?;
        Ok((index, skipped))
    }

    /// Adds `path` as a part of whatever id it declares, **as `kind`**, if it
    /// isn't one already — how the file named on the command line gets in
    /// whatever it's called (the command says what it is). Re-checks that the
    /// parts of its id still agree.
    pub fn include(
        &mut self,
        files: &mut FileCache,
        path: &Path,
        kind: Kind,
    ) -> Result<(), DiagnosticDocument> {
        let key = crate::model::files::canonical(path);
        let known = self
            .parts
            .values()
            .flatten()
            .any(|part| crate::model::files::canonical(&part.path) == key);
        if !known {
            self.add(files, path.to_path_buf(), kind)?;
            self.check_agreement()?;
        }
        Ok(())
    }

    fn add(
        &mut self,
        files: &mut FileCache,
        path: PathBuf,
        kind: Kind,
    ) -> Result<(), DiagnosticDocument> {
        let (id, namespace) = header(files, &path, kind)?;
        self.parts
            .entry((kind, id))
            .or_default()
            .push(Part { path, namespace });
        Ok(())
    }

    fn check_agreement(&self) -> Result<(), DiagnosticDocument> {
        for ((kind, id), parts) in &self.parts {
            let stated: Vec<&Part> = parts.iter().filter(|p| p.namespace.is_some()).collect();
            if let Some(first) = stated.first()
                && let Some(other) = stated.iter().find(|p| p.namespace != first.namespace)
            {
                return Err(single(format!(
                    "{} id {id:?} has parts that disagree on its namespace: {} says {:?}, \
                     {} says {:?}",
                    kind.word(),
                    first.path.display(),
                    first.namespace.as_deref().unwrap_or(""),
                    other.path.display(),
                    other.namespace.as_deref().unwrap_or(""),
                )));
            }
        }
        Ok(())
    }

    /// The parts of `id`, in path order.
    pub fn parts(&self, kind: Kind, id: &str) -> &[Part] {
        self.parts
            .get(&(kind, id.to_string()))
            .map_or(&[], Vec::as_slice)
    }

    pub fn ids(&self) -> impl Iterator<Item = (Kind, &str, &[Part])> {
        self.parts
            .iter()
            .map(|((kind, id), parts)| (*kind, id.as_str(), parts.as_slice()))
    }
}

fn stated(namespace: &str) -> Option<String> {
    (!namespace.is_empty()).then(|| namespace.to_string())
}

/// A file's `(id, stated namespace)`.
fn header(
    files: &mut FileCache,
    path: &Path,
    kind: Kind,
) -> Result<(String, Option<String>), DiagnosticDocument> {
    Ok(match kind {
        Kind::Schema => match &*files.schema(path)? {
            SchemaFile::Yaml(source) => (source.id.clone(), stated(&source.namespace)),
            SchemaFile::Turtle { id, .. } => (id.clone(), None),
        },
        Kind::Model => match &*files.model(path)? {
            ModelFile::Yaml(source) => (source.id.clone(), stated(&source.namespace)),
            ModelFile::Turtle { id, .. } => (id.clone(), None),
        },
        Kind::Viewpoint => (files.viewpoint(path)?.id.clone(), None),
    })
}

// ---------------------------------------------------------------------------
// `gulliver list`
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct LibraryListing {
    /// The project's named sources and where each is read from.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<Source>,
    pub entries: Vec<ListedEntry>,
    pub ids: Vec<ListedId>,
    /// Files the library selects that could not be read; the ids above leave them out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ListedEntry {
    pub expression: String,
    pub origin: Origin,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub files: usize,
}

#[derive(Debug, Serialize)]
pub struct ListedId {
    pub kind: &'static str,
    pub id: String,
    pub namespace: Option<String>,
    /// A viewpoint's title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The schema ids a model or viewpoint is written against — which is how you
    /// tell what applies to what.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub schemas: Vec<String>,
    pub files: Vec<PathBuf>,
}

/// What `gulliver list` prints: the entries and what each selected,
/// then every id found and the files that make it up.
pub fn list(request: &LibraryRequest, cwd: &Path) -> Result<LibraryListing, DiagnosticDocument> {
    let library = Library::resolve(request, cwd)?;
    let mut files = FileCache::default();
    let (index, skipped) = Index::build_tolerant(&mut files, &library)?;
    Ok(LibraryListing {
        skipped: skipped.iter().map(Skipped::summary).collect(),
        sources: library.sources.iter().cloned().collect(),
        entries: library
            .entries
            .iter()
            .map(|entry| ListedEntry {
                expression: entry.expression.clone(),
                origin: entry.origin.clone(),
                source: entry.source.clone(),
                files: entry.files.len(),
            })
            .collect(),
        ids: index
            .ids()
            .map(|(kind, id, parts)| {
                let mut title = None;
                let mut schemas: Vec<String> = Vec::new();
                for part in parts {
                    let entries: Vec<String> = match kind {
                        Kind::Viewpoint => match files.viewpoint(&part.path) {
                            Ok(source) => {
                                title = title.take().or_else(|| source.title.clone());
                                source.schemas.clone()
                            }
                            Err(_) => Vec::new(),
                        },
                        Kind::Model => match files.model(&part.path).as_deref() {
                            Ok(ModelFile::Yaml(source)) => source.schemas.clone(),
                            _ => Vec::new(),
                        },
                        Kind::Schema => Vec::new(),
                    };
                    for entry in entries {
                        if let Ok(entry) = crate::model::entry::parse_entry(&entry)
                            && !schemas.contains(&entry.id)
                        {
                            schemas.push(entry.id);
                        }
                    }
                }
                ListedId {
                    kind: kind.word(),
                    id: id.to_string(),
                    namespace: parts.iter().find_map(|p| p.namespace.clone()),
                    title,
                    schemas,
                    files: parts.iter().map(|p| p.path.clone()).collect(),
                }
            })
            .collect(),
    })
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir() -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gulliver-library-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, name: &str, contents: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, contents).unwrap();
        path
    }

    const MODEL: &str = "id: {ID}\nnamespace: \"https://example.org/{NS}#\"\n";

    fn model(id: &str, namespace: &str) -> String {
        MODEL.replace("{ID}", id).replace("{NS}", namespace)
    }

    #[test]
    fn segments_match_like_a_shell() {
        assert!(segment_matches("*.model.yaml", "hospital.model.yaml"));
        assert!(segment_matches("h?spital*", "hospital-baseline.model.yaml"));
        assert!(segment_matches("*", "anything"));
        assert!(!segment_matches("*.model.yaml", "hospital.schema.yaml"));
        assert!(!segment_matches("a?c", "ac"));
        assert!(
            !segment_matches("*", ".hidden"),
            "a wildcard skips dotfiles"
        );
        assert!(segment_matches(".*", ".hidden"));
        assert!(segment_matches("a*b*c", "aXXbYYc"));
        assert!(!segment_matches("a*b*c", "aXXbYY"));
    }

    #[test]
    fn a_directory_entry_selects_only_kind_infixed_files_and_is_not_recursive() {
        let dir = temp_dir();
        write(&dir, "a.model.yaml", &model("a", "a"));
        write(&dir, "b.schema.yaml", &model("b", "b"));
        write(&dir, "notes.yaml", "id: ignored\n");
        write(&dir, "sub/c.model.yaml", &model("c", "c"));
        let files = expand(dir.to_str().unwrap(), Path::new("")).unwrap();
        let names: Vec<_> = files
            .iter()
            .map(|f| f.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(names, ["a.model.yaml", "b.schema.yaml"]);
    }

    #[test]
    fn globs_cherry_pick_and_double_star_recurses() {
        let dir = temp_dir();
        write(&dir, "x/one.model.yaml", &model("one", "one"));
        write(&dir, "x/deep/two.model.yaml", &model("two", "two"));
        write(&dir, "y/three.model.yaml", &model("three", "three"));
        let names = |pattern: &str| -> Vec<String> {
            expand(pattern, &dir)
                .unwrap()
                .iter()
                .map(|f| f.file_name().unwrap().to_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(names("x/*.model.yaml"), ["one.model.yaml"]);
        assert_eq!(names("**/*.model.yaml").len(), 3);
        assert_eq!(names("x/**/*.model.yaml").len(), 2);
        assert_eq!(names("*/three.model.yaml"), ["three.model.yaml"]);
    }

    #[test]
    fn a_missing_path_or_an_unclassifiable_file_is_an_error_but_an_empty_glob_is_not() {
        let dir = temp_dir();
        write(&dir, "plain.yaml", "id: p\n");
        let missing = expand("nope", &dir).unwrap_err();
        assert!(missing.diagnostics[0].message.contains("does not exist"));
        let unclassified = expand("plain.yaml", &dir).unwrap_err();
        assert!(unclassified.diagnostics[0].message.contains("plain.yaml"));
        // A glob or directory that selects nothing is harmless.
        assert!(expand("*.model.yaml", &dir).unwrap().is_empty());
        assert!(
            expand("no-such-dir/**/*.schema.*", &dir)
                .unwrap()
                .is_empty()
        );
        let empty_dir = dir.join("empty");
        std::fs::create_dir_all(&empty_dir).unwrap();
        assert!(expand("empty", &dir).unwrap().is_empty());
    }

    #[test]
    fn only_the_named_file_joins_the_library_not_its_directory() {
        let dir = temp_dir();
        let a = write(
            &dir,
            "hospital-a.model.yaml",
            &model("hospital", "hospital"),
        );
        let b = write(
            &dir,
            "hospital-b.model.yaml",
            &model("hospital", "hospital"),
        );
        write(&dir, "other.model.yaml", &model("other", "other"));
        // The named file alone: its siblings are not on the path.
        let library = Library::resolve(
            &LibraryRequest {
                flags: vec![],
                root_file: Some(a.clone()),
                also: vec![],
            },
            &dir,
        )
        .unwrap();
        assert_eq!(library.entries.len(), 1);
        assert_eq!(library.entries[0].origin, Origin::CommandLine);
        let mut cache = FileCache::default();
        let index = Index::build(&mut cache, &library).unwrap();
        assert_eq!(index.parts(Kind::Model, "hospital").len(), 1);
        assert_eq!(index.parts(Kind::Model, "other").len(), 0);
        // Naming the other part (a file entry) adds it: that is how you cherry-pick.
        let library = Library::resolve(
            &LibraryRequest {
                flags: vec![b.to_str().unwrap().to_string()],
                root_file: Some(a),
                also: vec![],
            },
            &dir,
        )
        .unwrap();
        let index = Index::build(&mut cache, &library).unwrap();
        assert_eq!(index.parts(Kind::Model, "hospital").len(), 2);
        assert_eq!(
            index.parts(Kind::Schema, "hospital").len(),
            0,
            "kinds are separate"
        );
    }

    #[test]
    fn parts_that_disagree_on_namespace_are_an_error_naming_both() {
        let dir = temp_dir();
        write(&dir, "a.model.yaml", &model("hospital", "one"));
        write(&dir, "b.model.yaml", &model("hospital", "two"));
        let library = Library::resolve(
            &LibraryRequest {
                flags: vec![dir.to_str().unwrap().to_string()],
                root_file: None,
                also: vec![],
            },
            &dir,
        )
        .unwrap();
        let error = Index::build(&mut FileCache::default(), &library).unwrap_err();
        let message = &error.diagnostics[0].message;
        assert!(message.contains("a.model.yaml") && message.contains("b.model.yaml"));
        assert!(message.contains("disagree on its namespace"));
    }

    #[test]
    fn a_selected_file_that_does_not_parse_is_an_error_naming_it() {
        let dir = temp_dir();
        write(&dir, "broken.model.yaml", "::: not yaml :::");
        let library = Library::resolve(
            &LibraryRequest {
                flags: vec![dir.to_str().unwrap().to_string()],
                root_file: None,
                also: vec![],
            },
            &dir,
        )
        .unwrap();
        let error = Index::build(&mut FileCache::default(), &library).unwrap_err();
        assert!(error.diagnostics[0].message.contains("broken.model.yaml"));
    }

    #[test]
    fn flags_replace_the_project_file_which_replaces_the_environment() {
        let dir = temp_dir();
        write(&dir, "proj/gulliver.yaml", "library: [lib]\n");
        write(&dir, "proj/lib/p.model.yaml", &model("p", "p"));
        write(&dir, "flagged/f.model.yaml", &model("f", "f"));
        let proj = dir.join("proj");

        // Project file: found from the working directory, entries relative to it.
        let from_project = Library::resolve(&LibraryRequest::default(), &proj).unwrap();
        assert_eq!(from_project.entries[0].origin, Origin::ProjectFile);
        assert_eq!(from_project.files().len(), 1);

        // …and also from a subdirectory (nearest ancestor).
        std::fs::create_dir_all(proj.join("deeper")).unwrap();
        let nested = Library::resolve(&LibraryRequest::default(), &proj.join("deeper")).unwrap();
        assert_eq!(nested.entries[0].origin, Origin::ProjectFile);

        // A flag replaces it.
        let flagged = Library::resolve(
            &LibraryRequest {
                flags: vec![dir.join("flagged").to_str().unwrap().to_string()],
                root_file: None,
                also: vec![],
            },
            &proj,
        )
        .unwrap();
        assert_eq!(flagged.entries.len(), 1);
        assert_eq!(flagged.entries[0].origin, Origin::Flag);
        assert!(flagged.files()[0].ends_with("f.model.yaml"));
    }

    #[test]
    fn the_project_file_can_set_the_base_of_derived_namespaces() {
        let dir = temp_dir();
        write(
            &dir,
            "gulliver.yaml",
            "namespace_base: \"https://example.org/ns\"\n",
        );
        let library = Library::resolve(&LibraryRequest::default(), &dir).unwrap();
        assert_eq!(
            library.namespace_base.as_deref(),
            Some("https://example.org/ns")
        );
        assert!(library.entries.is_empty(), "no `library:` is fine");
        assert_eq!(
            crate::model::workspace::derived_namespace(
                "https://example.org/ns/",
                Kind::Schema,
                "archlang"
            ),
            "https://example.org/ns/schema/archlang#"
        );
    }

    #[test]
    fn a_glob_named_on_the_command_line_adds_to_the_project_file_not_replaces_it() {
        let dir = temp_dir();
        write(&dir, "gulliver.yaml", "library: [lib]\n");
        write(&dir, "lib/p.model.yaml", &model("p", "p"));
        write(&dir, "other/o.model.yaml", &model("o", "o"));
        let library = Library::resolve(
            &LibraryRequest {
                flags: vec![],
                root_file: None,
                also: vec!["other/*.model.yaml".to_string()],
            },
            &dir,
        )
        .unwrap();
        let origins: Vec<_> = library.entries.iter().map(|e| e.origin.clone()).collect();
        assert_eq!(origins, vec![Origin::ProjectFile, Origin::CommandLine]);
        assert_eq!(library.files().len(), 2);
    }

    // ---- named sources (`sources.rs`) ----

    /// A project in `dir/project` whose source `base` is `dir/base`, holding one model.
    fn project_with_a_source(extra: &str) -> PathBuf {
        let dir = temp_dir();
        write(&dir, "base/models/b.model.yaml", &model("b", "b"));
        write(&dir, "base/other.model.yaml", &model("o", "o"));
        write(
            &dir,
            "project/gulliver.yaml",
            &format!("sources:\n  base: {{path: ../base}}\n{extra}"),
        );
        dir.join("project")
    }

    fn resolve(dir: &Path) -> Result<Library, DiagnosticDocument> {
        Library::resolve(&LibraryRequest::default(), dir)
    }

    #[test]
    fn an_entry_that_names_a_source_is_a_path_inside_it() {
        let dir = project_with_a_source("library: [\"base:models/*.model.yaml\"]\n");
        let library = resolve(&dir).unwrap();
        assert_eq!(library.entries[0].source.as_deref(), Some("base"));
        let files = library.files();
        assert_eq!(files.len(), 1);
        assert!(files[0].ends_with("base/models/b.model.yaml"));
    }

    #[test]
    fn a_source_entry_may_be_a_file_or_a_directory_too() {
        let dir = project_with_a_source("library: [\"base:other.model.yaml\", \"base:models\"]\n");
        assert_eq!(resolve(&dir).unwrap().files().len(), 2);
    }

    #[test]
    fn a_flag_may_name_a_source_of_the_project() {
        let dir = project_with_a_source("library: []\n");
        let library = Library::resolve(
            &LibraryRequest {
                flags: vec!["base:models".to_string()],
                ..LibraryRequest::default()
            },
            &dir,
        )
        .unwrap();
        assert_eq!(library.files().len(), 1);
    }

    #[test]
    fn an_entry_that_names_an_undeclared_source_is_an_error_naming_those_declared() {
        let dir = project_with_a_source("library: [\"bose:models\"]\n");
        let problem = format!("{:?}", resolve(&dir).unwrap_err());
        assert!(
            problem.contains("names the source \\\"bose\\\"") && problem.contains("declared: base"),
            "{problem}"
        );
    }

    #[test]
    fn a_source_entry_cannot_leave_the_source() {
        for entry in ["base:../project", "base:/etc"] {
            let dir = project_with_a_source(&format!("library: [\"{entry}\"]\n"));
            let problem = format!("{:?}", resolve(&dir).unwrap_err());
            assert!(
                problem.contains("must stay inside the source"),
                "{entry}: {problem}"
            );
        }
    }

    #[test]
    fn a_source_that_is_not_a_directory_is_an_error_naming_it() {
        let dir = temp_dir();
        write(&dir, "gulliver.yaml", "sources:\n  base: {path: nowhere}\n");
        let problem = format!("{:?}", resolve(&dir).unwrap_err());
        assert!(
            problem.contains("source \\\"base\\\"") && problem.contains("not a directory"),
            "{problem}"
        );
    }

    #[test]
    fn a_source_name_must_be_a_label_of_two_characters_or_more() {
        let dir = temp_dir();
        write(&dir, "c/x.model.yaml", &model("x", "x"));
        write(&dir, "gulliver.yaml", "sources:\n  c: {path: c}\n");
        let problem = format!("{:?}", resolve(&dir).unwrap_err());
        assert!(problem.contains("two or more characters"), "{problem}");
    }

    #[test]
    fn the_local_file_replaces_a_source_by_name_and_cannot_add_one() {
        let dir = project_with_a_source("library: [\"base:models\"]\n");
        write(&dir, "../mine/models/m.model.yaml", &model("m", "m"));
        write(
            &dir,
            "gulliver.local.yaml",
            "sources:\n  base: {path: ../mine}\n",
        );
        let library = resolve(&dir).unwrap();
        assert!(library.files()[0].ends_with("mine/models/m.model.yaml"));
        let source = library.sources.iter().next().unwrap();
        assert_eq!(
            source.origin,
            crate::model::sources::SourceOrigin::LocalFile
        );

        write(
            &dir,
            "gulliver.local.yaml",
            "sources:\n  extra: {path: ../mine}\n",
        );
        let problem = format!("{:?}", resolve(&dir).unwrap_err());
        assert!(problem.contains("does not declare"), "{problem}");
    }

    #[test]
    fn a_colon_that_is_not_a_source_is_left_alone() {
        // No sources declared: a one-letter prefix (a drive) and an address are not source names.
        let sources = Sources::default();
        assert!(
            sources
                .split("C:\\lib", Path::new("C:\\lib"))
                .unwrap()
                .is_none()
        );
        assert!(
            sources
                .split("https://example.org/x", Path::new("nope"))
                .unwrap()
                .is_none()
        );
        // A file that exists under that very name is a file.
        let dir = temp_dir();
        let file = write(&dir, "odd:name.model.yaml", &model("z", "z"));
        assert!(
            sources
                .split("odd:name.model.yaml", &file)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn an_unknown_key_in_the_project_file_is_an_error() {
        let dir = temp_dir();
        write(&dir, "gulliver.yaml", "libary: [lib]\n");
        let problem = format!("{:?}", resolve(&dir).unwrap_err());
        assert!(problem.contains("libary"), "{problem}");
    }

    #[test]
    fn a_source_named_alone_is_its_own_library() {
        let dir = project_with_a_source("library: [\"base:\"]\n");
        // No project file in the source: say so, and what to write.
        let problem = format!("{:?}", resolve(&dir).unwrap_err());
        assert!(
            problem.contains("has no gulliver.yaml at its root"),
            "{problem}"
        );

        write(
            &dir,
            "../base/gulliver.yaml",
            "library: [models]\nnamespace_base: \"https://x.example\"\n",
        );
        let library = resolve(&dir).unwrap();
        let files = library.files();
        assert_eq!(
            files.len(),
            1,
            "what its library lists, not everything in it"
        );
        assert!(files[0].ends_with("base/models/b.model.yaml"));
        assert_eq!(
            library.namespace_base, None,
            "its base of namespaces is not taken"
        );
    }

    #[test]
    fn a_sources_own_library_cannot_leave_it_or_read_sources_of_its_own() {
        for (theirs, says) in [
            ("library: [\"../project\"]\n", "is outside the source"),
            (
                "sources:\n  deeper: {path: models}\nlibrary: [\"deeper:b.model.yaml\"]\n",
                "not followed",
            ),
        ] {
            let dir = project_with_a_source("library: [\"base:\"]\n");
            write(&dir, "../base/gulliver.yaml", theirs);
            let problem = format!("{:?}", resolve(&dir).unwrap_err());
            assert!(problem.contains(says), "{problem}");
        }
    }
}
