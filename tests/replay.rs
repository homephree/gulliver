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
