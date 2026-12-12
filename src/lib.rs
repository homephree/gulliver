//! Gulliver library root.

pub mod command;
pub mod diagnostic;
pub mod docs;
pub mod live;
pub mod loader;
pub mod mcp;
pub mod model;
pub mod repl;
pub mod target;
pub mod testing;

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
    pub element_types: Vec<String>,
    pub relationship_types: Vec<String>,
}

/// Loads and validates a schema file. `Err` covers every failure mode —
/// I/O, parsing, cross-reference and SHACL-shape problems alike — as a
/// single `DiagnosticDocument` so the CLI has one thing to print.
///
/// The schema is one *part* of the id it declares; the schemas its
/// `imports:` name (by id) are found on the library path — `library` holds
/// the `--library` entries, and the directory of `path` is always added —
/// and checked alongside, but only the schema at `path`'s id is reported on.
pub fn run_schema_command(
    path: &Path,
    library: &[String],
) -> Result<SchemaSummary, DiagnosticDocument> {
    let mut workspace = Workspace::open(Some((path, model::files::Kind::Schema)), library)?;
    workspace.require_complete()?;
    let schema = workspace.check_schema_file(path)?;
    Ok(SchemaSummary {
        id: schema.id,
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
/// other models it imports (by id: each one's elements and relationships
/// join this model's own view before checking; see
/// `model::model_source::ModelSource::imports`), against the schemas it names
/// in its own `schemas:` (see "yaml-model.md"). Every id is found on the
/// library path (`library`: the `--library` entries; the directory of
/// `model_path` is always added). `schema_ids` (`--schema <id>`) names
/// further schemas to check against: a hand-authored `.ttl`/`.turtle` model
/// has no `schemas:` field of its own to declare this in, so it's the only
/// mechanism such a model has. `Err` covers every failure mode — a bad
/// schema, a bad model file, or a model that fails to conform — as a single
/// `DiagnosticDocument`.
pub fn run_model_check_command(
    model_path: &Path,
    library: &[String],
    schema_ids: &[String],
) -> Result<ModelCheckSummary, DiagnosticDocument> {
    let mut workspace = Workspace::open(Some((model_path, model::files::Kind::Model)), library)?;
    workspace.require_complete()?;
    let checked = workspace.check_model_file(model_path, schema_ids)?;
    Ok(ModelCheckSummary::from(checked))
}

/// `gulliver model <path> --explain`: instead of checking, reports what the
/// library resolved to — the files behind each id and which library entry
/// selected them, every name declared in more than one place (and whether the
/// declarations agree), and what each `retract:` entry matched and which files
/// asserted it.
pub fn run_explain_command(
    model_path: &Path,
    library: &[String],
    schema_ids: &[String],
) -> Result<String, DiagnosticDocument> {
    run_explain_targets(
        &[model_path.to_string_lossy().into_owned()],
        library,
        schema_ids,
    )
}

/// The same for several targets — a model file, a glob, or `@id`.
pub fn run_explain_targets(
    targets: &[String],
    library: &[String],
    schema_ids: &[String],
) -> Result<String, DiagnosticDocument> {
    let mut outputs = Vec::new();
    for mut opened in target::open_all(targets, Some(model::files::Kind::Model), library)? {
        for (index, (_, id)) in opened.subjects.clone().into_iter().enumerate() {
            let mut isolated = opened.isolated(index)?;
            let workspace: &mut Workspace = match isolated.as_mut() {
                Some(fresh) => fresh,
                None => &mut opened.workspace,
            };
            outputs.push(render_yaml(&workspace.explain_model_id(&id, schema_ids)?));
        }
    }
    Ok(outputs.join("---\n"))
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
    run_convert_target(path, model::files::Kind::Schema, &[])
}

/// The model-side equivalent of `run_convert_schema_command` — `gulliver
/// convert model <path>`. Needs no `--schema` **flag** at all: `type:`
/// resolution goes through the namespaces of the schemas the model names
/// (read from their headers, never compiled or checked).
pub fn run_convert_model_command(path: &Path) -> Result<String, DiagnosticDocument> {
    run_convert_target(path, model::files::Kind::Model, &[])
}

/// What a workspace built from `library` *is*, as text: for every schema and model id, the canonical form of its
/// resolved graph (or the error that stopped it), and the result of checking it. Two workspaces are the same
/// exactly when their snapshots are equal. This is the definition behind `dev_log/PHASE-13.md`'s replay guarantee;
/// it is not a command.
pub fn workspace_snapshot(
    library: &[String],
) -> Result<std::collections::BTreeMap<String, String>, DiagnosticDocument> {
    let mut workspace = Workspace::open(None, library)?;
    let mut snapshot = std::collections::BTreeMap::new();
    record_skipped(&workspace, &mut snapshot);
    for (kind, id) in workspace.all_ids() {
        let key = format!("{} {id}", kind.word());
        let dump = workspace
            .canonical_dump(kind, &id)
            .unwrap_or_else(|errors| render_yaml(&errors));
        snapshot.insert(format!("{key} graph"), dump);
        let checked = run_check_command(Path::new(&format!("@{id}")), library, &[])
            .unwrap_or_else(|errors| render_yaml(&errors));
        snapshot.insert(format!("{key} check"), checked);
    }
    Ok(snapshot)
}

/// Files the library selected but could not read are part of what a workspace is.
fn record_skipped(
    workspace: &Workspace,
    snapshot: &mut std::collections::BTreeMap<String, String>,
) {
    if !workspace.skipped().is_empty() {
        let lines: Vec<String> = workspace.skipped().iter().map(|s| s.summary()).collect();
        snapshot.insert("skipped".into(), lines.join("\n"));
    }
}

/// The same snapshot, of a **standing** workspace: its graphs, and each id checked inside that workspace. Equal to
/// `workspace_snapshot` of the same files in library order, after any sequence of changes (`tests/standing.rs`).
pub fn standing_snapshot(
    standing: &mut model::standing::Standing,
) -> Result<std::collections::BTreeMap<String, String>, DiagnosticDocument> {
    let workspace = standing.workspace()?;
    let mut snapshot = std::collections::BTreeMap::new();
    record_skipped(workspace, &mut snapshot);
    // `check` fails on a library with a file that would not parse, in either workspace.
    let incomplete = workspace.require_complete().err();
    for (kind, id) in workspace.all_ids() {
        let key = format!("{} {id}", kind.word());
        let dump = workspace
            .canonical_dump(kind, &id)
            .unwrap_or_else(|errors| render_yaml(&errors));
        snapshot.insert(format!("{key} graph"), dump);
        let checked = match kind {
            _ if incomplete.is_some() => Err(incomplete.clone().unwrap_or_default()),
            model::files::Kind::Schema => workspace.check_schema_id(&id).map(|schema| {
                render_yaml(&SchemaSummary {
                    id: schema.id,
                    element_types: schema.element_types,
                    relationship_types: schema.relationship_types,
                })
            }),
            _ => workspace
                .check_model_id(&id, &[])
                .map(|checked| render_yaml(&ModelCheckSummary::from(checked))),
        };
        snapshot.insert(
            format!("{key} check"),
            checked.unwrap_or_else(|errors| render_yaml(&errors)),
        );
    }
    Ok(snapshot)
}

/// The syntax `convert` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConvertTo {
    /// The RDF + SHACL that checking reads (the default).
    #[default]
    Turtle,
    /// The same document, written as YAML (any JSON or YAML source).
    Yaml,
    /// The same document, written as JSON (any JSON or YAML source).
    Json,
}

impl ConvertTo {
    pub const NAMES: &'static [&'static str] = &["ttl", "yaml", "json"];
}

impl std::str::FromStr for ConvertTo {
    type Err = String;
    fn from_str(name: &str) -> Result<Self, String> {
        match name {
            "ttl" | "turtle" => Ok(ConvertTo::Turtle),
            "yaml" | "yml" => Ok(ConvertTo::Yaml),
            "json" => Ok(ConvertTo::Json),
            other => Err(format!(
                "unknown --to {other:?}: use one of {}",
                ConvertTo::NAMES.join(", ")
            )),
        }
    }
}

/// `convert` of a file, a glob or an `@id` (each part in turn, with `library`
/// saying where to find them), to Turtle.
pub fn run_convert_target(
    path: &Path,
    kind: model::files::Kind,
    library: &[String],
) -> Result<String, DiagnosticDocument> {
    run_convert_target_as(path, kind, library, ConvertTo::Turtle)
}

/// `convert --to`: Turtle compiles the file; YAML and JSON rewrite its own document in
/// the other syntax (comments are not kept, and a Turtle source has no YAML form).
pub fn run_convert_target_as(
    path: &Path,
    kind: model::files::Kind,
    library: &[String],
    to: ConvertTo,
) -> Result<String, DiagnosticDocument> {
    if to != ConvertTo::Turtle {
        return reformat_target(path, kind, library, to);
    }
    let arg = path.to_string_lossy();
    if let target::Target::File(_) = target::Target::parse(&arg) {
        require_convertible_extension(path)?;
        let mut workspace = Workspace::open(Some((path, kind)), library)?;
        return match kind {
            model::files::Kind::Schema => workspace.convert_schema(path),
            model::files::Kind::Model => workspace.convert_model(path),
            model::files::Kind::Viewpoint => {
                Err(single("a viewpoint is not RDF: nothing to convert"))
            }
        };
    }
    let mut out = String::new();
    for mut opened in target::open_all(&[arg.to_string()], Some(kind), library)? {
        for (kind, id) in opened.subjects.clone() {
            out.push_str(&opened.workspace.convert_id(kind, &id)?);
        }
    }
    Ok(out)
}

fn reformat_target(
    path: &Path,
    kind: model::files::Kind,
    library: &[String],
    to: ConvertTo,
) -> Result<String, DiagnosticDocument> {
    let arg = path.to_string_lossy();
    let mut parts: Vec<(model::files::Kind, PathBuf)> = Vec::new();
    if let target::Target::File(_) = target::Target::parse(&arg) {
        require_convertible_extension(path)?;
        parts.push((kind, path.to_path_buf()));
    } else {
        for opened in target::open_all(&[arg.to_string()], Some(kind), library)? {
            for (kind, id) in &opened.subjects {
                for part in opened.workspace.part_paths(*kind, id) {
                    parts.push((*kind, part));
                }
            }
        }
    }
    if parts.len() > 1 && to == ConvertTo::Json {
        return Err(single(format!(
            "{arg} is {} files, and JSON holds one document: convert one file at a time, or use --to yaml",
            parts.len()
        )));
    }
    let many = parts.len() > 1;
    let mut out = String::new();
    for (kind, part) in parts {
        let text = match kind {
            model::files::Kind::Schema => match model::files::parse_schema_file(&part)? {
                model::files::SchemaFile::Yaml(source) => write_document(&*source, to)?,
                model::files::SchemaFile::Turtle { .. } => return Err(already_turtle(&part)),
            },
            model::files::Kind::Model => match model::files::parse_model_file(&part)? {
                model::files::ModelFile::Yaml(source) => write_document(&*source, to)?,
                model::files::ModelFile::Turtle { .. } => return Err(already_turtle(&part)),
            },
            model::files::Kind::Viewpoint => {
                write_document(&model::files::parse_viewpoint_file(&part)?, to)?
            }
        };
        if many {
            out.push_str(&format!("---\n# part: {}\n", part.display()));
        }
        out.push_str(&text);
    }
    Ok(out)
}

fn already_turtle(path: &Path) -> DiagnosticDocument {
    single(format!(
        "{} is Turtle: there is no YAML or JSON form to write",
        path.display()
    ))
}

fn write_document<T: serde::Serialize>(
    value: &T,
    to: ConvertTo,
) -> Result<String, DiagnosticDocument> {
    match to {
        ConvertTo::Json => serde_json::to_string_pretty(value)
            .map(|text| text + "\n")
            .map_err(|e| single(format!("could not write JSON: {e}"))),
        _ => {
            serde_saphyr::to_string(value).map_err(|e| single(format!("could not write YAML: {e}")))
        }
    }
}

/// The REPL/MCP `check <target>` command: works out whether the target is a
/// schema or a model and runs the matching check — the unified counterpart to
/// the CLI's separate `gulliver schema`/`gulliver model`. The target is a file,
/// a glob, or `@id` (see `target`); several ids are reported one after another,
/// separated by `---`. For a file the kind comes from its name (`*.schema.*` /
/// `*.model.*`, which works for Turtle too); one with neither infix falls back
/// to whether its YAML/JSON parses as a schema — decided by that parse, not by
/// whether the *check* passes, so a schema that fails its own check is reported
/// as that schema's own failure, never silently retried as a model.
pub fn run_check_command(
    path: &Path,
    library: &[String],
    schema_ids: &[String],
) -> Result<String, DiagnosticDocument> {
    run_check_targets(
        &[path.to_string_lossy().into_owned()],
        None,
        library,
        schema_ids,
    )
}

/// `gulliver schema`/`gulliver model` (and `check`): checks every id the
/// `targets` name. `hint` is the kind the caller expects, if it says. Stops at
/// the first failure.
pub fn run_check_targets(
    targets: &[String],
    hint: Option<model::files::Kind>,
    library: &[String],
    schema_ids: &[String],
) -> Result<String, DiagnosticDocument> {
    let mut outputs = Vec::new();
    for mut opened in target::open_all_with(targets, hint, library, target::Policy::Fail)? {
        for (index, (kind, id)) in opened.subjects.clone().into_iter().enumerate() {
            let mut isolated = opened.isolated(index)?;
            let workspace: &mut Workspace = match isolated.as_mut() {
                Some(fresh) => fresh,
                None => &mut opened.workspace,
            };
            outputs.push(match kind {
                model::files::Kind::Schema => {
                    let schema = workspace.check_schema_id(&id)?;
                    render_yaml(&SchemaSummary {
                        id: schema.id,
                        element_types: schema.element_types,
                        relationship_types: schema.relationship_types,
                    })
                }
                model::files::Kind::Model => render_yaml(&ModelCheckSummary::from(
                    workspace.check_model_id(&id, schema_ids)?,
                )),
                model::files::Kind::Viewpoint => render_yaml(&workspace.check_viewpoint_id(&id)?),
            });
        }
    }
    Ok(outputs.join("---\n"))
}

/// The REPL/MCP `describe <target>` command: the same auto-detection as
/// `run_check_command`, but a parse only, never a check — a schema's or
/// model's own declared content as YAML (a `.ttl` file's raw text, as-is). An
/// id or glob describes each of its parts in turn, headed by its file.
pub fn run_describe_command(path: &Path) -> Result<String, DiagnosticDocument> {
    run_describe_target(path, &[])
}

/// `describe` with a library, for an `@id` or glob target.
pub fn run_describe_target(path: &Path, library: &[String]) -> Result<String, DiagnosticDocument> {
    let arg = path.to_string_lossy();
    if let target::Target::File(_) = target::Target::parse(&arg) {
        return describe_file(path);
    }
    let mut out = String::new();
    for opened in target::open_all(&[arg.into_owned()], None, library)? {
        for (kind, id) in &opened.subjects {
            for part in opened.workspace.part_paths(*kind, id) {
                out.push_str(&format!("# part: {}\n", part.display()));
                out.push_str(&describe_file(&part)?);
                out.push('\n');
            }
        }
    }
    Ok(out)
}

fn describe_file(path: &Path) -> Result<String, DiagnosticDocument> {
    if model::files::kind_of(path) == Some(model::files::Kind::Viewpoint) {
        return Ok(render_yaml(&model::files::parse_viewpoint_file(path)?));
    }
    if target::looks_like_schema(path) {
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

/// `gulliver list`: the library path's entries (and where each came from),
/// then every id found and the files that make it up — which is how a stale
/// file anywhere on the path becomes visible. With `ids_only`, just `kind id`
/// per line, sorted.
/// Adds `entries` to the library after what is loaded and reports what changed. In a REPL or server that is
/// the standing workspace; on the command line there is nothing standing, so this checks the entries against
/// the project's library and reports the same thing.
pub fn run_load(entries: &[String]) -> Result<String, DiagnosticDocument> {
    let refresh = match model::standing::with_installed(|standing| standing.load(entries)) {
        Some(refresh) => refresh?,
        None => model::standing::Standing::open(&[])?.load(entries)?,
    };
    Ok(render_yaml(&refresh))
}

/// The retractions in force. Named `library` entries make a workspace of their own; with none, the standing
/// workspace if there is one, else the project's library.
pub fn run_retractions(library: &[String]) -> Result<String, DiagnosticDocument> {
    let reports = match model::standing::with_installed(|standing| {
        library.is_empty().then(|| standing.retractions())
    }) {
        Some(Some(reports)) => reports?,
        _ => Workspace::open(None, library)?.retractions()?,
    };
    Ok(render_yaml(&reports))
}

/// `gulliver fetch`: makes sure each repository source of the project is on this machine, at the commit the lock
/// names. The one command that uses the network.
pub fn run_fetch(sources: &[String], update: bool) -> Result<String, DiagnosticDocument> {
    let cwd = std::env::current_dir()
        .map_err(|e| single(format!("can't read the working directory: {e}")))?;
    Ok(render_yaml(&model::library::fetch_sources(
        &cwd, sources, update,
    )?))
}

pub fn run_library_list(flags: &[String], ids_only: bool) -> Result<String, DiagnosticDocument> {
    let cwd = std::env::current_dir()
        .map_err(|e| single(format!("can't read the working directory: {e}")))?;
    let listing = model::library::list(
        &model::library::LibraryRequest {
            flags: flags.to_vec(),
            root_file: None,
            also: Vec::new(),
        },
        &cwd,
    )?;
    if !listing.skipped.is_empty() && target::strict_forced() {
        return Err(DiagnosticDocument::from_iter(
            listing
                .skipped
                .iter()
                .map(|s| diagnostic::Diagnostic::new(s.clone())),
        ));
    }
    for skipped in &listing.skipped {
        diagnostic::warn(skipped.clone());
    }
    if ids_only {
        let mut lines: Vec<String> = listing
            .ids
            .iter()
            .map(|listed| format!("{} {}\n", listed.kind, listed.id))
            .collect();
        lines.sort();
        return Ok(lines.concat());
    }
    Ok(render_yaml(&listing))
}

/// Every `(kind, id)` the library path selects — what Tab completion offers after `@`. Only the
/// library's *index* is read (each file's header), nothing is compiled or ingested; a library
/// that cannot be read simply offers nothing.
pub fn library_ids(flags: &[String]) -> Vec<(String, String)> {
    let Ok(cwd) = std::env::current_dir() else {
        return Vec::new();
    };
    let request = model::library::LibraryRequest {
        flags: flags.to_vec(),
        root_file: None,
        also: Vec::new(),
    };
    model::library::list(&request, &cwd)
        .map(|listing| {
            listing
                .ids
                .into_iter()
                .map(|listed| (listed.kind.to_string(), listed.id))
                .collect()
        })
        .unwrap_or_default()
}

/// Everything `view` takes besides the path — one value, shared by the
/// CLI, the REPL and MCP.
#[derive(Debug, Clone, Default)]
pub struct ViewOptions {
    /// Library entries, as `--library` (files, directories or globs); see
    /// `model::library`.
    pub library: Vec<String>,
    /// Extra schema ids, as `--schema` (only a hand-authored `.ttl` model
    /// needs these).
    pub schemas: Vec<String>,
    /// `path`'s own graph alone; by default it's unioned with its full
    /// resolved import closure.
    pub own: bool,
    pub types: Vec<String>,
    pub focus: Vec<String>,
    pub depth: Option<usize>,
    pub label_property: Option<String>,
    /// Properties listed under each node in the text format (repeatable).
    pub detail_properties: Vec<String>,
    /// Every literal property of each element (`--properties`).
    pub all_properties: bool,
    /// A SPARQL SELECT that chooses which elements are drawn: it binds `?e` (else its first
    /// variable) to element IRIs, and only those are kept (`docs/query.md`). Give this or
    /// `select_file`.
    pub select: Option<String>,
    /// A file holding the SELECT.
    pub select_file: Option<String>,
    /// A viewpoint id (`*.viewpoint.yaml` on the library): keep only what it
    /// selects. Applies to a model view.
    pub viewpoint: Option<String>,
    /// Instead of drawing, list the viewpoints on the library that apply to the
    /// model, and what each would draw of it.
    pub list_viewpoints: bool,
    /// Omit the `«Type»` line above each node's name in the diagram
    /// formats (the YAML `text` format always lists types).
    pub no_type: bool,
    /// Ignored with `serve`, which always draws the Mermaid diagram in a
    /// page it builds itself.
    pub format: ViewFormat,
    /// Write the rendering here (atomically) instead of returning it. A
    /// static file: it never refreshes itself.
    pub save_to: Option<PathBuf>,
    /// Keep running until Ctrl-C: watch `path` and everything it loaded, and redo the
    /// view whenever any of them changes. See `live::run`.
    pub live: bool,
    /// Implies `live`, and serves the diagram as a self-refreshing page on
    /// `localhost` (see `live`).
    pub serve: bool,
    /// Port for `serve` (default: any free port).
    pub port: Option<u16>,
    /// With `serve`, open the page in the default browser.
    pub open: bool,
}

/// `gulliver view <path>`: draws `path` (Roadmap item 8; design record
/// `dev_log/PHASE-8.md`). Returns the rendering — or, with `save_to`, writes it
/// there and returns a one-line note. With `live` or `serve`, runs until
/// Ctrl-C (see `live::run`), then returns an empty string — or `Err` if
/// `serve`'s server failed to start at all.
pub fn run_view_command(path: &Path, options: &ViewOptions) -> Result<String, DiagnosticDocument> {
    if options.live || options.serve {
        live::run(path, options)?;
        return Ok(String::new());
    }
    let rendered = render_view_once(path, options, options.format)?;
    match &options.save_to {
        Some(target) => {
            write_atomically(target, &rendered.output)?;
            Ok(format!("wrote {}\n", target.display()))
        }
        None => Ok(rendered.output),
    }
}

/// What one render produced.
pub(crate) struct ViewRender {
    /// The rendering, in the format it was asked for.
    pub output: String,
    /// Every file loaded to produce it — what `live` watches.
    pub loaded: Vec<PathBuf>,
}

/// Renders `path` once, in `format` — and only that format. (`live` asks
/// for `Mermaid` when serving, since the page it serves embeds that text;
/// anything saved from it is derived from the same string, not rendered
/// again.)
pub(crate) fn render_view_once(
    path: &Path,
    options: &ViewOptions,
    format: ViewFormat,
) -> Result<ViewRender, DiagnosticDocument> {
    let arg = path.to_string_lossy().into_owned();
    let mut opened = target::open(&arg, None, &options.library)?;
    let mut raw = model::view::RawSelection {
        types: options.types.clone(),
        focus: options.focus.clone(),
        depth: options.depth,
        label_property: options.label_property.clone(),
        detail_properties: options.detail_properties.clone(),
        all_properties: options.all_properties,
        only: None,
    };
    let select = query_text(
        &options.select,
        &options.select_file,
        "--select",
        "--select-file",
    )?;
    let [(kind, id)] = opened.subjects.as_slice() else {
        return Err(single(format!(
            "{arg:?} names {} ids — view draws one at a time",
            opened.subjects.len()
        )));
    };
    let (kind, id) = (*kind, id.clone());
    if let Some(text) = select {
        raw.only = Some(element_iris(
            &mut opened.workspace,
            kind,
            &id,
            &options.schemas,
            options.own,
            text,
        )?);
    }
    if options.list_viewpoints {
        let listed = match kind {
            model::files::Kind::Model => opened
                .workspace
                .applicable_viewpoints(&id, &options.schemas)?,
            model::files::Kind::Schema => opened.workspace.applicable_viewpoints_of_schema(&id)?,
            model::files::Kind::Viewpoint => {
                return Err(single(
                    "viewpoints apply to a model or a schema: name one to list them for",
                ));
            }
        };
        return Ok(ViewRender {
            output: render_yaml(&listed),
            loaded: opened.workspace.loaded_paths(),
        });
    }
    let graph = match kind {
        model::files::Kind::Model => opened.workspace.view_model_id(
            &id,
            &options.schemas,
            options.own,
            raw,
            options.viewpoint.as_deref(),
        )?,
        model::files::Kind::Schema => {
            opened
                .workspace
                .view_schema_id(&id, options.own, raw, options.viewpoint.as_deref())?
        }
        model::files::Kind::Viewpoint => {
            return Err(single(format!(
                "{arg:?} is a viewpoint, not something to draw — draw a model with `--viewpoint {id}`"
            )));
        }
    };
    Ok(ViewRender {
        output: format.render(&graph, !options.no_type),
        loaded: opened.workspace.loaded_paths(),
    })
}

/// What `gulliver query` is given besides its target.
#[derive(Debug, Clone, Default)]
pub struct QueryOptions {
    pub library: Vec<String>,
    /// Only matters for a hand-authored Turtle model (as `view`'s).
    pub schemas: Vec<String>,
    /// Only the target's own parts, none of what it imports.
    pub own: bool,
    /// Add the derived relationship-edge graph.
    pub edges: bool,
    /// The query text… (exactly one of `sparql` and `file`)
    pub sparql: Option<String>,
    /// …or a file holding it.
    pub file: Option<String>,
    /// …or the id of a viewpoint whose `select:` is the query, run with the viewpoint's prefixes.
    pub viewpoint: Option<String>,
    pub format: QueryFormat,
}

/// How `query` shows its result.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize, rmcp::schemars::JsonSchema,
)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum QueryFormat {
    /// `variables`, `count` and `rows` as YAML, IRIs in full.
    #[default]
    Yaml,
    /// CSV with a header row, IRIs in full.
    Csv,
    /// An aligned text table, IRIs written with the target's prefixes.
    Table,
}

impl QueryFormat {
    /// The spellings accepted on the command line.
    pub const NAMES: &'static [&'static str] = &["yaml", "csv", "table"];
}

impl std::str::FromStr for QueryFormat {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        match name {
            "yaml" => Ok(QueryFormat::Yaml),
            "csv" => Ok(QueryFormat::Csv),
            "table" => Ok(QueryFormat::Table),
            other => Err(format!(
                "unknown query format {other:?} — expected one of: {}",
                QueryFormat::NAMES.join(", ")
            )),
        }
    }
}

