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
    viewpoint(&dir, "w", "where:\n  - {lacks: k:delivers}\n");
    let (_, warned) = ok(&dir, &["view", "@clinic", "--viewpoint", "w"]);
    assert!(warned.contains("not applied to a schema"), "{warned}");
}

// ---------------------------------------------------------------------
// `where:` (step V2): tests with no SPARQL
// ---------------------------------------------------------------------

/// A second clinic with properties and a reference: services with a `status`, a `name` and an `hours` count,
/// staff with a `name`, a service's `lead` (an element-valued property), and two relationship types.
fn practice() -> PathBuf {
    let dir = scratch();
    write_in(&dir, "gulliver.yaml", "library: [\".\"]\n");
    write_in(
        &dir,
        "clinic.schema.yaml",
        "id: clinic\nclasses:\n  - name: Staff\n    properties:\n      - {name: name, range: string}\n  - name: Service\n    properties:\n      - {name: name, range: string}\n      - {name: status, range: string}\n      - {name: hours, range: integer}\n      - {name: lead, range: Staff}\nrelationships:\n  - name: delivers\n    source: [Staff]\n    target: [Service]\n  - name: covers\n    source: [Staff]\n    target: [Service]\n",
    );
    write_in(
        &dir,
        "town.model.yaml",
        "id: town\nschemas: [default:@clinic]\nelements:\n  - id: bloods\n    type: Service\n    properties: {name: [\"Blood tests\"], status: [live], hours: [\"3\"]}\n    references: {lead: ann}\n  - id: physio\n    type: Service\n    properties: {name: [\"Physiotherapy\"], status: [planned]}\n  - id: evening\n    type: Service\n    properties: {name: [\"Evening clinic\"]}\n  - id: ann\n    type: Staff\n    properties: {name: [\"Ann Blood\"]}\n  - id: bob\n    type: Staff\nrelationships:\n  - {id: r1, type: delivers, source: ann, target: bloods}\n  - {id: r2, type: covers, source: bob, target: physio}\n",
    );
    dir
}

/// The ids a viewpoint with this `where:` draws of the practice, sorted.
fn kept(dir: &Path, rest: &str) -> Vec<String> {
    viewpoint(dir, "w", rest);
    let (drawn, warned) = ok(dir, &["view", "@town", "--viewpoint", "w"]);
    assert!(warned.is_empty(), "{warned}");
    let nodes = drawn.split("edges:").next().unwrap().to_string();
    let mut ids: Vec<String> = ["bloods", "physio", "evening", "ann", "bob"]
        .iter()
        .filter(|id| nodes.contains(&format!("#{id}")))
        .map(|id| id.to_string())
        .collect();
    ids.sort();
    ids
}

#[test]
fn where_tests_a_propertys_value() {
    let dir = practice();
    assert_eq!(
        kept(&dir, "where:\n  - {property: k:status, is: live}\n"),
        ["bloods"]
    );
    // `is_not` passes an element that does not state the property at all.
    assert_eq!(
        kept(
            &dir,
            "types: [k:Service]\nwhere:\n  - {property: k:status, is_not: live}\n"
        ),
        ["evening", "physio"]
    );
    assert_eq!(
        kept(
            &dir,
            "where:\n  - {property: k:status, one_of: [live, planned]}\n"
        ),
        ["bloods", "physio"]
    );
    assert_eq!(
        kept(
            &dir,
            "types: [k:Service]\nwhere:\n  - {property: k:status, present: false}\n"
        ),
        ["evening"]
    );
    // A value is compared as it is written: `3`, not a number.
    assert_eq!(
        kept(&dir, "where:\n  - {property: k:hours, is: 3}\n"),
        ["bloods"]
    );
    // An element-valued property can be tested for being stated.
    assert_eq!(
        kept(&dir, "where:\n  - {property: k:lead, present: true}\n"),
        ["bloods"]
    );
}

#[test]
fn where_finds_text_in_any_property_or_in_those_named() {
    let dir = practice();
    assert_eq!(kept(&dir, "where:\n  - {says: BLOOD}\n"), ["ann", "bloods"]);
    assert_eq!(
        kept(
            &dir,
            "types: [k:Service]\nwhere:\n  - {says: blood, in: [k:name]}\n"
        ),
        ["bloods"]
    );
    assert_eq!(
        kept(&dir, "where:\n  - {says: live, in: [k:name]}\n"),
        Vec::<String>::new()
    );
}

