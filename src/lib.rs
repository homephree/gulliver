//! Gulliver library root.

pub mod diagnostic;
pub mod docs;
pub mod loader;
pub mod model;

use diagnostic::{Diagnostic, DiagnosticDocument};
use serde::Serialize;
use std::path::Path;

/// The greeting printed by the `hello` command. Returned (not printed) so it
/// can be unit-tested.
pub fn greeting() -> String {
    "Hello, world from Gulliver — an architecture compiler and runtime.".to_string()
}

/// Summary printed by `gulliver schema <path>` on success — a *view* over a
/// loaded `model::Schema`, not the schema itself. Kept as its own type (and
/// the side of the pair that derives `Serialize`) so this command's YAML
/// output is a stable contract with a shape of its own choosing, free to
/// diverge from however `model::Schema` happens to represent a loaded schema
/// internally as that type grows. See CLAUDE.md: "Models are authoritative;
/// views are derived."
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

/// Backs `gulliver doc [topic]`: the topic list with no argument, or one
/// topic's Markdown body. `Err` (an unknown slug) lists what does exist,
/// reusing `DiagnosticDocument` so every command's failure path prints the
/// same way.
pub fn run_doc_command(topic: Option<&str>) -> Result<String, DiagnosticDocument> {
    match topic {
        None => Ok(docs::topic_list()),
        Some(slug) => docs::find_topic(slug)
            .map(|topic| topic.body.to_string())
            .ok_or_else(|| {
                let available = docs::TOPICS
                    .iter()
                    .map(|topic| topic.slug)
                    .collect::<Vec<_>>()
                    .join(", ");
                DiagnosticDocument::from_iter([Diagnostic::new(format!(
                    "unknown doc topic {slug:?} — available: {available}"
                ))])
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greeting_is_non_empty() {
        assert!(greeting().contains("Gulliver"));
    }

    #[test]
    fn doc_command_lists_topics_when_none_given() {
        let list = run_doc_command(None).expect("listing never fails");
        assert!(list.contains("yaml-schema"));
        assert!(list.contains("ttl-schema"));
    }

    #[test]
    fn doc_command_returns_topic_body() {
        let body = run_doc_command(Some("yaml-schema")).expect("known topic");
        assert!(body.contains("Writing a schema in YAML"));
    }

    #[test]
    fn doc_command_reports_unknown_topic() {
        let diagnostics = run_doc_command(Some("nonexistent")).unwrap_err();
        assert!(!diagnostics.is_empty());
    }
}
