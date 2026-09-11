//! The RDF wrappers. `oxigraph::*` must never leak past this module — see
//! "RDF wrapping design.md" for the architecture this implements.

pub mod checks;
pub mod model_compile;
pub mod model_source;
pub mod schema_source;
pub mod turtle;

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use crate::loader;
use model_source::ModelSource;
use oxigraph::io::{RdfFormat, RdfParser};
use oxigraph::model::{IriParseError, NamedNode};
use oxigraph::store::{LoaderError, StorageError, Store};
use schema_source::SchemaSource;
use std::path::Path;
use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Error)]
enum ModelError {
    #[error("failed to open in-memory store: {0}")]
    Storage(#[from] StorageError),
    #[error(
        "could not build a graph identifier from schema id {id:?} / version {version:?}: {source}"
    )]
    InvalidGraphIri {
        id: String,
        version: String,
        #[source]
        source: IriParseError,
    },
    #[error("could not build a graph identifier for model id {id:?}: {source}")]
    InvalidModelGraphIri {
        id: String,
        #[source]
        source: IriParseError,
    },
    #[error("failed to parse Turtle: {0}")]
    Parse(#[from] LoaderError),
}

/// Sole owner and mutator of the store; named-graph aware. Everything else
/// in this module is a cheap, read-only handle into it.
pub struct ArchitectureGraph {
    store: Arc<Store>,
}

impl ArchitectureGraph {
    /// Opens a fresh, empty oxigraph store (no schemas loaded yet).
    pub fn new_in_memory() -> Result<Self, DiagnosticDocument> {
        let store = Store::new()
            .map_err(ModelError::from)
            .map_err(|e| single(e.to_string()))?;
        Ok(Self {
            store: Arc::new(store),
        })
    }

    /// Loads a schema into its own named graph — YAML compiled to RDF+SHACL,
    /// or Turtle ingested directly — then runs the RDF-level semantic checks
    /// (shape/class reference resolution, inheritance cycles). Returns the
    /// loaded `Schema` only if there is nothing to report.
    pub fn load_schema(&self, path: &Path) -> Result<Schema, DiagnosticDocument> {
        match path.extension().and_then(|ext| ext.to_str()) {
            Some("yaml") | Some("yml") => self.load_schema_from_yaml(path),
            Some("ttl") | Some("turtle") => self.load_schema_from_turtle(path),
            _ => Err(single(format!(
                "unsupported schema file extension: {}",
                path.display()
            ))),
        }
    }

    /// YAML/JSON path: deserialize to `SchemaSource`, compile that to Turtle
    /// text in memory, then ingest and check it exactly like a native `.ttl`
    /// schema would be.
    fn load_schema_from_yaml(&self, path: &Path) -> Result<Schema, DiagnosticDocument> {
        let source: SchemaSource =
            loader::load_document(path).map_err(|e| single(e.to_string()))?;
        let turtle_text =
            turtle::compile_to_turtle(&source).map_err(DiagnosticDocument::from_iter)?;
        let graph =
            schema_graph_iri(&source.id, &source.version).map_err(|e| single(e.to_string()))?;
        self.ingest_turtle(&graph, &turtle_text)
            .map_err(|e| single(e.to_string()))?;
        self.finish_load_schema(graph, source.id, source.version)
    }

