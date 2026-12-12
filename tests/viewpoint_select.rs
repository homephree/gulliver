//! A viewpoint's `select:` (`dev_log/ViewpointSelection.md`, step V1): a SPARQL SELECT kept in the viewpoint,
//! written with the viewpoint's own labels. Run through the binary, in a project directory, because warnings
//! are printed and not returned.

mod common;
use common::{scratch, write_in};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A clinic: three services, one of which nobody delivers. The model calls the schema `default:`; the
/// viewpoints below call it `k:`, to show that a viewpoint's query uses the viewpoint's labels.
fn clinic() -> PathBuf {
    let dir = scratch();
    write_in(&dir, "gulliver.yaml", "library: [\".\"]\n");
    write_in(
        &dir,
        "clinic.schema.yaml",
        "id: clinic\nclasses:\n  - name: Service\n  - name: Staff\nrelationships:\n  - name: delivers\n    source: [Staff]\n    target: [Service]\n",
    );
    write_in(
        &dir,
        "town.model.yaml",
        "id: town\nschemas: [default:@clinic]\nelements:\n  - {id: bloods, type: Service}\n  - {id: physio, type: Service}\n  - {id: evening, type: Service}\n  - {id: ann, type: Staff}\nrelationships:\n  - {id: r1, type: delivers, source: ann, target: bloods}\n  - {id: r2, type: delivers, source: ann, target: physio}\n",
    );
    viewpoint(
        &dir,
        "unstaffed",
        "types: [k:Service]\nselect: |\n  SELECT ?e WHERE {\n    ?e a k:Service .\n    FILTER NOT EXISTS { ?r a k:delivers ; gul:target ?e }\n  }\n",
    );
    dir
}

