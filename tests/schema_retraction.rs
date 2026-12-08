//! `dev_log/Retraction.md`, steps R4 and R5: one resolved graph per schema id, and `retract:` and `unset:` in schemas.
//!
//! A schema id is folded as a model id is: what it imports, then its own parts in library order. A part's `retract:`
//! takes a class or relationship type away, and its `unset:` one property of one; each removes what the imports and
//! earlier parts declare, and what the same part or a later one declares stands. Scope is the model rule: a profile
//! that retracts changes itself and whoever names it, never the schema it took from.

mod common;
use common::{scratch, write_in};
use gulliver::{run_check_command, run_explain_targets, run_retractions};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The base vocabulary: `Person` extends `Actor`; `serves` may start at a `Device` or a `Component`; `owns` only
/// at an `Actor`.
const ARCH: &str = r#"id: arch
classes:
  - name: Actor
    properties:
      - {name: name, range: string, required: true}
      - {name: role, range: string}
  - name: Person
    extends: Actor
  - name: Component
    properties:
      - {name: name, range: string, required: true}
  - name: Device
enums:
  - {name: Level, values: [low, high]}
relationships:
  - {name: serves, source: [Device, Component], target: [Component]}
  - {name: owns, source: [Actor], target: [Component]}
"#;

struct Case {
    dir: PathBuf,
}

fn case() -> Case {
    let dir = scratch();
    write_in(&dir, "arch.schema.yaml", ARCH);
    Case { dir }
}

impl Case {
    /// A part of the profile `prof`, which imports `arch`. Parts are read in file-name order.
    fn profile(&self, name: &str, body: &str) -> PathBuf {
        write_in(
            &self.dir,
            name,
            &format!("id: prof\nimports: [arch:@arch]\n{body}"),
        )
    }
    fn file(&self, name: &str, body: &str) -> PathBuf {
        write_in(&self.dir, name, body)
    }
    /// A model `m` naming `schemas` and holding `elements`.
    fn model(&self, schemas: &str, elements: &str) {
        self.file(
            "m.model.yaml",
            &format!("id: m\nschemas: {schemas}\nelements:\n{elements}"),
        );
    }
    fn library(&self) -> Vec<String> {
        vec![self.dir.to_string_lossy().into_owned()]
    }
    fn check(&self, target: &str) -> Result<String, String> {
        run_check_command(Path::new(target), &self.library(), &[]).map_err(|d| format!("{d:?}"))
    }
    fn ok(&self, target: &str) -> String {
        self.check(target)
            .unwrap_or_else(|problem| panic!("{target} should check: {problem}"))
    }
    /// The warnings `gulliver model <target>` prints, from the command line (warnings are per process).
    fn warnings(&self, target: &str) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_gulliver"))
            .args(["model", target, "--library"])
            .arg(&self.dir)
            .output()
            .expect("gulliver runs");
        assert!(out.status.success(), "{target} should check: {out:?}");
        String::from_utf8_lossy(&out.stderr).into_owned()
    }
    fn error(&self, target: &str) -> String {
        self.check(target)
            .expect_err(&format!("{target} should not check"))
    }
}

const A_DEVICE: &str = "  - {id: d, type: arch:Device}\n";

// ---------------------------------------------------------------------
// Scope
// ---------------------------------------------------------------------

#[test]
fn a_profile_that_retracts_a_class_lacks_it_and_the_schema_it_imports_keeps_it() {
    let c = case();
    c.profile("prof.schema.yaml", "retract: [arch:Device]\n");
    c.ok("@prof");
    c.ok("@arch");

    // Named with the profile, the class is gone, and the message says who took it.
    c.model("[default:@prof, arch:@arch]", A_DEVICE);
    let problem = c.error("@m");
    assert!(problem.contains("Device"), "{problem}");
    assert!(
        problem.contains("prof.schema.yaml retracts"),
        "the message should name the file that retracts it: {problem}"
    );

    // Without the profile, the schema it imported still has it.
    c.model("[default:@arch]", A_DEVICE);
    c.ok("@m");
}

#[test]
fn naming_the_imported_schema_as_well_is_a_label_not_a_way_round_the_profile() {
    let c = case();
    c.profile("prof.schema.yaml", "retract: [arch:Device]\n");
    // `arch` is named so the model can write `arch:Component`; the profile imports it, so the profile's view wins.
    c.model(
        "[default:@prof, arch:@arch]",
        "  - {id: k, type: arch:Component, properties: {name: K}}\n",
    );
    c.ok("@m");
    c.model("[default:@prof, arch:@arch]", A_DEVICE);
    c.error("@m");
}

#[test]
fn two_profiles_named_together_union_as_models_do() {
    let c = case();
    c.profile("prof.schema.yaml", "retract: [arch:Device]\n");
    c.file(
        "other.schema.yaml",
        "id: other\nimports: [arch:@arch]\nclasses:\n  - name: Note\n",
    );
    // `other` imports `arch` and retracts nothing, so `Device` is there through it.
    c.model("[default:@prof, o:@other, arch:@arch]", A_DEVICE);
    c.ok("@m");
}

