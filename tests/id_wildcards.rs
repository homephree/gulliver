//! `@sys*` and `model:@acme-?` name every id on the library path the pattern matches.

mod common;
use common::{scratch, write_in};
use std::process::{Command, Output};

fn project() -> std::path::PathBuf {
    let dir = scratch();
    write_in(
        &dir,
        "t.schema.yaml",
        "id: t\nclasses:\n  - {name: Thing, properties: [{name: name, range: string, required: true}]}\n",
    );
    for id in ["acme-a", "acme-b", "other"] {
        write_in(
            &dir,
            &format!("{id}.model.yaml"),
            &format!(
                "id: {id}\nschemas: [default:@t]\nelements:\n  - {{id: x, type: Thing, properties: {{name: [N]}}}}\n"
            ),
        );
    }
    dir
}

fn run(dir: &std::path::Path, args: &[&str]) -> Output {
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
fn a_wildcard_selects_the_ids_it_matches_and_no_others() {
    let dir = project();
    let o = run(&dir, &["check", "@acme-*"]);
    assert!(
        out(&o).contains("model_id: acme-a")
            && out(&o).contains("model_id: acme-b")
            && !out(&o).contains("model_id: other"),
        "{}",
        out(&o)
    );
    let o = run(&dir, &["check", "model:@acme-?"]);
    assert!(
        out(&o).contains("model_id: acme-a") && out(&o).contains("model_id: acme-b"),
        "{}",
        out(&o)
    );
    let o = run(&dir, &["check", "@*"]);
    assert!(out(&o).contains("model_id: other"), "{}", out(&o));
}

#[test]
fn a_pattern_that_matches_nothing_is_an_error_and_a_one_target_command_names_the_count() {
    let dir = project();
    let o = run(&dir, &["check", "@nothing*"]);
    assert!(
        !o.status.success() && out(&o).contains("matches @nothing*"),
        "{}",
        out(&o)
    );
    let o = run(&dir, &["view", "@acme-*", "--format", "text"]);
    assert!(out(&o).contains("names 2 ids"), "{}", out(&o));
    let o = run(&dir, &["check", "schema:@acme-*"]);
    assert!(!o.status.success(), "a schema pattern matches no model");
}
