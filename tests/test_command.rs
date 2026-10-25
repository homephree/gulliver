//! Integration tests for `gulliver test` (`docs/test.md`, `dev_log/PHASE-11.md`): test files that
//! name no target, run against whichever model or schema the command line gives.

mod common;
use common::{fx, scratch, write_in};
use gulliver::testing::{TestFormat, TestOptions, run_test_command};
use std::path::Path;

/// Runs `yaml` (written as `suite.test.yaml`) against `target`. Returns the report and whether the run passed.
fn run_with(
    target: &str,
    yaml: &str,
    adjust: impl FnOnce(&mut TestOptions),
) -> Result<(String, bool), String> {
    let dir = scratch();
    let file = write_in(&dir, "suite.test.yaml", yaml);
    let mut options = TestOptions {
        library: fx(),
        tests: vec![file.to_string_lossy().into_owned()],
        format: TestFormat::Text,
        ..TestOptions::default()
    };
    adjust(&mut options);
    run_test_command(Path::new(target), &options).map_err(|d| {
        d.diagnostics
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn run(target: &str, yaml: &str) -> (String, bool) {
    run_with(target, yaml, |_| {}).unwrap_or_else(|e| panic!("{e}"))
}

const CAPABILITY: &str = "SELECT ?name WHERE { ?c a default:Capability ; default:name ?name }";

#[test]
fn a_query_whose_rows_match_passes_and_the_run_is_ok() {
    let (out, ok) = run(
        "@hospital-baseline",
        &format!(
            "tests:\n  - id: cap\n    query: \"{CAPABILITY}\"\n    expect: {{rows: [Integrated longitudinal care record]}}\n"
        ),
    );
    assert!(ok, "{out}");
    assert!(out.contains("PASS   cap"), "{out}");
    assert!(out.contains("1 passed"), "{out}");
}

#[test]
fn rows_may_be_bare_values_lists_or_maps_and_a_map_compares_only_the_named_columns() {
    let q = "SELECT ?name ?c WHERE { ?c a default:Capability ; default:name ?name }";
    let (out, ok) = run(
        "@hospital-baseline",
        &format!(
            "tests:
  - id: by-list
    query: \"{q}\"
    expect: {{rows: [[Integrated longitudinal care record, \":cap-integrated-record\"]]}}
  - id: by-map-one-column
    query: \"{q}\"
    expect: {{rows: [{{name: Integrated longitudinal care record}}]}}
  - id: by-full-iri
    query: \"{q}\"
    expect: {{rows: [{{c: \"https://example.org/hospital#cap-integrated-record\"}}]}}
"
        ),
    );
    assert!(ok, "{out}");
    assert!(out.contains("3 passed"), "{out}");
}

#[test]
fn a_bare_value_or_a_wrong_width_list_is_an_error_not_a_pass() {
    let q = "SELECT ?name ?c WHERE { ?c a default:Capability ; default:name ?name }";
    let (out, ok) = run(
        "@hospital-baseline",
        &format!(
            "tests:
  - id: bare-on-two-columns
    query: \"{q}\"
    expect: {{rows: [x]}}
  - id: short-list
    query: \"{q}\"
    expect: {{rows: [[x]]}}
  - id: unknown-variable
    query: \"{q}\"
    expect: {{rows: [{{nope: x}}]}}
"
        ),
    );
    assert!(!ok, "{out}");
    assert!(out.contains("3 errors"), "{out}");
    assert!(out.contains("bare value"), "{out}");
    assert!(out.contains("names ?nope"), "{out}");
}

#[test]
fn a_failure_says_what_is_missing_and_what_is_unexpected_and_the_run_is_not_ok() {
    let (out, ok) = run(
        "@hospital-baseline",
        &format!(
            "tests:\n  - id: wrong\n    query: \"{CAPABILITY}\"\n    expect: {{rows: [Something else]}}\n"
        ),
    );
    assert!(!ok, "{out}");
    assert!(out.contains("FAIL   wrong"), "{out}");
    assert!(out.contains("missing 1: [Something else]"), "{out}");
    assert!(
        out.contains("unexpected 1: [Integrated longitudinal care record]"),
        "{out}"
    );
}

#[test]
fn rows_are_a_set_unless_ordered_and_duplicates_count() {
    let q = "SELECT ?n WHERE { VALUES ?n { \\\"b\\\" \\\"a\\\" \\\"a\\\" } }";
    let (out, ok) = run(
        "@hospital-baseline",
        &format!(
            "tests:
  - id: any-order
    query: \"{q}\"
    expect: {{rows: [a, a, b]}}
  - id: ordered-fails
    query: \"{q}\"
    expect: {{rows: [a, a, b], ordered: true}}
  - id: ordered-passes
    query: \"{q}\"
    expect: {{rows: [b, a, a], ordered: true}}
  - id: duplicates-count
    query: \"{q}\"
    expect: {{rows: [a, b]}}
"
        ),
    );
    assert!(!ok, "{out}");
    assert!(out.contains("PASS   any-order"), "{out}");
    assert!(out.contains("FAIL   ordered-fails"), "{out}");
    assert!(out.contains("PASS   ordered-passes"), "{out}");
    assert!(out.contains("FAIL   duplicates-count"), "{out}");
}

#[test]
fn count_empty_and_ask_expectations() {
    let (out, ok) = run(
        "@hospital-baseline",
        "tests:
  - id: count
    query: \"SELECT ?c WHERE { ?c a default:Capability }\"
    expect: {count: 1}
  - id: empty
    query: \"SELECT ?c WHERE { ?c a default:Risk }\"
    expect: {empty: true}
  - id: ask-true
    query: \"ASK { ?c a default:Capability }\"
    expect: {ask: true}
  - id: ask-false
    query: \"ASK { ?c a default:BusinessActor . ?c default:name ?n }\"
    expect: {ask: false}
",
    );
    assert!(ok, "{out}");
    assert!(out.contains("4 passed"), "{out}");
}

#[test]
fn an_ask_expecting_rows_or_a_select_expecting_an_ask_fails() {
    let (out, ok) = run(
        "@hospital-baseline",
        "tests:
  - id: ask-as-rows
    query: \"ASK { ?c a default:Capability }\"
    expect: {count: 1}
  - id: select-as-ask
    query: \"SELECT ?c WHERE { ?c a default:Capability }\"
    expect: {ask: true}
",
    );
    assert!(!ok, "{out}");
    assert!(out.contains("2 failed"), "{out}");
}

#[test]
fn a_query_that_does_not_parse_is_an_error() {
    let (out, ok) = run(
        "@hospital-baseline",
        "tests:\n  - id: bad\n    query: \"SELEC nothing\"\n    expect: {count: 1}\n",
    );
    assert!(!ok, "{out}");
    assert!(out.contains("ERROR  bad"), "{out}");
    assert!(out.contains("does not parse"), "{out}");
}

#[test]
fn skip_is_not_run_and_does_not_fail_the_run() {
    let (out, ok) = run(
        "@hospital-baseline",
        "tests:\n  - id: later\n    skip: needs a model with deployments\n",
    );
    assert!(ok, "{out}");
    assert!(
        out.contains("SKIP   later — needs a model with deployments"),
        "{out}"
    );
}

#[test]
fn an_expected_failure_is_recorded_not_reported_but_an_unexpected_pass_fails_the_run() {
    let (out, ok) = run(
        "@hospital-baseline",
        "tests:
  - id: cannot-say
    query: \"SELECT ?c WHERE { ?c a default:Risk }\"
    expect: {count: 1}
    xfail: this language has no way to say risk
",
    );
    assert!(ok, "{out}");
    assert!(
        out.contains("XFAIL  cannot-say — this language has no way to say risk"),
        "{out}"
    );

    let (out, ok) = run(
        "@hospital-baseline",
        "tests:
  - id: stale-belief
    query: \"ASK { ?c a default:Capability }\"
    expect: {ask: true}
    xfail: capabilities are not expressible
",
    );
    assert!(!ok, "{out}");
    assert!(out.contains("XPASS  stale-belief"), "{out}");
    assert!(out.contains("1 unexpected passes"), "{out}");
}

#[test]
fn an_expected_failure_covers_an_error_too() {
    let (out, ok) = run(
        "@hospital-baseline",
        "tests:\n  - id: unrunnable\n    query: \"SELEC\"\n    expect: {count: 1}\n    xfail: cannot even be phrased\n",
    );
    assert!(ok, "{out}");
    assert!(out.contains("XFAIL  unrunnable"), "{out}");
}

#[test]
fn the_same_test_file_runs_against_different_models_and_gets_different_verdicts() {
    let yaml = "tests:\n  - id: has-capability\n    query: \"ASK { ?c a default:Capability }\"\n    expect: {ask: true}\n";
    let (out, ok) = run("@hospital-baseline", yaml);
    assert!(ok, "{out}");
    // hospital-broken names the same schema but declares a capability with no name; a model
    // with no capability at all would fail. A model on another vocabulary has no `default:Capability`.
    let (out, ok) = run("@epr-fhir-exchange", yaml);
    assert!(
        !ok,
        "a model on another vocabulary should not satisfy the test: {out}"
    );
    assert!(out.contains("FAIL   has-capability"), "{out}");
}

#[test]
fn a_schema_can_be_the_target() {
    let (out, ok) = run(
        "@archlang-lite",
        "tests:
  - id: declares-capability
    query: \"ASK { default:Capability a rdfs:Class }\"
    expect: {ask: true}
  - id: declares-no-risk
    query: \"ASK { default:Risk a rdfs:Class }\"
    expect: {ask: false}
  - id: schema-is-sound
    check: true
    expect: {accepted: true}
",
    );
    assert!(ok, "{out}");
    assert!(out.contains("3 passed"), "{out}");
}

#[test]
fn check_expects_accepted_or_rejected_with_a_message() {
    let (out, ok) = run(
        "@hospital-baseline",
        "tests:
  - id: sound
    check: true
    expect: {accepted: true}
  - id: wrongly-expects-rejection
    check: true
    expect: {accepted: false}
",
    );
    assert!(!ok, "{out}");
    assert!(out.contains("PASS   sound"), "{out}");
    assert!(out.contains("FAIL   wrongly-expects-rejection"), "{out}");
    assert!(out.contains("was accepted"), "{out}");

    let (out, ok) = run(
        "@hospital-broken",
        "tests:
  - id: rejected
    check: true
    expect: {accepted: false}
  - id: rejected-for-the-right-reason
    check: true
    expect: {accepted: false, message: name}
  - id: rejected-for-another-reason
    check: true
    expect: {accepted: false, message: zebra}
  - id: wrongly-expects-acceptance
    check: true
    expect: {accepted: true}
",
    );
    assert!(!ok, "{out}");
    assert!(out.contains("PASS   rejected\n"), "{out}");
    assert!(
        out.contains("PASS   rejected-for-the-right-reason"),
        "{out}"
    );
    assert!(out.contains("FAIL   rejected-for-another-reason"), "{out}");
    assert!(out.contains("no diagnostic contains \"zebra\""), "{out}");
    assert!(out.contains("FAIL   wrongly-expects-acceptance"), "{out}");
}

#[test]
fn tags_select_tests() {
    let yaml = "tests:
  - id: one
    tags: [a]
    query: \"ASK { ?c a default:Capability }\"
    expect: {ask: true}
  - id: two
    tags: [b]
    query: \"ASK { ?c a default:Capability }\"
    expect: {ask: true}
  - id: untagged
    query: \"ASK { ?c a default:Capability }\"
    expect: {ask: true}
";
    let (out, _) = run_with("@hospital-baseline", yaml, |o| o.tags = vec!["b".into()]).unwrap();
    assert!(out.contains("PASS   two"), "{out}");
    assert!(!out.contains("one"), "{out}");
    assert!(!out.contains("untagged"), "{out}");
    assert!(out.contains("1 tests"), "{out}");
}

#[test]
fn yaml_is_the_default_report_and_names_covers_and_reasons() {
    let (out, ok) = run_with(
        "@hospital-baseline",
        "id: suite-one
about: problems/epr
tests:
  - id: cap
    covers: [need-capability, question-1]
    query: \"ASK { ?c a default:Capability }\"
    expect: {ask: true}
",
        |o| o.format = TestFormat::Yaml,
    )
    .unwrap();
    assert!(ok, "{out}");
    assert!(out.contains("ok: true"), "{out}");
    assert!(out.contains("id: suite-one"), "{out}");
    assert!(out.contains("about: problems/epr"), "{out}");
    assert!(out.contains("outcome: pass"), "{out}");
    assert!(out.contains("- need-capability"), "{out}");
}

#[test]
fn junit_marks_failures_errors_and_skips() {
    let (out, ok) = run_with(
        "@hospital-baseline",
        "tests:
  - id: good
    query: \"ASK { ?c a default:Capability }\"
    expect: {ask: true}
  - id: bad
    query: \"ASK { ?c a default:Capability }\"
    expect: {ask: false}
  - id: broken
    query: \"SELEC\"
    expect: {count: 1}
  - id: parked
    skip: \"later & elsewhere\"
",
        |o| o.format = TestFormat::Junit,
    )
    .unwrap();
    assert!(!ok);
    assert!(out.starts_with("<?xml"), "{out}");
    assert!(
        out.contains("tests=\"4\" failures=\"1\" errors=\"1\" skipped=\"1\""),
        "{out}"
    );
    assert!(out.contains("<failure message="), "{out}");
    assert!(out.contains("<error message="), "{out}");
    assert!(
        out.contains("<skipped message=\"later &amp; elsewhere\"/>"),
        "{out}"
    );
}

#[test]
fn a_directory_and_a_glob_name_their_test_files_and_several_files_run_in_order() {
    let dir = scratch();
    for name in ["b.test.yaml", "a.test.yaml"] {
        write_in(
            &dir,
            name,
            &format!(
                "id: {name}\ntests:\n  - id: t\n    query: \"ASK {{ ?c a default:Capability }}\"\n    expect: {{ask: true}}\n"
            ),
        );
    }
    write_in(&dir, "ignored.yaml", "not: a test file");
    let (out, ok) = run_with("@hospital-baseline", "tests: []\n", |o| {
        o.tests = vec![dir.to_string_lossy().into_owned()];
    })
    .unwrap();
    assert!(ok, "{out}");
    assert!(
        out.find("a.test.yaml").unwrap() < out.find("b.test.yaml").unwrap(),
        "{out}"
    );
    assert!(out.contains("2 tests"), "{out}");

    let (out, _) = run_with("@hospital-baseline", "tests: []\n", |o| {
        o.tests = vec![format!("{}/*.test.yaml", dir.display())];
    })
    .unwrap();
    assert!(out.contains("2 tests"), "{out}");
}

#[test]
fn a_badly_written_test_file_is_refused_before_anything_runs_and_says_everything_wrong() {
    let err = run_with(
        "@hospital-baseline",
        "tests:
  - id: two-expectations
    query: \"ASK { ?c a default:Capability }\"
    expect: {ask: true, count: 1}
  - id: no-action
    expect: {ask: true}
  - id: both-actions
    query: \"ASK { ?c a default:Capability }\"
    check: true
    expect: {ask: true}
  - id: no-expect
    query: \"ASK { ?c a default:Capability }\"
  - id: dup
    skip: x
  - id: dup
    skip: y
  - id: query-expects-accepted
    query: \"ASK { ?c a default:Capability }\"
    expect: {accepted: true}
  - id: skip-and-xfail
    skip: x
    xfail: y
",
        |_| {},
    )
    .expect_err("should be refused");
    for fragment in [
        "exactly one of rows, count, empty, ask, accepted",
        "has neither `query` nor `check`",
        "has both `query` and `check`",
        "has no `expect`",
        "is used twice",
        "cannot expect `accepted`",
        "is both `skip` and `xfail`",
    ] {
        assert!(err.contains(fragment), "missing {fragment:?} in:\n{err}");
    }
}

#[test]
fn an_unknown_field_in_a_test_file_is_an_error() {
    let err = run_with(
        "@hospital-baseline",
        "tests:\n  - id: typo\n    quary: \"ASK { ?c a default:Capability }\"\n    expect: {ask: true}\n",
        |_| {},
    )
    .expect_err("should be refused");
    assert!(err.contains("quary"), "{err}");
}

#[test]
fn no_tests_missing_files_and_unmatched_globs_are_refused() {
    let err = run_with("@hospital-baseline", "tests: []\n", |o| o.tests.clear()).unwrap_err();
    assert!(err.contains("no tests"), "{err}");
    let err = run_with("@hospital-baseline", "tests: []\n", |o| {
        o.tests = vec!["nope.test.yaml".into()]
    })
    .unwrap_err();
    assert!(err.contains("no test file or directory"), "{err}");
    let err = run_with("@hospital-baseline", "tests: []\n", |o| {
        o.tests = vec!["/nonexistent-dir-xyz/*.test.yaml".into()]
    })
    .unwrap_err();
    assert!(err.contains("matches no test files"), "{err}");
}

#[test]
fn a_target_that_does_not_exist_is_refused() {
    let err = run_with("@no-such-model", "tests: []\n", |_| {}).unwrap_err();
    assert!(!err.is_empty());
}