// ---------------------------------------------------------------------
// What is left pointing at a retracted class
// ---------------------------------------------------------------------

#[test]
fn a_relationship_end_that_lists_other_classes_simply_loses_the_retracted_one() {
    let c = case();
    c.profile("prof.schema.yaml", "retract: [arch:Device]\n");
    c.ok("@prof");
    c.model(
        "[default:@prof, arch:@arch]",
        "  - {id: k, type: arch:Component, properties: {name: K}}\n  - {id: l, type: arch:Component, properties: {name: L}}\nrelationships:\n  - {id: s, type: arch:serves, source: k, target: l}\n",
    );
    c.ok("@m");
}

#[test]
fn a_class_extending_a_retracted_class_and_an_end_left_empty_are_reported_naming_the_file() {
    let c = case();
    c.profile("prof.schema.yaml", "retract: [arch:Actor]\n");
    let problem = c.error("@prof");
    assert!(
        problem.contains("Person extends undeclared class") && problem.contains("retracts it"),
        "{problem}"
    );
    assert!(
        problem.contains("ownsShape has no source class left"),
        "{problem}"
    );
    assert!(
        !problem.contains("servesShape"),
        "serves never listed Actor: {problem}"
    );
}

#[test]
fn a_property_whose_range_was_retracted_is_reported() {
    let c = case();
    c.profile(
        "prof.schema.yaml",
        "retract: [arch:Device]\nclasses:\n  - name: Rack\n    properties:\n      - {name: holds, range: arch:Device}\n",
    );
    let problem = c.error("@prof");
    assert!(
        problem.contains("references undeclared class") && problem.contains("retracts it"),
        "{problem}"
    );
}

// ---------------------------------------------------------------------
// unset
// ---------------------------------------------------------------------

#[test]
fn unset_takes_one_property_and_the_class_keeps_the_others() {
    let c = case();
    c.profile(
        "prof.schema.yaml",
        "unset:\n  - {class: arch:Actor, property: role}\n",
    );
    c.ok("@prof");
    // Shapes are open: a value of a property the class no longer declares is a warning, as for any undeclared key.
    c.model(
        "[default:@prof, arch:@arch]",
        "  - {id: a, type: arch:Actor, properties: {name: A, role: lead}}\n",
    );
    let warnings = c.warnings("@m");
    assert!(
        warnings.contains("arch#role, which") && warnings.contains("does not declare"),
        "{warnings}"
    );
    c.model(
        "[default:@arch]",
        "  - {id: a, type: arch:Actor, properties: {name: A, role: lead}}\n",
    );
    assert!(!c.warnings("@m").contains("role"));

    // `name` is still declared, and still required.
    c.model(
        "[default:@prof, arch:@arch]",
        "  - {id: a, type: arch:Actor}\n",
    );
    let problem = c.error("@m");
    assert!(problem.contains("name"), "{problem}");
    c.model(
        "[default:@prof, arch:@arch]",
        "  - {id: a, type: arch:Actor, properties: {name: A}}\n",
    );
    c.ok("@m");
}

#[test]
fn unset_reaches_a_relationship_type_too() {
    let c = case();
    c.file(
        "rel.schema.yaml",
        "id: rel\nclasses:\n  - name: T\nrelationships:\n  - name: uses\n    source: [T]\n    target: [T]\n    properties:\n      - {name: since, range: date}\n",
    );
    c.file(
        "rel2.schema.yaml",
        "id: rel2\nimports: [rel:@rel]\nunset:\n  - {relationship: rel:uses, property: since}\n",
    );
    c.ok("@rel2");
    c.file(
        "m.model.yaml",
        "id: m\nschemas: [default:@rel2, rel:@rel]\nelements:\n  - {id: a, type: rel:T}\nrelationships:\n  - {id: u, type: rel:uses, source: a, target: a, properties: {since: \"2020\"}}\n",
    );
    let warnings = c.warnings("@m");
    assert!(warnings.contains("rel#since, which"), "{warnings}");
}

// ---------------------------------------------------------------------
// Order within an id
// ---------------------------------------------------------------------

#[test]
fn a_part_that_retracts_a_class_and_declares_it_again_replaces_it() {
    let c = case();
    c.file(
        "own1.schema.yaml",
        "id: own\nclasses:\n  - name: Thing\n    properties:\n      - {name: size, range: integer}\n",
    );
    c.file(
        "own2.schema.yaml",
        "id: own\nretract: [Thing]\nclasses:\n  - name: Thing\n    properties:\n      - {name: label, range: string}\n",
    );
    c.ok("@own");
    c.file(
        "m.model.yaml",
        "id: m\nschemas: [default:@own]\nelements:\n  - {id: t, type: Thing, properties: {size: \"3\"}}\n",
    );
    let warnings = c.warnings("@m");
    assert!(
        warnings.contains("own#size, which"),
        "only part 2's Thing stands: {warnings}"
    );
    c.file(
        "m.model.yaml",
        "id: m\nschemas: [default:@own]\nelements:\n  - {id: t, type: Thing, properties: {label: T}}\n",
    );
    c.ok("@m");
}

