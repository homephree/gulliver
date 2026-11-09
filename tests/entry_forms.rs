//! Ways to name an id, and to write `schemas:`/`imports:`, that need no `@`.
//!
//! `@` is reserved in YAML (a value cannot start with one) and means something to some shells, so: a bare word that can only be an id is the id
//! (`acme` for `@acme`, unless a file has that name); and `schemas:`/`imports:` may be a map from label to id (`{default: phase, b: base}`)
//! as well as the list of `label:@id` strings. Both forms give the same result, and `convert` writes the list form.

mod common;
use common::{scratch, write_in};
use std::path::Path;
use std::process::{Command, Output};

const BASE: &str = "id: base\nclasses:\n  - name: Thing\n    properties:\n      - {name: name, range: string, required: true}\n";
const WIDGETS: &str =
    "id: widgets\nimports: {b: base}\nclasses:\n  - name: Widget\n    extends: b:Thing\n";
const LIST_FORM: &str = "id: m-list\nschemas: [default:@widgets, b:@base]\nelements:\n  - {id: w1, type: Widget, properties: {\"b:name\": [x]}}\n";
const MAP_FORM: &str = "id: m-map\nschemas: {default: widgets, b: base}\nelements:\n  - {id: w1, type: Widget, properties: {\"b:name\": [x]}}\n";

fn project() -> std::path::PathBuf {
    let dir = scratch();
    write_in(&dir, "base.schema.yaml", BASE);
    write_in(&dir, "widgets.schema.yaml", WIDGETS);
    write_in(&dir, "list.model.yaml", LIST_FORM);
    write_in(&dir, "map.model.yaml", MAP_FORM);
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
fn a_bare_id_names_the_same_thing_as_at_id() {
    let dir = project();
    let with_at = out(&run(&dir, &["describe", "@m-list"]));
    let bare = out(&run(&dir, &["describe", "m-list"]));
    assert!(with_at.contains("id: m-list") && with_at == bare, "{bare}");
    for command in [
        &["check", "m-list"][..],
        &["query", "m-list", "--sparql", "ASK { ?s ?p ?o }"],
    ] {
        assert!(run(&dir, command).status.success(), "{command:?}");
    }
}

#[test]
fn an_unknown_bare_id_is_reported_as_an_id_not_as_a_missing_file() {
    let dir = project();
    let text = out(&run(&dir, &["describe", "nosuchid"]));
    assert!(
        text.contains("no file on the library path declares @nosuchid"),
        "{text}"
    );
}

#[test]
fn a_file_with_that_exact_name_wins_and_at_forces_the_id() {
    let dir = project();
    write_in(&dir, "m-list", "not a model");
    let as_file = out(&run(&dir, &["describe", "m-list"]));
    assert!(!as_file.contains("id: m-list"), "{as_file}"); // read as the file, which is not a model
    let forced = out(&run(&dir, &["describe", "@m-list"]));
    assert!(forced.contains("id: m-list"), "{forced}");
}

#[test]
fn the_map_form_of_schemas_and_imports_gives_the_same_result_as_the_list_form() {
    let dir = project();
    for id in ["m-list", "m-map"] {
        let checked = run(&dir, &["check", &format!("@{id}")]);
        assert!(checked.status.success(), "{id}: {}", out(&checked));
        assert!(
            !out(&checked).contains("diagnostics"),
            "{id}: {}",
            out(&checked)
        );
    }
    // The widgets schema imports base with a map too; and `convert` writes the canonical list form.
    let yaml = out(&run(&dir, &["convert", "model", "@m-map", "--to", "yaml"]));
    assert!(
        yaml.contains("- default:@widgets") && yaml.contains("- b:@base"),
        "{yaml}"
    );
    let schema = out(&run(
        &dir,
        &["convert", "schema", "@widgets", "--to", "yaml"],
    ));
    assert!(schema.contains("- b:@base"), "{schema}");
}

#[test]
fn a_map_value_may_carry_an_at_sign_and_the_order_written_is_kept() {
    let dir = project();
    write_in(
        &dir,
        "at.model.yaml",
        "id: m-at\nschemas: {b: \"@base\", default: widgets}\nelements: []\n",
    );
    let yaml = out(&run(&dir, &["convert", "model", "@m-at", "--to", "yaml"]));
    let (b, default) = (yaml.find("- b:@base"), yaml.find("- default:@widgets"));
    assert!(b.is_some() && default.is_some() && b < default, "{yaml}");
}

#[test]
fn a_bad_entry_in_a_map_is_reported_like_one_in_a_list() {
    let dir = project();
    write_in(
        &dir,
        "bad.model.yaml",
        "id: m-bad\nschemas: {default: widgets, \"b c\": base}\nelements: []\n",
    );
    let text = out(&run(&dir, &["check", "@m-bad"]));
    assert!(
        text.contains("not a valid label") || text.contains("b c"),
        "{text}"
    );
}
