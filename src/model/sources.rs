//! Named sources: a place the library reads from, stated once in the project file and referred to by name
//! (`dev_log/Sources.md`).
//!
//! ```yaml
//! # gulliver.yaml
//! sources:
//!   phase: {github: homephree/phase, version: v0.11.0}   # a repository at a version
//!   notes: {path: ../notes}                              # a directory
//! library:
//!   - "phase:schemas/core/*.schema.yaml"
//! ```
//!
//! A library entry that starts with a declared source's name and a colon is a path inside that source; what
//! follows the colon is an entry like any other (a file, a directory or a glob), and it cannot leave the source.
//!
//! **A repository is never fetched by a command that reads the library.** `gulliver fetch` (`fetch`, below) is
//! the one command that uses the network: it runs the user's `git`, copies the tree at the wanted commit into a
//! cache directory keyed by that commit, and writes what each version resolved to in `gulliver.lock` beside the
//! project file. Every other command reads the copy the lock names, and stops if it is not there.
//!
//! A source can be replaced, by name, without editing the shared project file: `gulliver.local.yaml` beside it
//! (not committed) may give the same name a directory, and `GULLIVER_SOURCE_<NAME>=<directory>` in the
//! environment replaces it for one process. The environment wins over the local file, which wins over the
//! project file.

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use crate::loader;
use crate::model::turtle::is_valid_label;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

/// The uncommitted file beside the project file whose `sources:` replace the project's, by name.
pub const LOCAL_FILE: &str = "gulliver.local.yaml";
/// Written by `gulliver fetch` beside the project file: the commit each version resolved to.
pub const LOCK_FILE: &str = "gulliver.lock";
/// `GULLIVER_SOURCE_<NAME>=<directory>` replaces source `<name>` for this process.
pub const ENV_PREFIX: &str = "GULLIVER_SOURCE_";
/// Where fetched copies are kept, if set; otherwise the platform's cache directory.
pub const CACHE_ENV: &str = "GULLIVER_CACHE";

/// One `sources:` entry as written: a directory (`path`), or a repository (`github` or `git`) at a `version`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceSpec {
    /// A directory, relative to the file that says so.
    #[serde(default)]
    pub path: Option<String>,
    /// `owner/repo` on GitHub.
    #[serde(default)]
    pub github: Option<String>,
    /// Any git remote: an `https://`, `ssh://` or `file://` address, `git@host:path`, or a directory.
    #[serde(default)]
    pub git: Option<String>,
    /// A tag, a branch or a full commit id. Required for a repository.
    #[serde(default)]
    pub version: Option<String>,
}

/// A `SourceSpec`, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    Directory(String),
    Repository(Repository),
}

/// A repository at a version, as the project file states it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    /// `github` or `git`: the key it was written under.
    pub kind: &'static str,
    /// What was written: `homephree/phase`, or the address.
    pub address: String,
    pub version: String,
}

impl Repository {
    /// The address `git` is given. A relative directory is relative to the project file.
    fn url(&self, project_dir: &Path) -> String {
        if self.kind == "github" {
            return format!("https://github.com/{}.git", self.address);
        }
        let is_remote = self.address.contains("://")
            || (self.address.contains('@') && self.address.contains(':'));
        if is_remote || Path::new(&self.address).is_absolute() {
            self.address.clone()
        } else {
            project_dir.join(&self.address).display().to_string()
        }
    }

    /// The directory under the cache that holds this repository's commits.
    fn cache_key(&self, project_dir: &Path) -> PathBuf {
        if self.kind == "github" {
            return Path::new("github.com").join(&self.address);
        }
        let url = self.url(project_dir);
        let tail: String = url
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\', ':'])
            .next()
            .unwrap_or("repository")
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .collect();
        Path::new("git").join(format!(
            "{tail}-{:016x}",
            crate::model::workspace::content_hash(url.as_bytes())
        ))
    }
}

