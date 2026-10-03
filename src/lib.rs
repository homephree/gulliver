//! Gulliver library root.

pub mod command;
pub mod diagnostic;
pub mod docs;
pub mod loader;
#[cfg(feature = "mcp")]
pub mod mcp;
pub mod model;
pub mod repl;

use diagnostic::{Diagnostic, DiagnosticDocument};
use model::workspace::Workspace;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// The greeting printed by the `hello` command. Returned (not printed) so it
/// can be unit-tested.
pub fn greeting() -> String {
    "Hello, world from Gulliver — an architecture compiler and runtime.".to_string()
}

/// Summary printed by `gulliver schema <path>` on success — a *view* over a
/// loaded `model::Schema`, not the schema itself. Kept as its own type (and
/// the side of the pair that derives `Serialize`) so this command's YAML
/// output is a stable contract with a shape of its own choosing, free to
/// diverge from however `model::Schema` happens to represent a loaded schema
/// internally as that type grows. See CLAUDE.md: "Models are authoritative;
/// views are derived."
#[derive(Debug, Serialize)]
pub struct SchemaSummary {
    pub id: String,
    pub version: String,
    pub element_types: Vec<String>,
    pub relationship_types: Vec<String>,
}

/// Loads and validates a schema file. `Err` covers every failure mode —
/// I/O, parsing, cross-reference and SHACL-shape problems alike — as a
/// single `DiagnosticDocument` so the CLI has one thing to print.
///
/// `import_paths` supplies any schemas this one declares in `imports:` (a
/// profile importing ArchiMate and FHIR, say) — each entry may be a single
/// schema file or a directory of them (`.yaml`/`.yml`/`.ttl`/`.turtle`,
/// non-recursive; see `model::expand_paths`). They're loaded alongside so
/// the schema's references resolve, but only the schema at `path` is
/// reported on. A schema with no imports needs none.
pub fn run_schema_command(
    path: &Path,
    import_paths: &[String],
) -> Result<SchemaSummary, DiagnosticDocument> {
    let mut workspace = Workspace::new()?;
    let mut paths = vec![path.to_path_buf()];
    paths.extend(model::expand_paths(import_paths));
    workspace.load_schemas(&paths)?;
    // Schemas are reported in load order, so the subject is first.
    let schema = workspace
        .check_schemas()?
        .into_iter()
        .next()
        .expect("the subject schema was loaded first");
    Ok(SchemaSummary {
        id: schema.id,
        version: schema.version,
        element_types: schema.element_types,
        relationship_types: schema.relationship_types,
    })
}

/// Summary printed by `gulliver model check <path> --schema ...` on success
/// — the model-side equivalent of `SchemaSummary`, for the same reason (a
/// stable, deliberately chosen output contract, independent of however
/// `model::Model`/`model::Schema` happen to be shaped internally).
#[derive(Debug, Serialize)]
pub struct ModelCheckSummary {
    pub model_id: String,
    pub schema_ids: Vec<String>,
    /// Provenance notes carried through from `model::Model::log` — empty
    /// unless the model (or one it imports — Phase 5 composes those in
    /// too) declared any. See `model_source::ModelSource::log`.
    pub log: Vec<String>,
    /// Element/relationship ids this model retracted from its base — empty
    /// for an ordinary model with nothing removed. See `model::change_set`
    /// and `model_source::ModelSource::retract`.
    pub retracted: Vec<String>,
    pub element_count: usize,
    pub relationship_count: usize,
}

/// Loads and checks the model at `model_path` — composed with whatever
/// other models it transitively names in its own `imports:` (each one's
/// elements and relationships join this model's own view before checking;
/// see `model::ModelSource::imports`), against the schemas it names in its
/// own `schemas:` (see "yaml-model.md"), plus whatever `schema_paths`
/// additionally supplies. `--model` is gone entirely — a model's own
/// `imports:` replaces it — but `schema_paths` (`--schema`) survives
/// narrowly: a hand-authored `.ttl`/`.turtle` model has no `schemas:` field
/// of its own to declare this in, so it's the only mechanism such a model
/// has. A YAML model already supplies everything itself and normally needs
/// this for nothing. `Err` covers every failure mode across both steps — a
/// bad schema, a bad model file, or a model that fails to conform — as a
/// single `DiagnosticDocument`.
pub fn run_model_check_command(
    model_path: &Path,
    schema_paths: &[String],
) -> Result<ModelCheckSummary, DiagnosticDocument> {
    let mut workspace = Workspace::new()?;
    let checked = workspace.check_model_file(model_path, &model::expand_paths(schema_paths))?;
    Ok(ModelCheckSummary::from(checked))
}

