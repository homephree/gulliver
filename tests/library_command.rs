//! Integration tests for the library path and id-based imports
//! (`dev_log/PHASE-9.md`): ids resolved through a library, an id as the union
//! of its parts, scenario swaps, scope, retraction across parts, collisions.
//!
//! Every test builds its own tree of files and names the library it needs —
//! a file's own directory is not searched — so no two tests may share one.

mod common;
use common::{fixture_str, scratch, write_in};
use gulliver::{ViewOptions, run_model_check_command, run_view_command};
use std::path::{Path, PathBuf};

/// Where `archlang-lite` is, as a library entry.
fn schema_lib() -> String {
    fixture_str("archlang-lite.schema.yaml")
}

fn dir_str(dir: &Path) -> String {
    dir.to_str().unwrap().to_string()
}

/// A model part: `id`, the `archlang-lite` default schema, plus `body`.
fn model(dir: &Path, file: &str, id: &str, body: &str) -> PathBuf {
    write_in(
        dir,
        file,
        &format!("id: {id}\nschemas: [default:@archlang-lite]\n{body}"),
    )
}

const HOSPITAL_BASE: &str = "\
elements:
  - id: svc
    type: BusinessService
  - id: clin
    type: BusinessActor
relationships:
  - id: serving-1
    type: serving
    source: svc
    target: clin
";

fn nodes(path: &Path, library: &[String]) -> Vec<String> {
    let text = run_view_command(
        path,
        &ViewOptions {
            library: library.to_vec(),
            ..ViewOptions::default()
        },
    )
    .expect("should draw");
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("- id: "))
        .map(|id| id.trim_matches('"').rsplit('#').next().unwrap().to_string())
        .collect()
}

// ---------------------------------------------------------------------
// Parts, and swapping them by library entry
// ---------------------------------------------------------------------

#[test]
fn an_id_is_the_union_of_its_parts() {
    let dir = scratch();
    model(
        &dir,
        "base/hospital-estates.model.yaml",
        "hospital",
        HOSPITAL_BASE,
    );
    model(
        &dir,
        "base/hospital-cyber.model.yaml",
        "hospital",
        "elements:\n  - id: fw\n    type: BusinessActor\n",
    );
    let app = model(
        &dir,
        "app/app.model.yaml",
        "app",
        "imports: [h:@hospital]\n",
    );
    let summary = run_model_check_command(&app, &[schema_lib(), dir_str(&dir.join("base"))], &[])
        .expect("both parts of `hospital` should be composed");
    assert_eq!(
        summary.element_count, 3,
        "svc, clin and the other part's fw"
    );
    assert_eq!(summary.relationship_count, 1);
}

#[test]
fn a_scenario_is_a_different_library_not_a_different_id() {
    // One downstream model, one id (`hospital`), two sets of parts selected
    // by library entry. Nothing in `app` changes between the runs.
    let dir = scratch();
    model(&dir, "base/hospital.model.yaml", "hospital", HOSPITAL_BASE);
    model(
        &dir,
        "perimeter/hospital-cyber.model.yaml",
        "hospital",
        "elements:\n  - id: fw-perimeter\n    type: BusinessActor\n",
    );
    model(
        &dir,
        "in-depth/hospital-cyber.model.yaml",
        "hospital",
        "elements:\n  - id: fw-in-depth\n    type: BusinessActor\n",
    );
    let app = model(
        &dir,
        "app/app.model.yaml",
        "app",
        "imports: [h:@hospital]\nelements:\n  - id: portal\n    type: BusinessService\n",
    );
    let with = |scenario: &str| {
        nodes(
            &app,
            &[
                schema_lib(),
                dir_str(&dir.join("base")),
                dir_str(&dir.join(scenario)),
            ],
        )
    };
    let perimeter = with("perimeter");
    let in_depth = with("in-depth");
    assert!(
        perimeter.contains(&"fw-perimeter".to_string()),
        "{perimeter:?}"
    );
    assert!(!perimeter.contains(&"fw-in-depth".to_string()));
    assert!(
        in_depth.contains(&"fw-in-depth".to_string()),
        "{in_depth:?}"
    );
    assert!(!in_depth.contains(&"fw-perimeter".to_string()));
    for nodes in [&perimeter, &in_depth] {
        assert!(nodes.contains(&"portal".to_string()), "app is untouched");
        assert!(nodes.contains(&"svc".to_string()), "so is the baseline");
    }
}

#[test]
fn parts_that_state_different_namespaces_are_an_error_naming_both_files() {
    let dir = scratch();
    write_in(
        &dir,
        "a.model.yaml",
        "id: h\nnamespace: \"https://example.org/one#\"\n",
    );
    write_in(
        &dir,
        "b.model.yaml",
        "id: h\nnamespace: \"https://example.org/two#\"\n",
    );
    let diagnostics = run_model_check_command(&dir.join("a.model.yaml"), &[dir_str(&dir)], &[])
        .expect_err("must disagree");
    let message = &diagnostics.diagnostics[0].message;
    assert!(
        message.contains("a.model.yaml") && message.contains("b.model.yaml"),
        "{message}"
    );
    assert!(message.contains("disagree on its namespace"));
}