impl SourceSpec {
    fn place(&self, name: &str) -> Result<Place, String> {
        let stated = [
            self.path.is_some(),
            self.github.is_some(),
            self.git.is_some(),
        ]
        .iter()
        .filter(|is| **is)
        .count();
        if stated != 1 {
            return Err(format!(
                "source {name:?} must say exactly one of `path`, `github` or `git`"
            ));
        }
        if let Some(path) = &self.path {
            if self.version.is_some() {
                return Err(format!(
                    "source {name:?} is a directory, which has no `version`"
                ));
            }
            return Ok(Place::Directory(path.clone()));
        }
        let (kind, address) = match (&self.github, &self.git) {
            (Some(address), _) => ("github", address),
            (_, Some(address)) => ("git", address),
            _ => unreachable!("one of the three is stated"),
        };
        let Some(version) = self.version.as_ref().filter(|v| !v.is_empty()) else {
            return Err(format!(
                "source {name:?} needs a `version`: a tag, a branch or a commit (there is no default, so that \
                 the project says which one it was written for)"
            ));
        };
        // Both are handed to `git` as arguments: neither may read as an option or a transport that runs a command.
        let safe = |text: &str| {
            !text.is_empty()
                && !text.starts_with('-')
                && !text.contains("::")
                && !text.chars().any(|c| c.is_control() || c.is_whitespace())
        };
        if !safe(address) || !safe(version) {
            return Err(format!(
                "source {name:?} has an address or version that cannot be used"
            ));
        }
        if kind == "github" {
            let parts: Vec<&str> = address.split('/').collect();
            let ok = |part: &str| {
                !part.is_empty()
                    && part != "."
                    && part != ".."
                    && part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            };
            if parts.len() != 2 || !parts.iter().all(|part| ok(part)) {
                return Err(format!(
                    "source {name:?}: `github:` is written `owner/repo`, not {address:?}"
                ));
            }
        }
        Ok(Place::Repository(Repository {
            kind,
            address: address.clone(),
            version: version.clone(),
        }))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalFile {
    #[serde(default)]
    sources: BTreeMap<String, SourceSpec>,
}

/// `gulliver.lock`: for each repository source, what was asked for and the commit it resolved to.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct LockFile {
    #[serde(default)]
    sources: BTreeMap<String, Locked>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Locked {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    github: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    git: Option<String>,
    version: String,
    commit: String,
}

impl Locked {
    fn of(repository: &Repository, commit: &str) -> Locked {
        Locked {
            github: (repository.kind == "github").then(|| repository.address.clone()),
            git: (repository.kind == "git").then(|| repository.address.clone()),
            version: repository.version.clone(),
            commit: commit.to_string(),
        }
    }

    fn is_for(&self, repository: &Repository) -> bool {
        Locked::of(repository, &self.commit) == *self
    }
}

fn read_lock(path: &Path) -> Result<LockFile, DiagnosticDocument> {
    if !path.is_file() {
        return Ok(LockFile::default());
    }
    // Not `loader::load_document`: that goes by the file's extension, and `.lock` is not one it knows.
    let text = std::fs::read_to_string(path)
        .map_err(|e| single(format!("can't read {}: {e}", path.display())))?;
    serde_saphyr::from_str(&text).map_err(|e| {
        single(format!(
            "{}: {e} (it is written by `gulliver fetch`; delete it and fetch again)",
            path.display()
        ))
    })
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
    /// A directory as written (`../phase`), when it is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// `owner/repo`, for a GitHub repository.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub github: Option<String>,
    /// The address of any other git repository.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git: Option<String>,
    /// The version asked for, and the commit the lock says it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    pub origin: SourceOrigin,
    /// The directory entries are resolved in.
    pub root: PathBuf,
}

/// The sources of one project, by name.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    by_name: BTreeMap<String, Source>,
}

/// The project file's `sources:`, checked, with nothing looked up on disk.
fn places(
    project_file: &Path,
    declared: &BTreeMap<String, SourceSpec>,
) -> Result<BTreeMap<String, Place>, DiagnosticDocument> {
    let mut problems = DiagnosticDocument::default();
    let mut places = BTreeMap::new();
    for (name, spec) in declared {
        if !is_valid_label(name) || name.len() < 2 {
            problems.push(Diagnostic::new(format!(
                "{}: source name {name:?} must be two or more characters: a letter or `_`, then \
                 letters, digits, `_` or `-`",
                project_file.display()
            )));
            continue;
        }
        match spec.place(name) {
            Ok(place) => {
                places.insert(name.clone(), place);
            }
            Err(problem) => problems.push(Diagnostic::new(format!(
                "{}: {problem}",
                project_file.display()
            ))),
        }
    }
    if problems.is_empty() {
        Ok(places)
    } else {
        Err(problems)
    }
}

impl Sources {
    /// Resolves the `sources:` of the project file at `project_file`, with the local file's and the
    /// environment's replacements. `cwd` is what a directory given in the environment is relative to. Nothing
    /// is fetched: a repository whose copy is not here is an error saying to run `gulliver fetch`.
    pub fn resolve(
        project_file: &Path,
        declared: &BTreeMap<String, SourceSpec>,
        cwd: &Path,
    ) -> Result<Sources, DiagnosticDocument> {
        if declared.is_empty() {
            return Ok(Sources::default());
        }
        let project_dir = project_file.parent().unwrap_or(Path::new(""));
        let places = places(project_file, declared)?;
        let mut problems = DiagnosticDocument::default();

        let local_file = project_dir.join(LOCAL_FILE);
        let mut local: BTreeMap<String, String> = BTreeMap::new();
        if local_file.is_file() {
            let file: LocalFile = loader::load_document(&local_file)
                .map_err(|e| single(format!("{}: {e}", local_file.display())))?;
            for (name, spec) in file.sources {
                if !declared.contains_key(&name) {
                    problems.push(Diagnostic::new(format!(
                        "{}: replaces source {name:?}, which {} does not declare",
                        local_file.display(),
                        project_file.display()
                    )));
                    continue;
                }
                match spec.place(&name) {
                    Ok(Place::Directory(path)) => {
                        local.insert(name, path);
                    }
                    Ok(Place::Repository(_)) => problems.push(Diagnostic::new(format!(
                        "{}: source {name:?} can be replaced by a directory (`path:`) only; a version \
                         belongs in {}",
                        local_file.display(),
                        project_file.display()
                    ))),
                    Err(problem) => problems.push(Diagnostic::new(format!(
                        "{}: {problem}",
                        local_file.display()
                    ))),
                }
            }
        }

        let lock_file = project_dir.join(LOCK_FILE);
        let lock = read_lock(&lock_file)?;
        let mut by_name = BTreeMap::new();
        for (name, place) in &places {
            let directory = |path: String, origin: SourceOrigin, base: &Path, said_by: String| {
                let root = base.join(&path);
                if root.is_dir() {
                    Ok(Source {
                        name: name.clone(),
                        path: Some(path),
                        github: None,
                        git: None,
                        version: None,
                        commit: None,
                        origin,
                        root,
                    })
                } else {
                    Err(format!(
                        "{said_by}: source {name:?} is at {path:?}, which is not a directory ({})",
                        root.display()
                    ))
                }
            };
            let resolved = if let Some(value) =
                std::env::var_os(env_name(name)).filter(|value| !value.is_empty())
            {
                directory(
                    value.to_string_lossy().into_owned(),
                    SourceOrigin::Environment,
                    cwd,
                    env_name(name),
                )
            } else if let Some(path) = local.get(name) {
                directory(
                    path.clone(),
                    SourceOrigin::LocalFile,
                    project_dir,
                    local_file.display().to_string(),
                )
            } else {
                match place {
                    Place::Directory(path) => directory(
                        path.clone(),
                        SourceOrigin::ProjectFile,
                        project_dir,
                        project_file.display().to_string(),
                    ),
                    Place::Repository(repository) => {
                        locked_copy(name, repository, &lock, project_dir).map(|(commit, root)| {
                            Source {
                                name: name.clone(),
                                path: None,
                                github: (repository.kind == "github")
                                    .then(|| repository.address.clone()),
                                git: (repository.kind == "git").then(|| repository.address.clone()),
                                version: Some(repository.version.clone()),
                                commit: Some(commit),
                                origin: SourceOrigin::ProjectFile,
                                root,
                            }
                        })
                    }
                }
            };
            match resolved {
                Ok(source) => {
                    by_name.insert(name.clone(), source);
                }
                Err(problem) => problems.push(Diagnostic::new(problem)),
            }
        }
        if problems.is_empty() {
            let sources = Sources { by_name };
            sources.remember_names();
            Ok(sources)
        } else {
            Err(problems)
        }
    }

