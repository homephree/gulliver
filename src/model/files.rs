//! The parsed-file cache: every schema or model file a session touches is
//! read and parsed exactly once, keyed by canonical path. Nothing here
//! compiles, ingests, or checks — that's `workspace`'s job, reading from
//! this cache instead of from disk.

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use crate::loader;
use crate::model::model_source::ModelSource;
use crate::model::schema_source::SchemaSource;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One schema file, parsed — either a YAML/JSON envelope (not yet compiled)
/// or a hand-authored Turtle file's raw text (nothing to compile; ingested
/// as-is). `id` comes from the filename for the Turtle case, which has no
/// envelope to carry one.
pub enum SchemaFile {
    Yaml(Box<SchemaSource>),
    Turtle { id: String, text: String },
}

/// One model file, parsed — the model-side mirror of `SchemaFile`.
pub enum ModelFile {
    Yaml(Box<ModelSource>),
    Turtle { id: String, text: String },
}

/// Whether a file is a schema or a model. Said by the filename, so it works
/// the same for Turtle, where nothing in the content could tell:
/// **`*.schema.yaml`** is a schema and **`*.model.yaml`** a model (likewise
/// `.yml`, `.json`, `.ttl`, `.turtle`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Schema,
    Model,
    /// A saved view selection (`*.viewpoint.yaml`) — read, never ingested.
    Viewpoint,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Schema => "schema",
            Kind::Model => "model",
            Kind::Viewpoint => "viewpoint",
        }
    }
}

/// The extensions a schema/model file may have.
pub const FILE_EXTENSIONS: [&str; 5] = ["yaml", "yml", "json", "ttl", "turtle"];

