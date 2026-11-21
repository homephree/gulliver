//! `type`, `properties` and `references` accept one value or a list: `type: A` / `type: [A, B]`, `name: Ann` / `name: [Ann]`.

mod common;
use common::{scratch, write_in};
use std::path::Path;
use std::process::{Command, Output};

const SCHEMA: &str = "id: two
namespace: \"https://example.org/two#\"
classes:
  - {name: Objective, properties: [{name: goal, range: string}, {name: owner, range: Objective}]}
  - {name: Need, properties: [{name: urgency, range: string, required: true}]}
  - {name: Mixin, abstract: true}
";

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gulliver"))
        .args(args)
        .args(["--library", "."])
        .current_dir(dir)
        .env_remove("GULLIVER_LIBRARY")
        .output()
        .expect("the binary runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn project(elements: &str) -> std::path::PathBuf {
    let dir = scratch();
    write_in(&dir, "two.schema.yaml", SCHEMA);
    write_in(
        &dir,
        "m.model.yaml",
        &format!("id: m\nschemas: [default:@two]\nelements:\n{elements}"),
    );
    dir
}

#[test]
fn a_single_value_needs_no_brackets() {
    let one = project(
        "  - {id: a, type: Objective, properties: {goal: G}, references: {owner: b}}\n  - {id: b, type: Objective}\n",
    );
    let list = project(
        "  - {id: a, type: Objective, properties: {goal: [G]}, references: {owner: [b]}}\n  - {id: b, type: Objective}\n",
    );
    let (one, list) = (
        run(&one, &["convert", "model", "@m", "--to", "ttl"]),
        run(&list, &["convert", "model", "@m", "--to", "ttl"]),
    );
    assert!(one.status.success(), "{}", text(&one.stdout));
    let body = |out: &Output| {
        text(&out.stdout)
            .lines()
            .skip(1)
            .collect::<Vec<_>>()
            .join("\n")
    }; // the first line names the scratch file
    assert_eq!(body(&one), body(&list));
    assert!(body(&one).contains(":a two:owner :b"), "{}", body(&one));
}

#[test]
fn a_type_list_gives_the_element_each_type_and_each_types_shape_applies() {
    let dir = project(
        "  - {id: b, type: [Objective, Need], properties: {goal: G, urgency: high}}\n  - {id: c, type: [Objective, Need], properties: {goal: G}}\n  - {id: d, type: [Objective, Mixin]}\n",
    );
    let checked = run(&dir, &["check", "@m"]);
    let out = text(&checked.stdout);
    assert!(
        out.contains("#c has 0 value(s)") && out.contains("urgency"),
        "{out}"
    );
    assert!(
        !out.contains("abstract"),
        "an abstract type beside a concrete one is allowed: {out}"
    );
    let drawn = text(&run(&dir, &["view", "@m", "--format", "mermaid"]).stdout);
    assert!(drawn.contains("«Need, Objective»"), "{drawn}");
    let only_need = text(&run(&dir, &["view", "@m", "-t", "Need", "--format", "text"]).stdout);
    assert!(
        only_need.contains("label: b")
            && only_need.contains("label: c")
            && !only_need.contains("label: d"),
        "{only_need}"
    );
}

#[test]
fn an_element_whose_only_types_are_abstract_is_still_refused() {
    let dir = project("  - {id: d, type: [Mixin]}\n");
    assert!(text(&run(&dir, &["check", "@m"]).stdout).contains("abstract"));
}