/// The query text given as text or as a file — at most one of them. `None` when neither is.
fn query_text(
    text: &Option<String>,
    file: &Option<String>,
    text_flag: &str,
    file_flag: &str,
) -> Result<Option<String>, DiagnosticDocument> {
    match (text, file) {
        (Some(_), Some(_)) => Err(single(format!(
            "give the query as {text_flag} <text> or {file_flag} <path>, not both"
        ))),
        (Some(text), None) => Ok(Some(text.clone())),
        (None, Some(file)) => std::fs::read_to_string(file)
            .map(Some)
            .map_err(|e| single(format!("could not read the query file {file}: {e}"))),
        (None, None) => Ok(None),
    }
}

/// Runs the SELECT `sparql` over a target and returns the element IRIs it names: the `?e`
/// column, or the first variable if there is no `?e`.
fn element_iris(
    workspace: &mut model::workspace::Workspace,
    kind: model::files::Kind,
    id: &str,
    schemas: &[String],
    own: bool,
    sparql: String,
) -> Result<std::collections::HashSet<String>, DiagnosticDocument> {
    let answer = workspace.query_id(
        kind,
        id,
        schemas,
        &model::workspace::QueryRequest {
            sparql,
            own,
            edges: false,
            prefixes: None,
        },
    )?;
    match answer.outcome {
        model::workspace::QueryOutcome::Boolean(_) => Err(single(
            "--select needs a SELECT that returns elements (an ASK answers yes or no)",
        )),
        model::workspace::QueryOutcome::Rows { variables, rows } => {
            if variables.is_empty() {
                return Err(single("--select's query selects no variables"));
            }
            let column = variables.iter().position(|v| v == "e").unwrap_or(0);
            Ok(rows
                .iter()
                .filter_map(|row| match row.get(column) {
                    Some(Some(model::workspace::Cell::Iri(iri))) => Some(iri.clone()),
                    _ => None,
                })
                .collect())
        }
    }
}

