//! The RDF wrappers. `oxigraph::*` must never leak past this module (or its
//! submodules `checks`/`change_set`/`turtle`/`model_compile`) to `lib.rs`/
//! `main.rs` — see "RDF wrapping design.md" for the architecture this
//! implements.
//!
//! Loading a schema or a model is two clean, separate stages, in this
//! order, never interleaved:
//!
//! - **Stage 1 — discover** (`discover`, below): starting from the root
//!   file(s) named on the command line, parse every file needed —
//!   following a model's `schemas:`/`imports:` transitively — into plain
//!   Rust values. Nothing is compiled to Turtle, nothing touches the
//!   store, nothing is checked. This is pure "what files do we need."
//! - **Stage 2 — resolve and check** (`load_schemas`/`load_models`'s own
//!   bodies, after calling `discover`): only once Stage 1 has finished,
//!   compile each parsed file to Turtle, ingest it, resolve its import
//!   closure (now a plain lookup — nothing left to read from disk), and
//!   run `checks::check_schema`/`check_model`. This is "is what we found
//!   valid."
//!
//! Schemas and models both go through this shape, sharing the `discover`
//! walk itself; what differs between them (id-based schema imports vs.
//! path-based model `imports:`, and what "checking" even means for each —
//! see `CLAUDE.md`) stays in their own, separate Stage 2 bodies.

pub mod change_set;
pub mod checks;
pub mod model_compile;
pub mod model_source;
pub mod schema_source;
pub mod turtle;

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use crate::loader;
use model_source::ModelSource;
use oxigraph::io::{RdfFormat, RdfParser};
use oxigraph::model::{IriParseError, NamedNode};
use oxigraph::store::{LoaderError, StorageError, Store};
use schema_source::SchemaSource;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use thiserror::Error;

/// File extensions `expand_paths` picks up when a `schema check --schema`
/// argument names a directory rather than a file.
const LOADABLE_EXTENSIONS: [&str; 4] = ["yaml", "yml", "ttl", "turtle"];

/// Expands each of `inputs` into the concrete files it names: a path that
/// is an existing directory expands, **non-recursively**, to every entry
/// directly inside it whose extension is `.yaml`/`.yml`/`.ttl`/`.turtle`
/// (sorted, for a deterministic load order). Anything else — including a
/// directory with nothing loadable in it, or a path that doesn't exist at
/// all — passes through unchanged: a genuinely missing file is already
/// reported clearly further down the pipeline (`discover`'s `parse`
/// failing with "failed to read"), so this is deliberately not the place
/// to duplicate that check.
pub fn expand_paths(inputs: &[String]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for input in inputs {
        let path = Path::new(input);
        if path.is_dir() {
            let mut entries: Vec<PathBuf> = std::fs::read_dir(path)
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|p| {
                    p.extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| LOADABLE_EXTENSIONS.contains(&ext))
                })
                .collect();
            entries.sort();
            out.extend(entries);
        } else {
            out.push(path.to_path_buf());
        }
    }
    out
}

/// Collapses `paths` to one entry per actual file, first occurrence wins,
/// compared by canonical path — the same file can otherwise appear twice
/// with no real conflict at all (named explicitly as the subject *and*
/// swept up by a directory that happens to contain it, say).
fn dedupe_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for path in paths {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
        if seen.insert(canonical) {
            out.push(path.clone());
        }
    }
    out
}

/// One file, parsed but not yet compiled, ingested, or checked —
/// `discover`'s output. `path` is canonical, so Stage 2's lookups (model
/// prefix derivation, import-closure resolution) can match by path
/// without re-resolving or re-reading anything.
struct Loaded<T> {
    path: PathBuf,
    source: T,
}

/// Stage 1: breadth-first discovery over the file graph `further_paths`
/// describes. Starting from `roots`, each file is parsed with `parse`
/// exactly once (by canonical path); `further_paths` is handed the parsed
/// result and the file's own directory (so it can resolve relative
/// entries), and whatever it returns is queued as more work. Repeats
/// until nothing new turns up.
///
/// This is the one shared engine behind both `load_schemas` and
/// `load_models`: a schema passes `further_paths = |_, _| vec![]` (its
/// own `imports:` stay id-based, resolved in Stage 2 against whatever's
/// explicitly supplied — schemas don't auto-discover further schemas); a
/// model's `further_paths` walks `imports:` to pull in every model it
/// transitively composes with. Nothing here compiles to Turtle, touches
/// the store, or checks anything — that's entirely Stage 2's job, which
/// only starts once this function returns.
///
/// `roots` are discovered first (and so appear first in the result)
/// before anything only reachable transitively, so a caller can rely on
/// "the subject is first."
fn discover<T>(
    roots: &[PathBuf],
    parse: impl Fn(&Path) -> Result<T, DiagnosticDocument>,
    further_paths: impl Fn(&T, &Path) -> Vec<PathBuf>,
) -> Result<Vec<Loaded<T>>, DiagnosticDocument> {
    let mut loaded = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut frontier: VecDeque<PathBuf> = dedupe_paths(roots).into_iter().collect();

    while let Some(path) = frontier.pop_front() {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
        if !seen.insert(canonical.clone()) {
            continue;
        }
        let source = parse(&path)?;
        let dir = path.parent().unwrap_or(Path::new(""));
        frontier.extend(further_paths(&source, dir));
        loaded.push(Loaded {
            path: canonical,
            source,
        });
    }
    Ok(loaded)
}

