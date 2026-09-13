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

    /// Loads one or more schemas together, in two phases — which imports
    /// make necessary: a schema that imports another can't be checked until
    /// that other schema's triples are in the store, so *every* schema is
    /// ingested first and only then checked.
    ///
    /// Each schema is checked against its own import closure (see
    /// `checks::check_schema`'s two views), so ordering on the command line
    /// doesn't matter and a profile may legitimately constrain classes that
    /// a schema it imports declared.
    pub fn load_schemas(&self, paths: &[&Path]) -> Result<Vec<Schema>, DiagnosticDocument> {
        // Phase 1 — ingest every schema's triples, no checking yet.
        let mut ingested = Vec::with_capacity(paths.len());
        for path in paths {
            ingested.push(self.ingest_schema(path)?);
        }

        // Phase 2 — check each against its own graph plus its import closure.
        let mut diagnostics = DiagnosticDocument::default();
        let mut schemas = Vec::with_capacity(ingested.len());
        for schema in &ingested {
            let closure = match import_closure(&schema.id, &ingested) {
                Ok(closure) => closure,
                Err(missing) => {
                    diagnostics.push(Diagnostic::new(format!(
                        "schema {:?} imports {missing:?}, which was not supplied — pass it with --schema",
                        schema.id
                    )));
                    continue;
                }
            };

            let own = checks::GraphView::single(schema.graph.clone());
            let vocab = checks::GraphView::union(
                closure
                    .iter()
                    .filter_map(|id| ingested.iter().find(|s| &s.id == id))
                    .map(|s| s.graph.clone()),
            );

            let result = checks::check_schema(&self.store, &own, &vocab);
            diagnostics.extend(result.diagnostics.diagnostics);
            schemas.push(Schema {
                graph: schema.graph.clone(),
                id: schema.id.clone(),
                version: schema.version.clone(),
                imports: schema.imports.clone(),
                element_types: result.element_types,
                relationship_types: result.relationship_types,
            });
        }

        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }
        Ok(schemas)
    }

    /// Ingests one schema's triples into its own named graph without
    /// checking anything — YAML compiled to RDF+SHACL, or Turtle taken
    /// as-is. Phase 1 of `load_schemas`.
    fn ingest_schema(&self, path: &Path) -> Result<IngestedSchema, DiagnosticDocument> {
        match path.extension().and_then(|ext| ext.to_str()) {
            Some("yaml") | Some("yml") | Some("json") => {
                let source: SchemaSource =
                    loader::load_document(path).map_err(|e| single(e.to_string()))?;
                let turtle_text =
                    turtle::compile_to_turtle(&source).map_err(DiagnosticDocument::from_iter)?;
                let graph = schema_graph_iri(&source.id, &source.version)
                    .map_err(|e| single(e.to_string()))?;
                self.ingest_turtle(&graph, &turtle_text)
                    .map_err(|e| single(e.to_string()))?;
                Ok(IngestedSchema {
                    id: source.id,
                    version: source.version,
                    imports: source.imports,
                    graph,
                })
            }
            // Turtle path: no `SchemaSource`/compile step — the file's text
            // already is RDF. `id` comes from the filename (Turtle has no
            // YAML envelope to carry one), `version` is always empty, and
            // there is no way to declare imports, so a hand-authored Turtle
            // schema is always checked against itself alone.
            Some("ttl") | Some("turtle") => {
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
                Ok(IngestedSchema {
                    id,
                    version: String::new(),
                    imports: Vec::new(),
                    graph,
                })
            }
            _ => Err(single(format!(
                "unsupported schema file extension: {}",
                path.display()
            ))),
        }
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
        check_declared_imports_are_present(&source.imports, schemas)?;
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
        // The shapes view is every given schema as one graph — not each in
        // turn — so a shape in one schema may reference a class in another
        // (a profile's `usesProtocol: ApplicationInterface -> Protocol`).
        let shapes = checks::GraphView::union(schemas.iter().map(|s| s.graph.clone()));
        let model = checks::GraphView::single(graph);
        let result = checks::check_model(&self.store, &model, &shapes);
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

/// One schema's triples in the store, before any checking — phase 1 of
/// `load_schemas`. Carries the `imports` list so phase 2 can resolve each
/// schema's closure without re-reading the file.
struct IngestedSchema {
    id: String,
    version: String,
    imports: Vec<String>,
    graph: NamedNode,
}

/// Every schema id reachable from `start` by following `imports`, including
/// `start` itself. `Err(id)` names the first import that isn't among
/// `available` — a missing `--schema`.
///
/// The seen-set makes an import cycle terminate rather than hang. Cycles
/// aren't reported: per `CLAUDE.md`, cycles are prohibited only where a pass
/// genuinely requires acyclicity, and a mutual import is a coherent thing to
/// write (two schemas that reference each other's classes) — it's only
/// inheritance that must stay acyclic.
fn import_closure(start: &str, available: &[IngestedSchema]) -> Result<Vec<String>, String> {
    let mut closure = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut frontier = vec![start.to_string()];

    while let Some(id) = frontier.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(schema) = available.iter().find(|s| s.id == id) else {
            return Err(id);
        };
        closure.push(id);
        frontier.extend(schema.imports.iter().cloned());
    }
    Ok(closure)
}

/// A model's `imports` are a presence check, not a scope: every declared id
/// — and everything it transitively imports — must be among the schemas
/// supplied via `--schema`, so a forgotten one is a single clear diagnostic
/// rather than an avalanche of "undeclared type".
fn check_declared_imports_are_present(
    imports: &[String],
    schemas: &[&Schema],
) -> Result<(), DiagnosticDocument> {
    let mut diagnostics = DiagnosticDocument::default();
    let mut seen = std::collections::HashSet::new();
    let mut frontier: Vec<String> = imports.to_vec();

    while let Some(id) = frontier.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        match schemas.iter().find(|s| s.id == id) {
            Some(schema) => frontier.extend(schema.imports.iter().cloned()),
            None => diagnostics.push(Diagnostic::new(format!(
                "model imports schema {id:?}, which was not supplied — pass it with --schema"
            ))),
        }
    }

    if diagnostics.is_empty() {
        Ok(())
    } else {
        Err(diagnostics)
    }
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
    /// Schema ids this one imports, retained from its source so a model's
    /// declared imports can be resolved transitively (see
    /// `check_declared_imports_are_present`). Not part of what a command
    /// prints, so it stays crate-internal like `graph`.
    pub(crate) imports: Vec<String>,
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