/// Runs a SPARQL SELECT or ASK over the model or schema `path` names and renders
/// the answer. See `docs/query.md`.
pub fn run_query_command(
    path: &Path,
    options: &QueryOptions,
) -> Result<String, DiagnosticDocument> {
    let written = query_text(&options.sparql, &options.file, "--sparql", "--file")?;
    if written.is_some() && options.viewpoint.is_some() {
        return Err(single(
            "give the query as --sparql, --file or --viewpoint: one of them",
        ));
    }
    let arg = path.to_string_lossy().into_owned();
    let mut opened = target::open(&arg, None, &options.library)?;
    let [(kind, id)] = opened.subjects.as_slice() else {
        return Err(single(format!(
            "{arg:?} names {} ids — query asks one at a time",
            opened.subjects.len()
        )));
    };
    let (kind, id) = (*kind, id.clone());
    let (sparql, prefixes) = match (&options.viewpoint, written) {
        (Some(viewpoint), _) => {
            let (sparql, prefixes) = opened.workspace.viewpoint_select(viewpoint)?;
            (sparql, Some(prefixes))
        }
        (None, Some(sparql)) => (sparql, None),
        (None, None) => {
            return Err(single(
                "no query: give --sparql <text>, --file <path> or --viewpoint <id> (see `gulliver \
                 doc query`)",
            ));
        }
    };
    let answer = opened.workspace.query_id(
        kind,
        &id,
        &options.schemas,
        &model::workspace::QueryRequest {
            sparql,
            own: options.own,
            edges: options.edges,
            prefixes,
        },
    )?;
    Ok(match options.format {
        QueryFormat::Yaml => answer.to_yaml(),
        QueryFormat::Csv => {
            // stdout stays valid CSV, so the warnings go to stderr.
            eprint!("{}", answer.warning_lines());
            answer.to_csv()
        }
        QueryFormat::Table => answer.to_table(),
    })
}