/// One schema file, parsed — either a YAML/JSON envelope (not yet compiled)
/// or a hand-authored Turtle file's raw text (nothing to compile; ingested
/// as-is, same as it always has been). `id`/`text` are pulled from the
/// filename for the Turtle case (it has no YAML envelope to carry them).
enum SchemaFile {
    Yaml(Box<SchemaSource>),
    Turtle { id: String, text: String },
}

fn parse_schema_file(path: &Path) -> Result<SchemaFile, DiagnosticDocument> {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("yaml") | Some("yml") | Some("json") => {
            let source: SchemaSource =
                loader::load_document(path).map_err(|e| single(e.to_string()))?;
            Ok(SchemaFile::Yaml(Box::new(source)))
        }
        Some("ttl") | Some("turtle") => {
            let text = std::fs::read_to_string(path)
                .map_err(|e| single(format!("failed to read {}: {e}", path.display())))?;
            let id = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("schema")
                .to_string();
            Ok(SchemaFile::Turtle { id, text })
        }
        _ => Err(single(format!(
            "unsupported schema file extension: {}",
            path.display()
        ))),
    }
}

/// A schema's own `imports:` stays id-based (resolved in Stage 2 against
/// whatever's explicitly supplied via `--schema`) — a schema never
/// auto-discovers further schemas the way a model's `schemas:`/`imports:`
/// does, so `discover` gets nothing more to queue here.
fn schema_further_paths(_file: &SchemaFile, _dir: &Path) -> Vec<PathBuf> {
    Vec::new()
}

/// One model file, parsed — the model-side mirror of `SchemaFile`.
enum ModelFile {
    Yaml(Box<ModelSource>),
    Turtle { id: String, text: String },
}

fn parse_model_file(path: &Path) -> Result<ModelFile, DiagnosticDocument> {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("yaml") | Some("yml") => {
            let source: ModelSource =
                loader::load_document(path).map_err(|e| single(e.to_string()))?;
            Ok(ModelFile::Yaml(Box::new(source)))
        }
        Some("ttl") | Some("turtle") => {
            let text = std::fs::read_to_string(path)
                .map_err(|e| single(format!("failed to read {}: {e}", path.display())))?;
            let id = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("model")
                .to_string();
            Ok(ModelFile::Turtle { id, text })
        }
        _ => Err(single(format!(
            "unsupported model file extension: {}",
            path.display()
        ))),
    }
}

/// A model's own `imports:` names other model *files*, resolved relative
/// to its own directory — this is what makes discovery transitive for
/// models (a change set built on a change set built on a baseline
/// resolves with nothing named on the command line beyond the one file
/// being checked). A model's `schemas:` are handled separately, in
/// `load_models` — they need a whole separate `discover` pass of their
/// own kind (`SchemaFile`, not `ModelFile`), not more work queued here.
fn model_further_paths(file: &ModelFile, dir: &Path) -> Vec<PathBuf> {
    match file {
        ModelFile::Yaml(source) => source
            .imports
            .iter()
            .map(|entry| dir.join(entry_path(entry)))
            .collect(),
        ModelFile::Turtle { .. } => Vec::new(),
    }
}

#[derive(Debug, Error)]
enum ModelError {
    #[error("failed to open in-memory store: {0}")]
    Storage(#[from] StorageError),
    #[error(
        "could not build a graph identifier from schema id {id:?} / version {version:?}: {source}"
    )]
    InvalidGraphIri {
        id: String,
        version: String,
        #[source]
        source: IriParseError,
    },
    #[error("could not build a graph identifier for model id {id:?}: {source}")]
    InvalidModelGraphIri {
        id: String,
        #[source]
        source: IriParseError,
    },
    #[error("failed to parse Turtle: {0}")]
    Parse(#[from] LoaderError),
}

/// Sole owner and mutator of the store; named-graph aware. Everything else
/// in this module is a cheap, read-only handle into it.
pub struct ArchitectureStore {
    store: Arc<Store>,
}