fn viewpoint(dir: &Path, id: &str, rest: &str) {
    write_in(
        dir,
        &format!("{id}.viewpoint.yaml"),
        &format!("id: {id}\nschemas: [k:@clinic]\n{rest}"),
    );
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gulliver"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("gulliver runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn ok(dir: &Path, args: &[&str]) -> (String, String) {
    let out = run(dir, args);
    assert!(
        out.status.success(),
        "{args:?}: {}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    (text(&out.stdout), text(&out.stderr))
}

fn fails(dir: &Path, args: &[&str]) -> String {
    let out = run(dir, args);
    assert!(!out.status.success(), "{args:?} should fail");
    format!("{}{}", text(&out.stdout), text(&out.stderr))
}

#[test]
fn a_viewpoints_query_narrows_the_elements_and_uses_the_viewpoints_own_labels() {
    let dir = clinic();
    let (drawn, warned) = ok(&dir, &["view", "@town", "--viewpoint", "unstaffed"]);
    assert!(drawn.contains("#evening"), "{drawn}");
    assert!(
        !drawn.contains("#bloods") && !drawn.contains("#physio"),
        "{drawn}"
    );
    assert!(!drawn.contains("#ann"), "{drawn}");
    assert!(warned.is_empty(), "nothing to warn of: {warned}");
}

#[test]
fn the_query_and_the_kinds_must_both_hold_and_the_calls_flags_still_narrow() {
    let dir = clinic();
    // The query keeps everything; `types` keeps staff only.
    viewpoint(
        &dir,
        "staff",
        "types: [k:Staff]\nselect: \"SELECT ?e WHERE { ?e a ?c }\"\n",
    );
    let (drawn, _) = ok(&dir, &["view", "@town", "--viewpoint", "staff"]);
    assert!(
        drawn.contains("#ann") && !drawn.contains("#bloods"),
        "{drawn}"
    );
    // A query with no `types` keeps what it binds; `--type` on the call narrows it.
    viewpoint(&dir, "all", "select: \"SELECT ?e WHERE { ?e a ?c }\"\n");
    let (drawn, _) = ok(
        &dir,
        &["view", "@town", "--viewpoint", "all", "--type", "Staff"],
    );
    assert!(
        drawn.contains("#ann") && !drawn.contains("#bloods"),
        "{drawn}"
    );
}

#[test]
fn viewpoints_lists_the_counts_with_the_query_applied() {
    let dir = clinic();
    let (listed, _) = ok(&dir, &["view", "@town", "--viewpoints"]);
    assert!(listed.contains("id: unstaffed"), "{listed}");
    assert!(listed.contains("nodes: 1"), "{listed}");
}

#[test]
fn query_with_a_viewpoint_gives_the_rows_of_its_query() {
    let dir = clinic();
    let (rows, _) = ok(&dir, &["query", "@town", "--viewpoint", "unstaffed"]);
    assert!(
        rows.contains("count: 1") && rows.contains("#evening"),
        "{rows}"
    );

    viewpoint(&dir, "kinds", "types: [k:Service]\n");
    let problem = fails(&dir, &["query", "@town", "--viewpoint", "kinds"]);
    assert!(problem.contains("has no `select:` query"), "{problem}");
    let problem = fails(
        &dir,
        &[
            "query",
            "@town",
            "--viewpoint",
            "unstaffed",
            "--sparql",
            "ASK {}",
        ],
    );
    assert!(problem.contains("one of them"), "{problem}");
}

#[test]
fn the_query_may_be_kept_in_a_file_beside_the_viewpoint() {
    let dir = clinic();
    write_in(
        &dir,
        "queries/staffed.rq",
        "SELECT ?e WHERE { ?r a k:delivers ; gul:target ?e }\n",
    );
    viewpoint(&dir, "staffed", "select_file: queries/staffed.rq\n");
    let (drawn, _) = ok(&dir, &["view", "@town", "--viewpoint", "staffed"]);
    assert!(
        drawn.contains("#bloods") && drawn.contains("#physio"),
        "{drawn}"
    );
    assert!(!drawn.contains("#evening"), "{drawn}");

    viewpoint(&dir, "gone", "select_file: queries/nope.rq\n");
    let problem = fails(&dir, &["check", "@gone"]);
    assert!(
        problem.contains("could not read `select_file:`"),
        "{problem}"
    );
    viewpoint(
        &dir,
        "both",
        "select: \"SELECT ?e WHERE { ?e a ?c }\"\nselect_file: queries/staffed.rq\n",
    );
    let problem = fails(&dir, &["check", "@both"]);
    assert!(problem.contains("not both"), "{problem}");
}

#[test]
fn check_refuses_a_query_that_cannot_be_used_and_names_the_file() {
    let dir = clinic();
    for (select, says) in [
        ("SELECT ?e WHERE { ?e a k:Service", "select:"),
        ("ASK { ?e a k:Service }", "needs a SELECT"),
        ("SELECT ?e WHERE { ?e a default:Service }", "default"),
        (
            "CONSTRUCT { ?e a k:Service } WHERE { ?e a k:Service }",
            "SELECT",
        ),
    ] {
        viewpoint(&dir, "bad", &format!("select: \"{select}\"\n"));
        let problem = fails(&dir, &["check", "@bad"]);
        assert!(
            problem.contains(says) && problem.contains("bad.viewpoint.yaml"),
            "{select}: {problem}"
        );
    }
}

#[test]
fn a_name_the_schemas_do_not_have_is_a_warning_when_checked_and_when_drawn() {
    let dir = clinic();
    viewpoint(
        &dir,
        "typo",
        "select: \"SELECT ?e WHERE { ?e a k:Servise }\"\n",
    );
    let (summary, warned) = ok(&dir, &["check", "@typo"]);
    assert!(summary.contains("select: true"), "{summary}");
    assert!(warned.contains("k:Servise"), "{warned}");
    let (drawn, warned) = ok(&dir, &["view", "@town", "--viewpoint", "typo"]);
    assert!(warned.contains("k:Servise"), "{warned}");
    assert!(
        !drawn.contains("#bloods"),
        "an empty view, not a failure: {drawn}"
    );
}

#[test]
fn two_parts_cannot_both_state_a_query() {
    let dir = clinic();
    write_in(
        &dir,
        "more/unstaffed.viewpoint.yaml",
        "id: unstaffed\nselect: \"SELECT ?e WHERE { ?e a k:Staff }\"\n",
    );
    write_in(&dir, "gulliver.yaml", "library: [\".\", more]\n");
    let problem = fails(&dir, &["view", "@town", "--viewpoint", "unstaffed"]);
    assert!(problem.contains("in two of its parts"), "{problem}");
}

#[test]
fn on_a_schema_the_query_is_not_applied_and_the_view_says_so() {
    let dir = clinic();
    let (drawn, warned) = ok(&dir, &["view", "@clinic", "--viewpoint", "unstaffed"]);
    assert!(drawn.contains("Service"), "{drawn}");
    assert!(warned.contains("not applied to a schema"), "{warned}");
}
