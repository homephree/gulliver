//! `dev_log/Retraction.md`, steps R2 and R3: taking away less than a whole element, and putting back.
//!
//! - `unset:` takes every value of a property, or one, from an element that stays.
//! - `unlink:` takes one link, written as the `links:` or `references:` entry that made it.
//! - `restore:` puts back what the imports say of an element an earlier part of the id retracted.
//!
//! All three follow the library order, as `retract:` does: they remove what the imports and earlier parts
//! assert, and what the same part or a later one asserts stands.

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
      - {name: name, range: string}
      - {name: size, range: integer}
      - {name: tags, range: string, multivalued: true}
relationships:
  - {name: uses, source: [Thing], target: [Thing]}
"#;

/// The baseline: `base`, three things, `x` uses `z`, `w` has two tags.
const BASE: &str = r#"id: base
schemas: [default:@t]
elements:
  - {id: x, type: Thing, properties: {name: X}, references: {uses: [z]}}
  - {id: z, type: Thing, properties: {name: Z}}
  - {id: w, type: Thing, properties: {name: W, tags: [a, b]}}
"#;

struct Case {
    dir: PathBuf,
}

fn case() -> Case {
    let dir = scratch();
    write_in(&dir, "t.schema.yaml", SCHEMA);
    write_in(&dir, "base.model.yaml", BASE);
    Case { dir }
}

impl Case {
    /// A part of the change set `c`, which imports `base`. Parts are read in file-name order.
    fn part(&self, name: &str, body: &str) -> PathBuf {
        write_in(
            &self.dir,
            name,
            &format!("id: c\nschemas: [default:@t]\nimports: [base:@base]\n{body}"),
        )
    }
    fn library(&self) -> Vec<String> {
        vec![self.dir.to_string_lossy().into_owned()]
    }
    fn rows(&self, id: &str, sparql: &str) -> String {
        run_query_command(
            Path::new(&format!("@{id}")),
            &QueryOptions {
                library: self.library(),
                sparql: Some(sparql.to_string()),
                format: QueryFormat::Csv,
                ..QueryOptions::default()
            },
        )
        .unwrap_or_else(|d| panic!("{d:?}"))
    }
    /// The tags of `w`, sorted, as `c` sees them.
    fn tags(&self) -> String {
        self.tags_in("c")
    }
    fn tags_in(&self, id: &str) -> String {
        let out = self.rows(
            id,
            "SELECT ?t WHERE { <https://humphries.tech/model/base#w> default:tags ?t } ORDER BY ?t",
        );
        out.lines().skip(1).collect::<Vec<_>>().join(",")
    }
    /// What `x` uses, as `c` sees it.
    fn used_by_x(&self) -> String {
        let out = self.rows(
            "c",
            "SELECT ?o WHERE { <https://humphries.tech/model/base#x> default:uses ?o } ORDER BY ?o",
        );
        out.lines()
            .skip(1)
            .map(|iri| iri.rsplit('#').next().unwrap())
            .collect::<Vec<_>>()
            .join(",")
    }
    fn error(&self) -> String {
        let problem = run_check_command(Path::new("@c"), &self.library(), &[])
            .expect_err("the change set should not load");
        format!("{problem:?}")
    }
    fn explain(&self) -> String {
        run_explain_targets(&["@c".to_string()], &self.library(), &[])
            .unwrap_or_else(|d| panic!("{d:?}"))
    }
}

// ---------------------------------------------------------------------
// unset
// ---------------------------------------------------------------------

#[test]
fn unset_takes_one_value_and_leaves_the_element_and_its_other_values() {
    let c = case();
    c.part(
        "c1.model.yaml",
        "unset:\n  - {id: \"base:w\", property: tags, value: a}\n",
    );
    assert_eq!(c.tags(), "b");
    let name = c.rows(
        "c",
        "SELECT ?n WHERE { <https://humphries.tech/model/base#w> default:name ?n }",
    );
    assert!(name.contains('W'), "{name}");
}

#[test]
fn unset_without_a_value_takes_every_value_of_the_property() {
    let c = case();
    c.part(
        "c1.model.yaml",
        "unset:\n  - {id: \"base:w\", property: tags}\n",
    );
    assert_eq!(c.tags(), "");
}

#[test]
fn unset_changes_the_id_that_declares_it_and_not_the_one_it_imports() {
    let c = case();
    c.part(
        "c1.model.yaml",
        "unset:\n  - {id: \"base:w\", property: tags, value: a}\n",
    );
    assert_eq!(c.tags_in("base"), "a,b");
}