impl ArchitectureStore {
    /// Opens a fresh, empty oxigraph store (nothing loaded yet).
    pub fn new_in_memory() -> Result<Self, DiagnosticDocument> {
        let store = Store::new()
            .map_err(ModelError::from)
            .map_err(|e| single(e.to_string()))?;
        Ok(Self {
            store: Arc::new(store),
        })
    }

    /// Loads and checks one or more schemas: Stage 1 (`discover`) parses
    /// every file `root_paths` names, then Stage 2 compiles each to
    /// Turtle, ingests it, resolves its import closure by id (a plain
    /// lookup among what was just parsed — a declared import that isn't
    /// among `root_paths` is reported, not fetched), and runs
    /// `checks::check_schema` (see that function's doc comment for the
    /// `own`/`vocab` split that makes cross-schema references work).
    ///
    /// Returns one `Schema` per path given, in the order given.
    pub fn load_schemas(&self, root_paths: &[PathBuf]) -> Result<Vec<Schema>, DiagnosticDocument> {
        let loaded = discover(root_paths, parse_schema_file, schema_further_paths)?;

        // Stage 2 — compile and ingest every schema before checking any of
        // them (a schema that imports another can't be checked until that
        // other schema's triples are already in the store).
        let mut compiled = Vec::with_capacity(loaded.len());
        for entry in loaded {
            compiled.push(self.compile_and_ingest_schema(entry.source)?);
        }

        if let Some(diagnostics) = report_duplicate_ids(&compiled, |s| &s.id, "schema") {
            return Err(diagnostics);
        }

        let mut diagnostics = DiagnosticDocument::default();
        let mut schemas = Vec::with_capacity(compiled.len());
        for schema in &compiled {
            let closure = match import_closure(&schema.id, &compiled) {
                Ok(closure) => closure,
                Err(missing) => {
                    diagnostics.push(Diagnostic::new(format!(
                        "schema {:?} imports {missing:?}, which was not supplied — pass it with --schema",
                        schema.id
                    )));
                    continue;
                }
            };

            let own = checks::GraphView::single(schema.graph.clone());
            let vocab = checks::GraphView::union(
                closure
                    .iter()
                    .filter_map(|id| compiled.iter().find(|s| &s.id == id))
                    .map(|s| s.graph.clone()),
            );

            let result = checks::check_schema(&self.store, &own, &vocab);
            diagnostics.extend(result.diagnostics.diagnostics);
            schemas.push(Schema {
                graph: schema.graph.clone(),
                id: schema.id.clone(),
                version: schema.version.clone(),
                element_types: result.element_types,
                relationship_types: result.relationship_types,
            });
        }

        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }
        Ok(schemas)
    }

    /// Compiles (YAML) or takes as-is (Turtle) one already-*parsed* schema
    /// and ingests it into its own named graph. The only store-touching
    /// step for schemas; everything before it (`discover`) was pure
    /// parsing, everything after it (closure resolution, `check_schema`)
    /// reads back what's now in the store.
    fn compile_and_ingest_schema(
        &self,
        file: SchemaFile,
    ) -> Result<CompiledSchema, DiagnosticDocument> {
        match file {
            SchemaFile::Yaml(source) => {
                let mut source = *source;
                source.derive_prefixes();
                let turtle_text =
                    turtle::compile_to_turtle(&source).map_err(DiagnosticDocument::from_iter)?;
                let graph = schema_graph_iri(&source.id, &source.version)
                    .map_err(|e| single(e.to_string()))?;
                self.ingest_turtle(&graph, &turtle_text)
                    .map_err(|e| single(e.to_string()))?;
                Ok(CompiledSchema {
                    id: source.id,
                    version: source.version,
                    imports: source.imports,
                    graph,
                })
            }
            SchemaFile::Turtle { id, text } => {
                let graph = schema_graph_iri(&id, "").map_err(|e| single(e.to_string()))?;
                self.ingest_turtle(&graph, &text)
                    .map_err(|e| single(e.to_string()))?;
                Ok(CompiledSchema {
                    id,
                    version: String::new(),
                    imports: Vec::new(),
                    graph,
                })
            }
        }
    }

    /// Loads and checks `model_path` and every model it transitively
    /// composes with via `imports:`. Stage 1 runs *twice*, for two
    /// different kinds of file: first every model reachable (transitively,
    /// via `imports:`) from `model_path`, then — now that every model's own
    /// `schemas:` list is known — every schema any of them names, unioned
    /// with `extra_schema_paths` (`--schema`, additive; the only mechanism
    /// a `.ttl`/`.turtle` model has, since it has no `schemas:` field of
    /// its own — a YAML model normally needs this for nothing). Stage 2
    /// then compiles and checks the schemas first (a model's own prefixes
    /// are derived by looking their `namespace`/`prefix` up directly — no
    /// more file reads at this point), then does the model-side
    /// equivalent: compile, ingest, resolve each model's import closure by
    /// canonical path (also a plain lookup now), resolve any `retract:`
    /// into a literal-triple retraction graph (see `change_set`), build
    /// the data/shapes `GraphView`s, and run `checks::check_model`.
    ///
    /// Returns one `Model` per model path *discovered* (`model_path`
    /// itself, or reached via `imports:`), alongside the resolved schema
    /// set, since the caller (`run_model_check_command`) needs both for its
    /// printed summary. Reporting only the subject's summary is the
    /// caller's choice, not something this method decides.
    pub fn load_models(
        &self,
        model_path: &Path,
        extra_schema_paths: &[PathBuf],
    ) -> Result<(Vec<Model>, Vec<Schema>), DiagnosticDocument> {
        // Stage 1a — discover every model transitively reachable via
        // imports:, pure parsing only.
        let loaded_models = discover(
            std::slice::from_ref(&model_path.to_path_buf()),
            parse_model_file,
            model_further_paths,
        )?;

        // Stage 1b — every schema any discovered model names for itself,
        // plus whatever --schema supplies (see the doc comment above).
        let mut schema_root_paths = extra_schema_paths.to_vec();
        for loaded in &loaded_models {
            if let ModelFile::Yaml(source) = &loaded.source {
                let dir = loaded.path.parent().unwrap_or(Path::new(""));
                schema_root_paths.extend(
                    source
                        .schemas
                        .iter()
                        .map(|entry| dir.join(entry_path(entry))),
                );
            }
        }
        if schema_root_paths.is_empty() {
            return Err(single(
                "model check requires at least one schema — declared in the model's own \
                 `schemas:` list, or passed via --schema",
            ));
        }
        let loaded_schemas = discover(&schema_root_paths, parse_schema_file, schema_further_paths)?;

        // Stage 2 (schemas) — compile, ingest, check.
        let mut compiled_schemas = Vec::with_capacity(loaded_schemas.len());
        for entry in loaded_schemas {
            compiled_schemas.push(self.compile_and_ingest_schema(entry.source)?);
        }
        if let Some(diagnostics) = report_duplicate_ids(&compiled_schemas, |s| &s.id, "schema") {
            return Err(diagnostics);
        }
        let mut diagnostics = DiagnosticDocument::default();
        let mut schemas = Vec::with_capacity(compiled_schemas.len());
        for schema in &compiled_schemas {
            let closure = match import_closure(&schema.id, &compiled_schemas) {
                Ok(closure) => closure,
                Err(missing) => {
                    diagnostics.push(Diagnostic::new(format!(
                        "schema {:?} imports {missing:?}, which was not supplied — pass it with --schema",
                        schema.id
                    )));
                    continue;
                }
            };
            let own = checks::GraphView::single(schema.graph.clone());
            let vocab = checks::GraphView::union(
                closure
                    .iter()
                    .filter_map(|id| compiled_schemas.iter().find(|s| &s.id == id))
                    .map(|s| s.graph.clone()),
            );
            let result = checks::check_schema(&self.store, &own, &vocab);
            diagnostics.extend(result.diagnostics.diagnostics);
            schemas.push(Schema {
                graph: schema.graph.clone(),
                id: schema.id.clone(),
                version: schema.version.clone(),
                element_types: result.element_types,
                relationship_types: result.relationship_types,
            });
        }
        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }

        // Stage 2 (models) — derive each model's prefixes by reading its
        // named schemas' own headers (just id/namespace/prefix — the same
        // small read `run_convert_model_command` does, not a full compile
        // or check), compile, ingest every model before checking any of
        // them (same reason schemas do this in two passes).
        let mut compiled_models = Vec::with_capacity(loaded_models.len());
        for entry in loaded_models {
            compiled_models.push(self.compile_and_ingest_model(entry.path, entry.source)?);
        }
        if let Some(diagnostics) = report_duplicate_ids(&compiled_models, |m| &m.id, "model") {
            return Err(diagnostics);
        }

        let shapes = checks::GraphView::union(schemas.iter().map(|s| s.graph.clone()));
        let mut models = Vec::with_capacity(compiled_models.len());
        for model in &compiled_models {
            let closure = model_closure(&model.path, &compiled_models);
            let mut data = checks::GraphView::union(closure.iter().map(|m| m.graph.clone()));

            if !model.retract.is_empty() {
                let retraction_graph =
                    model_retract_graph_iri(&model.id).map_err(|e| single(e.to_string()))?;
                change_set::resolve_retractions(
                    &self.store,
                    &data,
                    &retraction_graph,
                    &model.namespace,
                    &model.import_prefixes,
                    &model.retract,
                )?;
                data = data.with_retracted([retraction_graph]);
            }

            let result = checks::check_model(&self.store, &data, &shapes);
            if !result.diagnostics.is_empty() {
                diagnostics.extend(result.diagnostics.diagnostics);
                continue;
            }

            models.push(Model {
                id: model.id.clone(),
                log: model.log.clone(),
                retracted: model.retract.clone(),
                element_count: result.element_count,
                relationship_count: result.relationship_count,
            });
        }

        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }
        Ok((models, schemas))
    }

    /// Compiles (YAML) or takes as-is (Turtle) one already-*parsed* model
    /// and ingests it into its own named graph — the model-side mirror of
    /// `compile_and_ingest_schema`.
    fn compile_and_ingest_model(
        &self,
        path: PathBuf,
        file: ModelFile,
    ) -> Result<CompiledModel, DiagnosticDocument> {
        match file {
            ModelFile::Yaml(source) => {
                let mut source = *source;
                let model_dir = path.parent().unwrap_or(Path::new(""));
                let (prefixes, default, _schema_paths) =
                    derive_prefixes_from_schemas(model_dir, &source.schemas)?;
                source.prefixes = prefixes;
                source.default = default;
                source.import_prefixes =
                    derive_import_labels(model_dir, &source.imports, &source.namespace)?;
                check_label_spaces_disjoint(&source.prefixes, &source.import_prefixes)?;
                let import_paths: Vec<PathBuf> = source
                    .imports
                    .iter()
                    .map(|entry| {
                        let joined = model_dir.join(entry_path(entry));
                        joined.canonicalize().unwrap_or(joined)
                    })
                    .collect();
                let turtle_text = model_compile::compile_to_turtle(&source)
                    .map_err(DiagnosticDocument::from_iter)?;
                let graph = model_graph_iri(&source.id).map_err(|e| single(e.to_string()))?;
                self.ingest_turtle(&graph, &turtle_text)
                    .map_err(|e| single(e.to_string()))?;
                Ok(CompiledModel {
                    id: source.id,
                    path,
                    import_paths,
                    namespace: source.namespace,
                    import_prefixes: source.import_prefixes,
                    log: source.log,
                    retract: source.retract,
                    graph,
                })
            }
            ModelFile::Turtle { id, text } => {
                let graph = model_graph_iri(&id).map_err(|e| single(e.to_string()))?;
                self.ingest_turtle(&graph, &text)
                    .map_err(|e| single(e.to_string()))?;
                Ok(CompiledModel {
                    id,
                    path,
                    import_paths: Vec::new(),
                    namespace: String::new(),
                    import_prefixes: BTreeMap::new(),
                    log: Vec::new(),
                    retract: Vec::new(),
                    graph,
                })
            }
        }
    }

    /// Parses `turtle` and inserts its triples into `graph` (a named graph,
    /// not the store's unnamed default graph) — the one point where triples
    /// actually land in the oxigraph store.
    fn ingest_turtle(&self, graph: &NamedNode, turtle: &str) -> Result<(), ModelError> {
        self.store
            .load_from_reader(
                RdfParser::from_format(RdfFormat::Turtle).with_default_graph(graph.clone()),
                turtle.as_bytes(),
            )
            .map_err(ModelError::from)
    }
}

