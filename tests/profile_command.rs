//! Integration tests for `imports:` and the profile/stereotype pattern it
//! enables — a schema that declares rules about *other* schemas'
//! vocabularies, the RDF answer to UML profiles.
//!
//! The fixtures under test layer as: `archimate-epr.yaml` and
//! `fhir-lite.yaml` are self-contained base vocabularies;
//! `interface-profile.yaml` imports both and declares only rules;
//! `hospital-epr.yaml` imports the profile and holds the bindings.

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
        fixture_str("archimate-epr.yaml"),
        fixture_str("fhir-lite.yaml"),
    ]
}

/// Profile plus the vocabularies it imports — what a model importing the
/// profile transitively requires.
fn all_schemas() -> Vec<String> {
    let mut schemas = vec![fixture_str("interface-profile.yaml")];
    schemas.extend(base_schemas());
    schemas
}

#[test]
fn profile_checks_cleanly_when_its_imports_are_supplied() {
    let summary = gulliver::run_schema_command(&fixture("interface-profile.yaml"), &base_schemas())
        .expect("a profile should check cleanly against the schemas it imports");
    assert_eq!(summary.id, "interface-profile");
}

#[test]
fn profile_reports_only_its_own_declarations_not_its_imports() {
    // The `own` vs `vocab` split in check_schema: importing ArchiMate and
    // FHIR must not make their classes look like the profile's own.
    let summary =
        gulliver::run_schema_command(&fixture("interface-profile.yaml"), &base_schemas()).unwrap();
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
    let diagnostics = gulliver::run_schema_command(&fixture("interface-profile.yaml"), &[])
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
    // `usesProtocol` has an ArchiMate class as its permitted source and
    // `carriesPayload` a FHIR class as its target — neither declared in
    // the profile's own graph. Before imports, check_schema reported both
    // as undeclared; the import closure is what makes them resolve.
    let summary = gulliver::run_schema_command(&fixture("interface-profile.yaml"), &base_schemas());
    assert!(
        summary.is_ok(),
        "foreign endpoint classes should resolve via imports: {:?}",
        summary.err()
    );
}

#[test]
fn implementation_model_checks_cleanly_against_the_profile() {
    let summary = gulliver::run_model_check_command(&fixture("hospital-epr.yaml"), &all_schemas())
        .expect("the EPR model should conform to the profile and both base schemas");
    assert_eq!(summary.model_id, "hospital-epr");
    assert_eq!(summary.element_count, 8);
    assert_eq!(summary.relationship_count, 9);
}

#[test]
fn model_reports_a_transitively_required_schema_that_was_not_supplied() {
    // hospital-epr imports only interface-profile; fhir-lite is required
    // transitively, because the profile imports it.
    let diagnostics = gulliver::run_model_check_command(
        &fixture("hospital-epr.yaml"),
        &[
            fixture_str("interface-profile.yaml"),
            fixture_str("archimate-epr.yaml"),
        ],
    )
    .expect_err("a missing transitive import should be reported");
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
    let yaml = concat!(
        "id: bad-profile-use\n",
        "namespace: \"https://example.org/bad#\"\n",
        "prefixes:\n",
        "  arch: \"https://gulliver.dev/schema/archimate-epr#\"\n",
        "  prof: \"https://gulliver.dev/schema/interface-profile#\"\n",
        "default: arch\n",
        "imports: [interface-profile]\n",
        "elements:\n",
        "  - id: some-actor\n",
        "    type: BusinessActor\n",
        "  - id: a-protocol\n",
        "    type: prof:Protocol\n",
        "    properties:\n",
        "      technology: [JSON]\n",
        "relationships:\n",
        "  - id: wrong-attachment\n",
        "    type: prof:usesProtocol\n",
        "    source: some-actor\n",
        "    target: a-protocol\n",
    );
    std::fs::write(&path, yaml).unwrap();

    let diagnostics = gulliver::run_model_check_command(&path, &all_schemas())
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
    let yaml = concat!(
        "id: bad-tagged-value\n",
        "namespace: \"https://example.org/bad2#\"\n",
        "prefixes:\n",
        "  prof: \"https://gulliver.dev/schema/interface-profile#\"\n",
        "default: prof\n",
        "imports: [interface-profile]\n",
        "elements:\n",
        "  - id: a-protocol\n",
        "    type: Protocol\n",
        "    properties:\n",
        "      technology: [CARRIER_PIGEON]\n",
    );
    std::fs::write(&path, yaml).unwrap();

    let diagnostics = gulliver::run_model_check_command(&path, &all_schemas())
        .expect_err("a tagged value outside its enum should fail");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("not one of the permitted values"))
    );
}
