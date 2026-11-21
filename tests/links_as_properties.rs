//! A relationship type written as an element's property (`references: {memberOf: [t1]}`) is a link: a view draws it and `check`
//! validates its ends. A key the element's class does not declare is reported as a warning.

mod common;
use common::{scratch, write_in};
use std::path::Path;
use std::process::{Command, Output};

const SCHEMA: &str = "id: repro
namespace: \"https://example.org/r#\"
classes:
  - name: Person
    properties:
      - {name: name, range: string}
      - {name: manager, range: Person}
  - name: Team
relationships:
  - {name: memberOf, source: [Person], target: [Team]}
";

fn project() -> std::path::PathBuf {
    let dir = scratch();
    write_in(&dir, "r.schema.yaml", SCHEMA);
    write_in(
        &dir,
        "a.model.yaml",
        "id: repro-a\nschemas: [default:@repro]\nelements:\n  - {id: alice, type: Person, references: {manager: [bob], memberOf: [t1]}}\n  - {id: bob, type: Person}\n  - {id: t1, type: Team}\nrelationships:\n  - {id: r1, type: memberOf, source: bob, target: t1}\n",
    );
    write_in(
        &dir,
        "bad.model.yaml",
        "id: repro-bad\nschemas: [default:@repro]\nelements:\n  - {id: alice, type: Person, references: {memberOf: [bob], noSuchThing: [bob]}, properties: {alsoNotDeclared: [\"x\"]}}\n  - {id: bob, type: Person}\n",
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

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn a_relationship_type_written_as_a_property_is_drawn_like_a_relationship() {
    let dir = project();
    let drawn = run(&dir, &["view", "@repro-a", "--format", "mermaid"]);
    let out = text(&drawn.stdout);
    // bob -> t1 (the relationship node) and alice -> t1 (the property) are both there, as is alice -> bob (manager).
    assert_eq!(out.matches("|\"memberOf\"|").count(), 2, "{out}");
    assert_eq!(out.matches("|\"manager\"|").count(), 1, "{out}");
}

#[test]
fn its_ends_are_checked_like_a_relationships() {
    let dir = project();
    let checked = run(&dir, &["check", "@repro-bad"]);
    assert!(
        text(&checked.stdout).contains("expected one of") && text(&checked.stdout).contains("Team"),
        "{}",
        text(&checked.stdout)
    );
    assert!(!checked.status.success());
    let fine = run(&dir, &["check", "@repro-a"]);
    assert!(fine.status.success(), "{}", text(&fine.stdout));
    assert!(
        !text(&fine.stderr).contains("warning"),
        "{}",
        text(&fine.stderr)
    );
}

#[test]
fn an_undeclared_key_is_a_warning_not_a_failure() {
    let dir = project();
    let checked = run(&dir, &["check", "@repro-bad"]);
    let err = text(&checked.stderr);
    assert!(
        err.contains("noSuchThing") && err.contains("alsoNotDeclared"),
        "{err}"
    );
    assert!(
        !err.contains("memberOf, which"),
        "a relationship type is not an undeclared key: {err}"
    );
}
