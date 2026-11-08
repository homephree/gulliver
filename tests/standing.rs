//! Phase 13, step 3 (`dev_log/PHASE-13.md`): a standing workspace is a cache of the files.
//!
//! The differential test: after every change to the files, the standing workspace equals one built from the files on
//! disc in library order (`standing_snapshot` against `workspace_snapshot`). Then the smaller promises: refreshing
//! with nothing changed costs nothing, `load` is atomic and idempotent, `retractions` reads what is in force.

mod common;
use common::{scratch, write_in};
use gulliver::model::standing::Standing;
use gulliver::{standing_snapshot, workspace_snapshot};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const SCHEMA: &str = r#"id: t
classes:
  - name: Thing
    properties:
      - {name: name, range: string, required: true}
      - {name: size, range: integer}
      - {name: tags, range: string, multivalued: true}
"#;

fn model(extra_header: &str, elements: &str) -> String {
    format!("id: m\nschemas: [default:@t]\n{extra_header}elements:\n{elements}")
}

struct Project {
    dir: PathBuf,
    flags: Vec<String>,
}

fn project() -> Project {
    let dir = scratch();
    write_in(&dir, "t.schema.yaml", SCHEMA);
    write_in(
        &dir,
        "base.model.yaml",
        &model(
            "",
            "  - {id: y, type: Thing, properties: {name: [\"Y\"], size: [\"1\"], tags: [a]}}\n",
        ),
    );
    std::fs::create_dir_all(dir.join("changes")).unwrap();
    let flags = vec![
        dir.join("*.schema.yaml").to_string_lossy().into_owned(),
        dir.join("base.model.yaml").to_string_lossy().into_owned(),
        dir.join("changes/*.model.yaml")
            .to_string_lossy()
            .into_owned(),
    ];
    Project { dir, flags }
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

/// The standing workspace and a fresh build of the same files must agree.
fn assert_equal_to_fresh(project: &Project, standing: &mut Standing, step: &str) {
    standing
        .refresh()
        .unwrap_or_else(|d| panic!("{step}: {d:?}"));
    let warm = standing_snapshot(standing).unwrap();
    let cold = workspace_snapshot(&project.flags).unwrap();
    assert_eq!(differences(&warm, &cold), Vec::<String>::new(), "{step}");
}

fn change(dir: &Path, name: &str, elements: &str) {
    write_in(dir, &format!("changes/{name}"), &model("", elements));
}

const SIZE_AND_TAG_B: &str =
    "  - {id: y, type: Thing, properties: {name: [\"Y\"], size: [\"2\"], tags: [b]}}\n";
const SIZE_3: &str = "  - {id: y, type: Thing, properties: {name: [\"Y\"], size: [\"3\"]}}\n";
const SIZE_5: &str =
    "  - {id: y, type: Thing, properties: {name: [\"Y\"], size: [\"5\"], tags: [b]}}\n";

#[test]
fn after_every_change_to_the_files_a_standing_workspace_equals_a_fresh_one() {
    let p = project();
    let mut standing = Standing::open_in(&p.dir, &p.flags).unwrap();
    assert_equal_to_fresh(&p, &mut standing, "as opened");

    change(&p.dir, "0001-a.model.yaml", SIZE_AND_TAG_B);
    assert_equal_to_fresh(&p, &mut standing, "a change file is appended");

    change(&p.dir, "0002-b.model.yaml", SIZE_3);
    assert_equal_to_fresh(&p, &mut standing, "a later change file wins a clash");

    change(&p.dir, "0001-a.model.yaml", SIZE_5);
    assert_equal_to_fresh(&p, &mut standing, "an earlier file is edited");

    change(
        &p.dir,
        "0001a-middle.model.yaml",
        "  - {id: z, type: Thing, properties: {name: [\"Z\"]}}\n",
    );
    assert_equal_to_fresh(&p, &mut standing, "a file whose name sorts into the middle");

    std::fs::remove_file(p.dir.join("changes/0002-b.model.yaml")).unwrap();
    assert_equal_to_fresh(&p, &mut standing, "a file is removed");

    write_in(
        &p.dir,
        "changes/0003-retract.model.yaml",
        &model(
            "retract: [y]\n",
            "  - {id: w, type: Thing, properties: {name: [\"W\"]}}\n",
        ),
    );
    assert_equal_to_fresh(&p, &mut standing, "a retraction");

    std::fs::remove_file(p.dir.join("changes/0003-retract.model.yaml")).unwrap();
    assert_equal_to_fresh(&p, &mut standing, "the retraction is taken away");

    // The schema changes too: a model that conformed no longer does.
    write_in(
        &p.dir,
        "t.schema.yaml",
        &SCHEMA.replace("range: integer", "range: boolean"),
    );
    assert_equal_to_fresh(&p, &mut standing, "the schema changes under the models");
}

#[test]
fn refreshing_with_nothing_changed_rebuilds_nothing() {
    let p = project();
    let mut standing = Standing::open_in(&p.dir, &p.flags).unwrap();
    let first = standing.refresh().unwrap();
    assert!(!first.changed);
    assert_eq!(standing.generation(), 0);
    change(&p.dir, "0001-a.model.yaml", SIZE_AND_TAG_B);
    let second = standing.refresh().unwrap();
    assert!(second.changed && second.added.len() == 1, "{second:?}");
    assert_eq!(second.ids, ["model m"]);
    assert_eq!(standing.generation(), 1);
    assert!(!standing.refresh().unwrap().changed);
    assert_eq!(standing.generation(), 1);
}

#[test]
fn a_file_that_does_not_parse_is_set_aside_and_the_rest_keeps_working() {
    let p = project();
    let mut standing = Standing::open_in(&p.dir, &p.flags).unwrap();
    let before = standing_snapshot(&mut standing).unwrap();
    write_in(
        &p.dir,
        "changes/0001-broken.model.yaml",
        "::: not yet yaml :::",
    );
    let refresh = standing.refresh().expect("the workspace still builds");
    assert!(refresh.changed);
    assert_eq!(standing.workspace().unwrap().skipped().len(), 1);
    assert!(standing.workspace().unwrap().require_complete().is_err());
    let broken = standing_snapshot(&mut standing).unwrap();
    assert!(
        broken["skipped"].contains("0001-broken.model.yaml"),
        "{broken:?}"
    );
    assert_equal_to_fresh(&p, &mut standing, "a broken file is part of the state");
    write_in(&p.dir, "changes/0001-broken.model.yaml", &model("", SIZE_3));
    assert!(
        standing.refresh().unwrap().changed,
        "the next refresh picks up the fix"
    );
    assert!(standing.workspace().unwrap().skipped().is_empty());
    let fixed = standing_snapshot(&mut standing).unwrap();
    assert!(!fixed.contains_key("skipped"));
    assert_ne!(differences(&before, &fixed).len(), 0);
}

#[test]
fn a_fix_loads_while_another_file_is_still_broken_and_a_new_broken_file_is_refused() {
    let p = project();
    write_in(
        &p.dir,
        "changes/0001-broken.model.yaml",
        "::: not yet yaml :::",
    );
    let mut standing = Standing::open_in(&p.dir, &p.flags).unwrap();
    let good = write_in(&p.dir, "good.model.yaml", &model("", SIZE_3));
    let report = standing
        .load(&[good.to_string_lossy().into_owned()])
        .expect("a file that was already broken is not this load's fault");
    assert!(
        report
            .still_failing
            .iter()
            .any(|m| m.contains("0001-broken")),
        "{report:?}"
    );
    let bad = write_in(&p.dir, "worse.model.yaml", "::: also not yaml :::");
    let error = standing
        .load(&[bad.to_string_lossy().into_owned()])
        .unwrap_err();
    assert!(
        error.diagnostics[0].message.contains("worse.model.yaml"),
        "{error:?}"
    );
}

#[test]
fn load_adds_a_file_after_the_rest_and_is_idempotent() {
    let p = project();
    let mut standing = Standing::open_in(&p.dir, &p.flags).unwrap();
    // A file outside every glob: loading it names it, and it comes last.
    let extra = write_in(&p.dir, "extra.model.yaml", &model("", SIZE_3));
    let extra = extra.to_string_lossy().into_owned();
    let report = standing.load(std::slice::from_ref(&extra)).unwrap();
    assert!(report.changed && report.added.len() == 1, "{report:?}");
    assert_eq!(standing.loaded_entries(), std::slice::from_ref(&extra));
    let size = gulliver::run_query_command(
        Path::new("@m"),
        &gulliver::QueryOptions {
            library: {
                let mut library = p.flags.clone();
                library.push(extra.clone());
                library
            },
            sparql: Some("SELECT ?s WHERE { :y default:size ?s }".to_string()),
            format: gulliver::QueryFormat::Csv,
            ..gulliver::QueryOptions::default()
        },
    )
    .unwrap();
    assert_eq!(
        size.trim(),
        "s\n3",
        "the loaded file is later than the rest"
    );
    let generation = standing.generation();
    assert!(
        !standing.load(&[extra]).unwrap().changed,
        "loading what is loaded changes nothing"
    );
    assert_eq!(standing.generation(), generation);
}

#[test]
fn a_load_that_fails_its_check_changes_nothing() {
    let p = project();
    let mut standing = Standing::open_in(&p.dir, &p.flags).unwrap();
    let before = standing_snapshot(&mut standing).unwrap();
    let bad = write_in(
        &p.dir,
        "bad.model.yaml",
        &model(
            "",
            "  - {id: y, type: Thing, properties: {name: [\"Y\"], size: [\"not a number\"]}}\n",
        ),
    );
    let error = standing
        .load(&[bad.to_string_lossy().into_owned()])
        .unwrap_err();
    assert!(
        error.diagnostics[0].message.contains("integer"),
        "{error:?}"
    );
    assert!(
        standing.loaded_entries().is_empty(),
        "the entry was not kept"
    );
    assert_eq!(standing.generation(), 0);
    let after = standing_snapshot(&mut standing).unwrap();
    assert_eq!(differences(&before, &after), Vec::<String>::new());
}

#[test]
fn retractions_lists_what_is_in_force_and_who_declared_it() {
    let p = project();
    let mut standing = Standing::open_in(&p.dir, &p.flags).unwrap();
    assert!(standing.retractions().unwrap().is_empty());
    write_in(
        &p.dir,
        "changes/0001-retract.model.yaml",
        &model(
            "retract: [y]\n",
            "  - {id: w, type: Thing, properties: {name: [\"W\"]}}\n",
        ),
    );
    let found = standing.retractions().unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].entry, "y");
    assert!(found[0].declared_in[0].ends_with("0001-retract.model.yaml"));
}

