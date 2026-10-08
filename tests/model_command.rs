//! Command-level and fixture tests for `gulliver model check` (Phase 3).
//! Tests the library dispatch function directly, per the test plan
//! established in `schema_command.rs`, rather than spawning the binary.

mod common;
use common::{fixture, fixture_str, fx, scratch, write_in};

#[test]
fn conformant_model_checks_cleanly_against_its_schema() {
    // hospital-baseline.model.yaml names its own schema directly — no --schema
    // flag needed at all.
    let summary =
        gulliver::run_model_check_command(&fixture("hospital-baseline.model.yaml"), &fx(), &[])
            .expect("a conformant model should check cleanly");
    assert_eq!(summary.model_id, "hospital-baseline");
    assert_eq!(summary.schema_ids, vec!["archlang-lite".to_string()]);
    assert_eq!(summary.element_count, 3);
    assert_eq!(summary.relationship_count, 1);
}

#[test]
fn a_turtle_model_needs_schema_supplied_via_flag() {
    // A hand-authored .ttl model has no schemas: field to declare this in —
    // `--schema <id>` is the only mechanism it has (see "ttl-model.md"),
    // and `--library` says where that id is found. The model is copied
    // alone into a directory of its own: left beside its YAML twin on the
    // library, the two would be parts of one id and the YAML part would
    // supply the schema.
    let dir = scratch();
    let model = write_in(
        &dir,
        "hospital-baseline.model.ttl",
        &std::fs::read_to_string(fixture("hospital-baseline.model.ttl")).unwrap(),
    );
    let summary = gulliver::run_model_check_command(
        &model,
        &[fixture_str("archlang-lite.schema.yaml")],
        &["archlang-lite".to_string()],
    )
    .expect("a .ttl model should check cleanly once given a schema id via --schema");
    assert_eq!(summary.model_id, "hospital-baseline");
    assert_eq!(summary.element_count, 3);
    assert_eq!(summary.relationship_count, 1);
}

#[test]
fn a_turtle_model_with_no_schema_named_anywhere_is_reported() {
    let dir = scratch();
    let model = write_in(
        &dir,
        "hospital-baseline.model.ttl",
        &std::fs::read_to_string(fixture("hospital-baseline.model.ttl")).unwrap(),
    );
    let diagnostics = gulliver::run_model_check_command(&model, &[], &[])
        .expect_err("a Turtle model can't name its own schemas");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("at least one schema"))
    );
}

#[test]
fn the_yaml_and_turtle_encodings_of_one_id_are_parts_of_it() {
    // hospital-baseline exists as YAML and as Turtle, with the same IRIs:
    // both are on the library, both are parts of the one id, and
    // their union is exactly what either says alone.
    let summary =
        gulliver::run_model_check_command(&fixture("hospital-baseline.model.ttl"), &fx(), &[])
            .expect("the YAML part supplies the schemas the Turtle part cannot name");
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
    let diagnostics =
        gulliver::run_model_check_command(&fixture("hospital-broken.model.yaml"), &fx(), &[])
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

/// A model in a directory of its own, whose schema id `archlang-lite` is found via
/// the fixtures — `schemas: [default:@archlang-lite]` plus `body`.
fn archlang_lite_model(id: &str, body: &str) -> std::path::PathBuf {
    write_in(
        &scratch(),
        &format!("{id}.model.yaml"),
        &format!("id: {id}\nschemas: [default:@archlang-lite]\n{body}"),
    )
}

fn check(
    path: &std::path::Path,
) -> Result<gulliver::ModelCheckSummary, gulliver::diagnostic::DiagnosticDocument> {
    gulliver::run_model_check_command(path, &[fixture_str("archlang-lite.schema.yaml")], &[])
}

#[test]
fn an_endpoint_with_an_unknown_import_label_names_the_label() {
    // `nope:svc` where `nope` isn't one of this model's import labels used
    // to surface as "has type(s) [], expected one of [...]", as if a type
    // were wrong. The reference itself is what's wrong, so say that.
    let path = archlang_lite_model(
        "unknown-label-model",
        "\
elements:
  - id: actor
    type: BusinessActor
relationships:
  - id: r1
    type: serving
    source: nope:svc
    target: actor
",
    );
    let diagnostics = check(&path).expect_err("an unknown import label should fail");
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
    let path = archlang_lite_model("bad-model", "elements:\n  - id: x\n    type: Nonexistent\n");
    let diagnostics = check(&path).expect_err("an undeclared type reference should fail");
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
    let path = archlang_lite_model(
        "dangling-model",
        "\
elements:
  - id: summary-service
    type: BusinessService
relationships:
  - id: r1
    type: serving
    source: summary-service
    target: nonexistent-actor
",
    );
    let diagnostics = check(&path).expect_err("a dangling relationship endpoint should fail");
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
    // The model's own `schemas:` names nothing, and `--schema` adds nothing —
    // there's genuinely nothing to check against, from either source.
    let path = write_in(&scratch(), "schema-less.model.yaml", "id: schema-less\n");
    let diagnostics = gulliver::run_model_check_command(&path, &[], &[])
        .expect_err("no schema from either source should be rejected up front");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("at least one schema"))
    );
}

