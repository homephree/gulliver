//! Integration tests for `schemas:`'s self-declared-label grammar
//! (`"<default|label> <path>"`) — a model picks its own labels rather
//! than borrowing each schema's own self-declared `prefix:` header, and
//! exactly one entry must say `default`. See `mod.rs`'s
//! `derive_prefixes_from_schemas` and "yaml-model.md".

use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn schema_entry_with_no_colon_is_rejected() {
    let diagnostics =
        gulliver::run_model_check_command(&fixture("schemas-bare-entry.model.yaml"), &[])
            .expect_err("a schemas: entry with no default/label prefix should be rejected");
    assert!(diagnostics.diagnostics.iter().any(|d| {
        d.message
            .contains("must be `default:<path>` or `<label>:<path>`")
    }));
}

#[test]
fn schemas_with_no_default_entry_is_rejected() {
    let diagnostics =
        gulliver::run_model_check_command(&fixture("schemas-missing-default.model.yaml"), &[])
            .expect_err("schemas: naming no default entry should be rejected");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("must name exactly one `default` entry"))
    );
}

#[test]
fn schemas_with_two_default_entries_is_rejected() {
    let diagnostics =
        gulliver::run_model_check_command(&fixture("schemas-two-defaults.model.yaml"), &[])
            .expect_err("schemas: naming two default entries should be rejected");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("names more than one `default` entry"))
    );
}

#[test]
fn schemas_with_a_duplicate_label_is_rejected() {
    let diagnostics =
        gulliver::run_model_check_command(&fixture("schemas-duplicate-label.model.yaml"), &[])
            .expect_err(
                "two entries choosing the same label for two different schemas should be rejected",
            );
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("collides with another entry"))
    );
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
    // is that `derive_prefixes_from_schemas` actually lets it through.
    let summary =
        gulliver::run_model_check_command(&fixture("schemas-empty-pure-import.model.yaml"), &[])
            .expect("naming zero schemas of its own should not be rejected outright");
    assert_eq!(summary.element_count, 3);
    assert_eq!(summary.relationship_count, 1);
}

#[test]
fn an_unlabeled_import_with_a_mismatched_namespace_is_rejected() {
    // A bare source:/target:/retract: id always resolves against *this*
    // model's own namespace (pure string concatenation, never a search)
    // — so an unlabeled import whose own namespace differs is a trap:
    // silently wrong the moment anything references it, unless caught
    // here, eagerly, mirroring the schemas:/default check above.
    let diagnostics = gulliver::run_model_check_command(
        &fixture("hospital-mismatched-namespace.model.yaml"),
        &[],
    )
    .expect_err("an unlabeled import with a different namespace should be rejected");
    assert!(diagnostics.diagnostics.iter().any(|d| {
        d.message
            .contains("different from this model's own namespace")
            && d.message.contains("give this import its own label")
    }));
}

#[test]
fn a_model_still_composes_two_schemas_with_self_declared_labels() {
    // epr-fhir-exchange.model.yaml already demonstrates the common multi-schema
    // case with the new grammar — confirms the rewrite didn't change any
    // observable behavior for the already-passing case.
    let summary = gulliver::run_model_check_command(&fixture("epr-fhir-exchange.model.yaml"), &[])
        .expect("a model with default + one labeled schema should still check cleanly");
    assert_eq!(summary.model_id, "epr-fhir-exchange");
}