#[test]
fn a_part_that_omits_the_namespace_takes_the_one_another_part_states() {
    let dir = scratch();
    write_in(
        &dir,
        "a.model.yaml",
        "id: h\nnamespace: \"https://example.org/h#\"\nschemas: [default:@archlang-lite]\nelements:\n  - id: x\n    type: BusinessActor\n",
    );
    write_in(
        &dir,
        "b.model.yaml",
        "id: h\nschemas: [default:@archlang-lite]\nrelationships:\n  - id: r\n    type: serving\n    source: y\n    target: x\nelements:\n  - id: y\n    type: BusinessService\n",
    );
    let summary = run_model_check_command(
        &dir.join("b.model.yaml"),
        &[schema_lib(), dir_str(&dir)],
        &[],
    )
    .expect("`y` and `x` share the id's one namespace, so the relationship resolves");
    assert_eq!(summary.element_count, 2);
    assert_eq!(summary.relationship_count, 1);
}

#[test]
fn a_namespace_left_out_is_derived_from_kind_and_id() {
    let dir = scratch();
    let path = model(
        &dir,
        "solo.model.yaml",
        "solo",
        "elements:\n  - id: x\n    type: BusinessActor\n",
    );
    let text = run_view_command(
        &path,
        &ViewOptions {
            library: vec![schema_lib()],
            ..ViewOptions::default()
        },
    )
    .unwrap();
    assert!(
        text.contains("https://humphries.tech/model/solo#x"),
        "{text}"
    );
}

// ---------------------------------------------------------------------
// Scope
// ---------------------------------------------------------------------

#[test]
fn scope_is_explicit_and_not_transitive() {
    // `a` imports `b`, which imports `c`: c's data is in a's view, but its
    // objects are not *nameable* from `a` unless `a` imports `c` itself.
    let dir = scratch();
    model(
        &dir,
        "c.model.yaml",
        "c",
        "elements:\n  - id: cx\n    type: BusinessActor\n",
    );
    model(
        &dir,
        "b.model.yaml",
        "b",
        "imports: [c:@c]\nelements:\n  - id: bsvc\n    type: BusinessService\n",
    );
    let relationship =
        "relationships:\n  - id: r\n    type: serving\n    source: b:bsvc\n    target: c:cx\n";
    let without = model(
        &dir,
        "a-without.model.yaml",
        "a-without",
        &format!("imports: [b:@b]\n{relationship}"),
    );
    let diagnostics = run_model_check_command(&without, &[schema_lib(), dir_str(&dir)], &[])
        .expect_err("`c:` is not a label `a-without` declares");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("`c:cx`")
                && d.message.contains("not one of this model's import labels")),
        "{diagnostics:?}"
    );

    let with = model(
        &dir,
        "a-with.model.yaml",
        "a-with",
        &format!("imports: [b:@b, c:@c]\n{relationship}"),
    );
    let summary = run_model_check_command(&with, &[schema_lib(), dir_str(&dir)], &[])
        .expect("now it is in scope");
    assert_eq!(summary.element_count, 2);
    assert_eq!(summary.relationship_count, 1);
}

// ---------------------------------------------------------------------
// Retraction
// ---------------------------------------------------------------------

#[test]
fn a_retraction_in_one_part_removes_what_another_part_declared() {
    // The scenario case: the perimeter part takes out something the base
    // part declared, and everyone importing `hospital` sees it gone.
    let dir = scratch();
    model(&dir, "base/hospital.model.yaml", "hospital", HOSPITAL_BASE);
    model(
        &dir,
        "cyber/hospital-cyber.model.yaml",
        "hospital",
        "retract: [clin, serving-1]\nelements:\n  - id: medic\n    type: BusinessActor\nrelationships:\n  - id: serving-2\n    type: serving\n    source: svc\n    target: medic\n",
    );
    let app = model(
        &dir,
        "app/app.model.yaml",
        "app",
        "imports: [h:@hospital]\n",
    );
    let summary = run_model_check_command(
        &app,
        &[
            schema_lib(),
            dir_str(&dir.join("base")),
            dir_str(&dir.join("cyber")),
        ],
        &[],
    )
    .expect("the retraction applies to the id, so to its importers");
    assert_eq!(summary.element_count, 2, "svc and medic; clin is gone");
    assert_eq!(summary.relationship_count, 1, "serving-2 only");
}

#[test]
fn a_retraction_changes_the_id_that_declares_it_for_its_importers_only() {
    // `m` retracts clin from `hospital`. Anything importing `m` sees it gone;
    // `hospital` itself is unchanged, so a model importing *both* sees it
    // again — explicit, not surprising.
    let dir = scratch();
    model(&dir, "hospital.model.yaml", "hospital", HOSPITAL_BASE);
    model(
        &dir,
        "m.model.yaml",
        "m",
        "imports: [h:@hospital]\nretract: [h:clin, h:serving-1]\n",
    );
    let through_m = model(&dir, "p.model.yaml", "p", "imports: [m:@m]\n");
    let through_both = model(&dir, "q.model.yaml", "q", "imports: [m:@m, h:@hospital]\n");

    let p = run_model_check_command(&through_m, &[schema_lib(), dir_str(&dir)], &[]).unwrap();
    assert_eq!((p.element_count, p.relationship_count), (1, 0), "just svc");
    let q = run_model_check_command(&through_both, &[schema_lib(), dir_str(&dir)], &[]).unwrap();
    assert_eq!(
        (q.element_count, q.relationship_count),
        (2, 1),
        "hospital brings it back"
    );
}