#[test]
fn where_tests_the_relationships_an_element_has_or_lacks() {
    let dir = practice();
    assert_eq!(
        kept(&dir, "where:\n  - {has: k:delivers}\n"),
        ["ann", "bloods"]
    );
    assert_eq!(
        kept(&dir, "where:\n  - {has: k:delivers, as: source}\n"),
        ["ann"]
    );
    assert_eq!(
        kept(&dir, "where:\n  - {has: k:covers, as: target}\n"),
        ["physio"]
    );
    assert_eq!(
        kept(
            &dir,
            "types: [k:Service]\nwhere:\n  - {lacks: k:delivers, as: target}\n"
        ),
        ["evening", "physio"]
    );
    // An element-valued property is a link too: who is somebody's lead, and who has one.
    assert_eq!(
        kept(&dir, "where:\n  - {has: k:lead, as: target}\n"),
        ["ann"]
    );
    assert_eq!(
        kept(&dir, "where:\n  - {has: k:lead, as: source}\n"),
        ["bloods"]
    );
}

#[test]
fn every_entry_must_hold_and_the_query_and_the_parts_add_to_them() {
    let dir = practice();
    assert_eq!(
        kept(
            &dir,
            "where:\n  - {has: k:covers, as: target}\n  - {property: k:status, is: planned}\n"
        ),
        ["physio"]
    );
    assert_eq!(
        kept(
            &dir,
            "select: \"SELECT ?e WHERE { ?e a k:Service }\"\nwhere:\n  - {says: blood}\n"
        ),
        ["bloods"]
    );
    // A second part's entries apply as well.
    write_in(
        &dir,
        "more/w.viewpoint.yaml",
        "id: w\nwhere:\n  - {property: k:status, is: live}\n",
    );
    write_in(&dir, "gulliver.yaml", "library: [\".\", more]\n");
    assert_eq!(
        kept(&dir, "where:\n  - {has: k:delivers, as: target}\n"),
        ["bloods"]
    );
    let (listed, _) = ok(&dir, &["view", "@town", "--viewpoints"]);
    assert!(listed.contains("nodes: 1"), "{listed}");
    let (summary, _) = ok(&dir, &["check", "@w"]);
    assert!(summary.contains("where: 2"), "{summary}");
}

#[test]
fn check_refuses_a_where_entry_it_cannot_read_and_names_the_file() {
    let dir = practice();
    for (entry, says) in [
        ("{property: k:colour, is: red}", "is not declared"),
        ("{property: k:status}", "needs exactly one of"),
        (
            "{property: k:status, is: live, present: true}",
            "needs exactly one of",
        ),
        ("{says: x, has: k:delivers}", "exactly one of"),
        ("{is: live}", "exactly one of"),
        ("{says: x, as: source}", "`as` goes with"),
        ("{has: k:delivers, in: [k:name]}", "`in` goes with"),
        ("{has: k:owns}", "is not declared"),
        ("{says: x, in: [k:nope]}", "is not declared"),
    ] {
        viewpoint(&dir, "bad", &format!("where:\n  - {entry}\n"));
        let problem = fails(&dir, &["check", "@bad"]);
        assert!(
            problem.contains(says) && problem.contains("bad.viewpoint.yaml"),
            "{entry}: {problem}"
        );
    }
    // A bare name needs a `default:` schema, as everywhere in a viewpoint.
    viewpoint(&dir, "bad", "where:\n  - {property: status, is: live}\n");
    assert!(fails(&dir, &["check", "@bad"]).contains("default"));
    // A word that is not one of `where:`'s, or an end that is not one, makes the file unreadable: it is refused
    // when read, as any unknown field in a viewpoint is.
    for entry in [
        "{has: k:delivers, as: leaves}",
        "{property: k:status, equals: live}",
    ] {
        viewpoint(&dir, "bad", &format!("where:\n  - {entry}\n"));
        fails(&dir, &["check", "bad.viewpoint.yaml"]);
    }
}

