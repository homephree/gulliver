//! Integration tests for `--schema`/`--model` accepting a directory,
//! expanded non-recursively to every `.yaml`/`.yml`/`.ttl`/`.turtle` file
//! directly inside it. See `PHASE-5.md` and the doc comments on
//! `model::expand_paths`/`ArchitectureStore::load_schemas`.

use std::path::PathBuf;

/// A fresh temp directory for one test, cleaned up on the next run of the
/// same test (not on drop — matches this codebase's existing style of
/// writing straight into `std::env::temp_dir()`).
fn temp_subdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &std::path::Path, filename: &str, contents: &str) {
    std::fs::write(dir.join(filename), contents).unwrap();
}

const WIDGET_A_SCHEMA: &str = "\
id: widget-a
version: \"0.1\"
namespace: \"https://example.org/widget-a#\"
prefix: a
classes:
  - name: WidgetA
";

const WIDGET_B_SCHEMA: &str = "\
id: widget-b
version: \"0.1\"
namespace: \"https://example.org/widget-b#\"
prefix: b
classes:
  - name: WidgetB
";

#[test]
fn schema_check_loads_every_schema_file_from_a_directory() {
    let dir = temp_subdir("gulliver_dir_import_test_schema_check");
    write(&dir, "widget-a.yaml", WIDGET_A_SCHEMA);
    write(&dir, "widget-b.yaml", WIDGET_B_SCHEMA);
    // A profile importing both, to prove the directory's files actually
    // resolved (not just "didn't error") — cross-referencing widget-b from
    // widget-a's own file would need `imports:`, so this checks a third
    // file that imports the pair found in the directory.
    let profile_path = dir.join("uses-both.yaml");
    std::fs::write(
        &profile_path,
        "\
id: uses-both
version: \"0.1\"
namespace: \"https://example.org/uses-both#\"
prefix: p
references:
  a: \"https://example.org/widget-a#\"
  b: \"https://example.org/widget-b#\"
imports: [widget-a, widget-b]
classes:
  - name: Combiner
    extends: a:WidgetA
",
    )
    .unwrap();

    let summary = gulliver::run_schema_command(&profile_path, &[dir.to_str().unwrap().to_string()])
        .expect("a directory of schemas should satisfy the profile's imports");
    assert_eq!(summary.id, "uses-both");
}

#[test]
fn model_check_loads_a_transitively_needed_schema_from_a_directory() {
    // A model must name, in its own `schemas:`, every schema whose prefix
    // it actually writes a `type:` under — but a schema *that one imports*
    // (needed only for the closure `load_schemas` checks, not for any
    // prefix the model itself uses) can still arrive via `--schema
    // <directory>`, exactly like an unreferenced `--schema` always could.
    let dir = temp_subdir("gulliver_dir_import_test_model_check");
    write(&dir, "widget-a.yaml", WIDGET_A_SCHEMA);
    // A stray non-schema file must be ignored, not choke ingestion.
    write(&dir, "README.md", "not a schema");
    write(&dir, "notes.txt", "also not a schema");

    // A profile-style schema: imports widget-a (schema-level closure), and
    // extends its class — the same shape as interface-profile.schema.yaml
    // importing archimate-epr in the real fixtures.
    let profile_path = dir.join("widget-a-profile.yaml");
    std::fs::write(
        &profile_path,
        "\
id: widget-a-profile
version: \"0.1\"
namespace: \"https://example.org/widget-a-profile#\"
prefix: wp
references:
  a: \"https://example.org/widget-a#\"
imports: [widget-a]
classes:
  - name: WidgetAProfile
    extends: a:WidgetA
",
    )
    .unwrap();

    // The model names only the profile directly (for its own "wp" prefix)
    // — not widget-a, which it never writes a bare or qualified type
    // under. It lives outside `dir`, so `schemas:` names the profile by
    // its absolute path.
    let model_path = std::env::temp_dir().join("gulliver_dir_import_test_model.yaml");
    std::fs::write(
        &model_path,
        format!(
            "\
id: uses-profile-only
namespace: \"https://example.org/uses-profile-only#\"
schemas: [{:?}]
elements:
  - id: w1
    type: WidgetAProfile
",
            format!("default {}", profile_path.to_str().unwrap())
        ),
    )
    .unwrap();

    let summary = gulliver::run_model_check_command(
        &model_path,
        &[dir.to_str().unwrap().to_string()],
        &[],
    )
    .expect(
        "widget-a, needed only for the profile's own closure, should be found via --schema <dir>",
    );
    assert_eq!(summary.element_count, 1);
}

#[test]
fn a_directory_that_is_empty_of_loadable_files_supplies_nothing() {
    let dir = temp_subdir("gulliver_dir_import_test_empty");
    write(&dir, "README.md", "nothing loadable here");

    let diagnostics = gulliver::run_schema_command(
        &std::env::temp_dir().join("does-not-matter.yaml"),
        &[dir.to_str().unwrap().to_string()],
    )
    .expect_err("the subject file still doesn't exist, so this should fail regardless");
    // The failure should be about the missing subject file, not about the
    // (correctly empty) directory expansion.
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("failed to read"))
    );
}

#[test]
fn two_files_in_a_directory_claiming_the_same_schema_id_is_reported() {
    let dir = temp_subdir("gulliver_dir_import_test_duplicate");
    write(&dir, "widget-a.yaml", WIDGET_A_SCHEMA);
    // A second file, different name, same declared id.
    write(&dir, "widget-a-copy.yaml", WIDGET_A_SCHEMA);

    let diagnostics = gulliver::run_schema_command(
        &dir.join("widget-a.yaml"),
        &[dir.to_str().unwrap().to_string()],
    )
    .expect_err("two files claiming the same schema id should be rejected, not silently merged");
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|d| d.message.contains("widget-a") && d.message.contains("2 files"))
    );
}