/// The elements of `h`, with each one's type, as query output.
fn typed(target: &Path, dir: &Path) -> String {
    gulliver::run_query_command(
        target,
        &gulliver::QueryOptions {
            library: vec![schema_lib(), dir_str(dir)],
            sparql: Some(
                "SELECT ?e ?t WHERE { ?e a ?t FILTER(STRSTARTS(STR(?e), \"https://humphries.tech/model/h#\")) }"
                    .to_string(),
            ),
            format: gulliver::QueryFormat::Csv,
            ..gulliver::QueryOptions::default()
        },
    )
    .unwrap_or_else(|d| panic!("{d:?}"))
}

#[test]
fn a_part_that_retracts_and_declares_an_element_replaces_it() {
    // dev_log/Retraction.md: within a part the order is retract, then assert.
    // The replacement keeps the name, so what pointed at the old one still holds.
    let dir = scratch();
    model(
        &dir,
        "h1.model.yaml",
        "h",
        "elements:\n  - id: x\n    type: BusinessActor\n  - id: svc\n    type: BusinessService\nrelationships:\n  - id: r\n    type: serving\n    source: svc\n    target: x\n",
    );
    let second = model(
        &dir,
        "h2.model.yaml",
        "h",
        "retract: [x]\nelements:\n  - id: x\n    type: BusinessActor\n",
    );
    let summary = run_model_check_command(&second, &[schema_lib(), dir_str(&dir)], &[])
        .expect("the relationship to x still has its target");
    assert_eq!(summary.element_count, 2, "svc and the one x");
    assert_eq!(summary.relationship_count, 1);
    assert_eq!(typed(&second, &dir).matches("#x,").count(), 1);
}

#[test]
fn a_replacement_changes_the_type_and_drops_the_old_properties() {
    let dir = scratch();
    model(
        &dir,
        "h1.model.yaml",
        "h",
        "elements:\n  - id: x\n    type: ApplicationComponent\n    properties:\n      name: [\"Old\"]\n",
    );
    let second = model(
        &dir,
        "h2.model.yaml",
        "h",
        "retract: [x]\nelements:\n  - id: x\n    type: BusinessService\n",
    );
    let summary = run_model_check_command(&second, &[schema_lib(), dir_str(&dir)], &[])
        .expect("only the replacement is checked");
    assert_eq!(summary.element_count, 1);
    let out = typed(&second, &dir);
    assert!(out.contains("BusinessService"), "{out}");
    assert!(!out.contains("ApplicationComponent"), "{out}");
}

#[test]
fn what_a_later_part_asserts_stands_after_an_earlier_retraction() {
    let dir = scratch();
    model(
        &dir,
        "h1.model.yaml",
        "h",
        "elements:\n  - id: x\n    type: BusinessActor\n",
    );
    model(&dir, "h2.model.yaml", "h", "retract: [x]\n");
    let third = model(
        &dir,
        "h3.model.yaml",
        "h",
        "elements:\n  - id: x\n    type: BusinessService\n",
    );
    let summary = run_model_check_command(&third, &[schema_lib(), dir_str(&dir)], &[]).unwrap();
    assert_eq!(summary.element_count, 1, "the third part's x");
    assert!(typed(&third, &dir).contains("BusinessService"));
}

#[test]
fn a_retraction_removes_what_earlier_parts_declared() {
    let dir = scratch();
    model(
        &dir,
        "h1.model.yaml",
        "h",
        "elements:\n  - id: x\n    type: BusinessActor\n",
    );
    let second = model(&dir, "h2.model.yaml", "h", "retract: [x]\n");
    let summary = run_model_check_command(&second, &[schema_lib(), dir_str(&dir)], &[]).unwrap();
    assert_eq!(summary.element_count, 0);
}

#[test]
fn a_file_that_retracts_only_what_it_declares_itself_is_an_error() {
    // Nothing stands before the retraction, so it matches nothing: almost
    // certainly a mistake, and no longer an element that silently vanishes.
    let dir = scratch();
    let only = model(
        &dir,
        "h1.model.yaml",
        "h",
        "retract: [x]\nelements:\n  - id: x\n    type: BusinessActor\n",
    );
    let error = run_model_check_command(&only, &[schema_lib(), dir_str(&dir)], &[])
        .expect_err("the retraction has nothing before it to remove");
    assert!(
        format!("{error:?}").contains("matches nothing"),
        "{error:?}"
    );
}

#[test]
fn a_retraction_before_the_declaring_part_is_an_error() {
    let dir = scratch();
    model(&dir, "h1.model.yaml", "h", "retract: [x]\n");
    let second = model(
        &dir,
        "h2.model.yaml",
        "h",
        "elements:\n  - id: x\n    type: BusinessActor\n",
    );
    let error = run_model_check_command(&second, &[schema_lib(), dir_str(&dir)], &[])
        .expect_err("x is declared only after the part that retracts it");
    assert!(
        format!("{error:?}").contains("matches nothing"),
        "{error:?}"
    );
}

#[test]
fn two_parts_may_retract_the_same_element() {
    // Found in a real library: two parts of one id each retract the same imported element.
    let dir = scratch();
    model(
        &dir,
        "h1.model.yaml",
        "h",
        "elements:\n  - id: x\n    type: BusinessActor\n",
    );
    model(&dir, "h2.model.yaml", "h", "retract: [x]\n");
    let third = model(&dir, "h3.model.yaml", "h", "retract: [x]\n");
    let summary = run_model_check_command(&third, &[schema_lib(), dir_str(&dir)], &[]).unwrap();
    assert_eq!(summary.element_count, 0);
}

