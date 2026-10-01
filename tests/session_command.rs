//! Integration tests for `gulliver::session::Session` — the shared core
//! behind the REPL and MCP server (Roadmap item 7). Exercises the
//! operations directly, the same way the REPL/MCP layers themselves will,
//! rather than through either front end.

use gulliver::session::{SchemaLabel, Session};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn a_freshly_built_change_set_checks_cleanly() {
    let mut session = Session::new();
    session
        .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
        .expect("schema file exists");
    session.set_id("session-fresh-test");
    session.set_namespace("https://example.org/session-fresh-test#");
    session
        .add_element("actor1", "BusinessActor", BTreeMap::new())
        .expect("first use of this id should succeed");

    let summary = session
        .check()
        .expect("a well-formed change set should check cleanly");
    assert_eq!(summary.model_id, "session-fresh-test");
    assert_eq!(summary.element_count, 1);
    assert_eq!(summary.relationship_count, 0);
}

#[test]
fn adding_the_same_id_twice_is_rejected() {
    let mut session = Session::new();
    session
        .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
        .unwrap();
    session
        .add_element("actor1", "BusinessActor", BTreeMap::new())
        .unwrap();

    let error = session
        .add_element("actor1", "BusinessActor", BTreeMap::new())
        .expect_err("a duplicate id should be rejected immediately, not deferred to check");
    assert!(error.message.contains("already added this session"));
}

#[test]
fn deleting_a_session_added_element_removes_it() {
    let mut session = Session::new();
    session
        .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
        .unwrap();
    session
        .add_element("actor1", "BusinessActor", BTreeMap::new())
        .unwrap();

    session
        .delete("actor1")
        .expect("a session-added element should be deletable");
    assert_eq!(session.list().element_count, 0);
}

#[test]
fn deleting_something_never_added_this_session_suggests_retract() {
    let mut session = Session::new();
    let error = session
        .delete("not-mine")
        .expect_err("deleting an id this session never added should be rejected");
    assert!(error.message.contains("use `retract` instead"));
}

#[test]
fn retracting_a_session_added_id_suggests_delete() {
    let mut session = Session::new();
    session
        .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
        .unwrap();
    session
        .add_element("actor1", "BusinessActor", BTreeMap::new())
        .unwrap();

    let error = session
        .retract("actor1")
        .expect_err("retracting something added this session should be rejected");
    assert!(error.message.contains("use `delete` instead"));
}

#[test]
fn loading_a_nonexistent_path_is_rejected_immediately() {
    let mut session = Session::new();
    let error = session
        .load_model(Path::new("/does/not/exist.yaml"), None)
        .expect_err("a nonexistent path should be rejected without waiting for check");
    assert!(error.message.contains("failed to read"));
}

#[test]
fn use_default_does_not_retroactively_reinterpret_earlier_elements() {
    // The eager-qualification design's whole point: actor1 is added while
    // archimate-lite is the default, then fhir-lite becomes the default —
    // if actor1's type were stored bare instead of pre-qualified, it would
    // now incorrectly try to resolve as fhir:BusinessActor (undeclared)
    // and fail to check.
    let mut session = Session::new();
    session
        .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
        .unwrap();
    session
        .load_schema(
            &fixture("fhir-lite.schema.yaml"),
            SchemaLabel::Named("fhir".to_string()),
        )
        .unwrap();
    session.set_id("use-default-test");
    session.set_namespace("https://example.org/use-default-test#");

    session
        .add_element("actor1", "BusinessActor", BTreeMap::new())
        .unwrap();

    session.use_default("fhir").expect("fhir is a loaded label");

    let mut patient_props = BTreeMap::new();
    patient_props.insert("name".to_string(), vec!["Jones".to_string()]);
    session
        .add_element("patient1", "Patient", patient_props)
        .unwrap();

    let summary = session
        .check()
        .expect("both elements should still resolve against their own original default");
    assert_eq!(summary.element_count, 2);
}