/// `(prefixes, default, resolved schema paths)` — `derive_prefixes_from_schemas`'s result.
pub type DerivedPrefixes = (BTreeMap<String, String>, String, Vec<PathBuf>);

/// The path half of a `schemas:`/`imports:` entry — `"<label> <path>"`
/// splits on the first whitespace and returns the path; a bare entry with
/// no whitespace (legal only for `imports:` — see `ModelSource::imports`)
/// returns itself unchanged. Used wherever an entry needs just its path
/// (discovery, `import_paths`); label extraction does its own splitting
/// since it additionally needs the label half.
fn entry_path(raw: &str) -> &str {
    match raw.split_once(' ') {
        Some((_label, path)) => path,
        None => raw,
    }
}

/// Inserts `(label, namespace)` into `map`, rejecting a collision — the
/// same label already mapped to a *different* namespace — but tolerating
/// the same label/namespace pair inserted twice (the same schema/model
/// named more than once, harmless). Shared between
/// `derive_prefixes_from_schemas` (schema labels, including the label a
/// `default` entry uses internally) and `derive_import_labels`
/// (model-import labels): both are "this file's own labels must be
/// locally unique" checks, just for two different kinds of referent.
fn insert_unique_label(
    map: &mut BTreeMap<String, String>,
    label: &str,
    namespace: &str,
) -> Result<(), String> {
    match map.get(label) {
        Some(existing) if existing != namespace => Err(format!(
            "label {label:?} collides with another entry already using it for a different \
             namespace — entries named together must use distinct labels"
        )),
        Some(_) => Ok(()),
        None => {
            map.insert(label.to_string(), namespace.to_string());
            Ok(())
        }
    }
}