    /// Records, for `shown`, how a file in each fetched copy is to be written.
    fn remember_names(&self) {
        let mut names = NAMES
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for source in self.by_name.values() {
            let Some(version) = &source.version else {
                continue;
            };
            let root = source.root.display().to_string();
            let label = format!("{}@{version}:", source.name);
            names.retain(|(known, _)| *known != root);
            names.push((root, label));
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
        // `name:` alone is the source's own library (`library.rs`).
        let inside = Path::new(rest);
        // `has_root`, not `is_absolute`: on Windows `/etc` has a root and no drive, and joining it would still
        // leave the source.
        if inside.has_root()
            || rest.starts_with(['/', '\\'])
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

/// The commit the lock gives `repository`, and the directory its copy is in; an error that says to fetch if the
/// lock has no entry, has one for another address or version, or the copy is not on this machine.
fn locked_copy(
    name: &str,
    repository: &Repository,
    lock: &LockFile,
    project_dir: &Path,
) -> Result<(String, PathBuf), String> {
    let wanted = format!(
        "{} {} at {}",
        repository.kind, repository.address, repository.version
    );
    let Some(locked) = lock.sources.get(name) else {
        return Err(format!(
            "source {name:?} ({wanted}) has not been fetched: run `gulliver fetch`"
        ));
    };
    if !locked.is_for(repository) {
        return Err(format!(
            "source {name:?} is now {wanted}, and {LOCK_FILE} still records {} at {}: run `gulliver fetch`",
            locked
                .github
                .as_deref()
                .or(locked.git.as_deref())
                .unwrap_or("another address"),
            locked.version
        ));
    }
    let root = cache_dir()?
        .join("sources")
        .join(repository.cache_key(project_dir))
        .join(&locked.commit);
    if !root.is_dir() {
        return Err(format!(
            "source {name:?} ({wanted}, commit {}) has no copy on this machine: run `gulliver fetch`",
            short(&locked.commit)
        ));
    }
    Ok((locked.commit.clone(), root))
}

/// The roots of the fetched copies this process has read from, and what to write for each (`phase@v0.11.0:`).
static NAMES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// `text` with every file in a fetched copy written `source@version:path` in place of its path in the cache,
/// which is long, holds a commit id, and differs from one machine to the next. Applied to what a command
/// prints. The copy's own directory (what `list` gives as a source's `root`) is left as it is.
pub fn shown(text: &str) -> String {
    let names = NAMES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut text = text.to_string();
    for (root, label) in names.iter() {
        if !text.contains(root.as_str()) && !root.contains('\\') {
            continue;
        }
        // As written, and as a quoted YAML or JSON string writes a Windows path.
        let escaped = root.replace('\\', "\\\\");
        for prefix in [
            format!("{root}/"),
            format!("{root}\\"),
            format!("{escaped}\\\\"),
        ] {
            if text.contains(&prefix) {
                text = text.replace(&prefix, label);
            }
        }
    }
    text
}

/// `phase-core` -> `GULLIVER_SOURCE_PHASE_CORE`.
pub fn env_name(source: &str) -> String {
    format!(
        "{ENV_PREFIX}{}",
        source.to_ascii_uppercase().replace('-', "_")
    )
}

/// `$GULLIVER_CACHE`, else the platform's cache directory with `gulliver` under it.
pub fn cache_dir() -> Result<PathBuf, String> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = var(CACHE_ENV) {
        return Ok(dir);
    }
    let found = if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library").join("Caches"))
    } else if cfg!(windows) {
        var("LOCALAPPDATA")
    } else {
        var("XDG_CACHE_HOME").or_else(|| var("HOME").map(|home| home.join(".cache")))
    };
    found.map(|dir| dir.join("gulliver")).ok_or_else(|| {
        format!("can't tell where to keep fetched sources: set {CACHE_ENV} to a directory")
    })
}

fn short(commit: &str) -> &str {
    &commit[..commit.len().min(12)]
}

// ---------------------------------------------------------------------------
// gulliver fetch
// ---------------------------------------------------------------------------

/// What `gulliver fetch` did for one source.
#[derive(Debug, Serialize)]
pub struct Fetched {
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub github: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git: Option<String>,
    pub version: String,
    pub commit: String,
    /// `fetched` (a copy was made), `present` (the locked copy was already here).
    pub outcome: &'static str,
    /// The commit the lock named before, when this fetch changed it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct FetchReport {
    pub fetched: Vec<Fetched>,
    /// The lock file, when it was written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock: Option<String>,
}

/// `gulliver fetch [<source>...]`: for each repository source of the project file at `project_file` (or those
/// named), makes sure the copy the lock names is on this machine, resolving the version and writing the lock
/// where it has no entry for it or (`update`) again for every one. The only place Gulliver uses the network.
pub fn fetch(
    project_file: &Path,
    declared: &BTreeMap<String, SourceSpec>,
    only: &[String],
    update: bool,
) -> Result<FetchReport, DiagnosticDocument> {
    let project_dir = project_file.parent().unwrap_or(Path::new(""));
    let places = places(project_file, declared)?;
    for name in only {
        match places.get(name) {
            None => {
                return Err(single(format!(
                    "{} declares no source {name:?}",
                    project_file.display()
                )));
            }
            Some(Place::Directory(_)) => {
                return Err(single(format!(
                    "source {name:?} is a directory: there is nothing to fetch"
                )));
            }
            Some(Place::Repository(_)) => {}
        }
    }
    let lock_file = project_dir.join(LOCK_FILE);
    let mut lock = read_lock(&lock_file)?;
    let before = LockFile {
        sources: lock.sources.clone(),
    };
    let cache = cache_dir().map_err(single)?.join("sources");
    let mut fetched = Vec::new();
    for (name, place) in &places {
        let Place::Repository(repository) = place else {
            continue;
        };
        if !only.is_empty() && !only.contains(name) {
            continue;
        }
        let url = repository.url(project_dir);
        let locked = lock
            .sources
            .get(name)
            .filter(|locked| locked.is_for(repository))
            .cloned();
        let commit = match &locked {
            Some(locked) if !update => locked.commit.clone(),
            _ => resolve_version(&url, &repository.version)
                .map_err(|problem| single(format!("source {name:?}: {problem}")))?,
        };
        let root = cache.join(repository.cache_key(project_dir)).join(&commit);
        let outcome = if root.is_dir() {
            "present"
        } else {
            copy_commit(&url, &repository.version, &commit, &root)
                .map_err(|problem| single(format!("source {name:?}: {problem}")))?;
            "fetched"
        };
        let was = locked
            .as_ref()
            .filter(|locked| locked.commit != commit)
            .map(|locked| locked.commit.clone());
        lock.sources
            .insert(name.clone(), Locked::of(repository, &commit));
        fetched.push(Fetched {
            source: name.clone(),
            github: (repository.kind == "github").then(|| repository.address.clone()),
            git: (repository.kind == "git").then(|| repository.address.clone()),
            version: repository.version.clone(),
            commit,
            outcome,
            was,
        });
    }
    // A source the project no longer declares as a repository has no place in the lock.
    lock.sources
        .retain(|name, _| matches!(places.get(name), Some(Place::Repository(_))));
    let written = if lock != before {
        let text = format!(
            "# Written by `gulliver fetch`: the commit each source's version resolved to. Commit it with the \
             project;\n# do not edit it.\n{}",
            crate::render_yaml(&lock)
        );
        std::fs::write(&lock_file, text)
            .map_err(|e| single(format!("can't write {}: {e}", lock_file.display())))?;
        Some(lock_file.display().to_string())
    } else {
        None
    };
    Ok(FetchReport {
        fetched,
        lock: written,
    })
}

/// Runs `git` with `args` in `dir`, never asking the user anything, and returns what it printed.
fn git(dir: Option<&Path>, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    command
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null());
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    let output = command.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "`git` is not on the path, and fetching a source needs it".to_string()
        } else {
            format!("can't run git: {e}")
        }
    })?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let said = String::from_utf8_lossy(&output.stderr);
        Err(format!(
            "git {} failed: {}",
            args.first().copied().unwrap_or(""),
            said.trim()
        ))
    }
}

