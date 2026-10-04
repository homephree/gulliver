//! Integration tests for retraction (Roadmap item 6 / `dev_log/PHASE-5.md`'s
//! "change set" design): a model's `retract:` list expands, once its
//! import closure is loaded, to every triple currently asserted with that
//! id's subject — excluded from the view before `check_model` ever runs.
//! `hospital-baseline.model.yaml` is the shared base fixture (also used by
//! `tests/model_composition_command.rs`), retracted from by the fixtures
//! here.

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
fn retracting_an_element_and_its_relationship_then_replacing_them_checks_cleanly() {
    let summary = gulliver::run_model_check_command(
        &fixture("hospital-minus-clinician.model.yaml"),
        &[fixture_str("archlang-lite.schema.yaml")])
    .expect("a change set retracting a stale element/relationship and adding replacements should check cleanly");

    // Baseline's cap-integrated-record + summary-service survive; its
    // ambulance-clinician is retracted; paramedic-clinician is this
    // model's own addition — three elements total.
    assert_eq!(summary.element_count, 3);
    // Baseline's serving-1 is retracted; serving-2 is this model's own
    // addition — one relationship total.
    assert_eq!(summary.relationship_count, 1);
    assert_eq!(summary.retracted, vec!["ambulance-clinician", "serving-1"]);
}

#[test]
fn retracting_an_element_without_its_relationship_reports_the_dangling_endpoint() {
    // dev_log/PHASE-5.md: "retraction cascades are reported, not automatic" — the
    // relationship that still targets the retracted element must surface
    // as an ordinary check_model diagnostic.
    let diagnostics = gulliver::run_model_check_command(
        &fixture("hospital-minus-clinician-dangling.model.yaml"),
        &[fixture_str("archlang-lite.schema.yaml")],
    )
    .expect_err("a relationship dangling from a retracted endpoint should fail to check");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("does not declare") && d.message.contains("retracted"))
    );
}

#[test]
fn retract_entry_matching_nothing_in_the_closure_is_reported() {
    let diagnostics = gulliver::run_model_check_command(
        &fixture("hospital-retract-nothing-matching.model.yaml"),
        &[fixture_str("archlang-lite.schema.yaml")],
    )
    .expect_err("a retract id with no matching triples should be reported, not silently ignored");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("does-not-exist") && d.message.contains("matches nothing"))
    );
}

#[test]
fn a_model_with_no_retract_list_has_an_empty_retracted_summary() {
    let summary = gulliver::run_model_check_command(
        &fixture("hospital-baseline.model.yaml"),
        &[fixture_str("archlang-lite.schema.yaml")],
    )
    .expect("the plain baseline should still check cleanly, unaffected by retraction support");
    assert!(summary.retracted.is_empty());
}