/// Writes `text` to a sibling temp file, then renames it into place — the
/// target is always either the old or the new content, never half of one.
pub(crate) fn write_atomically(target: &Path, text: &str) -> Result<(), DiagnosticDocument> {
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

/// How `view` renders a graph. Parsed once, at the edge (clap, the REPL's
/// `--format`, or MCP's JSON), so nothing past that has to handle a format
/// that doesn't exist.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize, rmcp::schemars::JsonSchema,
)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum ViewFormat {
    /// The nodes and edges as YAML, like every other read command.
    #[default]
    Text,
    /// Graphviz DOT.
    Dot,
    /// Mermaid flowchart text.
    Mermaid,
    /// A plain page embedding the Mermaid diagram.
    Html,
    /// The nodes and edges as JSON — the same graph as `text`, for a program that draws it (an interactive view in a notebook, say).
    Json,
}

impl ViewFormat {
    /// The spellings accepted on the command line, in a stable order —
    /// the one list clap, REPL completion and error messages share.
    pub const NAMES: &'static [&'static str] = &["text", "dot", "mermaid", "html", "json"];

    /// Renders `graph` — one pass, one format.
    pub fn render(self, graph: &model::view::ViewGraph, show_type: bool) -> String {
        match self {
            ViewFormat::Text => render_yaml(graph),
            ViewFormat::Dot => model::view::to_dot(graph, show_type),
            ViewFormat::Mermaid => model::view::to_mermaid(graph, show_type),
            ViewFormat::Html => model::view::to_html(graph, show_type),
            ViewFormat::Json => serde_json::to_string_pretty(graph).unwrap_or_default() + "\n",
        }
    }
}

