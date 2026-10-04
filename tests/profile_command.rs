//! Integration tests for `imports:` and the profile/stereotype pattern it
//! enables — a schema that declares rules about *other* schemas'
//! vocabularies, the RDF answer to UML profiles.
//!
//! The fixtures under test layer as: `archlang-epr.schema.yaml` and
//! `fhir-lite.schema.yaml` are self-contained base vocabularies;
//! `interface-profile.schema.yaml` imports both and declares only rules;
//! `hospital-epr.model.yaml` imports the profile and holds the bindings.

use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn fixture_str(name: &str) -> String {
    fixture(name).to_str().unwrap().to_string()
}

/// The profile's two imports, for the many tests that need them.
fn base_schemas() -> Vec<String> {
    vec![
        fixture_str("archlang-epr.schema.yaml"),
        fixture_str("fhir-lite.schema.yaml"),
    ]
}

#[test]
fn profile_checks_cleanly_when_its_imports_are_supplied() {
    let summary =
        gulliver::run_schema_command(&fixture("interface-profile.schema.yaml"), &base_schemas())
            .expect("a profile should check cleanly against the schemas it imports");
    assert_eq!(summary.id, "interface-profile");
}

#[test]
fn profile_reports_only_its_own_declarations_not_its_imports() {
    // The `own` vs `vocab` split in check_schema: importing archlang and
    // FHIR must not make their classes look like the profile's own.
    let summary =
        gulliver::run_schema_command(&fixture("interface-profile.schema.yaml"), &base_schemas())
            .unwrap();
    assert_eq!(summary.element_types.len(), 1);
    assert!(summary.element_types[0].ends_with("#Protocol"));

    let mut relationships: Vec<String> = summary
        .relationship_types
        .iter()
        .map(|iri| iri.rsplit('#').next().unwrap().to_string())
        .collect();
    relationships.sort();
    assert_eq!(relationships, vec!["carriesPayload", "usesProtocol"]);
}

#[test]
fn profile_without_its_imports_is_reported() {
    let diagnostics = gulliver::run_schema_command(&fixture("interface-profile.schema.yaml"), &[])
        .expect_err("a profile whose imports aren't supplied should fail");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("was not supplied"))
    );
}

#[test]
fn cross_schema_relationship_endpoints_resolve_through_imports() {
    // `usesProtocol` has an archlang class as its permitted source and
    // `carriesPayload` a FHIR class as its target — neither declared in
    // the profile's own graph. Before imports, check_schema reported both
    // as undeclared; the import closure is what makes them resolve.
    let summary =
        gulliver::run_schema_command(&fixture("interface-profile.schema.yaml"), &base_schemas());
    assert!(
        summary.is_ok(),
        "foreign endpoint classes should resolve via imports: {:?}",
        summary.err()
    );
}

#[test]
fn implementation_model_checks_cleanly_against_the_profile() {
    // hospital-epr.model.yaml names all three schemas directly in its own
    // schemas: — no --schema flag needed at all.
    let summary = gulliver::run_model_check_command(&fixture("hospital-epr.model.yaml"), &[])
        .expect("the EPR model should conform to the profile and both base schemas");
    assert_eq!(summary.model_id, "hospital-epr");
    assert_eq!(summary.element_count, 8);
    assert_eq!(summary.relationship_count, 9);
}

#[test]
fn model_reports_a_transitively_required_schema_that_was_not_supplied() {
    // hospital-epr.model.yaml now names every schema it needs directly (Phase 5),
    // so it no longer demonstrates a *missing* transitive import — this
    // instead uses a minimal model naming only interface-profile.schema.yaml
    // (needing no arch:/fhir: prefix itself, so no elements at all): the
    // profile's own schema-level `imports: [archlang-epr, fhir-lite]` is
    // still required and still checked, entirely independent of whatever
    // the model itself uses a prefix for. Neither is supplied here, so
    // both are reported missing — the same `load_schemas` closure check
    // this always was, unaffected by anything Phase 5 changed.
    let path = std::env::temp_dir().join("gulliver_profile_test_names_only_profile.yaml");
    std::fs::write(
        &path,
        format!(
            "id: names-only-the-profile\nnamespace: \"https://example.org/names-only-the-profile#\"\nschemas: [{:?}]\n",
            format!("default:{}", fixture_str("interface-profile.schema.yaml"))
        ),
    )
    .unwrap();

    let diagnostics = gulliver::run_model_check_command(&path, &[])
        .expect_err("a missing transitive schema import should be reported");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("fhir-lite") && d.message.contains("was not supplied"))
    );
}

#[test]
fn stereotype_attached_to_the_wrong_metaclass_is_reported() {
    // The whole point of a profile: `«Protocol» usesProtocol` is declared
    // to attach to an ApplicationInterface, so attaching it to a
    // BusinessActor must be rejected. That rule lives in the profile; this
    // model merely tried to violate it.
    let dir = std::env::temp_dir();
    let path = dir.join("gulliver_profile_test_wrong_metaclass.yaml");
    // fhir-lite is named too, unused by any type: here — needed only for
    // interface-profile's own schema-level closure check, exactly as
    // --schema used to supply it.
    let yaml = format!(
        "\
id: bad-profile-use
namespace: \"https://example.org/bad#\"
schemas: [{:?}, {:?}, {:?}]
elements:
  - id: some-actor
    type: BusinessActor
  - id: a-protocol
    type: prof:Protocol
    properties:
      technology: [JSON]
relationships:
  - id: wrong-attachment
    type: prof:usesProtocol
    source: some-actor
    target: a-protocol
",
        format!("default:{}", fixture_str("archlang-epr.schema.yaml")),
        format!("prof:{}", fixture_str("interface-profile.schema.yaml")),
        format!("fhir:{}", fixture_str("fhir-lite.schema.yaml"))
    );
    std::fs::write(&path, yaml).unwrap();

    let diagnostics = gulliver::run_model_check_command(&path, &[])
        .expect_err("attaching the stereotype to the wrong metaclass should fail");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("ApplicationInterface"))
    );
}

#[test]
fn tagged_values_on_a_stereotype_are_checked() {
    // `technology` is an enum-ranged required property on Protocol — a
    // stereotype's tagged values are ordinary properties, so they get
    // ordinary property checks.
    let dir = std::env::temp_dir();
    let path = dir.join("gulliver_profile_test_bad_tagged_value.yaml");
    // archlang-epr/fhir-lite are named too, unused by any type: here —
    // needed only for interface-profile's own schema-level closure check,
    // exactly as `load_schemas` always required.
    let yaml = format!(
        "\
id: bad-tagged-value
namespace: \"https://example.org/bad2#\"
schemas: [{:?}, {:?}, {:?}]
elements:
  - id: a-protocol
    type: Protocol
    properties:
      technology: [CARRIER_PIGEON]
",
        format!("default:{}", fixture_str("interface-profile.schema.yaml")),
        format!("arch:{}", fixture_str("archlang-epr.schema.yaml")),
        format!("fhir:{}", fixture_str("fhir-lite.schema.yaml"))
    );
    std::fs::write(&path, yaml).unwrap();

    let diagnostics = gulliver::run_model_check_command(&path, &[])
        .expect_err("a tagged value outside its enum should fail");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("not one of the permitted values"))
    );
}
