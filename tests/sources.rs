//! Named sources (`dev_log/Sources.md`, step S0): the project file names a place once, and library entries are
//! paths inside it. Run through the binary, in the project's directory, because a source can be replaced from
//! the environment and the environment belongs to a process.

mod common;
use common::{scratch, write_in};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SCHEMA: &str = "id: t\nclasses:\n  - name: Thing\n";

/// `<dir>/vocab` holds schema `t`; `<dir>/project` is a project whose source `vocab` is that directory and
/// whose model uses the schema.
fn project() -> PathBuf {
    let dir = scratch();
    write_in(&dir, "vocab/schemas/t.schema.yaml", SCHEMA);
    write_in(
        &dir,
        "project/gulliver.yaml",
        "sources:\n  vocab: {path: ../vocab}\nlibrary:\n  - \"vocab:schemas/*.schema.yaml\"\n  - \"models/*.model.yaml\"\n",
    );
    write_in(
        &dir,
        "project/models/m.model.yaml",
        "id: m\nschemas: [default:@t]\nelements:\n  - {id: a, type: Thing}\n",
    );
    dir
}

fn run(dir: &Path, args: &[&str], env: &[(&str, &Path)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_gulliver"));
    command.args(args).current_dir(dir.join("project"));
    for (name, value) in env {
        command.env(name, value);
    }
    command.output().expect("gulliver runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn a_model_checks_against_a_schema_found_through_a_source() {
    let dir = project();
    let out = run(&dir, &["model", "@m"], &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("element_count: 1"));
}

#[test]
fn list_shows_the_sources_and_which_entries_read_from_them() {
    let dir = project();
    let out = text(&run(&dir, &["list"], &[]).stdout);
    assert!(out.contains("sources:"), "{out}");
    assert!(out.contains("name: vocab"), "{out}");
    assert!(out.contains("origin: project_file"), "{out}");
    assert!(out.contains("source: vocab"), "{out}");
}

#[test]
fn the_environment_replaces_a_source_for_one_process() {
    let dir = project();
    // Another copy of the vocabulary, with a different class: the model no longer conforms against it.
    write_in(
        &dir,
        "mine/schemas/t.schema.yaml",
        "id: t\nclasses:\n  - name: Other\n",
    );
    let mine = dir.join("mine");
    let out = run(&dir, &["model", "@m"], &[("GULLIVER_SOURCE_VOCAB", &mine)]);
    assert!(!out.status.success(), "the replaced source should be read");
    assert!(text(&out.stdout).contains("Thing") || text(&out.stderr).contains("Thing"));

    let listed = text(&run(&dir, &["list"], &[("GULLIVER_SOURCE_VOCAB", &mine)]).stdout);
    assert!(listed.contains("origin: environment"), "{listed}");

    // Without it, the project file's source is read again.
    assert!(run(&dir, &["model", "@m"], &[]).status.success());
}
