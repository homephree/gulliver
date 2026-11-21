//! A relationship type may declare properties, and a relationship in a model may carry them: the relationship is already a node with
//! its own identity, so its properties are triples on that node and are checked by the type's shape like a class's.

mod common;
use common::{scratch, write_in};
use std::path::Path;
use std::process::{Command, Output};

const SCHEMA: &str = "id: t
classes:
  - {name: Person, properties: [{name: name, range: string, required: true}]}
  - {name: Org, properties: [{name: name, range: string, required: true}]}
relationships:
  - name: employedBy
    source: [Person]
    target: [Org]
    properties:
      - {name: since, range: date, required: true}
      - {name: role, range: string}
";

fn model(id: &str, relationship_tail: &str) -> String {
    format!(
        "id: {id}\nschemas: [default:@t]\nelements:\n  - {{id: a, type: Person, properties: {{name: [Ann]}}}}\n  - {{id: o, type: Org, properties: {{name: [Acme]}}}}\nrelationships:\n  - {{id: e1, type: employedBy, source: a, target: o{relationship_tail}}}\n"
    )
}

fn project() -> std::path::PathBuf {
    let dir = scratch();
    write_in(&dir, "t.schema.yaml", SCHEMA);
    write_in(
        &dir,
        "ok.model.yaml",
        &model("ok", ", properties: {since: [\"2019-04\"], role: [Lead]}"),
    );
    write_in(&dir, "missing.model.yaml", &model("missing", ""));
    write_in(
        &dir,
        "bad.model.yaml",
        &model("bad", ", properties: {since: [last year]}"),
    );
    dir
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gulliver"))
        .args(args)
        .args(["--library", "."])
        .current_dir(dir)
        .env_remove("GULLIVER_LIBRARY")
        .output()
        .expect("the binary runs")
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn a_relationship_carries_the_properties_its_type_declares() {
    let dir = project();
    let checked = run(&dir, &["check", "ok.model.yaml"]);
    assert!(checked.status.success(), "{}", out(&checked));
    let rows = run(
        &dir,
        &[
            "query",
            "ok.model.yaml",
            "--sparql",
            "SELECT ?s ?r WHERE { ?e <https://humphries.tech/schema/t#since> ?s ; <https://humphries.tech/schema/t#role> ?r }",
        ],
    );
    assert!(
        out(&rows).contains("2019-04") && out(&rows).contains("Lead"),
        "{}",
        out(&rows)
    );
}

#[test]
fn a_required_property_of_a_relationship_is_required() {
    let checked = run(&project(), &["check", "missing.model.yaml"]);
    assert!(!checked.status.success());
    assert!(
        out(&checked).contains("expected at least 1"),
        "{}",
        out(&checked)
    );
}

#[test]
fn a_relationship_property_is_checked_against_its_range() {
    let checked = run(&project(), &["check", "bad.model.yaml"]);
    assert!(!checked.status.success());
    assert!(out(&checked).contains("is not a date"), "{}", out(&checked));
}

#[test]
fn a_bad_property_name_on_a_relationship_is_reported_with_the_relationship() {
    let dir = project();
    write_in(
        &dir,
        "name.model.yaml",
        &model("name", ", properties: {\"no good\": [x]}"),
    );
    let checked = run(&dir, &["check", "name.model.yaml"]);
    assert!(!checked.status.success());
    assert!(
        out(&checked).contains("on relationship \"e1\""),
        "{}",
        out(&checked)
    );
}

#[test]
fn view_draws_a_relationships_properties_on_its_edge_and_bundled_short_flags_work() {
    let dir = project();
    let plain = run(&dir, &["view", "ok.model.yaml", "--format", "mermaid"]);
    assert!(!out(&plain).contains("since"), "{}", out(&plain));
    for flags in [["-p"], ["-op"]] {
        let drawn = run(
            &dir,
            &["view", "ok.model.yaml", "--format", "mermaid", flags[0]],
        );
        assert!(
            out(&drawn).contains("employedBy\\nrole: Lead\\nsince: 2019-04"),
            "{}",
            out(&drawn)
        );
    }
    let text = run(&dir, &["view", "ok.model.yaml", "--format", "text", "-po"]);
    assert!(
        out(&text).contains("since:\n    - 2019-04"),
        "{}",
        out(&text)
    );
}
