//! Phase 13, step 2 (`dev_log/PHASE-13.md`): merging two parts of one id.
//!
//! Loading another part of an id **merges** at the triple level: the result is the union of what the parts say
//! (a superset). Where two parts put different values in one single-valued *slot* (the same element and the
//! same property name), the **later part in library order wins**, at that slot only, and `--explain` says so.

mod common;
use common::{scratch, write_in};
use gulliver::{
    QueryFormat, QueryOptions, run_check_command, run_explain_targets, run_query_command,
};
use std::path::{Path, PathBuf};

const SCHEMA: &str = r#"id: t
classes:
  - name: Thing
    properties:
      - {name: name, range: string, required: true}
      - {name: size, range: integer}
      - {name: tags, range: string, multivalued: true}
"#;

fn part(id_body: &str) -> String {
    format!("id: m\nschemas: [default:@t]\nelements:\n{id_body}")
}

struct Case {
    dir: PathBuf,
    schema: PathBuf,
}

fn case() -> Case {
    let dir = scratch();
    let schema = write_in(&dir, "t.schema.yaml", SCHEMA);
    Case { dir, schema }
}

impl Case {
    fn part(&self, name: &str, body: &str) -> PathBuf {
        write_in(&self.dir, name, &part(body))
    }
    /// The library, in the order given: the schema, then the parts as listed.
    fn library(&self, parts: &[&PathBuf]) -> Vec<String> {
        std::iter::once(&self.schema)
            .chain(parts.iter().copied())
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    }
}

fn rows(library: &[String], sparql: &str) -> String {
    run_query_command(
        Path::new("@m"),
        &QueryOptions {
            library: library.to_vec(),
            sparql: Some(sparql.to_string()),
            format: QueryFormat::Csv,
            ..QueryOptions::default()
        },
    )
    .unwrap_or_else(|d| panic!("{d:?}"))
}

const Y1: &str =
    "  - {id: y, type: Thing, properties: {name: [\"Y\"], size: [\"1\"], tags: [a]}}\n";
const Y2: &str =
    "  - {id: y, type: Thing, properties: {name: [\"Y\"], size: [\"2\"], tags: [b]}}\n";

#[test]
fn merging_two_parts_is_a_superset_and_a_later_value_replaces_a_single_valued_one() {
    let c = case();
    let a = c.part("a.model.yaml", Y1);
    let b = c.part("b.model.yaml", Y2);
    let library = c.library(&[&a, &b]);
    run_check_command(Path::new("@m"), &library, &[]).unwrap_or_else(|d| panic!("{d:?}"));
    let size = rows(&library, "SELECT ?s WHERE { :y default:size ?s }");
    assert_eq!(
        size.trim(),
        "s\n2",
        "the later part's value replaces the earlier"
    );
    let tags = rows(
        &library,
        "SELECT ?t WHERE { :y default:tags ?t } ORDER BY ?t",
    );
    assert_eq!(
        tags.trim(),
        "t\na\nb",
        "a property that holds many keeps both"
    );
}

#[test]
fn the_order_of_the_library_decides_which_part_is_later() {
    let c = case();
    let a = c.part("a.model.yaml", Y1);
    let b = c.part("b.model.yaml", Y2);
    let library = c.library(&[&b, &a]);
    let size = rows(&library, "SELECT ?s WHERE { :y default:size ?s }");
    assert_eq!(
        size.trim(),
        "s\n1",
        "listing b before a makes a the later part"
    );
}

#[test]
fn a_property_only_one_part_states_is_kept() {
    let c = case();
    let a = c.part(
        "a.model.yaml",
        "  - {id: y, type: Thing, properties: {name: [\"Y\"], size: [\"1\"]}}\n",
    );
    let b = c.part(
        "b.model.yaml",
        "  - {id: y, type: Thing, properties: {name: [\"Y\"], tags: [b]}}\n",
    );
    let library = c.library(&[&a, &b]);
    let out = rows(
        &library,
        "SELECT ?s ?t WHERE { :y default:size ?s ; default:tags ?t }",
    );
    assert_eq!(out.trim(), "s,t\n1,b");
}

#[test]
fn two_values_in_one_part_are_still_an_error() {
    let c = case();
    let a = c.part(
        "a.model.yaml",
        "  - {id: y, type: Thing, properties: {name: [\"Y\"], size: [\"1\", \"2\"]}}\n",
    );
    let message = run_check_command(Path::new("@m"), &c.library(&[&a]), &[]).unwrap_err();
    assert!(
        message.diagnostics[0].message.contains("at most 1"),
        "{message:?}"
    );
}

