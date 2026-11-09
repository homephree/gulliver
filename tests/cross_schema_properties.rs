//! A class in one schema that extends a class of another: its parent's properties are written with the parent's schema label.
//!
//! The compiler puts a property key in the namespace of the element's own type, so a subclass's inherited property landed in the subclass's
//! namespace, where the parent's shape never looks. A key may now be `label:name`, naming the schema (as this model's `schemas:` labels it).
//! Found by an architect building framework schemas on top of a base schema; see `gulliver doc yaml-model`, "Property keys".

mod common;
use common::{scratch, write_in};
use std::process::{Command, Output};

const BASE: &str = "id: base\nclasses:\n  - name: Thing\n    properties:\n      - {name: name, range: string, required: true}\n  - name: Owner\n    extends: Thing\n";
const WIDGETS: &str = "id: widgets\nimports: [b:@base]\nclasses:\n  - name: Widget\n    extends: b:Thing\n    properties:\n      - {name: colour, range: string, required: true}\n      - {name: ownedBy, range: b:Owner}\n";

fn project(widget_name_key: &str) -> String {
    let dir = scratch();
    write_in(&dir, "base.schema.yaml", BASE);
    write_in(&dir, "widgets.schema.yaml", WIDGETS);
    write_in(
        &dir,
        "m.model.yaml",
        &format!(
            "id: m\nschemas: [default:@widgets, b:@base]\nelements:\n  - {{id: o1, type: b:Owner, properties: {{name: [Acme]}}}}\n  - {{id: w1, type: Widget, properties: {{{widget_name_key}: [Sprocket], colour: [red]}}, references: {{ownedBy: [o1]}}}}\n"
        ),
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

#[test]
fn an_inherited_property_written_with_the_parents_label_satisfies_the_parents_shape() {
    let lib = project("\"b:name\"");
    let checked = run(&["check", "@m"], &lib);
    assert!(checked.status.success(), "{}", out(&checked));
    assert!(!out(&checked).contains("diagnostics"), "{}", out(&checked));
}

#[test]
fn the_key_lands_in_the_parents_namespace_and_a_bare_key_in_the_types_own() {
    let lib = project("\"b:name\"");
    let q = "SELECT ?p WHERE { :w1 ?p ?o } ORDER BY ?p";
    let rows = out(&run(
        &["query", "@m", "--sparql", q, "--format", "csv"],
        &lib,
    ));
    assert!(rows.contains("schema/base#name"), "{rows}");
    assert!(rows.contains("schema/widgets#colour"), "{rows}");
    assert!(!rows.contains("schema/widgets#name"), "{rows}");
}

#[test]
fn without_the_label_the_check_fails_and_says_what_to_do() {
    let lib = project("name");
    let checked = run(&["check", "@m"], &lib);
    assert!(!checked.status.success());
    let text = out(&checked);
    assert!(
        text.contains("has 0 value(s) for https://humphries.tech/schema/base#name"),
        "{text}"
    );
    assert!(
        text.contains("it has a value for https://humphries.tech/schema/widgets#name instead"),
        "{text}"
    );
    assert!(
        text.contains("write the key with that schema's label"),
        "{text}"
    );
}

#[test]
fn a_label_the_model_does_not_declare_is_refused_naming_the_labels_it_has() {
    let lib = project("\"zz:name\"");
    let checked = run(&["check", "@m"], &lib);
    assert!(!checked.status.success());
    let text = out(&checked);
    assert!(text.contains("uses the schema label"), "{text}");
    assert!(
        text.contains("zz") && text.contains("does not declare"),
        "{text}"
    );
    assert!(text.contains("labels: b, default"), "{text}");
}

#[test]
fn a_qualified_key_survives_a_round_trip_through_convert() {
    let lib = project("\"b:name\"");
    let yaml = out(&run(&["convert", "model", "@m", "--to", "yaml"], &lib));
    assert!(yaml.contains("\"b:name\":"), "{yaml}");
}