impl std::str::FromStr for ViewFormat {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        match name {
            "text" => Ok(ViewFormat::Text),
            "dot" => Ok(ViewFormat::Dot),
            "mermaid" => Ok(ViewFormat::Mermaid),
            "html" => Ok(ViewFormat::Html),
            "json" => Ok(ViewFormat::Json),
            other => Err(format!(
                "unknown view format {other:?} — expected one of: {}",
                ViewFormat::NAMES.join(", ")
            )),
        }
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

    /// A fresh directory per test, so tests never see each other's files.
    fn scratch() -> std::path::PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gulliver-lib-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_in(dir: &std::path::Path, filename: &str, contents: &str) -> std::path::PathBuf {
        let path = dir.join(filename);
        std::fs::write(&path, contents).unwrap();
        path
    }

    fn fixtures_dir() -> String {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .display()
            .to_string()
    }

    const WIDGET_SCHEMA: &str =
        "id: t\nnamespace: \"https://example.org/t#\"\nclasses:\n  - name: Widget\n";

    #[test]
    fn convert_schema_command_needs_no_ingestion_to_produce_turtle() {
        let path = write_in(&scratch(), "t.schema.yaml", WIDGET_SCHEMA);
        let turtle = run_convert_schema_command(&path).expect("should convert");
        assert!(turtle.contains("@prefix t: <https://example.org/t#> ."));
        assert!(turtle.contains("t:Widget a rdfs:Class ."));
    }