#[test]
fn use_default_rejects_an_unknown_label() {
    let mut session = Session::new();
    session
        .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
        .unwrap();
    let error = session
        .use_default("ghost")
        .expect_err("a label nothing was loaded under should be rejected");
    assert!(error.message.contains("no loaded schema has label"));
}

#[test]
fn a_change_set_can_reach_a_labeled_import_without_sharing_its_namespace() {
    let mut session = Session::new();
    session
        .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
        .unwrap();
    session
        .load_model(&fixture("hospital-baseline.yaml"), Some("baseline"))
        .unwrap();
    session.set_id("session-retract-test");
    session.set_namespace("https://example.org/session-retract-test#");

    session.retract("baseline:ambulance-clinician").unwrap();
    session.retract("baseline:serving-1").unwrap();
    session
        .add_element("paramedic", "BusinessActor", BTreeMap::new())
        .unwrap();
    session
        .add_relationship(
            "serving-2",
            "serving",
            "baseline:summary-service",
            "paramedic",
        )
        .unwrap();

    let summary = session
        .check()
        .expect("a labeled retraction plus a cross-import relationship should check cleanly");
    // baseline's cap-integrated-record + summary-service survive,
    // ambulance-clinician is retracted, paramedic is this session's own.
    assert_eq!(summary.element_count, 3);
    // baseline's serving-1 is retracted; serving-2 is this session's own.
    assert_eq!(summary.relationship_count, 1);
}

#[test]
fn save_writes_a_file_that_checks_cleanly_through_the_ordinary_pipeline() {
    let mut session = Session::new();
    session
        .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
        .unwrap();
    session.set_id("session-save-test");
    session.set_namespace("https://example.org/session-save-test#");
    session
        .add_element("actor1", "BusinessActor", BTreeMap::new())
        .unwrap();
    session.note("added actor1 by hand");

    let path = std::env::temp_dir().join("gulliver_session_save_test.yaml");
    session
        .save(&path)
        .expect("saving to a writable path should succeed");

    let summary = gulliver::run_model_check_command(&path, &[])
        .expect("the saved file should check cleanly through the ordinary CLI pipeline");
    assert_eq!(summary.model_id, "session-save-test");
    assert_eq!(summary.element_count, 1);
    assert_eq!(summary.log, vec!["added actor1 by hand".to_string()]);
}

#[test]
fn list_reports_the_current_state() {
    let mut session = Session::new();
    session
        .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
        .unwrap();
    session
        .add_element("actor1", "BusinessActor", BTreeMap::new())
        .unwrap();
    session.retract("some-base-id").unwrap();

    let summary = session.list();
    assert_eq!(summary.schemas.len(), 1);
    assert_eq!(summary.element_count, 1);
    assert_eq!(summary.relationship_count, 0);
    assert_eq!(summary.retract, vec!["some-base-id".to_string()]);
}

#[test]
fn show_renders_the_full_accumulated_content_as_yaml() {
    let mut session = Session::new();
    session
        .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
        .unwrap();
    session.set_id("show-test");
    session
        .add_element("actor1", "BusinessActor", BTreeMap::new())
        .unwrap();

    let yaml = session
        .show()
        .expect("a valid session should render as YAML");
    assert!(yaml.contains("id: show-test"));
    assert!(yaml.contains("actor1"));
    // The derived prefix maps must never leak into what's shown, only
    // what was actually authored (schemas:/elements:/etc).
    assert!(!yaml.contains("import_prefixes"));
}

#[test]
fn describe_schema_renders_a_yaml_schema_files_own_content() {
    let session = Session::new();
    let yaml = session
        .describe_schema(fixture("archimate-lite.schema.yaml").to_str().unwrap())
        .expect("an existing schema file should describe cleanly");
    assert!(yaml.contains("id: archimate-lite"));
    assert!(yaml.contains("Capability"));
    assert!(yaml.contains("BusinessActor"));
}