impl From<(model::Model, Vec<model::Schema>)> for ModelCheckSummary {
    fn from((model, schemas): (model::Model, Vec<model::Schema>)) -> Self {
        Self {
            model_id: model.id,
            schema_ids: schemas.into_iter().map(|schema| schema.id).collect(),
            log: model.log,
            retracted: model.retracted,
            element_count: model.element_count,
            relationship_count: model.relationship_count,
        }
    }
}

/// Compiles a schema YAML/JSON file straight to Turtle text — `gulliver
/// convert schema <path>` — without ingesting it into a store or running
/// `checks::check_schema` at all. Useful for inspecting exactly what
/// `turtle::compile_to_turtle` produces (e.g. to see the effect of
/// `prefixes`/`default`), independent of whether the result would actually
/// validate.
pub fn run_convert_schema_command(path: &Path) -> Result<String, DiagnosticDocument> {
    require_convertible_extension(path)?;
    Workspace::new()?.convert_schema(path)
}

/// The model-side equivalent of `run_convert_schema_command` — `gulliver
/// convert model <path>`. Needs no `--schema` **flag** at all: `type:`
/// resolution still goes through the model's own `prefixes`/`default`
/// exactly as `model_compile::compile_to_turtle` always has — the one
/// change is where those two now come from. Since a model's `schemas:`
/// replaced the old, directly-authored `prefixes:`/`default:` (see
/// "yaml-model.md"), converting now does read each schema file `schemas:`
/// names — just their header (`id`/`prefixes`/`default`), never compiling
/// or checking them — so it's a narrower dependency than `model check`'s,
/// not none at all.
pub fn run_convert_model_command(path: &Path) -> Result<String, DiagnosticDocument> {
    require_convertible_extension(path)?;
    Workspace::new()?.convert_model(path)
}

/// The REPL/MCP `check <path>` command: auto-detects whether `path` is a
/// schema or a model file and runs the matching one-shot check — the
/// unified counterpart to the CLI's separate `gulliver schema`/`gulliver
/// model`. Detection is by successful parse as a `SchemaSource` (it
/// requires fields, `version`/`prefix`, a model file doesn't have, so
/// this is a reliable discriminator for YAML/JSON), not by whether the
/// *check* passes — so a schema that fails its own check is reported as
/// that schema's own failure, never silently retried as a model. A
/// `.ttl`/`.turtle` file has no such structural signal (both kinds parse
/// as raw text) and defaults to being treated as a model — the
/// predominant real use for a hand-authored Turtle file in this project
/// (see `CLAUDE.md`'s dependency table note on `--schema`).
pub fn run_check_command(
    path: &Path,
    schema_paths: &[String],
) -> Result<String, DiagnosticDocument> {
    if looks_like_schema(path) {
        run_schema_command(path, schema_paths).map(|summary| render_yaml(&summary))
    } else {
        run_model_check_command(path, schema_paths).map(|summary| render_yaml(&summary))
    }
}

/// The REPL/MCP `describe <path>` command: the same auto-detection as
/// `run_check_command`, but a parse only, never a check — a schema's or
/// model's own declared content as YAML (a `.ttl` file's raw text,
/// as-is).
pub fn run_describe_command(path: &Path) -> Result<String, DiagnosticDocument> {
    if looks_like_schema(path) {
        match model::files::parse_schema_file(path)? {
            model::files::SchemaFile::Yaml(source) => Ok(render_yaml(&source)),
            model::files::SchemaFile::Turtle { text, .. } => Ok(text),
        }
    } else {
        match model::files::parse_model_file(path)? {
            model::files::ModelFile::Yaml(source) => Ok(render_yaml(&source)),
            model::files::ModelFile::Turtle { text, .. } => Ok(text),
        }
    }
}

