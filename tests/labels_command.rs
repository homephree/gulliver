//! Integration tests for the `[label:]@id` entries of `schemas:`/`imports:`:
//! a model picks its own local names for the ids it uses, exactly one
//! `schemas:` entry says `default`, and one label stands for exactly one id.
//! See `model::entry`, `workspace.rs`'s `check_labels`, and "yaml-model.md".

mod common;
use common::{fixture, fx};

#[test]
fn schema_entry_with_no_colon_is_rejected() {
    let diagnostics =
        gulliver::run_model_check_command(&fixture("schemas-bare-entry.model.yaml"), &fx(), &[])
            .expect_err("a schemas: entry with no default/label prefix should be rejected");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("must be `<label>:@<id>` or `@<id>`"))
    );
}

#[test]
fn schemas_with_no_default_entry_is_rejected() {
    let diagnostics = gulliver::run_model_check_command(
        &fixture("schemas-missing-default.model.yaml"),
        &fx(),
        &[],
    )
    .expect_err("schemas: naming no default entry should be rejected");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("must have a `default:@<id>` entry"))
    );
}

#[test]
fn schemas_with_two_default_entries_is_rejected() {
    let diagnostics =
        gulliver::run_model_check_command(&fixture("schemas-two-defaults.model.yaml"), &fx(), &[])
            .expect_err("schemas: naming two default entries should be rejected");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("a label maps to exactly one id"))
    );
}

#[test]
fn one_label_for_two_ids_is_rejected() {
    let diagnostics = gulliver::run_model_check_command(
        &fixture("schemas-duplicate-label.model.yaml"),
        &fx(),
        &[],
    )
    .expect_err("one label for two different schemas should be rejected");
    assert!(diagnostics.diagnostics.iter().any(|d| {
        d.message.contains("a label maps to exactly one id") && d.message.contains("\"x\"")
    }));
}

#[test]
fn a_model_naming_no_schemas_of_its_own_is_not_rejected() {
    // Unlike "some entries but none default" (genuinely ambiguous, see
    // `schemas_with_no_default_entry_is_rejected` above), naming *zero*
    // schemas is legitimate on its own — e.g. a change set that only
    // composes an already-schema'd import via `imports:` and adds
    // nothing of its own has no bare `type:` of its own to resolve, so
    // it needs no default either. `model_compile::compile_to_turtle`
    // already documented this as the intended behavior; the check here
    // is that header merging actually lets it through.
    let summary = gulliver::run_model_check_command(
        &fixture("schemas-empty-pure-import.model.yaml"),
        &fx(),
        &[],
    )
    .expect("naming zero schemas of its own should not be rejected outright");
    assert_eq!(summary.element_count, 3);
    assert_eq!(summary.relationship_count, 1);
}

#[test]
fn two_labels_for_one_id_are_fine() {
    // The reverse of the rejected case: a label is a local name, and an id
    // may have several.
    let dir = common::scratch();
    std::fs::copy(
        fixture("archlang-lite.schema.yaml"),
        dir.join("archlang-lite.schema.yaml"),
    )
    .unwrap();
    let path = common::write_in(
        &dir,
        "two-names.model.yaml",
        "id: two-names\nschemas: [default:@archlang-lite, a:@archlang-lite]\nelements:\n  - id: x\n    type: a:BusinessActor\n",
    );
    let summary =
        gulliver::run_model_check_command(&path, &[dir.to_str().unwrap().to_string()], &[])
            .expect("two local names for one id should both resolve");
    assert_eq!(summary.element_count, 1);
}

#[test]
fn an_import_cannot_be_labelled_default() {
    let dir = common::scratch();
    common::write_in(&dir, "base.model.yaml", "id: base\n");
    let path = common::write_in(&dir, "m.model.yaml", "id: m\nimports: [default:@base]\n");
    let diagnostics = gulliver::run_model_check_command(&path, &[], &[])
        .expect_err("`default` is the schema label");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("`default` is reserved"))
    );
}

#[test]
fn a_model_still_composes_two_schemas_with_self_declared_labels() {
    // epr-fhir-exchange.model.yaml already demonstrates the common multi-schema
    // case with the new grammar — confirms the rewrite didn't change any
    // observable behavior for the already-passing case.
    let summary =
        gulliver::run_model_check_command(&fixture("epr-fhir-exchange.model.yaml"), &fx(), &[])
            .expect("a model with default + one labeled schema should still check cleanly");
    assert_eq!(summary.model_id, "epr-fhir-exchange");
}