// ---- the REPL holds a standing workspace (step 4) --------------------------------------------------------------------------------

fn repl(dir: &Path, script: &str) -> String {
    use std::io::Write;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_gulliver"))
        .arg("repl")
        .env_remove("GULLIVER_LIBRARY")
        .current_dir(dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the binary runs");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_repl_loads_a_file_and_the_next_command_sees_it() {
    let dir = scratch();
    write_in(
        &dir,
        "gulliver.yaml",
        "library: [\"t.schema.yaml\", \"base.model.yaml\"]\n",
    );
    write_in(&dir, "t.schema.yaml", SCHEMA);
    write_in(
        &dir,
        "base.model.yaml",
        &model(
            "",
            "  - {id: y, type: Thing, properties: {name: [\"Y\"], size: [\"1\"]}}\n",
        ),
    );
    // A later file overwrites `size` (one slot, same name) and adds an element.
    write_in(
        &dir,
        "step1.model.yaml",
        &model(
            "",
            "  - {id: y, type: Thing, properties: {size: [\"2\"]}}\n  - {id: z, type: Thing, properties: {name: [\"Z\"]}}\n",
        ),
    );
    let ask = "query @m --sparql 'SELECT ?s WHERE { ?e a default:Thing ; default:size ?s } ORDER BY ?s'\n";
    let out = repl(
        &dir,
        &format!("{ask}load step1.model.yaml\n{ask}retractions\n"),
    );
    let (before, after) = out.split_once("added").expect("load reports what it added");
    assert!(before.contains('1') && !before.contains('2'), "{out}");
    assert!(after.contains("step1.model.yaml"), "{out}");
    assert!(
        after.contains('2') && !after.contains("\"1\""),
        "size is overwritten: {out}"
    );
}

#[test]
fn a_repl_refuses_a_library_of_its_own() {
    let dir = scratch();
    write_in(&dir, "gulliver.yaml", "library: [\"t.schema.yaml\"]\n");
    write_in(&dir, "t.schema.yaml", SCHEMA);
    let out = repl(&dir, "list --ids --library other\nlist --ids\n");
    assert!(out.contains("drop --library"), "{out}");
    assert!(
        out.contains("schema t"),
        "the plain command still works: {out}"
    );
}

// ---- a load may not make things worse, but it may leave alone what was already wrong ---------------------------------------------

const PERSON_SCHEMA: &str = "id: t\nclasses:\n  - name: Person\n  - name: Thing\n    properties:\n      - {name: owner, range: Person}\n";
const BAD_MODEL: &str = "id: m\nschemas: [default:@t]\nelements:\n  - {id: s, type: Thing}\n  - {id: y, type: Thing, references: {owner: [s]}}\n";

fn failing_project() -> Project {
    let dir = scratch();
    write_in(&dir, "t.schema.yaml", PERSON_SCHEMA);
    write_in(&dir, "m.model.yaml", BAD_MODEL);
    let flags = vec![
        dir.join("t.schema.yaml").to_string_lossy().into_owned(),
        dir.join("m.model.yaml").to_string_lossy().into_owned(),
    ];
    Project { dir, flags }
}

#[test]
fn a_fix_loads_while_the_id_it_touches_still_fails() {
    let p = failing_project();
    let mut standing = Standing::open_in(&p.dir, &p.flags).unwrap();
    // The model fails its check (owner points at a Thing, not a Person). A schema change that does not cure it, and adds nothing wrong, loads.
    let other = write_in(
        &p.dir,
        "a.schema.yaml",
        "id: t\nclasses:\n  - name: Thing\n    properties:\n      - {name: size, range: integer}\n",
    );
    let refresh = standing
        .load(&[other.to_string_lossy().into_owned()])
        .expect("the schema is fine; the model's old problem is not this load's");
    assert!(refresh.changed);
    // The model is a part of its own id: changing it while it still fails the same way is also allowed, and the problem is reported.
    let again = write_in(
        &p.dir,
        "b.model.yaml",
        "id: m\nschemas: [default:@t]\nelements:\n  - {id: z, type: Thing}\n",
    );
    let refresh = standing
        .load(&[again.to_string_lossy().into_owned()])
        .expect("an unchanged diagnostic is not a reason to refuse");
    assert!(
        refresh
            .still_failing
            .iter()
            .any(|m| m.contains("expected one of")),
        "{refresh:?}"
    );
}

#[test]
fn the_cure_is_loadable_and_clears_the_diagnostic() {
    let p = failing_project();
    let mut standing = Standing::open_in(&p.dir, &p.flags).unwrap();
    let cure = write_in(
        &p.dir,
        "cure.schema.yaml",
        "id: t\nclasses:\n  - name: Thing\n    properties:\n      - {name: owner, range: Thing}\n",
    );
    standing
        .load(&[cure.to_string_lossy().into_owned()])
        .expect("overwriting the owner slot makes the model valid");
    assert!(
        standing
            .workspace()
            .unwrap()
            .check_model_id("m", &[])
            .is_ok()
    );
}

#[test]
fn a_load_that_adds_a_new_problem_is_still_refused_when_one_already_exists() {
    let p = failing_project();
    let mut standing = Standing::open_in(&p.dir, &p.flags).unwrap();
    let worse = write_in(
        &p.dir,
        "worse.model.yaml",
        "id: m\nschemas: [default:@t]\nelements:\n  - {id: w, type: Nope}\n",
    );
    let error = standing
        .load(&[worse.to_string_lossy().into_owned()])
        .unwrap_err();
    assert!(
        error.diagnostics.iter().any(|d| d.message.contains("Nope")),
        "{error:?}"
    );
    assert!(standing.loaded_entries().is_empty());
}

#[test]
fn a_repl_warns_about_a_file_it_could_not_read_and_carries_on() {
    let dir = scratch();
    write_in(
        &dir,
        "gulliver.yaml",
        "library: [\"t.schema.yaml\", \"changes/*.yaml\"]\n",
    );
    write_in(&dir, "t.schema.yaml", SCHEMA);
    write_in(&dir, "changes/0001-broken.model.yaml", "::: not yaml :::");
    let out = repl(&dir, "list --ids\ncheck @t\n");
    assert!(
        out.contains("schema t") && out.contains("warning: skipped"),
        "{out}"
    );
    assert!(out.contains("0001-broken"), "check names the file: {out}");
}
