//! Phase 13, step 0 (`dev_log/PHASE-13.md`): the replay harness.
//!
//! The incremental workspace to come must always equal one built from the files in library order. "Equal" is
//! `gulliver::workspace_snapshot`: the canonical text of every id's resolved graph, and its check result. These
//! tests pin the definition and find nondeterminism in today's cold path, before any caching exists:
//! a workspace built twice from the same files must be identical, blank-node labels and all, and (today, while
//! parts only union) the order the files are listed in must not change the result.

mod common;
use common::{fx, scratch, write_in};
use gulliver::workspace_snapshot;
use std::collections::BTreeMap;

fn fixture_files() -> Vec<String> {
    let mut files: Vec<String> = std::fs::read_dir(common::fixtures_dir_str())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.contains(".schema.") || n.contains(".model."))
        })
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    files.sort();
    files
}

fn differences(a: &BTreeMap<String, String>, b: &BTreeMap<String, String>) -> Vec<String> {
    let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter(|k| a.get(*k) != b.get(*k))
        .cloned()
        .collect()
}

#[test]
fn a_snapshot_has_a_graph_and_a_check_for_every_id() {
    let snapshot = workspace_snapshot(&fx()).unwrap();
    assert!(
        snapshot.contains_key("model hospital-baseline graph"),
        "{:?}",
        snapshot.keys().collect::<Vec<_>>()
    );
    assert!(snapshot.contains_key("schema archlang-lite check"));
    assert!(snapshot["model hospital-baseline graph"].contains("cap-integrated-record"));
    // Every graph line is a triple, and the text is sorted and has no repeats.
    let graph = &snapshot["model hospital-baseline graph"];
    let lines: Vec<&str> = graph.lines().collect();
    let mut sorted = lines.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(lines, sorted);
}

#[test]
fn building_twice_from_the_same_files_gives_the_same_snapshot() {
    let first = workspace_snapshot(&fx()).unwrap();
    let second = workspace_snapshot(&fx()).unwrap();
    assert_eq!(differences(&first, &second), Vec::<String>::new());
}

#[test]
fn a_schemas_blank_nodes_are_labelled_by_structure_not_by_the_parser() {
    // The shapes of a compiled schema are blank nodes; the parser labels them differently each run.
    let a = workspace_snapshot(&fx()).unwrap();
    let b = workspace_snapshot(&fx()).unwrap();
    let key = "schema archlang-lite graph";
    assert!(a[key].contains("_:b"), "the schema has blank nodes");
    assert_eq!(a[key], b[key]);
}

#[test]
fn the_order_files_are_listed_in_does_not_change_the_result_while_parts_only_union() {
    let forward = fixture_files();
    let mut backward = forward.clone();
    backward.reverse();
    let a = workspace_snapshot(&forward).unwrap();
    let b = workspace_snapshot(&backward).unwrap();
    assert_eq!(differences(&a, &b), Vec::<String>::new());
}

#[test]
fn a_changed_file_changes_exactly_the_ids_that_depend_on_it() {
    // A copy of hospital-baseline gains one more element: its own graph differs, the schema's does not.
    let dir = scratch();
    for name in ["archlang-lite.schema.yaml", "hospital-baseline.model.yaml"] {
        std::fs::copy(common::fixture(name), dir.join(name)).unwrap();
    }
    let library = vec![dir.to_string_lossy().into_owned()];
    let before = workspace_snapshot(&library).unwrap();
    // The change is a file: a second part of the same id, adding one element (a merge, as a notebook would write it).
    write_in(
        &dir,
        "hospital-baseline.0001-extra.model.yaml",
        "id: hospital-baseline\nnamespace: \"https://example.org/hospital#\"\nschemas: [default:@archlang-lite]\n\nelements:\n  - id: extra-capability\n    type: Capability\n    properties:\n      name: [\"Extra\"]\n",
    );
    let after = workspace_snapshot(&library).unwrap();
    assert_eq!(
        differences(&before, &after),
        vec![
            "model hospital-baseline check".to_string(),
            "model hospital-baseline graph".to_string()
        ],
        "the model's graph and its element count change, and nothing else: the schema is untouched"
    );
}