fn looks_like_schema(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("yaml" | "yml" | "json")
    ) && model::files::parse_schema_file(path).is_ok()
}

/// Everything `view` takes besides the path — one value, shared by the
/// CLI, the REPL and MCP.
#[derive(Debug, Clone, Default)]
pub struct ViewOptions {
    /// Extra schemas, as `--schema` (only a hand-authored `.ttl` model
    /// needs these).
    pub schemas: Vec<String>,
    /// `path`'s own graph alone; by default it's unioned with its full
    /// resolved import closure.
    pub own: bool,
    pub types: Vec<String>,
    pub focus: Vec<String>,
    pub depth: Option<usize>,
    pub label_property: Option<String>,
    /// `"text"`/`"dot"`/`"mermaid"`/`"html"`.
    pub format: String,
    /// Write the rendering here (atomically) instead of returning it.
    pub save_to: Option<PathBuf>,
    /// Never return: watch `path` and everything it loaded, and redo the
    /// view whenever any of them changes. See `run_view_live`.
    pub live: bool,
}

/// `gulliver view <path>`: draws `path` (Roadmap item 8; design record
/// `PHASE-8.md`). Returns the rendering — or, with `save_to`, writes it
/// there and returns a one-line note. With `live`, never returns (see
/// `run_view_live`).
pub fn run_view_command(path: &Path, options: &ViewOptions) -> Result<String, DiagnosticDocument> {
    if options.live {
        run_view_live(path, options);
    }
    let (text, _, _) = render_view_once(path, options, None)?;
    match &options.save_to {
        Some(target) => {
            write_atomically(target, &text)?;
            Ok(format!("wrote {}\n", target.display()))
        }
        None => Ok(text),
    }
}

/// One rendering of `path`, plus every file it loaded (for `--live` to
/// watch). `live_sidecar` (the sidecar's file name) only matters for the
/// `html` format: it wires the page to poll that sidecar for changes, and
/// the sidecar's content comes back as the third element for the caller to
/// write next to the page.
fn render_view_once(
    path: &Path,
    options: &ViewOptions,
    live_sidecar: Option<&str>,
) -> Result<(String, Vec<PathBuf>, Option<String>), DiagnosticDocument> {
    let mut workspace = Workspace::new()?;
    let raw = model::view::RawSelection {
        types: options.types.clone(),
        focus: options.focus.clone(),
        depth: options.depth,
        label_property: options.label_property.clone(),
    };
    let graph = workspace.view_model_file(
        path,
        &model::expand_paths(&options.schemas),
        options.own,
        raw,
    )?;
    let mut sidecar_script = None;
    let text = match options.format.as_str() {
        "html" => match live_sidecar {
            Some(sidecar) => {
                let live = model::view::LiveReload {
                    version: model::view::live_version(&graph),
                    sidecar: sidecar.to_string(),
                };
                sidecar_script = Some(model::view::live_sidecar_script(&live.version));
                model::view::to_html(&graph, Some(&live))
            }
            None => model::view::to_html(&graph, None),
        },
        format => render_view(&graph, format)?,
    };
    Ok((text, workspace.loaded_paths(), sidecar_script))
}

/// How often `view --live` checks the watched files' modification times.
/// Polling rather than a filesystem-events crate: one fewer dependency
/// (CLAUDE.md), and half a second is invisible when you're editing a model
/// by hand.
const LIVE_POLL: std::time::Duration = std::time::Duration::from_millis(500);
/// Pause after noticing a change, so an editor's write-then-rename (or a
/// formatter touching several files) has finished before we re-read.
const LIVE_SETTLE: std::time::Duration = std::time::Duration::from_millis(150);

type FileStamp = Option<(std::time::SystemTime, u64)>;

