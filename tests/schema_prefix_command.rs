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
fn schema_entry_with_no_space_is_rejected() {
    let diagnostics =
        gulliver::run_model_check_command(&fixture("schemas-bare-entry.yaml"), &[], &[])
            .expect_err("a schemas: entry with no default/label prefix should be rejected");
    assert!(diagnostics.diagnostics.iter().any(|d| {
        d.message
            .contains("must be `default <path>` or `<label> <path>`")
    }));
}

#[test]
fn schemas_with_no_default_entry_is_rejected() {
    let diagnostics =
        gulliver::run_model_check_command(&fixture("schemas-missing-default.yaml"), &[], &[])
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
        gulliver::run_model_check_command(&fixture("schemas-two-defaults.yaml"), &[], &[])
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
        gulliver::run_model_check_command(&fixture("schemas-duplicate-label.yaml"), &[], &[])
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
fn a_model_still_composes_two_schemas_with_self_declared_labels() {
    // epr-fhir-exchange.yaml already demonstrates the common multi-schema
    // case with the new grammar — confirms the rewrite didn't change any
    // observable behavior for the already-passing case.
    let summary = gulliver::run_model_check_command(&fixture("epr-fhir-exchange.yaml"), &[], &[])
        .expect("a model with default + one labeled schema should still check cleanly");
    assert_eq!(summary.model_id, "epr-fhir-exchange");
}