    /// Turtle path: no `SchemaSource`/compile step — the file's text already
    /// is RDF, so it's read as-is and ingested directly. `id` is taken from
    /// the filename (Turtle has no YAML envelope to carry one) and `version`
    /// is always empty.
    fn load_schema_from_turtle(&self, path: &Path) -> Result<Schema, DiagnosticDocument> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| single(format!("failed to read {}: {e}", path.display())))?;
        let id = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("schema")
            .to_string();
        let graph = schema_graph_iri(&id, "").map_err(|e| single(e.to_string()))?;
        self.ingest_turtle(&graph, &text)
            .map_err(|e| single(e.to_string()))?;
        self.finish_load_schema(graph, id, String::new())
    }

    /// Common tail of both schema load paths, once triples are in the
    /// store: runs the RDF-level semantic checks (`checks::check_schema`)
    /// and turns the result into either a `Schema` (nothing to report) or
    /// the `DiagnosticDocument` those checks collected.
    fn finish_load_schema(
        &self,
        graph: NamedNode,
        id: String,
        version: String,
    ) -> Result<Schema, DiagnosticDocument> {
        let result = checks::check_schema(&self.store, &graph);
        if !result.diagnostics.is_empty() {
            return Err(result.diagnostics);
        }
        Ok(Schema {
            graph,
            id,
            version,
            element_types: result.element_types,
            relationship_types: result.relationship_types,
        })
    }

    /// Loads a model into its own named graph — YAML compiled to RDF (`type:`
    /// references resolved against the model's *own* declared `prefixes`,
    /// not `schemas` — see `model_compile`'s doc comment), or Turtle
    /// ingested directly. Then runs `checks::check_model` against `schemas`'
    /// shapes (the "import relation": a model doesn't declare which schema
    /// it conforms to in the file, it's given the schemas to check against
    /// here). Returns the loaded `Model` only if there is nothing to report
    /// — mirrors `load_schema`'s shape exactly.
    pub fn load_model(
        &self,
        path: &Path,
        schemas: &[&Schema],
    ) -> Result<Model, DiagnosticDocument> {
        match path.extension().and_then(|ext| ext.to_str()) {
            Some("yaml") | Some("yml") => self.load_model_from_yaml(path, schemas),
            Some("ttl") | Some("turtle") => self.load_model_from_turtle(path, schemas),
            _ => Err(single(format!(
                "unsupported model file extension: {}",
                path.display()
            ))),
        }
    }

    fn load_model_from_yaml(
        &self,
        path: &Path,
        schemas: &[&Schema],
    ) -> Result<Model, DiagnosticDocument> {
        let source: ModelSource = loader::load_document(path).map_err(|e| single(e.to_string()))?;
        let turtle_text =
            model_compile::compile_to_turtle(&source).map_err(DiagnosticDocument::from_iter)?;
        let graph = model_graph_iri(&source.id).map_err(|e| single(e.to_string()))?;
        self.ingest_turtle(&graph, &turtle_text)
            .map_err(|e| single(e.to_string()))?;
        self.finish_load_model(graph, source.id, schemas)
    }

    /// Turtle path: no `ModelSource`/compile step, so no schema-resolution
    /// happens up front — every model instance's `rdf:type` is checked
    /// against `schemas`' vocabulary as part of `checks::check_model`
    /// itself instead, same as a hand-authored Turtle schema relies on
    /// `checks::check_schema` for everything the YAML compiler would
    /// otherwise have caught first.
    fn load_model_from_turtle(
        &self,
        path: &Path,
        schemas: &[&Schema],
    ) -> Result<Model, DiagnosticDocument> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| single(format!("failed to read {}: {e}", path.display())))?;
        let id = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("model")
            .to_string();
        let graph = model_graph_iri(&id).map_err(|e| single(e.to_string()))?;
        self.ingest_turtle(&graph, &text)
            .map_err(|e| single(e.to_string()))?;
        self.finish_load_model(graph, id, schemas)
    }

    /// Common tail of both model load paths: runs `checks::check_model`
    /// against `schemas`' graphs and turns the result into either a `Model`
    /// (nothing to report) or the `DiagnosticDocument` those checks
    /// collected — the model-side mirror of `finish_load_schema`.
    fn finish_load_model(
        &self,
        graph: NamedNode,
        id: String,
        schemas: &[&Schema],
    ) -> Result<Model, DiagnosticDocument> {
        let schema_graphs: Vec<&NamedNode> = schemas.iter().map(|schema| &schema.graph).collect();
        let result = checks::check_model(&self.store, &graph, &schema_graphs);
        if !result.diagnostics.is_empty() {
            return Err(result.diagnostics);
        }
        Ok(Model {
            id,
            element_count: result.element_count,
            relationship_count: result.relationship_count,
        })
    }

    /// Parses `turtle` and inserts its triples into `graph` (a named graph,
    /// not the store's unnamed default graph) — the one point where triples
    /// actually land in the oxigraph store.
    fn ingest_turtle(&self, graph: &NamedNode, turtle: &str) -> Result<(), ModelError> {
        self.store
            .load_from_reader(
                RdfParser::from_format(RdfFormat::Turtle).with_default_graph(graph.clone()),
                turtle.as_bytes(),
            )
            .map_err(ModelError::from)
    }
}

/// Builds the IRI (RDF's URI-like universal identifier) that names the named
/// graph a schema's triples are stored under, e.g.
/// `gulliver:schema/archimate-lite/0.1` — so one store can hold multiple
/// schemas' triples without them colliding.
fn schema_graph_iri(id: &str, version: &str) -> Result<NamedNode, ModelError> {
    NamedNode::new(format!("gulliver:schema/{id}/{version}")).map_err(|source| {
        ModelError::InvalidGraphIri {
            id: id.to_string(),
            version: version.to_string(),
            source,
        }
    })
}

/// The model-side equivalent of `schema_graph_iri`, e.g.
/// `gulliver:model/hospital-baseline`. Models have no `version` field (see
/// "yaml-model.md"), so there's nothing to disambiguate beyond `id`.
fn model_graph_iri(id: &str) -> Result<NamedNode, ModelError> {
    NamedNode::new(format!("gulliver:model/{id}")).map_err(|source| {
        ModelError::InvalidModelGraphIri {
            id: id.to_string(),
            source,
        }
    })
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}

/// The domain handle for a loaded, validated schema.
///
/// Deliberately does not derive `Serialize`. Today's fields are plain data,
/// but this type is expected to grow into something closer to a handle back
/// into the store (e.g. `element(name)` querying lazily instead of
/// everything being pre-flattened into `Vec<String>` up front), and a
/// store-backed handle has no sensible YAML form. Commands that need to
/// print a schema build their own summary type from this one (see
/// `SchemaSummary` in `lib.rs`) rather than serializing it directly, so
/// refactoring this struct never silently changes a command's output
/// contract.
pub struct Schema {
    /// Which named graph this schema's triples live in — needed by
    /// `load_model`/`check_model` to query its shapes, but not the kind of
    /// thing a command ever prints, so it stays `pub(crate)` rather than
    /// `pub`: `oxigraph::model::NamedNode` must not leak past this module.
    pub(crate) graph: NamedNode,
    pub id: String,
    pub version: String,
    pub element_types: Vec<String>,
    pub relationship_types: Vec<String>,
}

/// The domain handle for a loaded, schema-checked model — the model-side
/// mirror of `Schema`. No `Element`/`Relationship` handles onto individual
/// instances yet (Phase 3 only needs counts for the command's summary); see
/// `Schema`'s doc comment for why that's expected to change without breaking
/// callers.
pub struct Model {
    pub id: String,
    pub element_count: usize,
    pub relationship_count: usize,
}
