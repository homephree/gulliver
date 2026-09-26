//! Gulliver library root.

pub mod diagnostic;
pub mod docs;
pub mod loader;
#[cfg(feature = "mcp")]
pub mod mcp;
pub mod model;
pub mod repl;
pub mod session;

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
///
/// `import_paths` supplies any schemas this one declares in `imports:` (a
/// profile importing ArchiMate and FHIR, say) — each entry may be a single
/// schema file or a directory of them (`.yaml`/`.yml`/`.ttl`/`.turtle`,
/// non-recursive; see `model::expand_paths`). They're loaded alongside so
/// the schema's references resolve, but only the schema at `path` is
/// reported on. A schema with no imports needs none.
pub fn run_schema_command(
    path: &Path,
    import_paths: &[String],
) -> Result<SchemaSummary, DiagnosticDocument> {
    let graph = model::ArchitectureStore::new_in_memory()?;

    let mut paths = vec![path.to_path_buf()];
    paths.extend(model::expand_paths(import_paths));

    let schemas = graph.load_schemas(&paths)?;
    // `load_schemas` preserves input order, so the subject schema is first.
    let schema = schemas
        .into_iter()
        .next()
        .expect("load_schemas returns one Schema per input path");
    Ok(SchemaSummary {
        id: schema.id,
        version: schema.version,
        element_types: schema.element_types,
        relationship_types: schema.relationship_types,
    })
}

/// Summary printed by `gulliver model check <path> --schema ...` on success
/// — the model-side equivalent of `SchemaSummary`, for the same reason (a
/// stable, deliberately chosen output contract, independent of however
/// `model::Model`/`model::Schema` happen to be shaped internally).
#[derive(Debug, Serialize)]
pub struct ModelCheckSummary {
    pub model_id: String,
    pub schema_ids: Vec<String>,
    /// Provenance notes carried through from `model::Model::log` — empty
    /// unless the model (or one it imports — Phase 5 composes those in
    /// too) declared any. See `model_source::ModelSource::log`.
    pub log: Vec<String>,
    /// Element/relationship ids this model retracted from its base — empty
    /// for an ordinary model with nothing removed. See `model::change_set`
    /// and `model_source::ModelSource::retract`.
    pub retracted: Vec<String>,
    pub element_count: usize,
    pub relationship_count: usize,
}

/// Loads and checks the model at `model_path` — composed with whatever
/// other models it transitively names in its own `imports:` (each one's
/// elements and relationships join this model's own view before checking;
/// see `model::ModelSource::imports`), against the schemas it names in its
/// own `schemas:` (see "yaml-model.md"), plus whatever `schema_paths`
/// additionally supplies. `--model` is gone entirely — a model's own
/// `imports:` replaces it — but `schema_paths` (`--schema`) survives
/// narrowly: a hand-authored `.ttl`/`.turtle` model has no `schemas:` field
/// of its own to declare this in, so it's the only mechanism such a model
/// has. A YAML model already supplies everything itself and normally needs
/// this for nothing. `Err` covers every failure mode across both steps — a
/// bad schema, a bad model file, or a model that fails to conform — as a
/// single `DiagnosticDocument`.
pub fn run_model_check_command(
    model_path: &Path,
    schema_paths: &[String],
) -> Result<ModelCheckSummary, DiagnosticDocument> {
    let graph = model::ArchitectureStore::new_in_memory()?;
    let extra_schema_paths = model::expand_paths(schema_paths);
    let (models, schemas) = graph.load_models(model_path, &extra_schema_paths)?;
    // `load_models` preserves input order, so the subject model is first.
    let model = models
        .into_iter()
        .next()
        .expect("load_models returns one Model per input path");

    Ok(ModelCheckSummary {
        model_id: model.id,
        schema_ids: schemas.iter().map(|schema| schema.id.clone()).collect(),
        log: model.log,
        retracted: model.retracted,
        element_count: model.element_count,
        relationship_count: model.relationship_count,
    })
}

/// Compiles a schema YAML/JSON file straight to Turtle text — `gulliver
/// convert schema <path>` — without ingesting it into a store or running
/// `checks::check_schema` at all. Useful for inspecting exactly what
/// `turtle::compile_to_turtle` produces (e.g. to see the effect of
/// `prefixes`/`default`), independent of whether the result would actually
/// validate.
pub fn run_convert_schema_command(path: &Path) -> Result<String, DiagnosticDocument> {
    require_convertible_extension(path)?;
    let mut source: model::schema_source::SchemaSource =
        loader::load_document(path).map_err(|e| single(e.to_string()))?;
    source.derive_prefixes();
    model::turtle::compile_to_turtle(&source).map_err(DiagnosticDocument::from_iter)
}