#[test]
fn explain_says_a_retracted_element_was_replaced() {
    let dir = scratch();
    model(
        &dir,
        "h1.model.yaml",
        "h",
        "elements:\n  - id: x\n    type: BusinessActor\n",
    );
    let second = model(
        &dir,
        "h2.model.yaml",
        "h",
        "retract: [x]\nelements:\n  - id: x\n    type: BusinessService\n",
    );
    let report =
        gulliver::run_explain_command(&second, &[schema_lib(), dir_str(&dir)], &[]).unwrap();
    assert!(report.contains("entry: x"), "{report}");
    assert!(report.contains("replaced, not removed"), "{report}");
    assert!(
        report.contains("h1.model.yaml"),
        "what was removed: {report}"
    );
}

// ---------------------------------------------------------------------
// Collisions
// ---------------------------------------------------------------------

#[test]
fn a_compatible_collision_unions_silently() {
    let dir = scratch();
    let same = "elements:\n  - id: x\n    type: ApplicationComponent\n    properties:\n      name: [\"A\"]\n";
    model(&dir, "h1.model.yaml", "h", same);
    let second = model(&dir, "h2.model.yaml", "h", same);
    let summary = run_model_check_command(&second, &[schema_lib(), dir_str(&dir)], &[]).unwrap();
    assert_eq!(summary.element_count, 1);
}

#[test]
fn a_conflicting_collision_is_resolved_by_the_later_part_and_explain_names_both_files() {
    // Phase 13: two parts put different values in one single-valued slot; the later part in library order wins
    // (it used to be a violation). Nothing disappears silently: `--explain` says what was replaced.
    let dir = scratch();
    let with = |name: &str| {
        format!(
            "elements:\n  - id: x\n    type: ApplicationComponent\n    properties:\n      name: [\"{name}\"]\n"
        )
    };
    model(&dir, "h1.model.yaml", "h", &with("A"));
    let second = model(&dir, "h2.model.yaml", "h", &with("B"));
    let library = [schema_lib(), dir_str(&dir)];
    run_model_check_command(&second, &library, &[]).expect("the later part wins, so it conforms");
    let explanation = gulliver::run_explain_command(&second, &library, &[]).unwrap();
    assert!(explanation.contains("overwrites:"), "{explanation}");
    assert!(
        explanation.contains("h2.model.yaml") && explanation.contains("h1.model.yaml"),
        "{explanation}"
    );
    assert!(
        explanation.contains("A") && explanation.contains("B"),
        "{explanation}"
    );
}

// ---------------------------------------------------------------------
// The library itself
// ---------------------------------------------------------------------

#[test]
fn a_selected_file_that_does_not_parse_is_an_error_naming_it() {
    let dir = scratch();
    write_in(&dir, "lib/broken.model.yaml", "::: not yaml :::");
    let app = model(&dir, "app/app.model.yaml", "app", "");
    let diagnostics =
        run_model_check_command(&app, &[schema_lib(), dir_str(&dir.join("lib"))], &[])
            .expect_err("you chose the file, so it must read");
    assert!(
        diagnostics.diagnostics[0]
            .message
            .contains("broken.model.yaml"),
        "{diagnostics:?}"
    );
}

#[test]
fn a_file_entry_with_neither_kind_infix_is_an_error_naming_it() {
    let dir = scratch();
    let plain = write_in(&dir, "plain.yaml", "id: p\n");
    let app = model(&dir, "app/app.model.yaml", "app", "");
    let diagnostics = run_model_check_command(&app, &[plain.to_str().unwrap().to_string()], &[])
        .expect_err("asked for by name, so it must say what it is");
    assert!(diagnostics.diagnostics[0].message.contains("plain.yaml"));
}

#[test]
fn a_directory_entry_ignores_files_without_a_kind_infix_and_globs_cherry_pick() {
    let dir = scratch();
    model(&dir, "lib/hospital.model.yaml", "hospital", HOSPITAL_BASE);
    write_in(&dir, "lib/notes.yaml", "this is not a model: [");
    write_in(&dir, "lib/README.md", "nothing");
    let app = model(
        &dir,
        "app/app.model.yaml",
        "app",
        "imports: [h:@hospital]\n",
    );
    // A directory entry skips what it can't classify.
    let by_dir = run_model_check_command(&app, &[schema_lib(), dir_str(&dir.join("lib"))], &[]);
    assert!(by_dir.is_ok(), "{by_dir:?}");
    // A glob picks just the files it names.
    let glob = format!("{}/lib/hosp*.model.yaml", dir.display());
    let by_glob = run_model_check_command(&app, &[schema_lib(), glob], &[]);
    assert!(by_glob.is_ok(), "{by_glob:?}");
}

#[test]
fn library_list_shows_every_id_and_the_files_that_make_it_up() {
    let dir = scratch();
    model(&dir, "hospital-a.model.yaml", "hospital", HOSPITAL_BASE);
    model(&dir, "hospital-b.model.yaml", "hospital", "");
    let listing = gulliver::run_library_list(&[dir_str(&dir)], false).unwrap();
    assert!(listing.contains("id: hospital"), "{listing}");
    assert!(listing.contains("hospital-a.model.yaml") && listing.contains("hospital-b.model.yaml"));
}

