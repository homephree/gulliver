//! Integration tests for Phase 5's first piece: a model's `imports:`
//! composing another *model's* data, not just checking a schema's
//! presence. See `PHASE-5.md` and `docs/yaml-model.md`.
//!
//! `hospital-baseline.yaml` <- `hospital-plus-telehealth.yaml` <-
//! `hospital-plus-telehealth-and-monitoring.yaml` is the fixture chain:
//! each imports the one before it and adds one element realising something
//! declared further back, proving composition is transitive.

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
fn composing_a_change_set_with_its_baseline_checks_cleanly() {
    let summary = gulliver::run_model_check_command(
        &fixture("hospital-plus-telehealth.yaml"),
        &[fixture_str("archimate-lite.schema.yaml")],
        &[fixture_str("hospital-baseline.yaml")],
        &[],
    )
    .expect("a change set plus the baseline it imports should check cleanly");
    assert_eq!(summary.model_id, "hospital-plus-telehealth");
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
fn change_set_without_its_baseline_supplied_is_reported() {
    let diagnostics = gulliver::run_model_check_command(
        &fixture("hospital-plus-telehealth.yaml"),
        &[fixture_str("archimate-lite.schema.yaml")],
        &[],
        &[],
    )
    .expect_err("a change set whose imported model wasn't supplied should fail");
    assert!(diagnostics.diagnostics.iter().any(|d| {
        d.message.contains("hospital-baseline") && d.message.contains("was not supplied")
    }));
}

#[test]
fn transitive_model_import_chain_resolves() {
    // hospital-plus-telehealth-and-monitoring imports only
    // hospital-plus-telehealth, but its relationship targets
    // summary-service, which lives two import-hops back in
    // hospital-baseline — both must be supplied for the closure to
    // resolve, exactly as a schema's transitive imports must be.
    let summary = gulliver::run_model_check_command(
        &fixture("hospital-plus-telehealth-and-monitoring.yaml"),
        &[fixture_str("archimate-lite.schema.yaml")],
        &[
            fixture_str("hospital-plus-telehealth.yaml"),
            fixture_str("hospital-baseline.yaml"),
        ],
        &[],
    )
    .expect("a transitive chain of model imports should resolve and check cleanly");
    assert_eq!(summary.element_count, 5);
    assert_eq!(summary.relationship_count, 3);
}

#[test]
fn missing_the_middle_of_a_transitive_import_chain_is_reported() {
    // Supplying only the root's direct import's baseline (skipping the
    // middle model) leaves hospital-plus-telehealth itself unresolved.
    let diagnostics = gulliver::run_model_check_command(
        &fixture("hospital-plus-telehealth-and-monitoring.yaml"),
        &[fixture_str("archimate-lite.schema.yaml")],
        &[fixture_str("hospital-baseline.yaml")],
        &[],
    )
    .expect_err("a missing intermediate model import should be reported");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("hospital-plus-telehealth"))
    );
}

#[test]
fn model_order_on_the_command_line_does_not_matter() {
    let summary = gulliver::run_model_check_command(
        &fixture("hospital-plus-telehealth-and-monitoring.yaml"),
        &[fixture_str("archimate-lite.schema.yaml")],
        &[
            fixture_str("hospital-baseline.yaml"),
            fixture_str("hospital-plus-telehealth.yaml"),
        ],
        &[],
    )
    .expect("model composition should not depend on --model order");
    assert_eq!(summary.element_count, 5);
    assert_eq!(summary.relationship_count, 3);
}

#[test]
fn mutually_importing_models_do_not_hang_and_still_check() {
    // Only schema *inheritance* must be acyclic (per CLAUDE.md); a mutual
    // model import is a coherent thing to write, and the closure walk's
    // seen-set must terminate rather than loop forever.
    let dir = std::env::temp_dir();
    let path_a = dir.join("gulliver_model_composition_test_mutual_a.yaml");
    let path_b = dir.join("gulliver_model_composition_test_mutual_b.yaml");
    std::fs::write(
        &path_a,
        concat!(
            "id: mutual-a\n",
            "namespace: \"https://example.org/mutual-a#\"\n",
            "prefixes:\n",
            "  arch: \"https://gulliver.dev/schema/archimate-lite#\"\n",
            "default: arch\n",
            "imports: [mutual-b]\n",
        ),
    )
    .unwrap();
    std::fs::write(
        &path_b,
        concat!(
            "id: mutual-b\n",
            "namespace: \"https://example.org/mutual-b#\"\n",
            "prefixes:\n",
            "  arch: \"https://gulliver.dev/schema/archimate-lite#\"\n",
            "default: arch\n",
            "imports: [mutual-a]\n",
        ),
    )
    .unwrap();

    let summary = gulliver::run_model_check_command(
        &path_a,
        &[fixture_str("archimate-lite.schema.yaml")],
        &[path_b.to_str().unwrap().to_string()],
        &[],
    )
    .expect("a mutual model import should terminate and check cleanly (both are empty)");
    assert_eq!(summary.element_count, 0);
    assert_eq!(summary.relationship_count, 0);
}

#[test]
fn an_unreferenced_model_supplied_via_flag_is_simply_unused() {
    // hospital-baseline.yaml doesn't import telehealth — supplying it via
    // --model anyway should have no effect, mirroring an unreferenced
    // --schema today.
    let summary = gulliver::run_model_check_command(
        &fixture("hospital-baseline.yaml"),
        &[fixture_str("archimate-lite.schema.yaml")],
        &[fixture_str("hospital-plus-telehealth.yaml")],
        &[],
    )
    .expect("an unreferenced --model should simply be unused");
    assert_eq!(summary.element_count, 3);
    assert_eq!(summary.relationship_count, 1);
}

#[test]
fn diamond_shaped_model_imports_do_not_double_count_the_shared_baseline() {
    // diamond-top imports both diamond-branch-b and diamond-branch-c, which
    // both import diamond-shared-baseline — the same shared baseline
    // reached via two different paths through the import graph, which is
    // exactly what happens whenever more than one change set builds on one
    // stable, shared baseline (the central case this whole design exists
    // for, not an edge case). Its one element must be counted once, not
    // once per path that reaches it: `model_closure`'s seen-set keeps a
    // model id out of the union's operand list the second time it's
    // reached, and `checks::GraphView`'s own read helpers deduplicate
    // quads across whatever graphs a view does end up unioning — either
    // one alone would prevent double-counting here.
    let summary = gulliver::run_model_check_command(
        &fixture("diamond-top.yaml"),
        &[fixture_str("archimate-lite.schema.yaml")],
        &[
            fixture_str("diamond-branch-b.yaml"),
            fixture_str("diamond-branch-c.yaml"),
            fixture_str("diamond-shared-baseline.yaml"),
        ],
        &[],
    )
    .expect("a diamond-shaped import graph should resolve and check cleanly");
    // top-widget + b-widget + c-widget + shared-widget — shared-widget
    // counted once despite being reached via both branches.
    assert_eq!(summary.element_count, 4);
    assert_eq!(summary.relationship_count, 1);
}
