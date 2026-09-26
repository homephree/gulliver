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

/// Parses a schema file without caching it — for one-off reads of a file
/// that isn't part of the session (e.g. `describe schema` on a path never
/// loaded).
pub fn parse_schema_file(path: &Path) -> Result<SchemaFile, DiagnosticDocument> {
    match extension(path) {
        Some("yaml" | "yml" | "json") => Ok(SchemaFile::Yaml(Box::new(load(path)?))),
        Some("ttl" | "turtle") => Ok(SchemaFile::Turtle {
            id: file_stem(path, "schema"),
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
            id: file_stem(path, "model"),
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

/// Canonical form of `path` — the cache key everywhere. A path that
/// doesn't exist stays as given, so the eventual read reports it.
pub fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

#[derive(Default)]
pub struct FileCache {
    schemas: HashMap<PathBuf, Arc<SchemaFile>>,
    models: HashMap<PathBuf, Arc<ModelFile>>,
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

fn file_stem(path: &Path, fallback: &str) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(fallback)
        .to_string()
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
