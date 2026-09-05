//! Command-level and fixture tests for `gulliver model check` (Phase 3).
//! Tests the library dispatch function directly, per the test plan
//! established in `schema_command.rs`, rather than spawning the binary.

use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn fixture_str(name: &str) -> String {
    fixture(name).to_str().unwrap().to_string()
}

#[test]
fn conformant_model_checks_cleanly_against_its_schema() {
    let summary = gulliver::run_model_check_command(
        &fixture("hospital-baseline.yaml"),
        &[fixture_str("archimate-lite.yaml")],
    )
    .expect("a conformant model should check cleanly");
    assert_eq!(summary.model_id, "hospital-baseline");
    assert_eq!(summary.schema_ids, vec!["archimate-lite".to_string()]);
    assert_eq!(summary.element_count, 3);
    assert_eq!(summary.relationship_count, 1);
}

#[test]
fn conformant_model_checks_cleanly_against_the_turtle_schema_too() {
    // The YAML and Turtle schema fixtures declare the same vocabulary
    // (schema_command.rs proves it); a model should conform to either.
    let summary = gulliver::run_model_check_command(
        &fixture("hospital-baseline.yaml"),
        &[fixture_str("archimate-lite.ttl")],
    )
    .expect("should conform to the Turtle schema fixture too");
    assert_eq!(summary.element_count, 3);
}

#[test]
fn non_conforming_model_is_reported_as_diagnostics() {
    let diagnostics = gulliver::run_model_check_command(
        &fixture("hospital-broken.yaml"),
        &[fixture_str("archimate-lite.yaml")],
    )
    .expect_err("a non-conforming model should fail");
    assert!(!diagnostics.is_empty());
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("expected at least 1"))
    );
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("expected one of"))
    );
}

#[test]
fn model_with_undeclared_type_reference_is_reported_at_compile_time() {
    // A model referencing a type no given schema declares should fail
    // during YAML compilation (model_compile::resolve_type), before it
    // ever reaches the store — not just show up later as a shape-checking
    // diagnostic.
    let temp_dir = std::env::temp_dir();
    let path = temp_dir.join("gulliver_model_command_test_undeclared_type.yaml");
    std::fs::write(
        &path,
        "id: bad-model\nnamespace: \"https://example.org/bad#\"\nelements:\n  - id: x\n    type: Nonexistent\n",
    )
    .unwrap();

    let diagnostics =
        gulliver::run_model_check_command(&path, &[fixture_str("archimate-lite.yaml")])
            .expect_err("an undeclared type reference should fail");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("undeclared type"))
    );
}

#[test]
fn model_check_requires_at_least_one_schema() {
    let diagnostics = gulliver::run_model_check_command(&fixture("hospital-baseline.yaml"), &[])
        .expect_err("no --schema at all should be rejected up front");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("at least one"))
    );
}

#[test]
fn missing_model_file_is_reported_as_a_diagnostic_not_a_panic() {
    let diagnostics = gulliver::run_model_check_command(
        &fixture("does-not-exist.yaml"),
        &[fixture_str("archimate-lite.yaml")],
    )
    .expect_err("missing file should fail cleanly");
    assert_eq!(diagnostics.diagnostics.len(), 1);
}
