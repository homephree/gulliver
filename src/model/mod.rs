//! The RDF wrappers. `oxigraph::*` must never leak past this module (or its
//! submodules) to `lib.rs`/`main.rs` — see "dev_log/RDF wrapping design.md" for the
//! architecture this implements.
//!
//! Three layers, each built on the one before:
//!
//! - **`files`** — every schema/model file parsed once, keyed by canonical
//!   path. Pure "what does this file say"; nothing compiled or checked.
//! - **`ArchitectureStore`** (here) — the one oxigraph store, named-graph
//!   aware; the only thing that writes triples.
//! - **`workspace`** — loads schemas and models into that store (compile
//!   and ingest each exactly once), resolves import closures, and runs
//!   `checks::check_schema`/`check_model`, caching results. Every command
//!   — CLI one-shots and REPL/MCP sessions alike — goes through it.

pub mod change_set;
pub mod checks;
pub mod entry;
pub mod files;
pub mod library;
pub mod model_compile;
pub mod model_source;
pub mod schema_source;
pub mod sources;
pub mod standing;
pub mod turtle;
pub mod view;
pub mod viewpoint;
pub mod workspace;

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use oxigraph::io::{RdfFormat, RdfParser};
use oxigraph::model::{IriParseError, NamedNode};
use oxigraph::store::{LoaderError, StorageError, Store};
use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Error)]
enum ModelError {
    #[error("failed to open in-memory store: {0}")]
    Storage(#[from] StorageError),
    #[error("could not build a graph identifier for id {id:?}: {source}")]
    InvalidGraphIri {
        id: String,
        #[source]
        source: IriParseError,
    },
    #[error("failed to parse Turtle: {0}")]
    Parse(#[from] LoaderError),
}

/// Sole owner and mutator of the store; named-graph aware.
pub struct ArchitectureStore {
    store: Arc<Store>,
}

impl ArchitectureStore {
    /// Opens a fresh, empty oxigraph store (nothing loaded yet).
    pub fn new_in_memory() -> Result<Self, DiagnosticDocument> {
        let store = Store::new()
            .map_err(ModelError::from)
            .map_err(|e| DiagnosticDocument::from_iter([Diagnostic::new(e.to_string())]))?;
        Ok(Self {
            store: Arc::new(store),
        })
    }

    /// Parses `turtle` and inserts its triples into `graph` (a named graph,
    /// not the store's unnamed default graph) — the one point where triples
    /// actually land in the store.
    fn ingest_turtle(&self, graph: &NamedNode, turtle: &str) -> Result<(), ModelError> {
        self.store
            .load_from_reader(
                RdfParser::from_format(RdfFormat::Turtle).with_default_graph(graph.clone()),
                turtle.as_bytes(),
            )
            .map_err(ModelError::from)
    }

    /// Empties `graph` — how a recompiled change set replaces its previous
    /// triples rather than adding to them.
    fn clear_graph(&self, graph: &NamedNode) -> Result<(), ModelError> {
        self.store
            .clear_graph(graph.as_ref())
            .map_err(ModelError::from)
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
    pub id: String,
    pub element_types: Vec<String>,
    pub relationship_types: Vec<String>,
}

/// The domain handle for a loaded, schema-checked model — the model-side
/// mirror of `Schema`. No `Element`/`Relationship` handles onto individual
/// instances yet (only counts are needed so far); see `Schema`'s doc
/// comment for why that's expected to change without breaking callers.
pub struct Model {
    pub id: String,
    /// Free-text provenance carried straight through from
    /// `ModelSource::log` — see that field's doc comment. Empty for a
    /// Turtle-authored model (no YAML envelope to carry it) or a model that
    /// simply never declared one.
    pub log: Vec<String>,
    /// Element/relationship ids this model retracted, carried straight
    /// through from `ModelSource::retract` — empty for an ordinary model
    /// with nothing removed. See `change_set`.
    pub retracted: Vec<String>,
    pub element_count: usize,
    pub relationship_count: usize,
}
