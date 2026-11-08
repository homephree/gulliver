//! A library file that will not parse: commands that only read warn and carry on; `check` and `test` fail; `--strict` makes any command fail.

mod common;
use common::{scratch, write_in};
use std::process::{Command, Output};

fn project() -> String {
    let dir = scratch();
    write_in(
        &dir,
        "t.schema.yaml",
        "id: t\nclasses:\n  - name: Thing\n    properties:\n      - {name: name, range: string}\n",
    );
    write_in(
        &dir,
        "m.model.yaml",
        "id: m\nschemas: [default:@t]\nelements:\n  - {id: y, type: Thing, properties: {name: [Y]}}\n",
    );
    write_in(
        &dir,
        "broken.model.yaml",
        "id: m\nelements:\n  - {id: z, type: Thing, properties: {name: \"scalar\"}}\n",
    );
    dir.to_string_lossy().into_owned()
}

fn run(args: &[&str], lib: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gulliver"))
        .args(args)
        .args(["--library", lib])
        .env_remove("GULLIVER_LIBRARY")
        .output()
        .expect("the binary runs")
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn commands_that_only_read_warn_and_carry_on() {
    let lib = project();
    for args in [
        vec!["view", "@m", "--format", "text"],
        vec!["describe", "@m"],
        vec!["query", "@m", "--sparql", "ASK {}"],
        vec!["list", "--ids"],
        vec!["convert", "schema", "@t"],
    ] {
        let o = run(&args, &lib);
        assert!(o.status.success(), "{args:?}: {}{}", out(&o), err(&o));
        assert!(
            err(&o).contains("warning: skipped") && err(&o).contains("broken.model.yaml"),
            "{args:?}: {}",
            err(&o)
        );
    }
    // The model that did parse is there, without the broken part.
    let o = run(&["list", "--ids"], &lib);
    assert!(
        out(&o).contains("model m") && out(&o).contains("schema t"),
        "{}",
        out(&o)
    );
}

#[test]
fn check_and_test_fail_on_a_skipped_file() {
    let lib = project();
    let o = run(&["check", "@m"], &lib);
    assert!(!o.status.success());
    assert!(out(&o).contains("broken.model.yaml"), "{}", out(&o));
    let tests = write_in(&scratch(), "x.test.yaml", "tests: []\n");
    let o = run(&["test", "@m", "--tests", tests.to_str().unwrap()], &lib);
    assert!(!o.status.success());
    assert!(
        out(&o).contains("broken.model.yaml"),
        "{}{}",
        out(&o),
        err(&o)
    );
}

#[test]
fn strict_makes_a_reading_command_fail() {
    let lib = project();
    for args in [
        vec!["view", "@m", "--strict"],
        vec!["describe", "@m", "--strict"],
        vec!["query", "@m", "--sparql", "ASK {}", "--strict"],
        vec!["list", "--strict"],
    ] {
        let o = run(&args, &lib);
        assert!(!o.status.success(), "{args:?} should fail");
        assert!(
            (out(&o) + &err(&o)).contains("broken.model.yaml"),
            "{args:?}: {}",
            out(&o)
        );
    }
}

#[test]
fn a_clean_library_has_no_warnings() {
    let dir = scratch();
    write_in(&dir, "t.schema.yaml", "id: t\nclasses:\n  - name: Thing\n");
    let o = run(&["list", "--ids"], &dir.to_string_lossy());
    assert!(o.status.success() && err(&o).is_empty(), "{}", err(&o));
}
