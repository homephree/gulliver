//! Gulliver library root.

pub mod diagnostic;
pub mod loader;
pub mod model;

use diagnostic::DiagnosticDocument;
use serde::Serialize;
use std::path::Path;

/// The greeting printed by the `hello` command. Returned (not printed) so it
/// can be unit-tested.
pub fn greeting() -> String {
    "Hello, world from Gulliver — an architecture compiler and runtime.".to_string()
}

/// Summary printed by `gulliver schema <path>` on success.
#[derive(Debug, Serialize)]
pub struct SchemaSummary {
    pub id: String,
    pub version: String,
    pub element_types: Vec<String>,
    pub relationship_types: Vec<String>,
}

/// Loads and validates a schema file. `Err` covers every failure mode —
/// I/O, parsing, cross-reference and SHACL-shape problems alike — as a
/// single `DiagnosticDocument` so the CLI has one thing to print.
pub fn run_schema_command(path: &Path) -> Result<SchemaSummary, DiagnosticDocument> {
    let graph = model::ArchitectureGraph::new_in_memory()?;
    let schema = graph.load_schema(path)?;
    Ok(SchemaSummary {
        id: schema.id,
        version: schema.version,
        element_types: schema.element_types,
        relationship_types: schema.relationship_types,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greeting_is_non_empty() {
        assert!(greeting().contains("Gulliver"));
    }
}