    #[test]
    fn convert_model_command_needs_no_schema_flag() {
        // The model names its schema by id; the library (here, its directory)
        // says where it is, and conversion reads only its header — the
        // namespace — never compiling or checking it.
        let dir = scratch();
        write_in(&dir, "t.schema.yaml", WIDGET_SCHEMA);
        let path = write_in(
            &dir,
            "m.model.yaml",
            "id: m\nnamespace: \"https://example.org/m#\"\nschemas: [default:@t]\nelements:\n  - id: w1\n    type: Widget\n",
        );
        let turtle = run_convert_target(
            &path,
            model::files::Kind::Model,
            &[dir.display().to_string()],
        )
        .expect("should convert");
        assert!(turtle.contains("@prefix : <https://example.org/m#> ."));
        assert!(turtle.contains("@prefix t: <https://example.org/t#> ."));
        assert!(turtle.contains(":w1 a t:Widget ."));
    }

    #[test]
    fn a_namespace_left_out_is_derived_from_kind_and_id() {
        let dir = scratch();
        write_in(&dir, "t.schema.yaml", "id: t\nclasses:\n  - name: Widget\n");
        let path = write_in(
            &dir,
            "m.model.yaml",
            "id: m\nschemas: [default:@t]\nelements:\n  - id: w1\n    type: Widget\n",
        );
        let turtle = run_convert_target(
            &path,
            model::files::Kind::Model,
            &[dir.display().to_string()],
        )
        .expect("should convert");
        assert!(turtle.contains("@prefix : <https://humphries.tech/model/m#> ."));
        assert!(turtle.contains("@prefix t: <https://humphries.tech/schema/t#> ."));
    }

