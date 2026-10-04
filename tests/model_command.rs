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
    // hospital-baseline.model.yaml names its own schema directly — no --schema
    // flag needed at all.
    let summary = gulliver::run_model_check_command(&fixture("hospital-baseline.model.yaml"), &[])
        .expect("a conformant model should check cleanly");
    assert_eq!(summary.model_id, "hospital-baseline");
    assert_eq!(summary.schema_ids, vec!["archlang-lite".to_string()]);
    assert_eq!(summary.element_count, 3);
    assert_eq!(summary.relationship_count, 1);
}

#[test]
fn a_turtle_model_needs_schema_supplied_via_flag() {
    // A hand-authored .ttl model has no schemas: field to declare this in
    // — --schema is the only mechanism it has (see "ttl-model.md").
    let summary = gulliver::run_model_check_command(
        &fixture("hospital-baseline.model.ttl"),
        &[fixture_str("archlang-lite.schema.yaml")],
    )
    .expect("a .ttl model should check cleanly once given a schema via --schema");
    assert_eq!(summary.model_id, "hospital-baseline");
    assert_eq!(summary.element_count, 3);
    assert_eq!(summary.relationship_count, 1);
}

// The YAML and Turtle schema fixtures declaring the same vocabulary is
// covered at the schema level by
// schema_command.rs::yaml_and_turtle_fixtures_agree_on_local_names — not
// re-tested here at the model level, because a model's `schemas:` now
// derives its own prefix from a *YAML* schema's header specifically (a
// Turtle schema has no such header to read; see "yaml-model.md"), so a
// model can no longer swap in a Turtle schema in place of the one it
// already names for its own vocabulary.

#[test]
fn non_conforming_model_is_reported_as_diagnostics() {
    let diagnostics = gulliver::run_model_check_command(
        &fixture("hospital-broken.model.yaml"),
        &[fixture_str("archlang-lite.schema.yaml")],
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
fn an_endpoint_with_an_unknown_import_label_names_the_label() {
    // `nope:svc` where `nope` isn't one of this model's import labels used
    // to surface as "has type(s) [], expected one of [...]", as if a type
    // were wrong. The reference itself is what's wrong, so say that.
    let path = std::env::temp_dir().join("gulliver_model_command_test_unknown_label.yaml");
    let yaml = format!(
        "\
id: unknown-label-model
namespace: \"https://example.org/unknown-label#\"
schemas: [{:?}]
elements:
  - id: actor
    type: BusinessActor
relationships:
  - id: r1
    type: serving
    source: nope:svc
    target: actor
",
        format!("default:{}", fixture_str("archlang-lite.schema.yaml"))
    );
    std::fs::write(&path, yaml).unwrap();

    let diagnostics = gulliver::run_model_check_command(&path, &[])
        .expect_err("an unknown import label should fail");
    assert!(diagnostics.diagnostics.iter().any(|d| {
        d.message.contains("`nope:svc`")
            && d.message.contains("not one of this model's import labels")
    }));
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
    let yaml = format!(
        "\
id: bad-model
namespace: \"https://example.org/bad#\"
schemas: [{:?}]
elements:
  - id: x
    type: Nonexistent
",
        format!("default:{}", fixture_str("archlang-lite.schema.yaml"))
    );
    std::fs::write(&path, yaml).unwrap();

    let diagnostics = gulliver::run_model_check_command(&path, &[])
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
    // endpoint-class check reports it as *undeclared* (not as a wrongly
    // typed thing: nothing declares it at all).
    let temp_dir = std::env::temp_dir();
    let path = temp_dir.join("gulliver_model_command_test_dangling_endpoint.yaml");
    let yaml = format!(
        "\
id: dangling-model
namespace: \"https://example.org/dangling#\"
schemas: [{:?}]
elements:
  - id: summary-service
    type: BusinessService
relationships:
  - id: r1
    type: serving
    source: summary-service
    target: nonexistent-actor
",
        format!("default:{}", fixture_str("archlang-lite.schema.yaml"))
    );
    std::fs::write(&path, yaml).unwrap();

    let diagnostics = gulliver::run_model_check_command(&path, &[])
        .expect_err("a dangling relationship endpoint should fail");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("does not declare")
                && d.message.contains("nonexistent-actor"))
    );
}

#[test]
fn model_check_requires_at_least_one_schema() {
    // Neither the model's own `schemas:` nor --schema names anything —
    // there's genuinely nothing to check against, from either source.
    let path = std::env::temp_dir().join("gulliver_model_command_test_no_schemas.yaml");
    std::fs::write(
        &path,
        "id: schema-less\nnamespace: \"https://example.org/schema-less#\"\n",
    )
    .unwrap();

    let diagnostics = gulliver::run_model_check_command(&path, &[])
        .expect_err("no schema from either source should be rejected up front");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("at least one schema"))
    );
}

#[test]
fn missing_model_file_is_reported_as_a_diagnostic_not_a_panic() {
    let diagnostics = gulliver::run_model_check_command(
        &fixture("does-not-exist.yaml"),
        &[fixture_str("archlang-lite.schema.yaml")],
    )
    .expect_err("missing file should fail cleanly");
    assert_eq!(diagnostics.diagnostics.len(), 1);
}