// ---------------------------------------------------------------------
// `around:` (step V3): what is selected, seen in its setting
// ---------------------------------------------------------------------

#[test]
fn around_draws_what_is_near_the_selection_and_marks_it_as_setting() {
    let dir = practice();
    // Only the blood tests are selected; Ann delivers them, and is one link away.
    let rest = "where:\n  - {property: k:status, is: live}\naround: 1\n";
    viewpoint(&dir, "w", rest);
    let (drawn, _) = ok(&dir, &["view", "@town", "--viewpoint", "w"]);
    let nodes = drawn.split("edges:").next().unwrap();
    assert!(
        nodes.contains("#bloods") && nodes.contains("#ann"),
        "{drawn}"
    );
    assert!(
        !nodes.contains("#physio") && !nodes.contains("#bob"),
        "{drawn}"
    );
    // Ann and the links to her are setting; the blood tests are not.
    let ann = nodes
        .split("- id:")
        .find(|node| node.contains("#ann"))
        .unwrap();
    let bloods = nodes
        .split("- id:")
        .find(|node| node.contains("#bloods"))
        .unwrap();
    assert!(ann.contains("setting: true"), "{drawn}");
    assert!(!bloods.contains("setting"), "{drawn}");
    assert!(
        drawn
            .split("edges:")
            .nth(1)
            .unwrap()
            .contains("setting: true"),
        "{drawn}"
    );

    // The counts are of what is selected, not of its setting.
    let (listed, _) = ok(&dir, &["view", "@town", "--viewpoints"]);
    assert!(
        listed.contains("nodes: 1") && listed.contains("edges: 0"),
        "{listed}"
    );
    let (summary, _) = ok(&dir, &["check", "@w"]);
    assert!(summary.contains("around: 1"), "{summary}");
}

#[test]
fn the_setting_is_dashed_in_a_picture() {
    let dir = practice();
    viewpoint(
        &dir,
        "w",
        "where:\n  - {property: k:status, is: live}\naround: 1\n",
    );
    let (dot, _) = ok(
        &dir,
        &["view", "@town", "--viewpoint", "w", "--format", "dot"],
    );
    let ann = dot.lines().find(|line| line.contains("#ann\" [")).unwrap();
    let bloods = dot
        .lines()
        .find(|line| line.contains("#bloods\" ["))
        .unwrap();
    assert!(
        ann.contains("style=dashed") && !bloods.contains("dashed"),
        "{dot}"
    );
    let (mermaid, _) = ok(
        &dir,
        &["view", "@town", "--viewpoint", "w", "--format", "mermaid"],
    );
    assert!(
        mermaid.contains("-.->") && mermaid.contains("classDef setting"),
        "{mermaid}"
    );
    // Without `around:` nothing is marked.
    viewpoint(&dir, "w", "types: [k:Staff, k:Service]\n");
    let (mermaid, _) = ok(
        &dir,
        &["view", "@town", "--viewpoint", "w", "--format", "mermaid"],
    );
    assert!(
        !mermaid.contains("-.->") && !mermaid.contains("setting"),
        "{mermaid}"
    );
}

#[test]
fn around_follows_only_the_links_the_viewpoint_draws_and_the_calls_flags_still_narrow() {
    let dir = practice();
    // Physiotherapy is reached by `covers`, which this viewpoint does not draw: Bob is not its setting.
    let rest = "types: [k:Service]\nrelationships: [k:delivers]\naround: 1\n";
    assert_eq!(kept(&dir, rest), ["ann", "bloods", "evening", "physio"]);
    // Two links from the blood tests reaches nothing further here; one link with every relationship
    // reaches both members of staff.
    assert_eq!(
        kept(&dir, "types: [k:Service]\naround: 2\n"),
        ["ann", "bloods", "bob", "evening", "physio"]
    );
    // `--type` on the call narrows the setting as well as the selection.
    viewpoint(&dir, "w", "types: [k:Service]\naround: 1\n");
    let (drawn, _) = ok(
        &dir,
        &["view", "@town", "--viewpoint", "w", "--type", "Service"],
    );
    assert!(
        !drawn.contains("#ann") && drawn.contains("#bloods"),
        "{drawn}"
    );
}