/// A model's `schemas:` labels and `imports:` labels are two separate
/// label spaces (`type:` qualifiers resolve against the first, `source:`/
/// `target:`/`retract:` qualifiers against the second) — but both end up
/// as `@prefix` declarations in the same compiled Turtle file
/// (`model_compile::emit_turtle`), so the same label meaning two
/// different namespaces in each space would silently redeclare one
/// `@prefix` line over the other. Called wherever both maps are derived
/// for the same model (`load_models`'s Stage 2, `run_convert_model_command`).
pub fn check_label_spaces_disjoint(
    schema_prefixes: &BTreeMap<String, String>,
    import_prefixes: &BTreeMap<String, String>,
) -> Result<(), DiagnosticDocument> {
    for label in import_prefixes.keys() {
        if schema_prefixes.contains_key(label) {
            return Err(single(format!(
                "label {label:?} is used by both a schema (`schemas:`) and a model import \
                 (`imports:`) — these are separate label spaces, but share one Turtle \
                 `@prefix` namespace, so one must be renamed"
            )));
        }
    }
    Ok(())
}

/// Derives a model's `prefixes`/`default` from its `schemas:` list. Each
/// entry is `"<default|label> <path>"` (see `ModelSource::schemas`'s doc
/// comment for the full grammar and rationale) — exactly one entry must
/// say the literal keyword `default`; every other entry supplies its own
/// label, chosen by this model rather than borrowed from the schema's own
/// `prefix:` header (the `default` entry is the one exception: since it
/// needs no queryable label of its own, it reuses the schema's own
/// self-declared `prefix:` internally, purely so `gulliver convert`
/// keeps emitting a readable CURIE like `arch:Capability` rather than a
/// bare `default:Capability`). Reads each named schema's `namespace`
/// header (and, for the `default` entry only, its `prefix`) — not a full
/// compile or check — so this is cheap enough to call both from
/// `load_models`'s Stage 2 and from `run_convert_model_command`, which
/// needs no full schema load at all. Two entries choosing the same label
/// for two different schemas is rejected (never silently shadowed); the
/// same label naming the same schema twice is harmless. Also returns each
/// named schema's resolved path, for callers (`run_convert_model_command`)
/// that want it without re-deriving it themselves.
pub fn derive_prefixes_from_schemas(
    model_dir: &Path,
    schema_entries: &[String],
) -> Result<DerivedPrefixes, DiagnosticDocument> {
    let mut prefixes = BTreeMap::new();
    let mut default = String::new();
    let mut schema_paths = Vec::new();

    for entry in schema_entries {
        let (label, path_str) = entry.split_once(' ').ok_or_else(|| {
            single(format!(
                "schema entry {entry:?} must be `default <path>` or `<label> <path>`"
            ))
        })?;
        let path = model_dir.join(path_str);
        let source: SchemaSource =
            loader::load_document(&path).map_err(|e| single(e.to_string()))?;

        let key = if label == "default" {
            if !default.is_empty() {
                return Err(single(
                    "`schemas:` names more than one `default` entry — exactly one schema may \
                     be the default",
                ));
            }
            source.prefix.clone()
        } else {
            label.to_string()
        };

        insert_unique_label(&mut prefixes, &key, &source.namespace)
            .map_err(|e| single(format!("schema {entry:?}: {e}")))?;

        if label == "default" {
            default = key;
        }
        schema_paths.push(path.canonicalize().unwrap_or(path));
    }

    // Zero entries is legitimate — a model that names no schema of its
    // own (e.g. a change set that only composes an already-schema'd
    // import, per `imports:`, and adds nothing of its own) needs no
    // default either; `model_compile::compile_to_turtle` already treats
    // an empty `default`/`prefixes` pair as "schemas: named nothing at
    // all," not an error. Only *some* entries with none marked `default`
    // is the genuinely ambiguous case worth rejecting here.
    if !schema_entries.is_empty() && default.is_empty() {
        return Err(single(
            "`schemas:` must name exactly one `default` entry — a model needs an implicit \
             default for bare `type:` references",
        ));
    }

    Ok((prefixes, default, schema_paths))
}

