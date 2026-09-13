//! Integration tests proving a model can use two independently-authored
//! schemas at once (`--schema` repeated) — the EPR/FHIR exchange fixture in
//! `tests/fixtures/epr-fhir-exchange.yaml`, checked before starting
//! Roadmap item 5 (schema composition with `add`) to establish exactly
//! what does and doesn't work today. See that fixture's own header comment
//! for what it deliberately does *not* attempt (a relationship crossing
//! the ArchiMate/FHIR boundary directly) and why.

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
fn archimate_epr_schema_loads_cleanly_on_its_own() {
    let summary = gulliver::run_schema_command(&fixture("archimate-epr.yaml"), &[])
        .expect("archimate-epr.yaml should be a valid schema");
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
    let summary = gulliver::run_schema_command(&fixture("fhir-lite.yaml"), &[])
        .expect("fhir-lite.yaml should be a valid schema");
    // Patient, Encounter, Observation, Bundle, Composition — the last two
    // added for the IPS document structure the interface profile carries.
    assert_eq!(summary.element_types.len(), 5);
    assert_eq!(summary.relationship_types.len(), 2);
}

#[test]
fn model_spanning_two_schemas_checks_cleanly_against_both() {
    let summary = gulliver::run_model_check_command(
        &fixture("epr-fhir-exchange.yaml"),
        &[
            fixture_str("archimate-epr.yaml"),
            fixture_str("fhir-lite.yaml"),
        ],
    )
    .expect("a model spanning two independently-loaded schemas should check cleanly");
    assert_eq!(summary.model_id, "epr-fhir-exchange");
    assert_eq!(
        summary.schema_ids,
        vec!["archimate-epr".to_string(), "fhir-lite".to_string()]
    );
    assert_eq!(summary.element_count, 6);
    assert_eq!(summary.relationship_count, 4);
}

#[test]
fn schema_order_on_the_command_line_does_not_matter() {
    // --schema fhir-lite --schema archimate-epr (reversed) should check
    // identically to the other order — the given schemas are pooled, not
    // consulted in sequence.
    let summary = gulliver::run_model_check_command(
        &fixture("epr-fhir-exchange.yaml"),
        &[
            fixture_str("fhir-lite.yaml"),
            fixture_str("archimate-epr.yaml"),
        ],
    )
    .expect("schema order should not matter");
    assert_eq!(summary.element_count, 6);
    assert_eq!(summary.relationship_count, 4);
}

#[test]
fn missing_one_of_the_two_schemas_is_reported() {
    // Checking against only the ArchiMate schema leaves every fhir:-typed
    // element and relationship undeclared.
    let diagnostics = gulliver::run_model_check_command(
        &fixture("epr-fhir-exchange.yaml"),
        &[fixture_str("archimate-epr.yaml")],
    )
    .expect_err("FHIR-typed instances should be reported as undeclared");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("fhir-lite#Patient"))
    );
}

#[test]
fn endpoint_typed_under_the_wrong_schema_is_reported() {
    // A relationship whose type is declared in one schema, given an
    // endpoint typed under the *other* — `fhir:subject` pointing at an
    // ArchiMate ApplicationComponent. Reported as an ordinary
    // endpoint-type mismatch, no special cross-schema handling.
    //
    // Note this is a wrong *use*, not a missing capability: a relationship
    // genuinely may cross schemas when a profile imports both and declares
    // it so — see `tests/profile_command.rs`.
    let temp_dir = std::env::temp_dir();
    let path = temp_dir.join("gulliver_multi_schema_test_cross_boundary.yaml");
    let yaml = concat!(
        "id: cross-boundary\n",
        "namespace: \"https://example.org/cross-boundary#\"\n",
        "prefixes:\n",
        "  arch: \"https://gulliver.dev/schema/archimate-epr#\"\n",
        "  fhir: \"https://gulliver.dev/schema/fhir-lite#\"\n",
        "default: arch\n",
        "elements:\n",
        "  - id: epr-system\n",
        "    type: ApplicationComponent\n",
        "    properties:\n",
        "      name: [\"EPR\"]\n",
        "  - id: patient-jones\n",
        "    type: fhir:Patient\n",
        "    properties:\n",
        "      name: [\"Jones\"]\n",
        "relationships:\n",
        "  - id: bad-subject\n",
        "    type: fhir:subject\n",
        "    source: epr-system\n",
        "    target: patient-jones\n",
    );
    std::fs::write(&path, yaml).unwrap();

    let diagnostics = gulliver::run_model_check_command(
        &path,
        &[
            fixture_str("archimate-epr.yaml"),
            fixture_str("fhir-lite.yaml"),
        ],
    )
    .expect_err("a relationship endpoint typed under the wrong schema should fail");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("expected one of"))
    );
}
