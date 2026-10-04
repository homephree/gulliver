//! Integration tests proving a model can use two independently-authored
//! schemas at once, each named directly in its own `schemas:` — the
//! EPR/FHIR exchange fixture in `tests/fixtures/epr-fhir-exchange.model.yaml`.
//! See that fixture's own header comment for what it deliberately does
//! *not* attempt (a relationship crossing the archlang/FHIR boundary
//! directly) and why.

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
fn archlang_epr_schema_loads_cleanly_on_its_own() {
    let summary = gulliver::run_schema_command(&fixture("archlang-epr.schema.yaml"), &[])
        .expect("archlang-epr.schema.yaml should be a valid schema");
    assert_eq!(summary.element_types.len(), 5);
    assert_eq!(summary.relationship_types.len(), 3);
    assert!(
        summary
            .element_types
            .iter()
            .any(|t| t.ends_with("#ApplicationInterface"))
    );
}

#[test]
fn fhir_lite_schema_loads_cleanly_on_its_own() {
    let summary = gulliver::run_schema_command(&fixture("fhir-lite.schema.yaml"), &[])
        .expect("fhir-lite.schema.yaml should be a valid schema");
    // Patient, Encounter, Observation, Bundle, Composition — the last two
    // added for the IPS document structure the interface profile carries.
    assert_eq!(summary.element_types.len(), 5);
    assert_eq!(summary.relationship_types.len(), 2);
}

#[test]
fn model_spanning_two_schemas_checks_cleanly_against_both() {
    // epr-fhir-exchange.model.yaml names both schemas directly in its own
    // schemas: — no --schema flag needed at all.
    let summary = gulliver::run_model_check_command(&fixture("epr-fhir-exchange.model.yaml"), &[])
        .expect("a model spanning two independently-loaded schemas should check cleanly");
    assert_eq!(summary.model_id, "epr-fhir-exchange");
    assert_eq!(
        summary.schema_ids,
        vec!["archlang-epr".to_string(), "fhir-lite".to_string()]
    );
    assert_eq!(summary.element_count, 6);
    assert_eq!(summary.relationship_count, 4);
}

#[test]
fn using_a_prefix_from_a_schema_this_model_never_named_is_reported() {
    // Phase 5 changed what "forgot a schema" looks like: epr-fhir-exchange
    // itself now names both archlang-epr and fhir-lite in its own
    // `schemas:`, so there's no longer a way to *use* the "fhir" prefix
    // without fhir-lite also being loaded and checked — supplying the
    // prefix and supplying the schema are the same act now. The remaining
    // failure mode is a model that names only archlang-epr and still
    // writes a `fhir:`-qualified type: since "fhir" was never declared as
    // a prefix here, it resolves to the ordinary unresolved-placeholder
    // path (see model_compile.rs), reported downstream the same way any
    // undeclared type is.
    let temp_dir = std::env::temp_dir();
    let path = temp_dir.join("gulliver_multi_schema_test_undeclared_prefix.yaml");
    let yaml = format!(
        "\
id: undeclared-fhir-prefix
namespace: \"https://example.org/undeclared-fhir-prefix#\"
schemas: [{:?}]
elements:
  - id: patient-jones
    type: fhir:Patient
    properties:
      name: [\"Jones\"]
",
        format!("default:{}", fixture_str("archlang-epr.schema.yaml"))
    );
    std::fs::write(&path, yaml).unwrap();

    let diagnostics = gulliver::run_model_check_command(&path, &[])
        .expect_err("a type qualified under a prefix this model never declared should fail");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("undeclared type"))
    );
}

#[test]
fn endpoint_typed_under_the_wrong_schema_is_reported() {
    // A relationship whose type is declared in one schema, given an
    // endpoint typed under the *other* — `fhir:subject` pointing at an
    // archlang ApplicationComponent. Reported as an ordinary
    // endpoint-type mismatch, no special cross-schema handling.
    //
    // Note this is a wrong *use*, not a missing capability: a relationship
    // genuinely may cross schemas when a profile imports both and declares
    // it so — see `tests/profile_command.rs`.
    let temp_dir = std::env::temp_dir();
    let path = temp_dir.join("gulliver_multi_schema_test_cross_boundary.yaml");
    let yaml = format!(
        "\
id: cross-boundary
namespace: \"https://example.org/cross-boundary#\"
schemas: [{:?}, {:?}]
elements:
  - id: epr-system
    type: ApplicationComponent
    properties:
      name: [\"EPR\"]
  - id: patient-jones
    type: fhir:Patient
    properties:
      name: [\"Jones\"]
relationships:
  - id: bad-subject
    type: fhir:subject
    source: epr-system
    target: patient-jones
",
        format!("default:{}", fixture_str("archlang-epr.schema.yaml")),
        format!("fhir:{}", fixture_str("fhir-lite.schema.yaml"))
    );
    std::fs::write(&path, yaml).unwrap();

    let diagnostics = gulliver::run_model_check_command(&path, &[])
        .expect_err("a relationship endpoint typed under the wrong schema should fail");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("expected one of"))
    );
}