fn is_commit_id(text: &str) -> bool {
    text.len() == 40 && text.chars().all(|c| c.is_ascii_hexdigit())
}

/// The commit `version` names at `url`: itself if it is a full commit id, else the tag of that name (the commit
/// an annotated tag points at), else the branch.
fn resolve_version(url: &str, version: &str) -> Result<String, String> {
    if is_commit_id(version) {
        return Ok(version.to_ascii_lowercase());
    }
    let tag = format!("refs/tags/{version}");
    let peeled = format!("refs/tags/{version}^{{}}");
    let branch = format!("refs/heads/{version}");
    let listed = git(None, &["ls-remote", "--", url, &tag, &peeled, &branch])?;
    let find = |wanted: &str| {
        listed.lines().find_map(|line| {
            let (commit, name) = line.split_once('\t')?;
            (name == wanted && is_commit_id(commit)).then(|| commit.to_string())
        })
    };
    find(&peeled)
        .or_else(|| find(&tag))
        .or_else(|| find(&branch))
        .ok_or_else(|| format!("{url} has no tag or branch called {version:?}"))
}

/// Copies the tree of `commit` at `url` into `root` (which does not exist): a shallow fetch into a temporary
/// directory beside it, the `.git` directory dropped, the files made read-only, then one rename.
fn copy_commit(url: &str, version: &str, commit: &str, root: &Path) -> Result<(), String> {
    let parent = root.parent().ok_or("the cache path has no parent")?;
    std::fs::create_dir_all(parent).map_err(|e| format!("can't make {}: {e}", parent.display()))?;
    let work = parent.join(format!(
        ".fetching-{}-{}",
        std::process::id(),
        short(commit)
    ));
    if work.exists() {
        remove_tree(&work);
    }
    std::fs::create_dir_all(&work).map_err(|e| format!("can't make {}: {e}", work.display()))?;
    let result = (|| {
        git(Some(&work), &["init", "-q"])?;
        // By commit where the server allows it; else by the name, and all of it if the name has moved on.
        let attempts: [&[&str]; 3] = [
            &["fetch", "-q", "--depth", "1", "--", url, commit],
            &["fetch", "-q", "--depth", "1", "--", url, version],
            &[
                "fetch",
                "-q",
                "--",
                url,
                "+refs/heads/*:refs/remotes/origin/*",
                "+refs/tags/*:refs/tags/*",
            ],
        ];
        let mut last = String::new();
        let mut got = false;
        for attempt in attempts {
            match git(Some(&work), attempt) {
                Ok(_) => {
                    if git(
                        Some(&work),
                        &["cat-file", "-e", &format!("{commit}^{{commit}}")],
                    )
                    .is_ok()
                    {
                        got = true;
                        break;
                    }
                    last = format!("commit {} is not what {version:?} names now", short(commit));
                }
                Err(problem) => last = problem,
            }
        }
        if !got {
            return Err(format!(
                "could not get commit {} from {url}: {last}",
                short(commit)
            ));
        }
        git(
            Some(&work),
            &[
                "-c",
                "advice.detachedHead=false",
                "checkout",
                "-q",
                "--detach",
                commit,
            ],
        )?;
        remove_tree(&work.join(".git"));
        drop_links(&work);
        make_read_only(&work);
        std::fs::rename(&work, root).map_err(|e| {
            // Another process may have made the same copy meanwhile: that is success.
            if root.is_dir() {
                String::new()
            } else {
                format!("can't move the copy into place at {}: {e}", root.display())
            }
        })
    })();
    match result {
        Ok(()) => Ok(()),
        Err(problem) => {
            remove_tree(&work);
            if problem.is_empty() {
                Ok(())
            } else {
                Err(problem)
            }
        }
    }
}