/// Derives `label -> namespace` for every `imports:` entry that opted
/// into the two-token `"<label> <path>"` form (see `ModelSource::imports`'s
/// doc comment) — a bare, unlabeled entry contributes nothing here, but
/// still must be *read*: a bare `source:`/`target:`/`retract:` id always
/// resolves by concatenating `own_namespace` (pure string concatenation,
/// never a search — see `CLAUDE.md`), so an unlabeled import whose own
/// namespace differs from `own_namespace` would silently produce a wrong
/// IRI the moment anything referenced it — caught here instead, eagerly,
/// mirroring `derive_prefixes_from_schemas`'s own `default`-requirement
/// check. Reads just each import's own `namespace` header — not a full
/// model load or check — so this is cheap enough to call both from
/// `load_models`'s Stage 2 and from `run_convert_model_command`. Two
/// *labeled* entries choosing the same label for two different imports is
/// rejected, mirroring `derive_prefixes_from_schemas`'s schema-label
/// check.
pub fn derive_import_labels(
    model_dir: &Path,
    import_entries: &[String],
    own_namespace: &str,
) -> Result<BTreeMap<String, String>, DiagnosticDocument> {
    let mut labels = BTreeMap::new();

    for entry in import_entries {
        let Some((label, path_str)) = entry.split_once(' ') else {
            let path = model_dir.join(entry);
            let source: ModelSource =
                loader::load_document(&path).map_err(|e| single(e.to_string()))?;
            if source.namespace != own_namespace {
                return Err(single(format!(
                    "import {entry:?} has its own namespace {:?}, different from this model's \
                     own namespace {own_namespace:?} — an unlabeled import must share this \
                     model's namespace (a bare id always resolves against it directly); give \
                     this import its own label instead: \"<label> {entry}\"",
                    source.namespace
                )));
            }
            continue; // unlabeled, matching namespace — nothing to derive
        };
        let path = model_dir.join(path_str);
        let source: ModelSource =
            loader::load_document(&path).map_err(|e| single(e.to_string()))?;
        insert_unique_label(&mut labels, label, &source.namespace)
            .map_err(|e| single(format!("import entry {entry:?}: {e}")))?;
    }

    Ok(labels)
}

