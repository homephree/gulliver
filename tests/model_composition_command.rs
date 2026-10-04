//! Integration tests for Phase 5's model composition: a model's
//! `imports:` names other model *files*, resolved relative to its own
//! directory (the same convention as `schemas:`), composing their data
//! into its own view — discovered and ingested automatically, with no
//! flag needed at all (there is no `--model` flag; a model's own
//! `imports:` is the only mechanism). See `dev_log/PHASE-5.md` and
//! `docs/yaml-model.md`.
//!
//! `hospital-baseline.model.yaml` <- `hospital-plus-telehealth.model.yaml` <-
//! `hospital-plus-telehealth-and-monitoring.model.yaml` is the fixture chain:
//! each imports the one before it (by path) and adds one element
//! realising something declared further back, proving composition is
//! transitive — and self-sufficient: `gulliver model
//! hospital-plus-telehealth-and-monitoring.model.yaml` alone resolves the whole
//! chain.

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
fn a_change_set_finds_its_baseline_via_imports_alone() {
    // hospital-plus-telehealth.model.yaml's own `imports: [hospital-baseline.model.yaml]`
    // is a file path, resolved relative to its own directory — no flag
    // needed at all, mirroring how `schemas:` removed the need for
    // --schema.
    let summary =
        gulliver::run_model_check_command(&fixture("hospital-plus-telehealth.model.yaml"), &[])
            .expect("the baseline should be discovered via imports: alone");
    // hospital-baseline's 3 elements/1 relationship, plus this file's own
    // telehealth-portal element and its realises relationship.
    assert_eq!(summary.element_count, 4);
    assert_eq!(summary.relationship_count, 2);
    assert_eq!(
        summary.log,
        vec![
            "imported hospital-baseline".to_string(),
            "added telehealth-portal, realising cap-integrated-record".to_string(),
        ]
    );
}

#[test]
fn a_broken_import_path_is_reported_as_a_read_failure() {
    // Since imports: are file paths now, a nonexistent one fails the same
    // way a nonexistent --schema/--model always has: a plain "failed to
    // read", not a "was not supplied" hedge — there's no flag to suggest
    // passing, the fix is fixing the path written in the file itself.
    let path = std::env::temp_dir().join("gulliver_model_composition_test_broken_import.yaml");
    std::fs::write(
        &path,
        format!(
            "\
id: broken-import
namespace: \"https://example.org/broken-import#\"
schemas: [{:?}]
imports: [does-not-exist.yaml]
",
            format!("default:{}", fixture_str("archlang-lite.schema.yaml"))
        ),
    )
    .unwrap();

    let diagnostics = gulliver::run_model_check_command(&path, &[])
        .expect_err("an imports: entry naming a nonexistent file should fail");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("failed to read"))
    );
}

#[test]
fn transitive_model_import_chain_resolves_with_no_flags_at_all() {
    // hospital-plus-telehealth-and-monitoring imports only
    // hospital-plus-telehealth.model.yaml (a path), but its relationship targets
    // summary-service, which lives two import-hops back in
    // hospital-baseline.model.yaml — discovery walks the whole chain
    // transitively (hospital-plus-telehealth.model.yaml's own
    // `imports: [hospital-baseline.model.yaml]` gets resolved in turn), exactly
    // as a schema's transitive imports would be, needing nothing on the
    // command line beyond the one file being checked.
    let summary = gulliver::run_model_check_command(
        &fixture("hospital-plus-telehealth-and-monitoring.model.yaml"),
        &[],
    )
    .expect("a transitive chain of model imports should resolve and check cleanly");
    assert_eq!(summary.element_count, 5);
    assert_eq!(summary.relationship_count, 3);
}

