//! Integration tests for `imports:` and the profile/stereotype pattern it
//! enables — a schema that declares rules about *other* schemas'
//! vocabularies, the RDF answer to UML profiles.
//!
//! The fixtures under test layer as: `archlang-epr.schema.yaml` and
//! `fhir-lite.schema.yaml` are self-contained base vocabularies;
//! `interface-profile.schema.yaml` imports both and declares only rules;
//! `hospital-epr.model.yaml` imports the profile and holds the bindings.

mod common;
use common::{fixture, fixture_str, fx, scratch, write_in};

/// The profile on a library of its own, with the two schemas it imports
/// found where they live — the fixtures directory.
fn profile_alone() -> std::path::PathBuf {
    common::isolated("interface-profile.schema.yaml")
}

fn base_schemas() -> Vec<String> {
    vec![common::fixtures_dir_str()]
}

#[test]
fn profile_checks_cleanly_when_its_imports_are_found_on_the_library() {
    let summary = gulliver::run_schema_command(&profile_alone(), &base_schemas())
        .expect("a profile should check cleanly against the schemas it imports");
    assert_eq!(summary.id, "interface-profile");
}

#[test]
fn profile_reports_only_its_own_declarations_not_its_imports() {
    // The `own` vs `vocab` split in check_schema: importing archlang and
    // FHIR must not make their classes look like the profile's own.
    let summary = gulliver::run_schema_command(&profile_alone(), &base_schemas()).unwrap();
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
    let diagnostics = gulliver::run_schema_command(&profile_alone(), &[])
        .expect_err("a profile whose imports aren't on the library should fail");
    assert!(diagnostics.diagnostics.iter().any(|d| {
        d.message.contains("archlang-epr")
            && d.message.contains("schema \"interface-profile\"")
            && d.message.contains("library path")
    }));
}

#[test]
fn cross_schema_relationship_endpoints_resolve_through_imports() {
    // `usesProtocol` has an archlang class as its permitted source and
    // `carriesPayload` a FHIR class as its target — neither declared in
    // the profile's own graph. Before imports, check_schema reported both
    // as undeclared; the import closure is what makes them resolve.
    let summary = gulliver::run_schema_command(&profile_alone(), &base_schemas());
    assert!(
        summary.is_ok(),
        "foreign endpoint classes should resolve via imports: {:?}",
        summary.err()
    );
}

#[test]
fn implementation_model_checks_cleanly_against_the_profile() {
    // hospital-epr.model.yaml names all three schemas by id in its own
    // schemas:, and the fixtures library finds them.
    let summary =
        gulliver::run_model_check_command(&fixture("hospital-epr.model.yaml"), &fx(), &[])
            .expect("the EPR model should conform to the profile and both base schemas");
    assert_eq!(summary.model_id, "hospital-epr");
    assert_eq!(summary.element_count, 8);
    assert_eq!(summary.relationship_count, 9);
}

#[test]
fn model_reports_a_transitively_required_schema_that_is_not_on_the_library() {
    // A minimal model naming only interface-profile (needing no arch:/fhir:
    // prefix itself, so no elements at all): the profile's own schema-level
    // `imports: [arch:@archlang-epr, fhir:@fhir-lite]` is still needed and
    // still checked, entirely independent of whatever the model itself
    // uses a prefix for. Only the profile is on the library here, so the
    // first schema it imports that is missing is reported.
    let path = write_in(
        &scratch(),
        "names-only-the-profile.model.yaml",
        "id: names-only-the-profile\nschemas: [default:@interface-profile]\n",
    );
    let diagnostics = gulliver::run_model_check_command(
        &path,
        &[fixture_str("interface-profile.schema.yaml")],
        &[],
    )
    .expect_err("a missing transitive schema import should be reported");
    assert!(diagnostics.diagnostics.iter().any(|d| {
        d.message.contains("archlang-epr")
            && d.message.contains("schema \"interface-profile\"")
            && d.message.contains("library path")
    }));
}

#[test]
fn stereotype_attached_to_the_wrong_metaclass_is_reported() {
    // The whole point of a profile: `«Protocol» usesProtocol` is declared
    // to attach to an ApplicationInterface, so attaching it to a
    // BusinessActor must be rejected. That rule lives in the profile; this
    // model merely tried to violate it.
    let path = write_in(
        &scratch(),
        "bad-profile-use.model.yaml",
        "\
id: bad-profile-use
schemas: [default:@archlang-epr, prof:@interface-profile]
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
    );

    let diagnostics = gulliver::run_model_check_command(&path, &base_schemas(), &[])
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
    let path = write_in(
        &scratch(),
        "bad-tagged-value.model.yaml",
        "\
id: bad-tagged-value
schemas: [default:@interface-profile]
elements:
  - id: a-protocol
    type: Protocol
    properties:
      technology: [CARRIER_PIGEON]
",
    );

    let diagnostics = gulliver::run_model_check_command(&path, &base_schemas(), &[])
        .expect_err("a tagged value outside its enum should fail");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("not one of the permitted values"))
    );
}