// ---------------------------------------------------------------------
// --explain
// ---------------------------------------------------------------------

#[test]
fn explain_reports_each_ids_files_and_the_entry_that_selected_them() {
    let dir = scratch();
    model(&dir, "lib/hospital.model.yaml", "hospital", HOSPITAL_BASE);
    let app = model(
        &dir,
        "app/app.model.yaml",
        "app",
        "imports: [h:@hospital]\n",
    );
    let lib = dir_str(&dir.join("lib"));
    let report = gulliver::run_explain_command(&app, &[schema_lib(), lib.clone()], &[]).unwrap();
    assert!(
        report.contains("id: hospital") && report.contains("hospital.model.yaml"),
        "{report}"
    );
    assert!(report.contains(&format!("selected_by: {lib}")), "{report}");
    assert!(
        report.contains("archlang-lite"),
        "schemas are listed too: {report}"
    );
}

#[test]
fn explain_lists_collisions_as_identical_or_conflicting() {
    let dir = scratch();
    let with = |name: &str| {
        format!(
            "elements:\n  - id: x\n    type: ApplicationComponent\n    properties:\n      name: [\"{name}\"]\n"
        )
    };
    model(&dir, "same1.model.yaml", "same", &with("A"));
    model(&dir, "same2.model.yaml", "same", &with("A"));
    let same = gulliver::run_explain_command(
        &dir.join("same1.model.yaml"),
        &[schema_lib(), dir_str(&dir)],
        &[],
    )
    .unwrap();
    assert!(same.contains("outcome: identical"), "{same}");

    let dir = scratch();
    model(&dir, "diff1.model.yaml", "diff", &with("A"));
    model(&dir, "diff2.model.yaml", "diff", &with("B"));
    let diff = gulliver::run_explain_command(
        &dir.join("diff1.model.yaml"),
        &[schema_lib(), dir_str(&dir)],
        &[],
    )
    .unwrap();
    assert!(diff.contains("outcome: conflict"), "{diff}");
    assert!(diff.contains("diff1.model.yaml") && diff.contains("diff2.model.yaml"));
}

#[test]
fn explain_flags_a_retraction_that_removed_another_parts_content() {
    let dir = scratch();
    model(&dir, "base/hospital.model.yaml", "hospital", HOSPITAL_BASE);
    let cyber = model(
        &dir,
        "cyber/hospital-cyber.model.yaml",
        "hospital",
        "retract: [clin]\n",
    );
    let report =
        gulliver::run_explain_command(&cyber, &[schema_lib(), dir_str(&dir.join("base"))], &[])
            .unwrap();
    assert!(report.contains("entry: clin"), "{report}");
    assert!(
        report.contains("hospital-cyber.model.yaml"),
        "declared in: {report}"
    );
    assert!(
        report.contains("note:") && report.contains("hospital.model.yaml"),
        "{report}"
    );
}

// ---------------------------------------------------------------------
// Schemas spread over parts, multiple inheritance
// ---------------------------------------------------------------------

#[test]
fn schema_parts_can_reference_each_others_classes_and_inherit_from_several() {
    let dir = scratch();
    write_in(
        &dir,
        "s/part-a.schema.yaml",
        "id: multi\nclasses:\n  - name: Thing\n  - name: Named\n    properties:\n      - name: label\n        range: string\n        required: true\n",
    );
    let b = write_in(
        &dir,
        "s/part-b.schema.yaml",
        // `Thing` and `Named` live in the other part; both are parents here.
        "id: multi\nclasses:\n  - name: Widget\n    package: \"Things::Structure\"\n    extends: [Thing, Named]\n",
    );
    let model_path = write_in(
        &dir,
        "m/m.model.yaml",
        "id: m\nschemas: [default:@multi]\nelements:\n  - id: w\n    type: Widget\n    properties:\n      label: [\"hello\"]\n",
    );
    let library = vec![dir_str(&dir.join("s"))];
    let schema = gulliver::run_schema_command(&b, &library).expect("parts reference each other");
    assert_eq!(schema.element_types.len(), 3, "{schema:?}");
    // A `Widget` carries `Named`'s required property: the second parent counts.
    let summary = run_model_check_command(&model_path, &library, &[]).unwrap();
    assert_eq!(summary.element_count, 1);
    let missing = write_in(
        &dir,
        "m2/m2.model.yaml",
        "id: m2\nschemas: [default:@multi]\nelements:\n  - id: w\n    type: Widget\n",
    );
    let error = run_model_check_command(&missing, &library, &[]).unwrap_err();
    assert!(
        error
            .diagnostics
            .iter()
            .any(|d| d.message.contains("at least 1")),
        "{error:?}"
    );
    // And a view filtered on the second parent keeps the Widget.
    let drawn = run_view_command(
        &model_path,
        &ViewOptions {
            library,
            types: vec!["Named".to_string()],
            ..ViewOptions::default()
        },
    )
    .unwrap();
    assert!(drawn.contains("#w"), "{drawn}");
}

// ---------------------------------------------------------------------
// Commands take ids and globs as well as paths; schemas can be viewed
// ---------------------------------------------------------------------