#[test]
fn describe_schema_returns_raw_text_for_a_turtle_schema() {
    let session = Session::new();
    let yaml = session
        .describe_schema(fixture("archimate-lite.schema.ttl").to_str().unwrap())
        .expect("an existing Turtle schema should describe cleanly too");
    // No YAML envelope to parse it into — the raw Turtle comes back as-is.
    assert!(yaml.contains("@prefix"));
}

#[test]
fn describe_schema_reports_a_missing_file_clearly() {
    let session = Session::new();
    let error = session
        .describe_schema("/does/not/exist.yaml")
        .expect_err("a nonexistent schema file should be reported, not panic");
    assert!(error.message.contains("failed to read"));
}

#[test]
fn describe_schema_by_a_loaded_label_finds_the_same_content_as_by_path() {
    let mut session = Session::new();
    session
        .load_schema(
            &fixture("fhir-lite.schema.yaml"),
            SchemaLabel::Named("fhir".to_string()),
        )
        .unwrap();

    let yaml = session
        .describe_schema("fhir")
        .expect("a label loaded this session should resolve to its schema's own content");
    assert!(yaml.contains("id: fhir-lite"));
    assert!(yaml.contains("Patient"));
}

#[test]
fn describe_model_renders_a_model_files_own_content_without_resolving_its_imports() {
    let session = Session::new();
    let yaml = session
        .describe_model(fixture("hospital-plus-telehealth.yaml").to_str().unwrap())
        .expect("an existing model file should describe cleanly");
    assert!(yaml.contains("id: hospital-plus-telehealth"));
    assert!(yaml.contains("telehealth-portal"));
    // hospital-plus-telehealth.yaml imports hospital-baseline.yaml (which
    // declares ambulance-clinician among its own elements) but never
    // mentions that element itself, directly or indirectly — describe is
    // shallow, it must not resolve/inline the import's own elements.
    assert!(!yaml.contains("ambulance-clinician"));
}

#[test]
fn describe_model_by_a_loaded_label_finds_the_same_content_as_by_path() {
    let mut session = Session::new();
    session
        .load_model(&fixture("hospital-baseline.yaml"), Some("baseline"))
        .unwrap();

    let yaml = session
        .describe_model("baseline")
        .expect("a label loaded this session should resolve to its model's own content");
    assert!(yaml.contains("id: hospital-baseline"));
    assert!(yaml.contains("ambulance-clinician"));
}

#[test]
fn describe_resolves_a_schema_label_without_naming_schema_or_model() {
    let mut session = Session::new();
    session
        .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
        .unwrap();

    let yaml = session
        .describe("default")
        .expect("a loaded schema label should resolve with the unified `describe`");
    assert!(yaml.contains("id: archimate-lite"));
}

#[test]
fn describe_resolves_a_model_label_without_naming_schema_or_model() {
    let mut session = Session::new();
    session
        .load_model(&fixture("hospital-baseline.yaml"), Some("baseline"))
        .unwrap();

    let yaml = session
        .describe("baseline")
        .expect("a loaded import label should resolve with the unified `describe`");
    assert!(yaml.contains("ambulance-clinician"));
}

#[test]
fn describe_resolves_a_session_added_id_without_naming_id() {
    let mut session = Session::new();
    session
        .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
        .unwrap();
    session
        .add_element("actor1", "BusinessActor", BTreeMap::new())
        .unwrap();

    let yaml = session
        .describe("actor1")
        .expect("a session-added id should resolve with the unified `describe`");
    assert!(yaml.contains("id: actor1"));
}

#[test]
fn describe_falls_back_to_a_schema_or_model_path() {
    let session = Session::new();

    let schema_yaml = session
        .describe(fixture("archimate-lite.schema.yaml").to_str().unwrap())
        .expect("an unloaded schema path should still resolve");
    assert!(schema_yaml.contains("id: archimate-lite"));

    let model_yaml = session
        .describe(fixture("hospital-baseline.yaml").to_str().unwrap())
        .expect("an unloaded model path should still resolve");
    assert!(model_yaml.contains("ambulance-clinician"));
}