#[test]
fn a_value_written_as_a_number_matches_the_value_as_text() {
    let c = case();
    c.part(
        "c1.model.yaml",
        "elements:\n  - {id: n, type: Thing, properties: {tags: [7, 8]}}\n",
    );
    c.part(
        "c2.model.yaml",
        "unset:\n  - {id: n, property: tags, value: 7}\n",
    );
    let out = c.rows("c", "SELECT ?t WHERE { :n default:tags ?t }");
    assert_eq!(out.lines().skip(1).collect::<Vec<_>>(), ["8"], "{out}");
}

#[test]
fn what_the_same_part_sets_after_an_unset_stands() {
    // Within a part the order is: restore, take away, assert. So this replaces the tags.
    let c = case();
    c.part(
        "c1.model.yaml",
        "elements:\n  - {id: n, type: Thing, properties: {tags: [old, older]}}\n",
    );
    c.part(
        "c2.model.yaml",
        "unset:\n  - {id: n, property: tags}\nelements:\n  - {id: n, type: Thing, properties: {tags: [new]}}\n",
    );
    let out = c.rows("c", "SELECT ?t WHERE { :n default:tags ?t }");
    assert_eq!(out.lines().skip(1).collect::<Vec<_>>(), ["new"], "{out}");
}

#[test]
fn what_a_later_part_sets_after_an_unset_stands() {
    let c = case();
    c.part(
        "c1.model.yaml",
        "unset:\n  - {id: \"base:w\", property: tags, value: a}\n",
    );
    c.part(
        "c2.model.yaml",
        "elements:\n  - {id: n, type: Thing}\nunset:\n  - {id: \"base:w\", property: tags, value: b}\n",
    );
    assert_eq!(c.tags(), "", "each part took one of the two");
}

#[test]
fn an_unset_that_matches_nothing_is_an_error() {
    let c = case();
    c.part(
        "c1.model.yaml",
        "unset:\n  - {id: \"base:w\", property: tags, value: zzz}\n",
    );
    let error = c.error();
    assert!(error.contains("unset entry"), "{error}");
    assert!(error.contains("matches nothing"), "{error}");
}

#[test]
fn an_unset_names_its_property_by_a_schema_label_this_model_declares() {
    let c = case();
    c.part(
        "c1.model.yaml",
        "unset:\n  - {id: \"base:w\", property: \"nope:tags\"}\n",
    );
    let error = c.error();
    assert!(error.contains("schema label \\\"nope\\\""), "{error}");
}

// ---------------------------------------------------------------------
// unlink
// ---------------------------------------------------------------------

#[test]
fn unlink_takes_one_link_and_leaves_both_ends() {
    let c = case();
    c.part(
        "c1.model.yaml",
        "unlink:\n  - {source: \"base:x\", property: uses, target: \"base:z\"}\n",
    );
    assert_eq!(c.used_by_x(), "");
    run_check_command(Path::new("@c"), &c.library(), &[]).unwrap_or_else(|d| panic!("{d:?}"));
    let things = c.rows("c", "SELECT ?e WHERE { ?e a default:Thing }");
    assert!(things.contains("#x") && things.contains("#z"), "{things}");
}

#[test]
fn unlink_takes_back_a_link_an_earlier_part_added() {
    let c = case();
    c.part(
        "c1.model.yaml",
        "links:\n  - {source: \"base:x\", property: uses, target: \"base:w\"}\n",
    );
    assert_eq!(c.used_by_x(), "w,z");
    c.part(
        "c2.model.yaml",
        "unlink:\n  - {source: \"base:x\", property: uses, target: \"base:w\"}\n",
    );
    assert_eq!(c.used_by_x(), "z");
}

#[test]
fn a_part_that_unlinks_and_links_moves_the_link() {
    let c = case();
    c.part(
        "c1.model.yaml",
        "unlink:\n  - {source: \"base:x\", property: uses, target: \"base:z\"}\nlinks:\n  - {source: \"base:x\", property: uses, target: \"base:w\"}\n",
    );
    assert_eq!(c.used_by_x(), "w");
}

#[test]
fn an_unlink_that_matches_no_link_is_an_error() {
    let c = case();
    c.part(
        "c1.model.yaml",
        "unlink:\n  - {source: \"base:z\", property: uses, target: \"base:x\"}\n",
    );
    let error = c.error();
    assert!(error.contains("unlink entry"), "{error}");
    assert!(error.contains("matches nothing"), "{error}");
}

