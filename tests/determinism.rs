//! Order is not promised by the store, so nothing here sorts to hide it, but nothing of ours may add randomness either.
//!
//! * Our own steps (`view` in every format, `describe`, `check`, `convert`, `list`) give byte-identical output on every run:
//!   the std hash maps that once scrambled `view` are for lookup only.
//! * `query` is treated like a database: without `ORDER BY` only the *set* of rows is promised, so that is what is compared.
//! * The same parts loaded in a different library order give the same content (the same lines, in any order).

mod common;
use common::{fixture_str, scratch, write_in};
use std::collections::BTreeSet;
use std::process::Command;

fn run(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_gulliver"))
        .args(args)
        .env_remove("GULLIVER_LIBRARY")
        .output()
        .expect("the binary runs");
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn lines(text: &str) -> BTreeSet<String> {
    text.lines().map(str::to_string).collect()
}

#[test]
fn our_own_commands_give_identical_output_every_run() {
    let lib = fixture_str("");
    let commands: Vec<Vec<&str>> = vec![
        vec!["view", "@hospital-baseline", "--format", "text"],
        vec!["view", "@hospital-baseline", "--format", "dot"],
        vec!["view", "@hospital-baseline", "--format", "mermaid"],
        vec!["view", "@hospital-baseline", "--format", "html"],
        vec!["describe", "@hospital-baseline"],
        vec!["check", "@hospital-baseline"],
        vec!["convert", "model", "@hospital-baseline", "--to", "ttl"],
        vec!["list"],
    ];
    for mut args in commands {
        args.extend(["--library", &lib]);
        let first = run(&args);
        for _ in 0..7 {
            assert_eq!(run(&args), first, "{args:?} changed between runs");
        }
    }
}

#[test]
fn a_query_without_order_by_is_compared_as_a_set() {
    let lib = fixture_str("");
    let args = [
        "query",
        "@hospital-baseline",
        "--sparql",
        "SELECT ?e ?t WHERE { ?e a ?t }",
        "--library",
        &lib,
    ];
    let first = lines(&run(&args));
    assert!(first.len() > 3);
    for _ in 0..5 {
        assert_eq!(lines(&run(&args)), first);
    }
}

const SCHEMA: &str = "id: t\nclasses:\n  - name: Thing\n    properties:\n      - {name: name, range: string}\nrelationships:\n  - {name: near, source: [Thing], target: [Thing]}\n";

fn part(elements: &str, relationships: &str) -> String {
    format!("id: m\nschemas: [default:@t]\nelements:\n{elements}relationships:\n{relationships}")
}

#[test]
fn the_same_parts_in_a_different_library_order_give_the_same_content() {
    let dir = scratch();
    write_in(&dir, "t.schema.yaml", SCHEMA);
    let a = write_in(
        &dir,
        "a.model.yaml",
        &part(
            "  - {id: a1, type: Thing, properties: {name: [A1]}}\n  - {id: a2, type: Thing, properties: {name: [A2]}}\n",
            "  - {id: r1, type: near, source: a1, target: a2}\n",
        ),
    );
    let b = write_in(
        &dir,
        "b.model.yaml",
        &part(
            "  - {id: b1, type: Thing, properties: {name: [B1]}}\n  - {id: b2, type: Thing, properties: {name: [B2]}}\n",
            "  - {id: r2, type: near, source: b1, target: b2}\n  - {id: r3, type: near, source: a2, target: b1}\n",
        ),
    );
    let schema = dir.join("t.schema.yaml");
    let (a, b, schema) = (
        a.to_string_lossy().into_owned(),
        b.to_string_lossy().into_owned(),
        schema.to_string_lossy().into_owned(),
    );
    for format in ["text", "dot", "mermaid"] {
        let one = run(&[
            "view",
            "@m",
            "--format",
            format,
            "--library",
            &schema,
            "--library",
            &a,
            "--library",
            &b,
        ]);
        let other = run(&[
            "view",
            "@m",
            "--format",
            format,
            "--library",
            &schema,
            "--library",
            &b,
            "--library",
            &a,
        ]);
        assert!(one.contains("b2") && one.contains("a1"), "{one}");
        assert_eq!(
            lines(&one),
            lines(&other),
            "{format}: content differs by library order"
        );
    }
}

#[test]
fn json_view_is_the_same_graph_as_text_and_parses() {
    let lib = fixture_str("");
    let json = run(&[
        "view",
        "@hospital-baseline",
        "--format",
        "json",
        "--library",
        &lib,
    ]);
    let value: serde_json::Value = serde_json::from_str(&json).expect("json view is JSON");
    let nodes = value["nodes"].as_array().expect("nodes");
    let edges = value["edges"].as_array().expect("edges");
    assert!(!nodes.is_empty() && !edges.is_empty());
    assert!(nodes[0]["id"].as_str().unwrap().starts_with("http"));
    assert!(nodes[0]["label"].is_string() && edges[0]["source"].is_string());
    let text = run(&[
        "view",
        "@hospital-baseline",
        "--format",
        "text",
        "--library",
        &lib,
    ]);
    assert_eq!(text.matches("- id:").count(), nodes.len() + edges.len());
    assert_eq!(
        json,
        run(&[
            "view",
            "@hospital-baseline",
            "--format",
            "json",
            "--library",
            &lib
        ])
    );
}
