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
fn model_with_undeclared_type_reference_is_reported_by_check_model() {
    // model_compile.rs deliberately does *not* reject this at compile
    // time — it emits a placeholder type IRI and lets check_model catch it
    // downstream, the same mechanism that's the only thing catching this
    // mistake in a hand-authored Turtle model. See model_compile.rs's
    // module doc comment ("least work converting, let check_model test").
    let temp_dir = std::env::temp_dir();
    let path = temp_dir.join("gulliver_model_command_test_undeclared_type.yaml");
    let yaml = concat!(
        "id: bad-model\n",
        "namespace: \"https://example.org/bad#\"\n",
        "prefixes:\n",
        "  arch: \"https://gulliver.dev/schema/archimate-lite#\"\n",
        "default: arch\n",
        "elements:\n",
        "  - id: x\n",
        "    type: Nonexistent\n",
    );
    std::fs::write(&path, yaml).unwrap();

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
fn model_with_dangling_relationship_endpoint_is_reported_by_check_model() {
    // Same story as the undeclared-type case: an endpoint id that doesn't
    // match any element in this model isn't rejected at compile time — it
    // becomes an IRI with no rdf:type triple, and check_model's
    // endpoint-class check reports it via an empty/mismatched type set.
    let temp_dir = std::env::temp_dir();
    let path = temp_dir.join("gulliver_model_command_test_dangling_endpoint.yaml");
    let yaml = concat!(
        "id: dangling-model\n",
        "namespace: \"https://example.org/dangling#\"\n",
        "prefixes:\n",
        "  arch: \"https://gulliver.dev/schema/archimate-lite#\"\n",
        "default: arch\n",
        "elements:\n",
        "  - id: summary-service\n",
        "    type: BusinessService\n",
        "relationships:\n",
        "  - id: r1\n",
        "    type: serving\n",
        "    source: summary-service\n",
        "    target: nonexistent-actor\n",
    );
    std::fs::write(&path, yaml).unwrap();

    let diagnostics =
        gulliver::run_model_check_command(&path, &[fixture_str("archimate-lite.yaml")])
            .expect_err("a dangling relationship endpoint should fail");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("expected one of"))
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