#[test]
fn check_takes_an_id_a_glob_or_several_targets() {
    let dir = scratch();
    model(&dir, "lib/hospital-a.model.yaml", "hospital", HOSPITAL_BASE);
    model(&dir, "lib/other.model.yaml", "other", "");
    let library = vec![schema_lib(), dir_str(&dir.join("lib"))];
    let check = |targets: &[&str]| {
        gulliver::run_check_targets(
            &targets.iter().map(|t| t.to_string()).collect::<Vec<_>>(),
            Some(gulliver::model::files::Kind::Model),
            &library,
            &[],
        )
    };
    let by_id = check(&["@hospital"]).expect("by id, no file named");
    assert!(by_id.contains("model_id: hospital") && by_id.contains("element_count: 2"));

    let glob = format!("{}/lib/*.model.yaml", dir.display());
    let by_glob = check(&[&glob]).unwrap();
    assert!(by_glob.contains("model_id: hospital") && by_glob.contains("model_id: other"));
    assert!(by_glob.contains("---"), "one document per id");

    let both = check(&["@hospital", "@other"]).unwrap();
    assert!(both.contains("model_id: other"));
    // Naming the same id twice (an id, then a file that is a part of it) checks it once.
    let file = dir.join("lib/hospital-a.model.yaml");
    let twice = check(&["@hospital", file.to_str().unwrap()]).unwrap();
    assert_eq!(twice.matches("model_id: hospital").count(), 1);

    let missing = check(&["@nope"]).unwrap_err();
    assert!(
        missing.diagnostics[0]
            .message
            .contains("no file on the library path")
    );
}

#[test]
fn an_id_that_is_both_a_schema_and_a_model_must_say_which() {
    let dir = scratch();
    write_in(&dir, "x.schema.yaml", "id: x\nclasses:\n  - name: A\n");
    write_in(&dir, "x.model.yaml", "id: x\n");
    let library = vec![dir_str(&dir)];
    let ambiguous =
        gulliver::run_check_targets(&["@x".to_string()], None, &library, &[]).unwrap_err();
    assert!(ambiguous.diagnostics[0].message.contains("schema:@x"));
    let schema =
        gulliver::run_check_targets(&["schema:@x".to_string()], None, &library, &[]).unwrap();
    assert!(schema.contains("id: x") && schema.contains("element_types"));
}

#[test]
fn a_schema_can_be_viewed_as_classes_extends_and_relationships() {
    let dir = scratch();
    write_in(
        &dir,
        "s/a.schema.yaml",
        "id: sch\nclasses:\n  - name: Thing\n    package: \"Core::Structure\"\n  - name: Actor\n    extends: Thing\nrelationships:\n  - name: serves\n    source: [Actor]\n    target: [Thing]\n",
    );
    write_in(
        &dir,
        "s/b.schema.yaml",
        "id: sch\nclasses:\n  - name: Doctor\n    extends: [Actor]\n",
    );
    let library = vec![dir_str(&dir.join("s"))];
    let draw = |types: &[&str]| {
        run_view_command(
            Path::new("@sch"),
            &ViewOptions {
                library: library.clone(),
                types: types.iter().map(|t| t.to_string()).collect(),
                ..ViewOptions::default()
            },
        )
        .unwrap()
    };
    let all = draw(&[]);
    for class in ["#Thing", "#Actor", "#Doctor"] {
        assert!(
            all.contains(class),
            "{class} (two parts, one schema): {all}"
        );
    }
    assert!(
        all.contains("Core::Structure"),
        "the package types the node"
    );
    assert!(all.contains("extends") && all.contains("serves"), "{all}");
    // `--type` keeps a class and its descendants.
    let some = draw(&["Actor"]);
    assert!(some.contains("#Doctor") && some.contains("#Actor"));
    assert!(
        !some.contains("- id: \"https://github.com") && !some.contains("#Thing\""),
        "{some}"
    );
}

#[test]
fn a_subclass_instance_satisfies_a_relationship_endpoint_naming_its_ancestor() {
    // `sh:class` means "instance of the class or of a subclass", so a relationship
    // whose ends are declared against an abstract parent accepts its children —
    // the form nearly every UAF relationship takes.
    let dir = scratch();
    write_in(
        &dir,
        "s/s.schema.yaml",
        "id: sch\nclasses:\n  - name: Thing\n  - name: Actor\n    extends: Thing\n  - name: Place\nrelationships:\n  - name: serves\n    source: [Thing]\n    target: [Thing]\n",
    );
    let body = |source: &str| {
        format!(
            "id: m\nschemas: [default:@sch]\nelements:\n  - id: a\n    type: Actor\n  - id: b\n    type: Actor\n  - id: p\n    type: Place\nrelationships:\n  - id: r\n    type: serves\n    source: {source}\n    target: b\n"
        )
    };
    let library = vec![dir_str(&dir.join("s"))];
    let ok = write_in(&dir, "ok/m.model.yaml", &body("a"));
    run_model_check_command(&ok, &library, &[]).expect("an Actor is a Thing");
    let bad = write_in(&dir, "bad/m.model.yaml", &body("p"));
    let error = run_model_check_command(&bad, &library, &[]).unwrap_err();
    assert!(
        error
            .diagnostics
            .iter()
            .any(|d| d.message.contains("has type(s)")),
        "a Place is not a Thing: {error:?}"
    );
}

// ---------------------------------------------------------------------
// Viewpoints: saved selections for `view`
// ---------------------------------------------------------------------