// ---------------------------------------------------------------------
// restore
// ---------------------------------------------------------------------

#[test]
fn restore_puts_back_an_imported_element_an_earlier_part_retracted() {
    let c = case();
    c.part("c1.model.yaml", "retract: [\"base:w\"]\n");
    assert_eq!(c.tags(), "");
    c.part("c2.model.yaml", "restore: [\"base:w\"]\n");
    assert_eq!(c.tags(), "a,b");
}

#[test]
fn restore_puts_back_what_an_unset_and_an_unlink_took() {
    let c = case();
    c.part(
        "c1.model.yaml",
        "unset:\n  - {id: \"base:w\", property: tags, value: a}\nunlink:\n  - {source: \"base:x\", property: uses, target: \"base:z\"}\n",
    );
    c.part("c2.model.yaml", "restore: [\"base:w\", \"base:x\"]\n");
    assert_eq!(c.tags(), "a,b");
    assert_eq!(c.used_by_x(), "z");
}

#[test]
fn restore_brings_back_what_the_imports_say_not_what_this_models_parts_added() {
    let c = case();
    c.part(
        "c1.model.yaml",
        "links:\n  - {source: \"base:x\", property: uses, target: \"base:w\"}\n",
    );
    c.part("c2.model.yaml", "retract: [\"base:x\"]\n");
    c.part("c3.model.yaml", "restore: [\"base:x\"]\n");
    assert_eq!(c.used_by_x(), "z", "the link c1 added is not an import's");
}

#[test]
fn a_later_part_may_retract_again_what_was_restored() {
    let c = case();
    c.part("c1.model.yaml", "retract: [\"base:w\"]\n");
    c.part("c2.model.yaml", "restore: [\"base:w\"]\n");
    c.part(
        "c3.model.yaml",
        "unset:\n  - {id: \"base:w\", property: tags, value: b}\n",
    );
    assert_eq!(c.tags(), "a");
}

#[test]
fn a_part_restores_before_it_takes_away() {
    let c = case();
    c.part("c1.model.yaml", "retract: [\"base:w\"]\n");
    c.part(
        "c2.model.yaml",
        "restore: [\"base:w\"]\nunset:\n  - {id: \"base:w\", property: tags, value: a}\n",
    );
    assert_eq!(c.tags(), "b");
}

#[test]
fn a_restore_that_undoes_nothing_is_an_error() {
    let c = case();
    c.part("c1.model.yaml", "restore: [\"base:w\"]\n");
    let error = c.error();
    assert!(error.contains("undoes nothing"), "{error}");
}

#[test]
fn a_restore_in_the_part_that_retracts_undoes_nothing() {
    let c = case();
    c.part(
        "c1.model.yaml",
        "retract: [\"base:w\"]\nrestore: [\"base:w\"]\n",
    );
    let error = c.error();
    assert!(error.contains("undoes nothing"), "{error}");
}

#[test]
fn a_restore_of_this_models_own_element_is_an_error_that_says_to_declare_it_again() {
    let c = case();
    c.part("c1.model.yaml", "elements:\n  - {id: n, type: Thing}\n");
    c.part("c2.model.yaml", "retract: [n]\n");
    c.part("c3.model.yaml", "restore: [n]\n");
    let error = c.error();
    assert!(error.contains("declare it again"), "{error}");
}

// ---------------------------------------------------------------------
// Reports
// ---------------------------------------------------------------------

#[test]
fn explain_reports_each_entry_with_its_kind_and_what_it_removed_or_put_back() {
    let c = case();
    c.part(
        "c1.model.yaml",
        "retract: [\"base:z\"]\nunset:\n  - {id: \"base:w\", property: tags, value: a}\nunlink:\n  - {source: \"base:x\", property: uses, target: \"base:z\"}\n",
    );
    c.part("c2.model.yaml", "restore: [\"base:w\"]\n");
    let out = c.explain();
    for expected in [
        "kind: element",
        "kind: value",
        "kind: link",
        "kind: restore",
        "base:w.tags = \"a\"",
        "base:x -uses-> base:z",
        "restored:",
        "a later part restores what the imports say of it",
    ] {
        assert!(
            out.contains(expected) || out.contains(&expected.replace('"', "\\\"")),
            "missing {expected:?} in:\n{out}"
        );
    }
}