    #[test]
    fn check_command_auto_detects_a_schema_file() {
        let path = write_in(&scratch(), "t.schema.yaml", WIDGET_SCHEMA);
        let yaml =
            run_check_command(&path, &[], &[]).expect("a well-formed schema should check cleanly");
        assert!(yaml.contains("id: t"));
        assert!(yaml.contains("Widget"));
    }

    #[test]
    fn check_command_auto_detects_a_model_file() {
        let dir = scratch();
        write_in(&dir, "t.schema.yaml", WIDGET_SCHEMA);
        let path = write_in(
            &dir,
            "m.model.yaml",
            "id: m\nnamespace: \"https://example.org/m#\"\nschemas: [default:@t]\nelements:\n  - id: w1\n    type: Widget\n",
        );
        let yaml = run_check_command(&path, &[dir.display().to_string()], &[])
            .expect("a well-formed model should check cleanly");
        assert!(yaml.contains("model_id: m"));
        assert!(yaml.contains("element_count: 1"));
    }

    #[test]
    fn check_command_reports_a_schemas_own_check_failure_without_a_confusing_model_retry() {
        // A file that parses fine as a schema but fails its own check
        // (here: an undeclared `extends` target) must be reported as
        // that schema's failure — not silently retried as a model, which
        // would fail to parse too and bury the real diagnostic.
        let path = write_in(
            &scratch(),
            "t.schema.yaml",
            "id: t\nnamespace: \"https://example.org/t#\"\nclasses:\n  - name: Widget\n    extends: Missing\n",
        );
        let diagnostics = run_check_command(&path, &[], &[]).unwrap_err();
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .any(|d| d.message.contains("Missing"))
        );
    }

    #[test]
    fn describe_command_auto_detects_a_schema_file() {
        let path = write_in(&scratch(), "t.schema.yaml", WIDGET_SCHEMA);
        let yaml = run_describe_command(&path).expect("should describe");
        assert!(yaml.contains("id: t"));
        assert!(yaml.contains("Widget"));
    }

    #[test]
    fn describe_command_auto_detects_a_model_file() {
        let path = write_in(
            &scratch(),
            "m.model.yaml",
            "id: m\nnamespace: \"https://example.org/m#\"\nelements:\n  - id: w1\n    type: Widget\n",
        );
        let yaml = run_describe_command(&path).expect("should describe");
        assert!(yaml.contains("id: m"));
        assert!(yaml.contains("w1"));
    }

    #[test]
    fn convert_rejects_a_turtle_input() {
        let path = write_in(&scratch(), "t.schema.ttl", "");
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
            .join("tests/fixtures/hospital-baseline.model.yaml");
        let target = std::env::temp_dir().join("gulliver_lib_test_view.html");
        let _ = std::fs::remove_file(&target);
        let note = run_view_command(
            &schema,
            &ViewOptions {
                library: vec![fixtures_dir()],
                format: ViewFormat::Html,
                save_to: Some(target.clone()),
                ..ViewOptions::default()
            },
        )
        .expect("should render");
        assert!(note.starts_with("wrote "));
        let page = std::fs::read_to_string(&target).unwrap();
        assert!(page.contains("class=\"mermaid\""));
        assert!(!page.contains("http-equiv"), "only --live adds the refresh");
        assert!(
            !target
                .with_file_name("gulliver_lib_test_view.html.gulliver-tmp")
                .exists()
        );
    }

    #[test]
    fn view_format_parses_every_advertised_name_and_rejects_others() {
        for name in ViewFormat::NAMES {
            assert!(name.parse::<ViewFormat>().is_ok(), "{name} should parse");
        }
        let error = "svg".parse::<ViewFormat>().unwrap_err();
        assert!(error.contains("svg") && error.contains("html"));
    }

    #[test]
    fn rendering_is_one_pass_per_format() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/hospital-baseline.model.yaml");
        let render = |format| {
            run_view_command(
                &path,
                &ViewOptions {
                    library: vec![fixtures_dir()],
                    format,
                    ..ViewOptions::default()
                },
            )
            .unwrap()
        };
        assert!(render(ViewFormat::Text).starts_with("nodes:"));
        assert!(render(ViewFormat::Dot).starts_with("digraph"));
        assert!(render(ViewFormat::Mermaid).starts_with("flowchart TD"));
        assert!(render(ViewFormat::Html).starts_with("<!doctype html>"));
    }
}