#[test]
fn mutually_importing_models_do_not_hang_and_still_check() {
    // Only schema *inheritance* must be acyclic (per CLAUDE.md); a mutual
    // model import is a coherent thing to write, and discovery's seen-set
    // (keyed on canonical path) must terminate rather than loop forever.
    // Both files live in the same directory, so each resolves the other's
    // plain filename with no --model needed at all.
    let dir = std::env::temp_dir();
    let path_a = dir.join("gulliver_model_composition_test_mutual_a.yaml");
    let path_b = dir.join("gulliver_model_composition_test_mutual_b.yaml");
    // Both share one namespace: an unlabeled import must match the
    // importing model's own namespace (see `derive_import_labels`) — a
    // mutual import is otherwise unrelated to that check, so there's no
    // reason for these two to disagree.
    std::fs::write(
        &path_a,
        format!(
            "\
id: mutual-a
namespace: \"https://example.org/mutual#\"
schemas: [{:?}]
imports: [gulliver_model_composition_test_mutual_b.yaml]
",
            format!("default:{}", fixture_str("archlang-lite.schema.yaml"))
        ),
    )
    .unwrap();
    std::fs::write(
        &path_b,
        format!(
            "\
id: mutual-b
namespace: \"https://example.org/mutual#\"
schemas: [{:?}]
imports: [gulliver_model_composition_test_mutual_a.yaml]
",
            format!("default:{}", fixture_str("archlang-lite.schema.yaml"))
        ),
    )
    .unwrap();

    let summary = gulliver::run_model_check_command(&path_a, &[])
        .expect("a mutual model import should terminate and check cleanly (both are empty)");
    assert_eq!(summary.element_count, 0);
    assert_eq!(summary.relationship_count, 0);
}

#[test]
fn diamond_shaped_model_imports_do_not_double_count_the_shared_baseline() {
    // diamond-top.model.yaml imports both diamond-branch-b.model.yaml and
    // diamond-branch-c.model.yaml (by path), which both import
    // diamond-shared-baseline.model.yaml — the same shared baseline reached via
    // two different paths through the import graph, which is exactly what
    // happens whenever more than one change set builds on one stable,
    // shared baseline (the central case this whole design exists for, not
    // an edge case). Checked with no flags at all: discovery finds all
    // four files transitively. Its one element must be counted once, not
    // once per path that reaches it: discovery's seen-set (keyed on
    // canonical path) keeps a model out of the union's operand list the
    // second time it's reached, and `checks::GraphView`'s own read helpers
    // deduplicate quads across whatever graphs a view does end up
    // unioning — either one alone would prevent double-counting here.
    let summary = gulliver::run_model_check_command(&fixture("diamond-top.model.yaml"), &[])
        .expect("a diamond-shaped import graph should resolve and check cleanly");
    // top-widget + b-widget + c-widget + shared-widget — shared-widget
    // counted once despite being reached via both branches.
    assert_eq!(summary.element_count, 4);
    assert_eq!(summary.relationship_count, 1);
}

#[test]
fn a_labeled_import_reaches_the_baseline_without_sharing_its_namespace() {
    // hospital-qualified-change-set.model.yaml has its own, distinct namespace
    // from hospital-baseline.model.yaml — only reachable because `imports:
    // [baseline hospital-baseline.model.yaml]` gives it a label, letting
    // `retract:`/`target:` qualify their way in (`baseline:<id>`) instead
    // of relying on a shared namespace.
    let summary = gulliver::run_model_check_command(
        &fixture("hospital-qualified-change-set.model.yaml"),
        &[],
    )
    .expect(
        "a labeled import should let a change set reach the baseline without sharing its namespace",
    );
    // Baseline's cap-integrated-record + summary-service survive;
    // ambulance-clinician is retracted; paramedic-clinician is this
    // model's own addition.
    assert_eq!(summary.element_count, 3);
    // Baseline's serving-1 is retracted; serving-2 (crossing into the
    // baseline via the label) is this model's own addition.
    assert_eq!(summary.relationship_count, 1);
    assert_eq!(
        summary.retracted,
        vec!["baseline:ambulance-clinician", "baseline:serving-1"]
    );
}

#[test]
fn a_relationship_endpoint_qualified_with_an_unknown_import_label_is_reported() {
    let diagnostics = gulliver::run_model_check_command(
        &fixture("hospital-qualified-unknown-label.model.yaml"),
        &[],
    )
    .expect_err("an endpoint qualified with a label imports: never declares should fail to check");
    assert!(diagnostics.diagnostics.iter().any(|d| {
        d.message
            .contains("is not one of this model's import labels")
    }));
}

#[test]
fn a_retract_entry_qualified_with_an_unknown_import_label_is_reported() {
    let diagnostics = gulliver::run_model_check_command(
        &fixture("hospital-retract-unknown-label.model.yaml"),
        &[],
    )
    .expect_err("a retract entry qualified with an undeclared import label should be reported");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("ghost") && d.message.contains("does not declare"))
    );
}