#[test]
fn describe_reports_clearly_when_nothing_matches() {
    let session = Session::new();
    let error = session
        .describe("nonexistent-thing")
        .expect_err("an unknown label/id/path should be reported, not silently empty");
    assert!(error.message.contains("nonexistent-thing"));
}

#[test]
fn a_fresh_session_with_no_namespace_set_can_still_add_view_and_check() {
    // The reported repro: load a schema, add an element of one of its
    // types, and try to look at or check it — all with no `set
    // namespace` step at all, which used to crash with a Turtle parse
    // error ("No scheme found in an absolute IRI") the instant anything
    // tried to ingest the change set's empty-namespace `@prefix : <> .`.
    let mut session = Session::new();
    session
        .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
        .unwrap();
    session
        .add_element(
            "e1",
            "ApplicationComponent",
            [("name".to_string(), vec!["Foo".to_string()])]
                .into_iter()
                .collect(),
        )
        .unwrap();

    session
        .view(false, &[], gulliver::model::view::RawSelection::default())
        .expect("a fresh session's own content should be viewable with no namespace set");
    let summary = session
        .check()
        .expect("a fresh session's own content should check cleanly with no namespace set");
    assert_eq!(summary.element_count, 1);
}

#[test]
fn a_session_that_only_imports_a_schemad_model_checks_without_its_own_schema() {
    // The exact reported repro: `load model <path>` then `check`, with
    // no `load schema` at all — the session's own change set adds
    // nothing and names no schema of its own, but the model it imports
    // (hospital-baseline.yaml) already has one. This used to fail with
    // "`schemas:` must name exactly one `default` entry", even though
    // this session has no bare `type:` of its own that would ever need
    // one. Namespace matches the baseline's own — an unlabeled import
    // must share it (see `derive_import_labels`), and this session adds
    // nothing of its own that would want a distinct identity anyway.
    let mut session = Session::new();
    session
        .load_model(&fixture("hospital-baseline.yaml"), None)
        .unwrap();
    session.set_id("pure-import-test");
    session.set_namespace("https://example.org/hospital#");

    let summary = session.check().expect(
        "a change set that only imports an already-schema'd model needs no default of its own",
    );
    assert_eq!(summary.element_count, 3);
    assert_eq!(summary.relationship_count, 1);
}

#[test]
fn describe_id_renders_a_session_added_elements_own_declaration() {
    let mut session = Session::new();
    session
        .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
        .unwrap();
    session
        .add_element("actor1", "BusinessActor", BTreeMap::new())
        .unwrap();

    let yaml = session
        .describe_id("actor1")
        .expect("a session-added element should describe cleanly");
    assert!(yaml.contains("id: actor1"));
    assert!(yaml.contains("BusinessActor"));
}

#[test]
fn describe_id_reaches_into_a_labeled_imports_own_file() {
    let mut session = Session::new();
    session
        .load_model(&fixture("hospital-baseline.yaml"), Some("baseline"))
        .unwrap();

    let yaml = session
        .describe_id("baseline:ambulance-clinician")
        .expect("an id declared directly in a labeled import's own file should describe cleanly");
    assert!(yaml.contains("id: ambulance-clinician"));
}

#[test]
fn describe_id_reports_an_unknown_label_clearly() {
    let session = Session::new();
    let error = session
        .describe_id("ghost:foo")
        .expect_err("a label nothing was loaded under should be rejected");
    assert!(error.message.contains("no loaded import has label"));
}

#[test]
fn describe_id_reports_a_bare_id_not_added_this_session() {
    let session = Session::new();
    let error = session
        .describe_id("nope")
        .expect_err("an id this session never added should be rejected, not panic");
    assert!(error.message.contains("was not added this session"));
}