#[test]
fn a_retraction_still_wins_over_every_merged_part() {
    let c = case();
    let a = c.part("a.model.yaml", Y1);
    let b = write_in(
        &c.dir,
        "b.model.yaml",
        "id: m\nschemas: [default:@t]\nretract: [y]\nelements:\n  - {id: z, type: Thing, properties: {name: [\"Z\"]}}\n",
    );
    let library = c.library(&[&a, &b]);
    let out = rows(&library, "SELECT ?e WHERE { ?e a default:Thing }");
    assert!(out.contains("#z") && !out.contains("#y"), "{out}");
}

#[test]
fn explain_names_each_overwritten_slot_and_the_file_that_won() {
    let c = case();
    let a = c.part("a.model.yaml", Y1);
    let b = c.part("b.model.yaml", Y2);
    let out = run_explain_targets(&["@m".to_string()], &c.library(&[&a, &b]), &[]).unwrap();
    assert!(out.contains("overwrites:"), "{out}");
    assert!(out.contains("size"), "{out}");
    assert!(out.contains("b.model.yaml"), "{out}");
    // Nothing is reported when the parts agree.
    let c2 = case();
    let a2 = c2.part("a.model.yaml", Y1);
    let b2 = c2.part("b.model.yaml", Y1);
    let out = run_explain_targets(&["@m".to_string()], &c2.library(&[&a2, &b2]), &[]).unwrap();
    assert!(out.contains("overwrites: []"), "{out}");
}

// ---- the order promise -------------------------------------------------------------------------------------------------
// Order now means something (the later part wins), so how a library expands is a promise: entries in the order
// written; each expands to its files in sorted path order (component by component, bytes within a component), hidden
// files skipped; a file already selected is not repeated.

fn parts_in_order(library: &[String]) -> Vec<String> {
    let out = run_explain_targets(&["@m".to_string()], library, &[]).unwrap();
    let lines: Vec<&str> = out.lines().collect();
    let mut files = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(value) = line.trim().trim_start_matches("- ").strip_prefix("file:") else {
            continue;
        };
        // A long path is folded onto the next line (`file: >-`).
        let path = match value.trim() {
            ">-" | ">" => lines[i + 1].trim(),
            other => other,
        };
        if path.contains(".model.") {
            files.push(path.rsplit('/').next().unwrap().to_string());
        }
    }
    files
}

#[test]
fn a_directory_and_a_glob_expand_in_byte_order_not_locale_order() {
    let c = case();
    for name in [
        "b.model.yaml",
        "C.model.yaml",
        "a.model.yaml",
        "0010-x.model.yaml",
        "0002-y.model.yaml",
    ] {
        c.part(name, Y1);
    }
    let by_directory = parts_in_order(&[
        c.schema.to_string_lossy().into_owned(),
        c.dir.to_string_lossy().into_owned(),
    ]);
    assert_eq!(
        by_directory,
        [
            "0002-y.model.yaml",
            "0010-x.model.yaml",
            "C.model.yaml",
            "a.model.yaml",
            "b.model.yaml"
        ],
        "digits, then capitals, then lower case: zero-padded sequence names sort in the order made"
    );
    let by_glob = parts_in_order(&[
        c.schema.to_string_lossy().into_owned(),
        c.dir.join("*.model.yaml").to_string_lossy().into_owned(),
    ]);
    assert_eq!(by_glob, by_directory);
}

#[test]
fn entries_are_taken_in_the_order_written_and_a_file_is_taken_once() {
    let c = case();
    let a = c.part("a.model.yaml", Y1);
    let b = c.part("b.model.yaml", Y1);
    let schema = c.schema.to_string_lossy().into_owned();
    let dir = c.dir.to_string_lossy().into_owned();
    // b is named first, then the whole directory: b keeps its first place, and is not listed again.
    let library = [schema, b.to_string_lossy().into_owned(), dir];
    assert_eq!(parts_in_order(&library), ["b.model.yaml", "a.model.yaml"]);
    let _ = a;
}

#[test]
fn hidden_files_are_not_part_of_a_library() {
    let c = case();
    c.part("a.model.yaml", Y1);
    c.part(".b.model.yaml", Y2);
    let library = [
        c.schema.to_string_lossy().into_owned(),
        c.dir.join("*.model.yaml").to_string_lossy().into_owned(),
    ];
    assert_eq!(parts_in_order(&library), ["a.model.yaml"]);
}