fn viewpoint_world() -> (PathBuf, Vec<String>) {
    let dir = scratch();
    write_in(
        &dir,
        "lib/s.schema.yaml",
        "id: sch\nclasses:\n  - name: Thing\n    package: \"Core::Structure\"\n  - name: Actor\n    extends: Thing\n    package: \"Core::Structure\"\n  - name: Place\n    package: \"Geo::Taxonomy\"\nrelationships:\n  - name: serves\n    source: [Thing]\n    target: [Thing]\n  - name: near\n    source: [Place]\n    target: [Place]\n",
    );
    let model = write_in(
        &dir,
        "lib/m.model.yaml",
        "id: m\nschemas: [default:@sch]\nelements:\n  - id: a\n    type: Actor\n  - id: b\n    type: Actor\n  - id: p\n    type: Place\n  - id: q\n    type: Place\nrelationships:\n  - id: r1\n    type: serves\n    source: a\n    target: b\n  - id: r2\n    type: near\n    source: p\n    target: q\n",
    );
    (model, vec![dir_str(&dir.join("lib"))])
}

fn draw_with(viewpoint: &str, library: &[String], model: &Path) -> String {
    run_view_command(
        model,
        &ViewOptions {
            library: library.to_vec(),
            viewpoint: Some(viewpoint.to_string()),
            ..ViewOptions::default()
        },
    )
    .unwrap()
}

#[test]
fn a_viewpoint_keeps_the_classes_and_relationship_types_it_names() {
    let (model, library) = viewpoint_world();
    let dir = model.parent().unwrap().to_path_buf();
    write_in(
        &dir,
        "vp-actors.viewpoint.yaml",
        "id: vp-actors\nschemas: [default:@sch]\ntypes: [Thing]\nrelationships: [serves]\n",
    );
    let library: Vec<String> = library.into_iter().chain([dir_str(&dir)]).collect();
    let drawn = draw_with("vp-actors", &library, &model);
    // `Thing` stands for its descendants: both actors, but no places, and only `serves`.
    assert!(drawn.contains("#a") && drawn.contains("#b"), "{drawn}");
    assert!(!drawn.contains("#p") && !drawn.contains("#q"), "{drawn}");
    assert!(
        drawn.contains("serves") && !drawn.contains("near"),
        "{drawn}"
    );
}

#[test]
fn a_viewpoint_can_select_by_package_and_draw_no_relationships_with_an_empty_list() {
    let (model, library) = viewpoint_world();
    let dir = model.parent().unwrap().to_path_buf();
    write_in(
        &dir,
        "vp-geo.viewpoint.yaml",
        "id: vp-geo\nschemas: [default:@sch]\npackages: [\"Geo::Taxonomy\"]\nrelationships: []\n",
    );
    let library: Vec<String> = library.into_iter().chain([dir_str(&dir)]).collect();
    let drawn = draw_with("vp-geo", &library, &model);
    assert!(drawn.contains("#p") && drawn.contains("#q"), "{drawn}");
    assert!(!drawn.contains("#a"), "{drawn}");
    assert!(
        !drawn.contains("near"),
        "`[]` draws elements alone: {drawn}"
    );
}

#[test]
fn a_schema_files_default_package_reaches_a_viewpoint() {
    let dir = scratch();
    write_in(
        &dir,
        "lib/s.schema.yaml",
        "id: sch\npackage: Geo\nclasses:\n  - name: Place\n  - name: Town\n    extends: Place\n  - name: Actor\n    package: Core\n",
    );
    let model = write_in(
        &dir,
        "lib/m.model.yaml",
        "id: m\nschemas: [default:@sch]\nelements:\n  - id: p\n    type: Place\n  - id: t\n    type: Town\n  - id: a\n    type: Actor\n",
    );
    write_in(
        &dir,
        "lib/vp-geo.viewpoint.yaml",
        "id: vp-geo\nschemas: [default:@sch]\npackages: [Geo]\n",
    );
    let library = vec![dir_str(&dir.join("lib"))];
    let drawn = draw_with("vp-geo", &library, &model);
    assert!(drawn.contains("#p") && drawn.contains("#t"), "{drawn}");
    assert!(!drawn.contains("#a"), "a class's own package wins: {drawn}");
}

#[test]
fn a_viewpoint_that_names_something_undeclared_is_reported_by_check() {
    let (model, library) = viewpoint_world();
    let dir = model.parent().unwrap().to_path_buf();
    write_in(
        &dir,
        "vp-bad.viewpoint.yaml",
        "id: vp-bad\nschemas: [default:@sch]\ntypes: [Nonexistent]\n",
    );
    write_in(
        &dir,
        "vp-bad-pkg.viewpoint.yaml",
        "id: vp-bad-pkg\nschemas: [default:@sch]\npackages: [\"No::Such\"]\n",
    );
    let library: Vec<String> = library.into_iter().chain([dir_str(&dir)]).collect();
    for (id, wants) in [("vp-bad", "Nonexistent"), ("vp-bad-pkg", "No::Such")] {
        let error =
            gulliver::run_check_targets(&[format!("@{id}")], None, &library, &[]).unwrap_err();
        assert!(error.diagnostics[0].message.contains(wants), "{error:?}");
    }
    write_in(
        &dir,
        "vp-good.viewpoint.yaml",
        "id: vp-good\ntitle: Good\nschemas: [default:@sch]\ntypes: [Actor]\n",
    );
    let ok = gulliver::run_check_targets(&["@vp-good".to_string()], None, &library, &[]).unwrap();
    assert!(
        ok.contains("id: vp-good") && ok.contains("classes: 1"),
        "{ok}"
    );
}