#[test]
fn a_schema_id_nothing_on_the_library_declares_is_reported_with_who_asked() {
    let path = write_in(
        &scratch(),
        "lost.model.yaml",
        "id: lost\nschemas: [default:@no-such-schema]\n",
    );
    let diagnostics = gulliver::run_model_check_command(&path, &[], &[])
        .expect_err("an id that no file declares can't be resolved");
    assert!(diagnostics.diagnostics.iter().any(|d| {
        d.message.contains("no-such-schema")
            && d.message.contains("model \"lost\"")
            && d.message.contains("library path")
    }));
}

#[test]
fn a_path_in_schemas_is_not_an_entry() {
    let path = write_in(
        &scratch(),
        "pathy.model.yaml",
        "id: pathy\nschemas: [default:archlang-lite.schema.yaml]\n",
    );
    let diagnostics = gulliver::run_model_check_command(&path, &[], &[])
        .expect_err("schemas: names ids, never files");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("an id, not a path"))
    );
}

#[test]
fn missing_model_file_is_reported_as_a_diagnostic_not_a_panic() {
    let diagnostics = gulliver::run_model_check_command(
        &fixture("does-not-exist.yaml"),
        &[fixture_str("archlang-lite.schema.yaml")],
        &[],
    )
    .expect_err("missing file should fail cleanly");
    assert_eq!(diagnostics.diagnostics.len(), 1);
}

#[test]
fn a_relationship_written_under_elements_is_rejected_not_silently_dropped() {
    let dir = scratch();
    let model = write_in(
        &dir,
        "m.model.yaml",
        "id: m\nschemas: [default:@archlang-lite]\nelements:\n  - id: a\n    type: BusinessActor\n  - id: r\n    type: Serving\n    source: a\n    target: a\n",
    );
    let diagnostics = gulliver::run_model_check_command(&model, &fx(), &[])
        .expect_err("`source` is not an element field");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("unknown field `source`")),
        "{diagnostics:?}"
    );
}

#[test]
fn a_misspelt_top_level_field_is_rejected_by_name_not_silently_ignored() {
    // `schema:` for `schemas:` once vanished, and the model then failed with a baffling message.
    let dir = scratch();
    let model = write_in(
        &dir,
        "m.model.yaml",
        "id: m\nschema: [default:@archlang-lite]\nelements:\n  - id: a\n    type: BusinessActor\n",
    );
    let diagnostics = gulliver::run_model_check_command(&model, &fx(), &[])
        .expect_err("`schema` is not a model field");
    let text = format!("{diagnostics:?}");
    assert!(text.contains("unknown field `schema`"), "{text}");
    assert!(
        text.contains("schemas"),
        "the expected fields are listed: {text}"
    );
}

#[test]
fn a_bare_type_with_no_default_schema_says_so_instead_of_calling_it_an_invalid_identifier() {
    let dir = scratch();
    let model = write_in(
        &dir,
        "m.model.yaml",
        "id: m\nelements:\n  - id: a\n    type: BusinessActor\n",
    );
    let diagnostics = gulliver::run_model_check_command(&model, &fx(), &[])
        .expect_err("a bare type needs a default schema");
    let text = diagnostics
        .diagnostics
        .iter()
        .map(|d| d.message.clone())
        .collect::<String>();
    assert!(text.contains("no default schema"), "{text}");
    assert!(text.contains("default:@"), "{text}");
    assert!(!text.contains("not a valid identifier"), "{text}");
}