/// Builds the IRI (RDF's URI-like universal identifier) that names the named
/// graph a schema's triples are stored under, e.g.
/// `gulliver:schema/archimate-lite/0.1` — so one store can hold multiple
/// schemas' triples without them colliding.
fn schema_graph_iri(id: &str, version: &str) -> Result<NamedNode, ModelError> {
    NamedNode::new(format!("gulliver:schema/{id}/{version}")).map_err(|source| {
        ModelError::InvalidGraphIri {
            id: id.to_string(),
            version: version.to_string(),
            source,
        }
    })
}

/// The model-side equivalent of `schema_graph_iri`, e.g.
/// `gulliver:model/hospital-baseline`. Models have no `version` field (see
/// "yaml-model.md"), so there's nothing to disambiguate beyond `id`.
fn model_graph_iri(id: &str) -> Result<NamedNode, ModelError> {
    NamedNode::new(format!("gulliver:model/{id}")).map_err(|source| {
        ModelError::InvalidModelGraphIri {
            id: id.to_string(),
            source,
        }
    })
}

/// The named graph a model's *retraction* triples live in, e.g.
/// `gulliver:model/epic-to-cerner/retract` — kept separate from the
/// model's own graph so its triples stay ordinary positive assertions in
/// the store (see `change_set`'s doc comment) while still being
/// excludable as one unit via `checks::GraphView::with_retracted`.
fn model_retract_graph_iri(id: &str) -> Result<NamedNode, ModelError> {
    NamedNode::new(format!("gulliver:model/{id}/retract")).map_err(|source| {
        ModelError::InvalidModelGraphIri {
            id: id.to_string(),
            source,
        }
    })
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}

/// One schema's triples in the store, before any checking — Stage 2's
/// bookkeeping, built once `discover`'s parsed result has been compiled
/// and ingested. Carries `imports` so closure resolution is a plain
/// lookup, never a re-read.
struct CompiledSchema {
    id: String,
    version: String,
    imports: Vec<String>,
    graph: NamedNode,
}

/// Groups `compiled` by id and reports one diagnostic per id claimed by
/// more than one file — a directory argument makes this possible (two
/// files in it declaring the same id), and it has to be caught *before*
/// any closure walk: `import_closure`/`model_closure`'s lookups would
/// otherwise silently pick whichever happened to come first, masking the
/// very ambiguity this exists to catch. `kind` is just "schema" or
/// "model", for the message.
fn report_duplicate_ids<T>(
    compiled: &[T],
    id_of: impl Fn(&T) -> &String,
    kind: &str,
) -> Option<DiagnosticDocument> {
    let mut by_id: HashMap<&str, Vec<&T>> = HashMap::new();
    for item in compiled {
        by_id.entry(id_of(item).as_str()).or_default().push(item);
    }
    let mut diagnostics = DiagnosticDocument::default();
    let mut ids: Vec<&&str> = by_id.keys().collect();
    ids.sort();
    for id in ids {
        let entries = &by_id[id];
        if entries.len() > 1 {
            diagnostics.push(Diagnostic::new(format!(
                "{kind} id {id:?} was loaded from {} files — rename or remove the duplicate",
                entries.len()
            )));
        }
    }
    if diagnostics.is_empty() {
        None
    } else {
        Some(diagnostics)
    }
}