#[test]
fn describe_id_does_not_walk_a_labeled_imports_own_further_imports() {
    // hospital-plus-telehealth.yaml imports hospital-baseline.yaml and
    // adds telehealth-portal itself — describe_id on a labeled import
    // only ever reads that one file's own declared content, so an id
    // that exists only via *its* further imports must not be found here.
    let mut session = Session::new();
    session
        .load_model(&fixture("hospital-plus-telehealth.yaml"), Some("plus"))
        .unwrap();

    let yaml = session
        .describe_id("plus:telehealth-portal")
        .expect("an id declared directly in the labeled file itself should describe cleanly");
    assert!(yaml.contains("id: telehealth-portal"));

    let error = session.describe_id("plus:ambulance-clinician").expect_err(
        "an id only reachable via the labeled file's own further imports should not be found",
    );
    assert!(error.message.contains("further imports"));
}

#[test]
fn loading_the_same_path_twice_is_a_harmless_no_op() {
    // A real scenario: `gulliver repl <path>` loads it once, and someone
    // types `load model <path>` again not realizing it already happened
    // — this must not produce a literal duplicate imports:/schemas: entry.
    let mut session = Session::new();
    let path = fixture("hospital-baseline.yaml");
    session.load_model(&path, None).unwrap();
    session.load_model(&path, None).unwrap();
    assert_eq!(session.list().imports.len(), 1);

    let schema_path = fixture("archimate-lite.schema.yaml");
    session
        .load_schema(&schema_path, SchemaLabel::Default)
        .unwrap();
    session
        .load_schema(&schema_path, SchemaLabel::Default)
        .unwrap();
    assert_eq!(session.list().schemas.len(), 1);
}

#[test]
fn a_second_check_replaces_the_change_set_rather_than_adding_to_it() {
    let mut session = Session::new();
    session
        .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
        .unwrap();
    session.set_id("replace-test");
    session.set_namespace("https://example.org/replace-test#");
    session
        .add_element("actor1", "BusinessActor", BTreeMap::new())
        .unwrap();
    session
        .add_element("actor2", "BusinessActor", BTreeMap::new())
        .unwrap();
    assert_eq!(session.check().unwrap().element_count, 2);

    session.delete("actor2").unwrap();
    assert_eq!(
        session.check().unwrap().element_count,
        1,
        "the deleted element's triples must not survive into the next check"
    );
}

#[test]
fn retractions_are_rebuilt_not_accumulated_across_checks() {
    let mut session = Session::new();
    session
        .load_model(&fixture("hospital-baseline.yaml"), Some("baseline"))
        .unwrap();
    session.set_id("retract-twice");
    session.set_namespace("https://example.org/retract-twice#");
    assert_eq!(session.check().unwrap().element_count, 3);

    session.retract("baseline:cap-integrated-record").unwrap();
    assert_eq!(session.check().unwrap().element_count, 2);
    assert_eq!(session.check().unwrap().element_count, 2);
}

#[test]
fn an_import_edited_on_disk_is_picked_up_by_reload_not_before() {
    let dir = std::env::temp_dir().join("gulliver_session_reload_test");
    std::fs::create_dir_all(&dir).unwrap();
    let import = dir.join("editable.yaml");
    let schema = fixture("archimate-lite.schema.yaml");
    let write_import = |elements: &str| {
        std::fs::write(
            &import,
            format!(
                "id: editable\nnamespace: \"https://example.org/editable#\"\n\
                 schemas: [\"default:{}\"]\nelements:\n{elements}",
                schema.display()
            ),
        )
        .unwrap();
    };
    write_import("  - id: a\n    type: BusinessActor\n");

    let mut session = Session::new();
    session.load_model(&import, Some("ed")).unwrap();
    session.set_id("reload-test");
    session.set_namespace("https://example.org/reload-test#");
    assert_eq!(session.check().unwrap().element_count, 1);

    write_import("  - id: a\n    type: BusinessActor\n  - id: b\n    type: BusinessActor\n");
    assert_eq!(
        session.check().unwrap().element_count,
        1,
        "a loaded file is cached for the session"
    );

    session.reload().unwrap();
    assert_eq!(session.check().unwrap().element_count, 2);
}