fn stamp(path: &Path) -> FileStamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// `view <path> --live`: renders `path`, then watches it and every file it
/// loaded (imports, schemas), re-rendering whenever any changes. Never
/// returns — stop it with Ctrl-C. A render that fails (say, YAML half-typed
/// mid-edit) prints its diagnostics to stderr and leaves the last good
/// output in place; the next save tries again. Output goes to `save_to`
/// (rewritten atomically, so a browser never reads half a file) or stdout.
/// With `--format html`, a sidecar `<save-to>.version.js` is written next to
/// the page; the page polls it and reloads only when the diagram changed.
pub fn run_view_live(path: &Path, options: &ViewOptions) -> ! {
    let sidecar_name = options.save_to.as_ref().and_then(|target| {
        let mut name = target.file_name()?.to_os_string();
        name.push(".version.js");
        Some(name)
    });
    let mut watched: Vec<PathBuf> = vec![path.to_path_buf()];
    let mut announced = false;
    loop {
        let sidecar_arg = sidecar_name.as_ref().and_then(|name| name.to_str());
        match render_view_once(path, options, sidecar_arg) {
            Ok((text, loaded, sidecar_script)) => {
                watched = std::iter::once(path.to_path_buf()).chain(loaded).collect();
                match &options.save_to {
                    Some(target) => {
                        // Page first, then the sidecar that tells open tabs
                        // to reload — so a tab never reloads into stale HTML.
                        let written = write_atomically(target, &text).and_then(|()| {
                            match (&sidecar_name, &sidecar_script) {
                                (Some(name), Some(script)) => {
                                    write_atomically(&target.with_file_name(name), script)
                                }
                                _ => Ok(()),
                            }
                        });
                        match written {
                            Ok(()) => eprintln!("wrote {}", target.display()),
                            Err(error) => eprint!("{}", render_yaml(&error)),
                        }
                    }
                    None => print!("{text}"),
                }
                if !announced {
                    eprintln!("watching {} file(s) — Ctrl-C to stop", watched.len());
                    announced = true;
                }
            }
            Err(error) => eprint!("{}", render_yaml(&error)),
        }

        let before: Vec<FileStamp> = watched.iter().map(|p| stamp(p)).collect();
        loop {
            std::thread::sleep(LIVE_POLL);
            let now: Vec<FileStamp> = watched.iter().map(|p| stamp(p)).collect();
            if now != before {
                std::thread::sleep(LIVE_SETTLE);
                break;
            }
        }
    }
}

/// Writes `text` to a sibling temp file, then renames it into place — the
/// target is always either the old or the new content, never half of one.
fn write_atomically(target: &Path, text: &str) -> Result<(), DiagnosticDocument> {
    let mut temp_name = target
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    temp_name.push(".gulliver-tmp");
    let temp = target.with_file_name(temp_name);
    std::fs::write(&temp, text)
        .and_then(|()| std::fs::rename(&temp, target))
        .map_err(|e| single(format!("failed to write {}: {e}", target.display())))
}

/// Renders a `ViewGraph` per `format` — shared by `run_view_command` and
/// `command::Command::View`'s execution, so the CLI and every session
/// front end render identically.
pub fn render_view(
    graph: &model::view::ViewGraph,
    format: &str,
) -> Result<String, DiagnosticDocument> {
    match format {
        "text" => Ok(render_yaml(graph)),
        "dot" => Ok(model::view::to_dot(graph)),
        "mermaid" => Ok(model::view::to_mermaid(graph)),
        "html" => Ok(model::view::to_html(graph, None)),
        other => Err(single(format!(
            "unknown view format {other:?} — expected \"text\", \"dot\", \"mermaid\", or \"html\""
        ))),
    }
}

fn require_convertible_extension(path: &Path) -> Result<(), DiagnosticDocument> {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("yaml") | Some("yml") | Some("json") => Ok(()),
        _ => Err(single(format!(
            "cannot convert {}: already Turtle, or an unsupported extension",
            path.display()
        ))),
    }
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}

