//! Command-level and fixture tests for `gulliver schema <path>` (Phase 2).
//! Tests the library dispatch function directly, per the test plan, rather
//! than spawning the binary.

mod common;
use common::{fixture, fx, isolated};

#[test]
fn yaml_fixture_loads_and_validates_cleanly() {
    let summary = gulliver::run_schema_command(&fixture("archlang-lite.schema.yaml"), &fx())
        .expect("well-formed schema should load");
    assert_eq!(summary.id, "archlang-lite");
    assert_eq!(summary.element_types.len(), 4);
    assert_eq!(summary.relationship_types.len(), 2);
}

#[test]
fn turtle_fixture_loads_and_validates_cleanly() {
    let summary = gulliver::run_schema_command(&isolated("archlang-lite.schema.ttl"), &[])
        .expect("well-formed Turtle schema should load");
    assert_eq!(summary.element_types.len(), 4);
    assert_eq!(summary.relationship_types.len(), 2);
}

#[test]
fn yaml_and_turtle_fixtures_agree_on_local_names() {
    // Both encodings declare the one id `archlang-lite`, so side by side on
    // a library they are two *parts* of it — each is checked alone here, by
    // copying it somewhere of its own.
    let yaml_summary =
        gulliver::run_schema_command(&isolated("archlang-lite.schema.yaml"), &[]).unwrap();
    let turtle_summary =
        gulliver::run_schema_command(&isolated("archlang-lite.schema.ttl"), &[]).unwrap();

    let local_name = |iri: &str| iri.rsplit('#').next().unwrap().to_string();
    let mut yaml_elements: Vec<String> = yaml_summary
        .element_types
        .iter()
        .map(|s| local_name(s))
        .collect();
    let mut turtle_elements: Vec<String> = turtle_summary
        .element_types
        .iter()
        .map(|s| local_name(s))
        .collect();
    yaml_elements.sort();
    turtle_elements.sort();
    assert_eq!(yaml_elements, turtle_elements);

    let mut yaml_rels: Vec<String> = yaml_summary
        .relationship_types
        .iter()
        .map(|s| local_name(s))
        .collect();
    let mut turtle_rels: Vec<String> = turtle_summary
        .relationship_types
        .iter()
        .map(|s| local_name(s))
        .collect();
    yaml_rels.sort();
    turtle_rels.sort();
    assert_eq!(yaml_rels, turtle_rels);
}

#[test]
fn broken_references_are_reported_as_diagnostics() {
    let diagnostics =
        gulliver::run_schema_command(&fixture("broken-references.schema.yaml"), &fx())
            .expect_err("schema with unresolved references should fail");
    assert_eq!(diagnostics.diagnostics.len(), 2);
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("Nonexistent"))
    );
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("AlsoNonexistent"))
    );
}

#[test]
fn missing_file_is_reported_as_a_diagnostic_not_a_panic() {
    let diagnostics = gulliver::run_schema_command(&fixture("does-not-exist.yaml"), &fx())
        .expect_err("missing file should fail cleanly");
    assert_eq!(diagnostics.diagnostics.len(), 1);
}

#[test]
fn unsupported_extension_is_reported_as_a_diagnostic() {
    let diagnostics = gulliver::run_schema_command(&fixture("archlang-lite.yaml.bak"), &fx())
        .expect_err("unsupported extension should fail cleanly");
    assert_eq!(diagnostics.diagnostics.len(), 1);
}

#[test]
fn both_encodings_of_an_id_on_one_library_are_parts_that_union_cleanly() {
    // The YAML and Turtle fixtures say the same thing under the same
    // IRIs, so as two parts of one id they merge into exactly what either
    // says alone — no double-counting, no conflict.
    let summary = gulliver::run_schema_command(&fixture("archlang-lite.schema.yaml"), &fx())
        .expect("two compatible parts of one id should union");
    assert_eq!(summary.element_types.len(), 4);
    assert_eq!(summary.relationship_types.len(), 2);
}
