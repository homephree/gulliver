//! The binary's CLI is the shared command table (`command::COMMANDS`) behind a
//! thin clap shell — these run the real executable to prove the wiring: the
//! same words and flags the REPL accepts, ids and short flags, exit codes.

mod common;
use common::{fixture_str, scratch, write_in};
use std::process::{Command, Output};

fn gulliver(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gulliver"))
        .args(args)
        // Don't inherit a library from the environment of whoever runs the tests.
        .env_remove("GULLIVER_LIBRARY")
        .current_dir(scratch())
        .output()
        .expect("the binary runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn help_lists_every_command_from_the_table() {
    let out = stdout(&gulliver(&["--help"]));
    for word in [
        "check", "schema", "model", "describe", "view", "query", "convert", "list", "doc",
    ] {
        assert!(out.contains(word), "{word} missing from:\n{out}");
    }
}

#[test]
fn a_commands_help_shows_its_flags_with_short_forms() {
    let out = stdout(&gulliver(&["view", "--help"]));
    assert!(
        out.contains("-t, --type") && out.contains("--format"),
        "{out}"
    );
}

#[test]
fn schema_and_model_take_ids_and_set_the_exit_code() {
    let lib = fixture_str("");
    let ok = gulliver(&["schema", "@archlang-lite", "--library", &lib]);
    assert!(ok.status.success());
    assert!(stdout(&ok).contains("id: archlang-lite"));

    let ok = gulliver(&["model", "@hospital-baseline", "--library", &lib]);
    assert!(ok.status.success(), "{}", stdout(&ok));
    assert!(stdout(&ok).contains("element_count: 3"));

    let missing = gulliver(&["model", "@no-such-model", "--library", &lib]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(stdout(&missing).contains("no file on the library path"));
}

#[test]
fn flags_are_parsed_by_the_same_parser_as_the_repl_short_forms_included() {
    let dir = scratch();
    let schema = write_in(
        &dir,
        "s.schema.yaml",
        "id: s\nclasses:\n  - name: A\n  - name: B\n    extends: A\n  - name: C\n",
    );
    let drawn = stdout(&gulliver(&[
        "view",
        schema.to_str().unwrap(),
        "-t",
        "A",
        "--format=mermaid",
        "--no-type",
    ]));
    assert!(
        drawn.contains("\"A\"") && drawn.contains("\"B\""),
        "{drawn}"
    );
    assert!(
        !drawn.contains("\"C\""),
        "-t keeps A and its descendants only: {drawn}"
    );
}

#[test]
fn a_bad_flag_is_a_usage_error_with_exit_code_two() {
    let out = gulliver(&["view", "x.model.yaml", "--bogus"]);
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("--bogus") && err.contains("usage: view"),
        "{err}"
    );
    assert_eq!(gulliver(&["nonsense"]).status.code(), Some(2));
}

#[test]
fn list_doc_and_convert_work_from_the_cli_too() {
    let lib = fixture_str("");
    assert!(stdout(&gulliver(&["list", "--library", &lib])).contains("id: archlang-lite"));
    assert!(stdout(&gulliver(&["doc", "library"])).contains("library path"));
    let turtle = stdout(&gulliver(&[
        "convert",
        "schema",
        "@archlang-lite",
        "--library",
        &lib,
    ]));
    assert!(
        turtle.contains("# part:") && turtle.contains("rdfs:Class"),
        "{turtle}"
    );
}

#[test]
fn list_ids_is_a_compact_catalogue() {
    let lib = fixture_str("");
    let ids = stdout(&gulliver(&["list", "--ids", "--library", &lib]));
    assert!(ids.lines().all(|l| l.split(' ').count() == 2), "{ids}");
    assert!(ids.contains("schema archlang-lite\n") && ids.contains("model hospital-baseline\n"));
}

fn gulliver_with_stdin(args: &[&str], input: &str) -> Output {
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_gulliver"))
        .args(args)
        .env_remove("GULLIVER_LIBRARY")
        .current_dir(scratch())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the binary runs");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn a_query_can_be_piped_in_on_standard_input() {
    let library = fixture_str("");
    let out = gulliver_with_stdin(
        &[
            "query",
            "@hospital-baseline",
            "--library",
            &library,
            "--file",
            "-",
        ],
        "SELECT ?e WHERE { ?e a default:Capability }",
    );
    let text = stdout(&out);
    assert!(out.status.success(), "{text}");
    assert!(text.contains("#cap-integrated-record"), "{text}");
}

#[test]
fn a_select_piped_to_view_chooses_what_is_drawn() {
    let library = fixture_str("");
    let out = gulliver_with_stdin(
        &[
            "view",
            "@hospital-baseline",
            "--library",
            &library,
            "--select-file",
            "-",
        ],
        "SELECT ?e WHERE { ?e a default:Capability }",
    );
    let text = stdout(&out);
    assert!(out.status.success(), "{text}");
    assert!(text.contains("#cap-integrated-record"), "{text}");
    assert!(!text.contains("#summary-service"), "{text}");
}

#[test]
fn a_schema_file_given_to_model_is_refused_with_a_hint_about_shell_globs() {
    // `gulliver model @m --library *.yaml` unquoted: the shell hands over every matching file,
    // and the schema among them lands as a second target of `model`.
    let schema = fixture_str("archlang-lite.schema.yaml");
    let out = gulliver(&["model", &schema]);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(!out.status.success(), "{text}");
    assert!(text.contains("named like a schema"), "{text}");
    assert!(text.contains("--library '*.yaml'"), "{text}");
}