/// Serializes any command output type to YAML text for printing — shared
/// by `main.rs` (every CLI command's success/failure output) and
/// `repl.rs` (each REPL command's result), so both front ends render
/// exactly the same way.
pub fn render_yaml<T: Serialize>(value: &T) -> String {
    serde_saphyr::to_string(value)
        .unwrap_or_else(|e| format!("(failed to render YAML output: {e})\n"))
}

/// Backs `gulliver doc [topic]`: the topic list with no argument, or one
/// topic's Markdown body. `Err` (an unknown slug) lists what does exist,
/// reusing `DiagnosticDocument` so every command's failure path prints the
/// same way.
pub fn run_doc_command(topic: Option<&str>) -> Result<String, DiagnosticDocument> {
    match topic {
        None => Ok(docs::topic_list()),
        Some(slug) => docs::find_topic(slug)
            .map(|topic| topic.body.to_string())
            .ok_or_else(|| {
                let available = docs::TOPICS
                    .iter()
                    .map(|topic| topic.slug)
                    .collect::<Vec<_>>()
                    .join(", ");
                DiagnosticDocument::from_iter([Diagnostic::new(format!(
                    "unknown doc topic {slug:?} — available: {available}"
                ))])
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greeting_is_non_empty() {
        assert!(greeting().contains("Gulliver"));
    }

    #[test]
    fn doc_command_lists_topics_when_none_given() {
        let list = run_doc_command(None).expect("listing never fails");
        assert!(list.contains("yaml-schema"));
        assert!(list.contains("ttl-schema"));
    }

    #[test]
    fn doc_command_returns_topic_body() {
        let body = run_doc_command(Some("yaml-schema")).expect("known topic");
        assert!(body.contains("Writing a schema in YAML"));
    }

    #[test]
    fn doc_command_reports_unknown_topic() {
        let diagnostics = run_doc_command(Some("nonexistent")).unwrap_err();
        assert!(!diagnostics.is_empty());
    }

    fn write_temp(filename: &str, contents: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(filename);
        std::fs::write(&path, contents).unwrap();
        path
    }

    #[test]
    fn convert_schema_command_needs_no_ingestion_to_produce_turtle() {
        let path = write_temp(
            "gulliver_lib_test_convert_schema.yaml",
            "id: t\nversion: \"0\"\nnamespace: \"https://example.org/t#\"\nprefix: t\nclasses:\n  - name: Widget\n",
        );
        let turtle = run_convert_schema_command(&path).expect("should convert");
        assert!(turtle.contains("@prefix t: <https://example.org/t#> ."));
        assert!(turtle.contains("t:Widget a rdfs:Class ."));
    }

    #[test]
    fn convert_model_command_needs_no_schema_flag() {
        // No --schema *flag* is needed — the model names its schema file
        // directly via `schemas:`, and `run_convert_model_command` reads
        // just that schema's header (id/namespace, and `default`'s own
        // `prefix`) to derive its own prefixes, the same as
        // checking a model does.
        write_temp(
            "gulliver_lib_test_convert_model_schema.yaml",
            "id: t\nversion: \"0\"\nnamespace: \"https://example.org/t#\"\nprefix: t\nclasses:\n  - name: Widget\n",
        );
        let path = write_temp(
            "gulliver_lib_test_convert_model.yaml",
            "id: m\nnamespace: \"https://example.org/m#\"\nschemas: [default:gulliver_lib_test_convert_model_schema.yaml]\nelements:\n  - id: w1\n    type: Widget\n",
        );
        let turtle = run_convert_model_command(&path).expect("should convert");
        assert!(turtle.contains("@prefix : <https://example.org/m#> ."));
        assert!(turtle.contains("@prefix t: <https://example.org/t#> ."));
        assert!(turtle.contains(":w1 a t:Widget ."));
    }

    #[test]
    fn check_command_auto_detects_a_schema_file() {
        let path = write_temp(
            "gulliver_lib_test_check_schema.yaml",
            "id: t\nversion: \"0\"\nnamespace: \"https://example.org/t#\"\nprefix: t\nclasses:\n  - name: Widget\n",
        );
        let yaml =
            run_check_command(&path, &[]).expect("a well-formed schema should check cleanly");
        assert!(yaml.contains("id: t"));
        assert!(yaml.contains("Widget"));
    }

    #[test]
    fn check_command_auto_detects_a_model_file() {
        write_temp(
            "gulliver_lib_test_check_model_schema.yaml",
            "id: t\nversion: \"0\"\nnamespace: \"https://example.org/t#\"\nprefix: t\nclasses:\n  - name: Widget\n",
        );
        let path = write_temp(
            "gulliver_lib_test_check_model.yaml",
            "id: m\nnamespace: \"https://example.org/m#\"\nschemas: [default:gulliver_lib_test_check_model_schema.yaml]\nelements:\n  - id: w1\n    type: Widget\n",
        );
        let yaml = run_check_command(&path, &[]).expect("a well-formed model should check cleanly");
        assert!(yaml.contains("model_id: m"));
        assert!(yaml.contains("element_count: 1"));
    }

    #[test]
    fn check_command_reports_a_schemas_own_check_failure_without_a_confusing_model_retry() {
        // A file that parses fine as a schema but fails its own check
        // (here: an undeclared `extends` target) must be reported as
        // that schema's failure — not silently retried as a model, which
        // would fail to parse too and bury the real diagnostic.
        let path = write_temp(
            "gulliver_lib_test_check_bad_schema.yaml",
            "id: t\nversion: \"0\"\nnamespace: \"https://example.org/t#\"\nprefix: t\nclasses:\n  - name: Widget\n    extends: Missing\n",
        );
        let diagnostics = run_check_command(&path, &[]).unwrap_err();
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .any(|d| d.message.contains("Missing"))
        );
    }

    #[test]
    fn describe_command_auto_detects_a_schema_file() {
        let path = write_temp(
            "gulliver_lib_test_describe_schema.yaml",
            "id: t\nversion: \"0\"\nnamespace: \"https://example.org/t#\"\nprefix: t\nclasses:\n  - name: Widget\n",
        );
        let yaml = run_describe_command(&path).expect("should describe");
        assert!(yaml.contains("id: t"));
        assert!(yaml.contains("Widget"));
    }

    #[test]
    fn describe_command_auto_detects_a_model_file() {
        let path = write_temp(
            "gulliver_lib_test_describe_model.yaml",
            "id: m\nnamespace: \"https://example.org/m#\"\nelements:\n  - id: w1\n    type: Widget\n",
        );
        let yaml = run_describe_command(&path).expect("should describe");
        assert!(yaml.contains("id: m"));
        assert!(yaml.contains("w1"));
    }

    #[test]
    fn convert_rejects_a_turtle_input() {
        let path = write_temp("gulliver_lib_test_convert.ttl", "");
        let diagnostics = run_convert_schema_command(&path).unwrap_err();
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .any(|d| d.message.contains("already Turtle"))
        );
    }

    #[test]
    fn view_command_saves_html_to_a_file_instead_of_returning_it() {
        let schema = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/hospital-baseline.yaml");
        let target = std::env::temp_dir().join("gulliver_lib_test_view.html");
        let _ = std::fs::remove_file(&target);
        let note = run_view_command(
            &schema,
            &ViewOptions {
                format: "html".to_string(),
                save_to: Some(target.clone()),
                ..ViewOptions::default()
            },
        )
        .expect("should render");
        assert!(note.starts_with("wrote "));
        let page = std::fs::read_to_string(&target).unwrap();
        assert!(page.contains("<pre class=\"mermaid\">"));
        assert!(!page.contains("http-equiv"), "only --live adds the refresh");
        assert!(
            !target
                .with_file_name("gulliver_lib_test_view.html.gulliver-tmp")
                .exists()
        );
    }

    #[test]
    fn view_command_rejects_an_unknown_format() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/hospital-baseline.yaml");
        let error = run_view_command(
            &path,
            &ViewOptions {
                format: "svg".to_string(),
                ..ViewOptions::default()
            },
        )
        .unwrap_err();
        assert!(error.diagnostics.iter().any(|d| d.message.contains("html")));
    }
}