/// An external library, for a real check of the harness against a large one:
///   GULLIVER_REPLAY_LIBRARY='/path/schemas/**/*.schema.*:/path/models/**/*.model.*' cargo test --test replay -- --nocapture
#[test]
fn an_external_library_builds_the_same_twice() {
    let Ok(entries) = std::env::var("GULLIVER_REPLAY_LIBRARY") else {
        return;
    };
    let library: Vec<String> = entries.split(':').map(str::to_string).collect();
    let first = workspace_snapshot(&library).unwrap();
    let second = workspace_snapshot(&library).unwrap();
    println!("{} entries in the snapshot", first.len());
    // To compare two builds of Gulliver itself (before and after a change to the workspace), write the snapshot out
    // and diff the files: GULLIVER_REPLAY_OUT=/tmp/before.txt, then again after the change.
    if let Ok(out) = std::env::var("GULLIVER_REPLAY_OUT") {
        let text: String = first
            .iter()
            .map(|(k, v)| format!("=== {k}\n{v}\n"))
            .collect();
        std::fs::write(out, text).unwrap();
    }
    assert_eq!(differences(&first, &second), Vec::<String>::new());
}

// ---- a command's answer does not depend on what else is loaded ---------------------------------------------------------------

/// Two models whose schemas share a namespace and a class, but one schema requires a property the other does not
/// have. Checked one after the other in one workspace, each must give the answer it gives in a workspace of its
/// own: what is loaded for one must not leak into the other. This is what lets a workspace stay alive between
/// commands.
#[test]
fn what_is_loaded_for_one_model_does_not_change_the_answer_for_another() {
    use gulliver::model::files::Kind;
    use gulliver::model::workspace::Workspace;
    let dir = scratch();
    let schema = |id: &str, extra: &str| {
        format!(
            "id: {id}\nnamespace: \"https://example.org/shared#\"\nclasses:\n  - name: Thing\n    properties:\n      - {{name: name, range: string, required: true}}\n{extra}"
        )
    };
    write_in(
        &dir,
        "sa.schema.yaml",
        &schema(
            "sa",
            "      - {name: owner, range: string, required: true}\n",
        ),
    );
    write_in(&dir, "sb.schema.yaml", &schema("sb", ""));
    let model = |id: &str, schema: &str, props: &str| {
        format!(
            "id: {id}\nschemas: [default:@{schema}]\nelements:\n  - {{id: y, type: Thing, properties: {{{props}}}}}\n"
        )
    };
    write_in(
        &dir,
        "a.model.yaml",
        &model("a", "sa", "name: [\"Y\"], owner: [\"me\"]"),
    );
    write_in(&dir, "b.model.yaml", &model("b", "sb", "name: [\"Y\"]"));
    let library = vec![dir.to_string_lossy().into_owned()];

    let mut alone = Workspace::open(None, &library).unwrap();
    let b_alone = alone.check_model_id("b", &[]).map(|(m, _)| m.element_count);
    assert!(b_alone.is_ok(), "b conforms to its own schema: {b_alone:?}");

    let mut shared = Workspace::open(None, &library).unwrap();
    shared
        .check_model_id("a", &[])
        .expect("a conforms to its own schema");
    let b_after_a = shared
        .check_model_id("b", &[])
        .map(|(m, _)| m.element_count);
    assert!(
        b_after_a.is_ok(),
        "loading a first must not change b's answer: {b_after_a:?}"
    );
    assert_eq!(
        shared.canonical_dump(Kind::Model, "b").unwrap(),
        alone.canonical_dump(Kind::Model, "b").unwrap()
    );
}