#[test]
fn a_later_part_that_declares_a_retracted_class_again_brings_it_back() {
    let c = case();
    c.file("own1.schema.yaml", "id: own\nclasses:\n  - name: Thing\n");
    c.file("own2.schema.yaml", "id: own\nretract: [Thing]\n");
    c.file("own3.schema.yaml", "id: own\nclasses:\n  - name: Thing\n");
    c.file(
        "m.model.yaml",
        "id: m\nschemas: [default:@own]\nelements:\n  - {id: t, type: Thing}\n",
    );
    c.ok("@m");
}

#[test]
fn a_retraction_no_later_part_undoes_is_in_force() {
    let c = case();
    c.file(
        "own1.schema.yaml",
        "id: own\nclasses:\n  - name: Thing\n  - name: Other\n",
    );
    c.file("own2.schema.yaml", "id: own\nretract: [Thing]\n");
    c.file(
        "m.model.yaml",
        "id: m\nschemas: [default:@own]\nelements:\n  - {id: t, type: Thing}\n",
    );
    c.error("@m");
    let summary = c.ok("@own");
    assert!(!summary.contains("#Thing"), "{summary}");
    assert!(summary.contains("#Other"), "{summary}");
}

// ---------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------

#[test]
fn a_retraction_that_matches_nothing_before_it_is_an_error() {
    let c = case();
    c.file("own.schema.yaml", "id: own\nretract: [Ghost]\n");
    let problem = c.error("@own");
    assert!(
        problem.contains("matches nothing declared before it"),
        "{problem}"
    );
}

#[test]
fn a_file_cannot_retract_its_own_only_declaration() {
    let c = case();
    c.file(
        "own.schema.yaml",
        "id: own\nretract: [Thing]\nclasses:\n  - name: Thing\n",
    );
    let problem = c.error("@own");
    assert!(
        problem.contains("matches nothing declared before it"),
        "{problem}"
    );
}

#[test]
fn a_bare_name_for_an_imported_class_says_how_to_write_it() {
    let c = case();
    c.profile("prof.schema.yaml", "retract: [Device]\n");
    let problem = c.error("@prof");
    assert!(problem.contains("write arch:Device"), "{problem}");
}

#[test]
fn an_enum_cannot_be_retracted_and_the_message_says_why() {
    let c = case();
    c.profile("prof.schema.yaml", "retract: [arch:Level]\n");
    let problem = c.error("@prof");
    assert!(problem.contains("Level is an enum"), "{problem}");
}

#[test]
fn an_unknown_label_or_property_is_an_error() {
    let c = case();
    c.profile("prof.schema.yaml", "retract: [zz:Device]\n");
    let problem = c.error("@prof");
    assert!(problem.contains("does not import"), "{problem}");

    let c = case();
    c.profile(
        "prof.schema.yaml",
        "unset:\n  - {class: arch:Actor, property: colour}\n",
    );
    let problem = c.error("@prof");
    assert!(
        problem.contains("matches nothing declared before it"),
        "{problem}"
    );
}

#[test]
fn a_model_cannot_retract_schema_things() {
    let c = case();
    c.model("[default:@arch]", A_DEVICE);
    c.file(
        "m2.model.yaml",
        "id: m\nschemas: [default:@arch]\nretract: [\"arch:Device\"]\n",
    );
    let problem = c.error("@m");
    assert!(problem.contains("arch"), "{problem}");
}

// ---------------------------------------------------------------------
// Reporting
// ---------------------------------------------------------------------

#[test]
fn retractions_lists_schema_entries_with_what_they_removed() {
    let c = case();
    c.profile(
        "prof.schema.yaml",
        "retract: [arch:Device, arch:owns]\nunset:\n  - {class: arch:Actor, property: role}\n",
    );
    let out = run_retractions(&c.library()).unwrap_or_else(|d| panic!("{d:?}"));
    assert!(out.contains("schema: prof"), "{out}");
    assert!(out.contains("kind: class"), "{out}");
    assert!(out.contains("kind: relationship"), "{out}");
    assert!(out.contains("kind: property"), "{out}");
    assert!(out.contains("arch.schema.yaml"), "{out}");
    assert!(!out.contains("model: prof"), "{out}");
}

#[test]
fn explain_of_a_model_lists_its_schemas_retractions() {
    let c = case();
    c.profile("prof.schema.yaml", "retract: [arch:Device]\n");
    c.model(
        "[default:@prof, arch:@arch]",
        "  - {id: k, type: arch:Component, properties: {name: K}}\n",
    );
    let out = run_explain_targets(&["@m".to_string()], &c.library(), &[])
        .unwrap_or_else(|d| panic!("{d:?}"));
    assert!(out.contains("schema: prof"), "{out}");
    assert!(out.contains("entry: arch:Device"), "{out}");
}