#[test]
fn view_can_list_the_viewpoints_that_apply_to_a_model_and_library_list_says_what_each_is_for() {
    let (model, library) = viewpoint_world();
    let dir = model.parent().unwrap().to_path_buf();
    write_in(
        &dir,
        "vp-actors.viewpoint.yaml",
        "id: vp-actors\ntitle: Actors\nschemas: [default:@sch]\ntypes: [Actor]\n",
    );
    write_in(
        &dir,
        "vp-places.viewpoint.yaml",
        "id: vp-places\ntitle: Places\nschemas: [default:@sch]\ntypes: [Place]\nrelationships: [near]\n",
    );
    // Written against a schema the model does not use: not applicable.
    write_in(
        &dir,
        "other.schema.yaml",
        "id: other\nclasses:\n  - name: Z\n",
    );
    write_in(
        &dir,
        "vp-elsewhere.viewpoint.yaml",
        "id: vp-elsewhere\nschemas: [default:@other]\ntypes: [Z]\n",
    );
    let library: Vec<String> = library.into_iter().chain([dir_str(&dir)]).collect();
    let listed = run_view_command(
        &model,
        &ViewOptions {
            library: library.clone(),
            list_viewpoints: true,
            ..ViewOptions::default()
        },
    )
    .unwrap();
    assert!(
        listed.contains("id: vp-actors") && listed.contains("id: vp-places"),
        "{listed}"
    );
    assert!(
        !listed.contains("vp-elsewhere"),
        "not written against a schema the model uses: {listed}"
    );
    assert!(
        listed.contains("title: Actors") && listed.contains("nodes: 2"),
        "{listed}"
    );

    let catalogue = gulliver::run_library_list(&library, false).unwrap();
    assert!(
        catalogue.contains("kind: viewpoint") && catalogue.contains("title: Places"),
        "{catalogue}"
    );
    assert!(
        catalogue.contains("- sch"),
        "a viewpoint lists the schema it is written against: {catalogue}"
    );
}

#[test]
fn list_ids_prints_one_kind_and_id_per_line_sorted() {
    let dir = scratch();
    write_in(&dir, "b.model.yaml", "id: b\n");
    write_in(&dir, "a.model.yaml", "id: a\n");
    write_in(&dir, "s.schema.yaml", "id: s\nclasses:\n  - name: A\n");
    let ids = gulliver::run_library_list(&[dir_str(&dir)], true).unwrap();
    assert_eq!(ids, "model a\nmodel b\nschema s\n");
}

#[test]
fn a_viewpoint_can_draw_and_be_listed_for_a_schema() {
    let (model, library) = viewpoint_world();
    let dir = model.parent().unwrap().to_path_buf();
    write_in(
        &dir,
        "vp-actors.viewpoint.yaml",
        "id: vp-actors\ntitle: Actors\nschemas: [default:@sch]\ntypes: [Thing]\nrelationships: [serves]\n",
    );
    let library: Vec<String> = library.into_iter().chain([dir_str(&dir)]).collect();
    let options = |viewpoint: Option<&str>, list_viewpoints| ViewOptions {
        library: library.clone(),
        viewpoint: viewpoint.map(str::to_string),
        list_viewpoints,
        ..ViewOptions::default()
    };
    // Classes: `Thing` and its descendant `Actor`, not `Place`; edges: `serves`, not `near`.
    let drawn = run_view_command(Path::new("@sch"), &options(Some("vp-actors"), false)).unwrap();
    assert!(
        drawn.contains("#Thing") && drawn.contains("#Actor"),
        "{drawn}"
    );
    assert!(
        !drawn.contains("#Place") && !drawn.contains("near"),
        "{drawn}"
    );
    assert!(drawn.contains("serves"), "{drawn}");
    let listed = run_view_command(Path::new("@sch"), &options(None, true)).unwrap();
    assert!(
        listed.contains("id: vp-actors") && listed.contains("title: Actors"),
        "{listed}"
    );
}

#[test]
fn a_library_entry_that_selects_nothing_is_harmless_but_a_missing_path_is_not() {
    let dir = scratch();
    write_in(
        &dir,
        "lib/m.model.yaml",
        "id: m\nelements:\n  - id: a\n    type: Thing\n",
    );
    write_in(
        &dir,
        "lib/s.schema.yaml",
        "id: s\nclasses:\n  - name: Thing\n",
    );
    let lib = dir_str(&dir.join("lib"));
    let empty_glob = dir_str(&dir.join("profiles/**/*.schema.*"));
    // The empty glob is listed with no files, and the rest of the library works.
    let listing =
        gulliver::run_library_list(&[lib.clone(), empty_glob.clone()], true).expect("harmless");
    assert!(
        listing.contains("model m") && listing.contains("schema s"),
        "{listing}"
    );
    let full = gulliver::run_library_list(&[lib.clone(), empty_glob], false).unwrap();
    assert!(full.contains("files: 0"), "{full}");
    // A path that does not exist at all is still a typo.
    let missing = gulliver::run_library_list(&[lib, dir_str(&dir.join("nope"))], true).unwrap_err();
    assert!(
        missing.diagnostics[0].message.contains("does not exist"),
        "{missing:?}"
    );
}