/// Every file under `dir`, with directories after what they hold.
fn walk(dir: &Path, visit: &mut dyn FnMut(&Path, bool)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_dir {
            walk(&path, visit);
        }
        visit(&path, is_dir);
    }
}

fn set_read_only(path: &Path, read_only: bool) {
    if let Ok(metadata) = std::fs::symlink_metadata(path) {
        if metadata.file_type().is_symlink() {
            return;
        }
        let mut permissions = metadata.permissions();
        if permissions.readonly() != read_only {
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(read_only);
            let _ = std::fs::set_permissions(path, permissions);
        }
    }
}

/// A copy holds files only: a link in a repository could point anywhere on this machine, so none is kept.
fn drop_links(dir: &Path) {
    walk(dir, &mut |path, _| {
        if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
            let _ = std::fs::remove_file(path).or_else(|_| std::fs::remove_dir(path));
        }
    });
}

/// A fetched copy is read and never written: its files are marked so.
fn make_read_only(dir: &Path) {
    walk(dir, &mut |path, is_dir| {
        if !is_dir {
            set_read_only(path, true);
        }
    });
}

/// Removes a directory whose files may be read-only (git's own objects are, and so is a finished copy).
fn remove_tree(dir: &Path) {
    walk(dir, &mut |path, is_dir| {
        if !is_dir {
            set_read_only(path, false);
        }
    });
    let _ = std::fs::remove_dir_all(dir);
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}