/// Every schema id reachable from `start` by following `imports`, including
/// `start` itself. `Err(id)` names the first import that isn't among
/// `available` — a missing `--schema`.
///
/// The seen-set makes an import cycle terminate rather than hang. Cycles
/// aren't reported: per `CLAUDE.md`, cycles are prohibited only where a pass
/// genuinely requires acyclicity, and a mutual import is a coherent thing to
/// write (two schemas that reference each other's classes) — it's only
/// inheritance that must stay acyclic.
fn import_closure(start: &str, available: &[CompiledSchema]) -> Result<Vec<String>, String> {
    let mut closure = Vec::new();
    let mut seen = HashSet::new();
    let mut frontier = vec![start.to_string()];

    while let Some(id) = frontier.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(schema) = available.iter().find(|s| s.id == id) else {
            return Err(id);
        };
        closure.push(id);
        frontier.extend(schema.imports.iter().cloned());
    }
    Ok(closure)
}

/// One model's triples in the store, before any checking — Stage 2's
/// bookkeeping, the model-side mirror of `CompiledSchema`. `path` is this
/// model's own canonical path (how `model_closure` finds it again) and
/// `import_paths` are its `imports:` entries already resolved to canonical
/// paths, so the closure walk below is a plain graph walk over paths
/// already known, never a re-read. `namespace`/`import_prefixes` are
/// needed to resolve `retract:`'s (possibly-qualified) ids into full
/// subject IRIs (see `change_set`); `log` survives into the `Model`
/// handle untouched.
struct CompiledModel {
    id: String,
    path: PathBuf,
    import_paths: Vec<PathBuf>,
    namespace: String,
    import_prefixes: BTreeMap<String, String>,
    log: Vec<String>,
    retract: Vec<String>,
    graph: NamedNode,
}

/// Every compiled model reachable from `start`'s own `import_paths`,
/// transitively — the model-side data-view closure, walked by *path*
/// rather than id (that's the graph `imports:` actually describes; an id
/// only exists once a path has already resolved to one). There's no
/// "missing" case to report here: `load_models`'s discovery phase already
/// ingested every path any model's `imports:` names, or already failed
/// loudly (an ordinary "failed to read" diagnostic) trying to. A lookup
/// that still misses — it shouldn't — is simply skipped.
///
/// The seen-set makes an import cycle terminate rather than hang, same
/// rationale as `import_closure`.
fn model_closure<'a>(start: &Path, available: &'a [CompiledModel]) -> Vec<&'a CompiledModel> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    let mut frontier = vec![start.to_path_buf()];

    while let Some(path) = frontier.pop() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let Some(model) = available.iter().find(|m| m.path == path) else {
            continue;
        };
        result.push(model);
        frontier.extend(model.import_paths.iter().cloned());
    }
    result
}

/// The domain handle for a loaded, validated schema.
///
/// Deliberately does not derive `Serialize`. Today's fields are plain data,
/// but this type is expected to grow into something closer to a handle back
/// into the store (e.g. `element(name)` querying lazily instead of
/// everything being pre-flattened into `Vec<String>` up front), and a
/// store-backed handle has no sensible YAML form. Commands that need to
/// print a schema build their own summary type from this one (see
/// `SchemaSummary` in `lib.rs`) rather than serializing it directly, so
/// refactoring this struct never silently changes a command's output
/// contract.
pub struct Schema {
    /// Which named graph this schema's triples live in — needed by
    /// `load_models`/`check_model` to query its shapes, but not the kind
    /// of thing a command ever prints, so it stays `pub(crate)` rather
    /// than `pub`: `oxigraph::model::NamedNode` must not leak past this
    /// module.
    pub(crate) graph: NamedNode,
    pub id: String,
    pub version: String,
    pub element_types: Vec<String>,
    pub relationship_types: Vec<String>,
}

/// The domain handle for a loaded, schema-checked model — the model-side
/// mirror of `Schema`. No `Element`/`Relationship` handles onto individual
/// instances yet (Phase 3 only needs counts for the command's summary); see
/// `Schema`'s doc comment for why that's expected to change without breaking
/// callers.
pub struct Model {
    pub id: String,
    /// Free-text provenance carried straight through from
    /// `ModelSource::log` — see that field's doc comment. Empty for a
    /// Turtle-authored model (no YAML envelope to carry it) or a model that
    /// simply never declared one.
    pub log: Vec<String>,
    /// Element/relationship ids this model retracted, carried straight
    /// through from `ModelSource::retract` — empty for an ordinary model
    /// with nothing removed. See `change_set`.
    pub retracted: Vec<String>,
    pub element_count: usize,
    pub relationship_count: usize,
}
