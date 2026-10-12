//! Datatype ranges (`date`, `datetime`, `decimal`), element-valued properties
//! (`references:`), the `abstract` class flag, and `convert --to yaml|json`.

mod common;
use common::{scratch, write_in};
use gulliver::{
    ConvertTo, QueryFormat, QueryOptions, ViewOptions, run_check_command, run_convert_target_as,
    run_query_command, run_view_command,
};
use std::path::Path;

const SCHEMA: &str = r#"id: t
classes:
  - name: Thing
    abstract: true
  - name: Site
    extends: Thing
  - name: Unit
    extends: Thing
    properties:
      - {name: opened, range: date}
      - {name: stamp, range: datetime}
      - {name: cost, range: decimal}
      - {name: at, range: Site}
"#;

fn project(model_body: &str) -> (std::path::PathBuf, Vec<String>) {
    let dir = scratch();
    write_in(&dir, "t.schema.yaml", SCHEMA);
    write_in(
        &dir,
        "m.model.yaml",
        &format!("id: m\nschemas: [default:@t]\nelements:\n{model_body}"),
    );
    let library = vec![dir.join("*.yaml").to_string_lossy().into_owned()];
    (dir, library)
}

fn check(model_body: &str) -> Result<String, String> {
    let (_dir, library) = project(model_body);
    run_check_command(Path::new("@m"), &library, &[]).map_err(|d| {
        d.diagnostics
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

#[test]
fn well_formed_dates_decimals_and_references_check() {
    check(
        r#"  - id: s1
    type: Site
  - id: u1
    type: Unit
    properties: {opened: ["2019"], stamp: ["2019-04-01T10:30:00+01:00"], cost: ["-12.50"]}
    references: {at: [s1]}
  - id: u2
    type: Unit
    properties: {opened: ["2019-04"]}
  - id: u3
    type: Unit
    properties: {opened: ["2020-02-29"], stamp: ["2019-04"]}
"#,
    )
    .expect("should conform");
}

#[test]
fn malformed_dates_and_decimals_are_reported() {
    let message = check(
        r#"  - id: u1
    type: Unit
    properties: {opened: ["2019-13"], stamp: ["2019-04-01T25:00"], cost: ["1,5"]}
  - id: u2
    type: Unit
    properties: {opened: ["2019-02-29"]}
"#,
    )
    .unwrap_err();
    assert!(message.contains("\"2019-13\""), "{message}");
    assert!(message.contains("dateTime"), "{message}");
    assert!(message.contains("\"1,5\""), "{message}");
    assert!(message.contains("\"2019-02-29\""), "{message}");
}

#[test]
fn a_reference_must_point_at_the_right_kind_of_element() {
    let message = check(
        r#"  - id: u1
    type: Unit
  - id: u2
    type: Unit
    references: {at: [u1]}
  - id: u3
    type: Unit
    references: {at: [nowhere]}
"#,
    )
    .unwrap_err();
    assert!(message.contains("expected one of"), "{message}");
    assert!(message.contains("does not declare"), "{message}");
}

#[test]
fn a_literal_where_a_reference_belongs_is_reported() {
    let message =
        check("  - id: u1\n    type: Unit\n    properties: {at: [\"somewhere\"]}\n").unwrap_err();
    assert!(message.contains("should be a reference"), "{message}");
}

#[test]
fn an_element_typed_with_an_abstract_class_is_reported_with_the_concrete_choices() {
    let message = check("  - id: x\n    type: Thing\n").unwrap_err();
    assert!(message.contains("abstract"), "{message}");
    assert!(message.contains("Site, Unit"), "{message}");
}

#[test]
fn a_reference_is_a_direct_triple_a_query_can_follow() {
    let (_dir, library) = project(
        "  - id: s1\n    type: Site\n  - id: u1\n    type: Unit\n    references: {at: [s1]}\n",
    );
    let out = run_query_command(
        Path::new("@m"),
        &QueryOptions {
            library,
            sparql: Some("SELECT ?u ?s WHERE { ?u default:at ?s }".to_string()),
            format: QueryFormat::Csv,
            ..QueryOptions::default()
        },
    )
    .unwrap_or_else(|d| panic!("{d:?}"));
    assert!(out.contains("#u1,") && out.contains("#s1"), "{out}");
}

#[test]
fn a_view_draws_a_reference_as_an_edge() {
    let (_dir, library) = project(
        "  - id: s1\n    type: Site\n  - id: u1\n    type: Unit\n    references: {at: [s1]}\n",
    );
    let out = run_view_command(
        Path::new("@m"),
        &ViewOptions {
            library,
            format: gulliver::ViewFormat::Mermaid,
            ..ViewOptions::default()
        },
    )
    .unwrap_or_else(|d| panic!("{d:?}"));
    assert!(out.contains("-->") && out.contains("at"), "{out}");
}

#[test]
fn convert_to_yaml_and_json_round_trips_a_document() {
    let (dir, library) = project("  - id: s1\n    type: Site\n");
    let json = run_convert_target_as(
        &dir.join("m.model.yaml"),
        gulliver::model::files::Kind::Model,
        &library,
        ConvertTo::Json,
    )
    .unwrap_or_else(|d| panic!("{d:?}"));
    assert!(json.trim_start().starts_with('{'), "{json}");
    // The JSON, as a model of its own, checks the same way.
    write_in(
        &dir,
        "j.model.json",
        &json.replace("\"id\": \"m\"", "\"id\": \"j\""),
    );
    let out = run_check_command(Path::new("@j"), &library_for(&dir), &[])
        .unwrap_or_else(|d| panic!("{d:?}"));
    assert!(out.contains("element_count: 1"), "{out}");
    let yaml = run_convert_target_as(
        &dir.join("t.schema.yaml"),
        gulliver::model::files::Kind::Schema,
        &library,
        ConvertTo::Yaml,
    )
    .unwrap_or_else(|d| panic!("{d:?}"));
    assert!(yaml.contains("abstract: true"), "{yaml}");
    assert!(!yaml.contains("required: false"), "{yaml}");
}

fn library_for(dir: &Path) -> Vec<String> {
    vec![
        dir.join("*.yaml").to_string_lossy().into_owned(),
        dir.join("*.json").to_string_lossy().into_owned(),
    ]
}

#[test]
fn convert_to_json_refuses_several_files() {
    let (dir, library) = project("  - id: s1\n    type: Site\n");
    write_in(&dir, "m2.model.yaml", "id: m\nschemas: [default:@t]\n");
    let error = run_convert_target_as(
        Path::new("@m"),
        gulliver::model::files::Kind::Model,
        &library,
        ConvertTo::Json,
    )
    .unwrap_err();
    assert!(error.diagnostics[0].message.contains("one document"));
}

#[test]
fn a_link_adds_a_reference_to_an_element_declared_in_an_import() {
    let (dir, library) = project("  - id: s1\n    type: Site\n  - id: u1\n    type: Unit\n");
    write_in(
        &dir,
        "c.model.yaml",
        "id: c\nschemas: [default:@t]\nimports: [base:@m]\nelements:\n  - id: s2\n    type: Site\n\
         links:\n  - {source: \"base:u1\", property: at, target: s2}\n",
    );
    let out = run_query_command(
        Path::new("@c"),
        &QueryOptions {
            library: library.clone(),
            sparql: Some("SELECT ?u ?s WHERE { ?u default:at ?s }".to_string()),
            format: QueryFormat::Csv,
            ..QueryOptions::default()
        },
    )
    .unwrap_or_else(|d| panic!("{d:?}"));
    assert!(
        out.contains("model/m#u1,") && out.contains("model/c#s2"),
        "{out}"
    );
    // …and it is checked like any other reference: a Unit is not a Site.
    write_in(
        &dir,
        "d.model.yaml",
        "id: d\nschemas: [default:@t]\nimports: [base:@m]\n\
         links:\n  - {source: \"base:u1\", property: at, target: \"base:u1\"}\n",
    );
    let message = run_check_command(Path::new("@d"), &library, &[]).unwrap_err();
    assert!(
        message.diagnostics[0].message.contains("expected one of"),
        "{message:?}"
    );
}