/// The model-side equivalent of `run_convert_schema_command` — `gulliver
/// convert model <path>`. Needs no `--schema` **flag** at all: `type:`
/// resolution still goes through the model's own `prefixes`/`default`
/// exactly as `model_compile::compile_to_turtle` always has — the one
/// change is where those two now come from. Since a model's `schemas:`
/// replaced the old, directly-authored `prefixes:`/`default:` (see
/// "yaml-model.md"), converting now does read each schema file `schemas:`
/// names — just their header (`id`/`prefixes`/`default`), never compiling
/// or checking them — so it's a narrower dependency than `model check`'s,
/// not none at all.
pub fn run_convert_model_command(path: &Path) -> Result<String, DiagnosticDocument> {
    require_convertible_extension(path)?;
    let mut source: model::model_source::ModelSource =
        loader::load_document(path).map_err(|e| single(e.to_string()))?;
    let model_dir = path.parent().unwrap_or(Path::new(""));
    let (prefixes, default, _schema_paths) =
        model::derive_prefixes_from_schemas(model_dir, &source.schemas)?;
    source.prefixes = prefixes;
    source.default = default;
    source.import_prefixes =
        model::derive_import_labels(model_dir, &source.imports, &source.namespace)?;
    model::check_label_spaces_disjoint(&source.prefixes, &source.import_prefixes)?;
    model::model_compile::compile_to_turtle(&source).map_err(DiagnosticDocument::from_iter)
}

fn require_convertible_extension(path: &Path) -> Result<(), DiagnosticDocument> {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("yaml") | Some("yml") | Some("json") => Ok(()),
        _ => Err(single(format!(
            "cannot convert {}: already Turtle, or an unsupported extension",
            path.display()
        ))),
    }
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}

/// Serializes any command output type to YAML text for printing — shared
/// by `main.rs` (every CLI command's success/failure output) and
/// `repl.rs` (each REPL command's result), so both front ends render
/// exactly the same way.
pub fn render_yaml<T: Serialize>(value: &T) -> String {
    serde_saphyr::to_string(value)
        .unwrap_or_else(|e| format!("(failed to render YAML output: {e})\n"))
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

    fn write_temp(filename: &str, contents: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(filename);
        std::fs::write(&path, contents).unwrap();
        path
    }

    #[test]
    fn convert_schema_command_needs_no_ingestion_to_produce_turtle() {
        let path = write_temp(
            "gulliver_lib_test_convert_schema.yaml",
            "id: t\nversion: \"0\"\nnamespace: \"https://example.org/t#\"\nprefix: t\nclasses:\n  - name: Widget\n",
        );
        let turtle = run_convert_schema_command(&path).expect("should convert");
        assert!(turtle.contains("@prefix t: <https://example.org/t#> ."));
        assert!(turtle.contains("t:Widget a rdfs:Class ."));
    }

    #[test]
    fn convert_model_command_needs_no_schema_flag() {
        // No --schema *flag* is needed — the model names its schema file
        // directly via `schemas:`, and `run_convert_model_command` reads
        // just that schema's header (id/namespace, and `default`'s own
        // `prefix`) to derive its own prefixes, the same as
        // `model::load_models` does.
        write_temp(
            "gulliver_lib_test_convert_model_schema.yaml",
            "id: t\nversion: \"0\"\nnamespace: \"https://example.org/t#\"\nprefix: t\nclasses:\n  - name: Widget\n",
        );
        let path = write_temp(
            "gulliver_lib_test_convert_model.yaml",
            "id: m\nnamespace: \"https://example.org/m#\"\nschemas: [default gulliver_lib_test_convert_model_schema.yaml]\nelements:\n  - id: w1\n    type: Widget\n",
        );
        let turtle = run_convert_model_command(&path).expect("should convert");
        assert!(turtle.contains("@prefix : <https://example.org/m#> ."));
        assert!(turtle.contains("@prefix t: <https://example.org/t#> ."));
        assert!(turtle.contains(":w1 a t:Widget ."));
    }

    #[test]
    fn convert_rejects_a_turtle_input() {
        let path = write_temp("gulliver_lib_test_convert.ttl", "");
        let diagnostics = run_convert_schema_command(&path).unwrap_err();
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .any(|d| d.message.contains("already Turtle"))
        );
    }
}