/// The kind `path`'s name declares, if it declares one: `None` for a file
/// with neither infix (or an extension we don't read).
pub fn kind_of(path: &Path) -> Option<Kind> {
    if !extension(path).is_some_and(|ext| FILE_EXTENSIONS.contains(&ext)) {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    if stem.ends_with(".schema") {
        Some(Kind::Schema)
    } else if stem.ends_with(".model") {
        Some(Kind::Model)
    } else if stem.ends_with(".viewpoint") {
        Some(Kind::Viewpoint)
    } else {
        None
    }
}

/// A file's name without its extension or its kind infix — `hospital.model.ttl`
/// is `hospital`. A Turtle file has no header to carry an id, so this *is*
/// its id; a YAML/JSON file states its own.
pub fn id_stem(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("unnamed");
    stem.strip_suffix(".schema")
        .or_else(|| stem.strip_suffix(".model"))
        .or_else(|| stem.strip_suffix(".viewpoint"))
        .unwrap_or(stem)
        .to_string()
}

/// Parses a schema file without caching it — for one-off reads of a file
/// that isn't part of the session (e.g. `describe schema` on a path never
/// loaded).
pub fn parse_schema_file(path: &Path) -> Result<SchemaFile, DiagnosticDocument> {
    match extension(path) {
        Some("yaml" | "yml" | "json") => Ok(SchemaFile::Yaml(Box::new(load(path)?))),
        Some("ttl" | "turtle") => Ok(SchemaFile::Turtle {
            id: id_stem(path),
            text: read_text(path)?,
        }),
        // Read first, as `loader` does, so a missing file says so.
        _ => Err(read_text(path).map_or_else(
            |missing| missing,
            |_| {
                single(format!(
                    "unsupported schema file extension: {}",
                    path.display()
                ))
            },
        )),
    }
}

/// Parses a model file without caching it — see `parse_schema_file`.
pub fn parse_model_file(path: &Path) -> Result<ModelFile, DiagnosticDocument> {
    match extension(path) {
        Some("yaml" | "yml" | "json") => Ok(ModelFile::Yaml(Box::new(load(path)?))),
        Some("ttl" | "turtle") => Ok(ModelFile::Turtle {
            id: id_stem(path),
            text: read_text(path)?,
        }),
        // Read first, as `loader` does, so a missing file says so.
        _ => Err(read_text(path).map_or_else(
            |missing| missing,
            |_| {
                single(format!(
                    "unsupported model file extension: {}",
                    path.display()
                ))
            },
        )),
    }
}

/// Parses a viewpoint file (YAML/JSON only — it is not RDF).
pub fn parse_viewpoint_file(
    path: &Path,
) -> Result<crate::model::viewpoint::ViewpointSource, DiagnosticDocument> {
    match extension(path) {
        Some("yaml" | "yml" | "json") => load(path),
        _ => Err(single(format!(
            "a viewpoint must be YAML or JSON: {}",
            path.display()
        ))),
    }
}

/// Canonical form of `path` — the cache key everywhere. A path that
/// doesn't exist stays as given, so the eventual read reports it.
pub fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

#[derive(Default)]
pub struct FileCache {
    schemas: HashMap<PathBuf, Arc<SchemaFile>>,
    models: HashMap<PathBuf, Arc<ModelFile>>,
    viewpoints: HashMap<PathBuf, Arc<crate::model::viewpoint::ViewpointSource>>,
}

impl FileCache {
    /// The parsed schema at `path`, reading it on first use.
    pub fn schema(&mut self, path: &Path) -> Result<Arc<SchemaFile>, DiagnosticDocument> {
        let key = canonical(path);
        if let Some(file) = self.schemas.get(&key) {
            return Ok(Arc::clone(file));
        }
        let file = Arc::new(parse_schema_file(path)?);
        self.schemas.insert(key, Arc::clone(&file));
        Ok(file)
    }

    /// The parsed model at `path`, reading it on first use.
    pub fn model(&mut self, path: &Path) -> Result<Arc<ModelFile>, DiagnosticDocument> {
        let key = canonical(path);
        if let Some(file) = self.models.get(&key) {
            return Ok(Arc::clone(file));
        }
        let file = Arc::new(parse_model_file(path)?);
        self.models.insert(key, Arc::clone(&file));
        Ok(file)
    }

    /// The parsed viewpoint at `path`, reading it on first use.
    pub fn viewpoint(
        &mut self,
        path: &Path,
    ) -> Result<Arc<crate::model::viewpoint::ViewpointSource>, DiagnosticDocument> {
        let key = canonical(path);
        if let Some(file) = self.viewpoints.get(&key) {
            return Ok(Arc::clone(file));
        }
        let file = Arc::new(parse_viewpoint_file(path)?);
        self.viewpoints.insert(key, Arc::clone(&file));
        Ok(file)
    }

    /// The parsed schema at `path` if it's already cached — never reads.
    pub fn cached_schema(&self, path: &Path) -> Option<Arc<SchemaFile>> {
        self.schemas.get(&canonical(path)).cloned()
    }

    /// The parsed model at `path` if it's already cached — never reads.
    pub fn cached_model(&self, path: &Path) -> Option<Arc<ModelFile>> {
        self.models.get(&canonical(path)).cloned()
    }
}

fn extension(path: &Path) -> Option<&str> {
    path.extension().and_then(|ext| ext.to_str())
}

fn load<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, DiagnosticDocument> {
    loader::load_document(path).map_err(|e| single(e.to_string()))
}

fn read_text(path: &Path) -> Result<String, DiagnosticDocument> {
    std::fs::read_to_string(path)
        .map_err(|e| single(format!("failed to read {}: {e}", path.display())))
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_comes_from_the_infix_and_works_for_turtle_too() {
        let kind = |name: &str| kind_of(Path::new(name));
        assert_eq!(kind("archlang.schema.yaml"), Some(Kind::Schema));
        assert_eq!(kind("hospital.model.yml"), Some(Kind::Model));
        assert_eq!(kind("a/b/fhir-r4.schema.ttl"), Some(Kind::Schema));
        assert_eq!(kind("hospital.model.turtle"), Some(Kind::Model));
        assert_eq!(kind("x.model.json"), Some(Kind::Model));
        assert_eq!(kind("hospital.yaml"), None, "neither infix");
        assert_eq!(kind("notes.model.md"), None, "not a file we read");
        assert_eq!(
            kind("model.yaml"),
            None,
            "`model` alone is a name, not an infix"
        );
    }

    #[test]
    fn a_turtle_files_id_is_its_name_without_infix_or_extension() {
        assert_eq!(
            id_stem(Path::new("archlang-lite.schema.ttl")),
            "archlang-lite"
        );
        assert_eq!(id_stem(Path::new("dir/hospital.model.ttl")), "hospital");
        assert_eq!(id_stem(Path::new("plain.ttl")), "plain");
    }
}
