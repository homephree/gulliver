//! The RDF wrappers. `oxigraph::*` must never leak past this module — see
//! "RDF wrapping design.md" for the architecture this implements.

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
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use thiserror::Error;

/// File extensions `expand_paths` will pick up when a `--schema`/`--model`
/// argument names a directory rather than a file.
const LOADABLE_EXTENSIONS: [&str; 4] = ["yaml", "yml", "ttl", "turtle"];

/// One resolved file to load, tagged with how it was named on the command
/// line. The tag is what `--noimport` acts on: it only ever suppresses a
/// `from_directory: true` entry — a file you named directly is never
/// dropped, which is what makes "supply a directory, then override one id
/// out of it with your own file" work (see `load_schemas`/`load_models`).
pub struct ExpandedPath {
    path: PathBuf,
    from_directory: bool,
}

/// Expands each of `inputs` into the concrete files it names: a path that
/// is an existing directory expands, **non-recursively**, to every entry
/// directly inside it whose extension is `.yaml`/`.yml`/`.ttl`/`.turtle`
/// (sorted, for a deterministic load order), each tagged
/// `from_directory: true`. Anything else — including a directory that
/// happens to be empty, or a path that doesn't exist at all — passes
/// through unchanged as a single explicit entry: a genuinely missing file
/// is already reported clearly further down the pipeline (`ingest_schema`/
/// `ingest_model`'s "failed to read" diagnostic), so this is deliberately
/// not the place to duplicate that check.
pub fn expand_paths(inputs: &[String]) -> Vec<ExpandedPath> {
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
            out.extend(entries.into_iter().map(|path| ExpandedPath {
                path,
                from_directory: true,
            }));
        } else {
            out.push(ExpandedPath {
                path: path.to_path_buf(),
                from_directory: false,
            });
        }
    }
    out
}

/// Collapses `paths` down to one entry per actual file — the same file can
/// otherwise appear twice with no real conflict at all: named explicitly
/// as the check's own subject *and* swept up by a `--schema`/`--model`
/// directory that happens to contain it, say. Without this, two identical
/// copies of one file would look exactly like the genuine ambiguity
/// `report_duplicate_ids` exists to catch — two *different* files
/// claiming the same id — which it plainly isn't.
///
/// When a path is seen more than once, the surviving entry is
/// `from_directory: false` if *any* mention of it was explicit: naming a
/// file directly is a stronger statement of intent than a directory sweep
/// picking it up incidentally, so it should never become excludable by
/// `--noimport` just because a directory scan also happened to find it.
fn dedupe_by_path(paths: &[ExpandedPath]) -> Vec<ExpandedPath> {
    let mut index: HashMap<PathBuf, usize> = HashMap::new();
    let mut out: Vec<ExpandedPath> = Vec::new();
    for entry in paths {
        let key = entry
            .path
            .canonicalize()
            .unwrap_or_else(|_| entry.path.clone());
        match index.get(&key) {
            Some(&i) => {
                if !entry.from_directory {
                    out[i].from_directory = false;
                }
            }
            None => {
                index.insert(key, out.len());
                out.push(ExpandedPath {
                    path: entry.path.clone(),
                    from_directory: entry.from_directory,
                });
            }
        }
    }
    out
}

/// Wraps a single explicit path (never subject to `--noimport`, and never
/// itself expanded even if it happened to be a directory) — used for the
/// "subject" file (`schema check <path>`, `model check <path>`), which is
/// always exactly one file, as distinct from its `--schema`/`--model`
/// operands, which do go through `expand_paths`.
pub fn explicit(path: &Path) -> ExpandedPath {
    ExpandedPath {
        path: path.to_path_buf(),
        from_directory: false,
    }
}

/// `derive_prefixes_from_schemas`'s result: the `prefixes` map and
/// `default` label to populate a `ModelSource` with, plus the resolved
/// path of every schema named — see that function's doc comment.
pub type DerivedPrefixes = (BTreeMap<String, String>, String, Vec<PathBuf>);

/// Reads just the header — `id`, `prefixes`, `default` — of each schema
/// file `schema_entries` names (a model's own `schemas:` list), resolved
/// relative to `model_dir` (the model file's own directory, so the list
/// is portable regardless of `model check`'s working directory), and
/// derives a model's `prefixes`/`default` from them: each schema
/// contributes its *own* `(default label -> its own default IRI)` pair,
/// in the order listed, with the **first** becoming the implicit default.
///
/// This is the one place a model's *compilation* now depends on schema
/// files existing on disk — a much narrower dependency than `check_model`'s:
/// only these four header fields are read (a plain deserialize), nothing
/// here compiles or checks the schema itself, and no store is touched.
///
/// Two schemas that happen to use the same internal label (two
/// independently-authored schemas both calling themselves `arch`, say)
/// can't both be named by one model this way — reported as a diagnostic
/// rather than one silently shadowing the other. Also returns each named
/// schema's resolved path, for the caller to fold into the set `model
/// check` loads and validates against (see `ArchitectureGraph::load_models`).
pub fn derive_prefixes_from_schemas(
    model_dir: &Path,
    schema_entries: &[String],
) -> Result<DerivedPrefixes, DiagnosticDocument> {
    let mut prefixes = BTreeMap::new();
    let mut default = String::new();
    let mut schema_paths = Vec::new();

    for entry in schema_entries {
        let path = model_dir.join(entry);
        let header: SchemaSource = loader::load_document(&path).map_err(|e| {
            single(format!(
                "failed to read schema {entry:?} named by this model: {e}"
            ))
        })?;
        // `namespace`/`prefix` are exactly this schema's own identity —
        // `derive_prefixes()` (which also folds in `references`, meant
        // only for *that* schema's own qualified extends:/source:/
        // target:) would be the wrong thing to call here.
        match prefixes.get(&header.prefix) {
            Some(existing_iri) if *existing_iri != header.namespace => {
                return Err(single(format!(
                    "schema {:?}'s own prefix label {:?} collides with another schema this \
                     model already lists — schemas named together must use distinct prefixes",
                    header.id, header.prefix
                )));
            }
            Some(_) => {} // same label, same IRI — the same schema named twice, harmless
            None => {
                if default.is_empty() {
                    default = header.prefix.clone();
                }
                prefixes.insert(header.prefix.clone(), header.namespace.clone());
            }
        }
        schema_paths.push(path);
    }

    Ok((prefixes, default, schema_paths))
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
pub struct ArchitectureGraph {
    store: Arc<Store>,
}

impl ArchitectureGraph {
    /// Opens a fresh, empty oxigraph store (no schemas loaded yet).
    pub fn new_in_memory() -> Result<Self, DiagnosticDocument> {
        let store = Store::new()
            .map_err(ModelError::from)
            .map_err(|e| single(e.to_string()))?;
        Ok(Self {
            store: Arc::new(store),
        })
    }

    /// Loads one or more schemas together, in two phases — which imports
    /// make necessary: a schema that imports another can't be checked until
    /// that other schema's triples are in the store, so *every* schema is
    /// ingested first and only then checked.
    ///
    /// `excluded_ids` is `--noimport`: after ingesting, any entry whose id
    /// matches — but only one that came from expanding a directory
    /// argument, never one named directly — is dropped before duplicate-id
    /// detection or checking runs. This is how a directory of schemas can
    /// supply most of what's needed while one id is overridden by a file
    /// you name explicitly instead: exclude the directory's copy, keep
    /// yours (see `expand_paths`).
    ///
    /// Each surviving schema is checked against its own import closure (see
    /// `checks::check_schema`'s two views), so ordering on the command line
    /// doesn't matter and a profile may legitimately constrain classes that
    /// a schema it imports declared.
    pub fn load_schemas(
        &self,
        paths: &[ExpandedPath],
        excluded_ids: &[String],
    ) -> Result<Vec<Schema>, DiagnosticDocument> {
        let paths = dedupe_by_path(paths);

        // Phase 1 — ingest every schema's triples, no checking yet.
        let mut ingested = Vec::with_capacity(paths.len());
        for path in &paths {
            ingested.push(self.ingest_schema(path)?);
        }

        // `--noimport`: drop directory-discovered entries whose id was
        // named, then reject any id that still has more than one survivor
        // — a genuine ambiguity (two files claiming the same schema id)
        // that duplicate-detection couldn't even see before this filter,
        // since `import_closure`'s `find` would have silently picked
        // whichever came first.
        ingested.retain(|s| !(s.from_directory && excluded_ids.contains(&s.id)));
        if let Some(diagnostics) = report_duplicate_ids(&ingested, |s| &s.id, "schema") {
            return Err(diagnostics);
        }

        // Phase 2 — check each against its own graph plus its import closure.
        let mut diagnostics = DiagnosticDocument::default();
        let mut schemas = Vec::with_capacity(ingested.len());
        for schema in &ingested {
            let closure = match import_closure(&schema.id, &ingested) {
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
                    .filter_map(|id| ingested.iter().find(|s| &s.id == id))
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

    /// Ingests one schema's triples into its own named graph without
    /// checking anything — YAML compiled to RDF+SHACL, or Turtle taken
    /// as-is. Phase 1 of `load_schemas`.
    fn ingest_schema(&self, expanded: &ExpandedPath) -> Result<IngestedSchema, DiagnosticDocument> {
        let path = expanded.path.as_path();
        match path.extension().and_then(|ext| ext.to_str()) {
            Some("yaml") | Some("yml") | Some("json") => {
                let mut source: SchemaSource =
                    loader::load_document(path).map_err(|e| single(e.to_string()))?;
                source.derive_prefixes();
                let turtle_text =
                    turtle::compile_to_turtle(&source).map_err(DiagnosticDocument::from_iter)?;
                let graph = schema_graph_iri(&source.id, &source.version)
                    .map_err(|e| single(e.to_string()))?;
                self.ingest_turtle(&graph, &turtle_text)
                    .map_err(|e| single(e.to_string()))?;
                Ok(IngestedSchema {
                    id: source.id,
                    version: source.version,
                    imports: source.imports,
                    graph,
                    from_directory: expanded.from_directory,
                })
            }
            // Turtle path: no `SchemaSource`/compile step — the file's text
            // already is RDF. `id` comes from the filename (Turtle has no
            // YAML envelope to carry one), `version` is always empty, and
            // there is no way to declare imports, so a hand-authored Turtle
            // schema is always checked against itself alone.
            Some("ttl") | Some("turtle") => {
                let text = std::fs::read_to_string(path)
                    .map_err(|e| single(format!("failed to read {}: {e}", path.display())))?;
                let id = path
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("schema")
                    .to_string();
                let graph = schema_graph_iri(&id, "").map_err(|e| single(e.to_string()))?;
                self.ingest_turtle(&graph, &text)
                    .map_err(|e| single(e.to_string()))?;
                Ok(IngestedSchema {
                    id,
                    version: String::new(),
                    imports: Vec::new(),
                    graph,
                    from_directory: expanded.from_directory,
                })
            }
            _ => Err(single(format!(
                "unsupported schema file extension: {}",
                path.display()
            ))),
        }
    }

    /// Loads one or more models together, *discovering* the full set as it
    /// goes: each model's `imports:` (see
    /// `model_source::ModelSource::imports`) names other model *files*,
    /// resolved relative to its own directory — exactly like `schemas:` —
    /// so a model composing with others needs no `--model` flag at all;
    /// `paths` only need to name the file(s) you actually want checked,
    /// plus anything extra you want available but not necessarily composed
    /// with (an unreferenced entry is simply unused, same as an
    /// unreferenced `--schema`).
    ///
    /// This is a breadth-first discovery, not a fixed two-phase ingest:
    /// starting from `paths`, every model's own `import_paths` are queued
    /// as more work, so a change set built on a change set built on a
    /// baseline resolves in one call with nothing named at the command
    /// line beyond the one file you're checking. `paths` are discovered
    /// (and so end up first in `ingested`) before anything only reachable
    /// via `imports:`, so the caller can still rely on "the subject is
    /// first" the same way `load_schemas` guarantees it.
    ///
    /// Also *discovers* which schemas to check against, the same way:
    /// each model names its own schema needs via `schemas:` (see
    /// `model_source::ModelSource::schemas`), and those — unioned with
    /// whatever `extra_schema_paths` supplies (`--schema`, additive, not
    /// mandatory) — together form the schema set every model here is
    /// checked against. Returns that resolved set alongside the checked
    /// models, since the caller (`run_model_check_command`) needs both for
    /// its printed summary.
    ///
    /// Returns one `Model` per path *discovered* (given or reached via
    /// `imports:`), each checked against its own resolved closure — itself
    /// plus every model it transitively imports, unioned into one data
    /// view. Reporting only the subject's summary is the caller's choice,
    /// not something this method decides — same division of
    /// responsibility as `load_schemas`.
    ///
    /// `excluded_ids` is `--noimport`, applied to *both* pools — see
    /// `load_schemas`'s doc comment for the rule (only ever drops a
    /// directory-discovered entry). Neither a model's own `schemas:` entry
    /// nor an `imports:` entry is ever directory-discovered, so
    /// `--noimport` can't touch either — overriding one means editing the
    /// model file itself.
    pub fn load_models(
        &self,
        paths: &[ExpandedPath],
        extra_schema_paths: &[ExpandedPath],
        excluded_ids: &[String],
    ) -> Result<(Vec<Model>, Vec<Schema>), DiagnosticDocument> {
        // Discovery: breadth-first over the file graph `imports:`
        // describes. `paths` (the caller's own subject plus --model
        // operands) are seeded first, so they're ingested — and so appear
        // in `ingested`, in order — before anything only reachable
        // transitively; `seen_paths` (canonical) is what keeps a diamond
        // or a mutual import from being ingested twice or looping forever.
        let seeds = dedupe_by_path(paths);
        let mut ingested: Vec<IngestedModel> = Vec::with_capacity(seeds.len());
        let mut seen_paths: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
        let mut frontier: VecDeque<ExpandedPath> = seeds.into_iter().collect();

        while let Some(next) = frontier.pop_front() {
            let canonical = next
                .path
                .canonicalize()
                .unwrap_or_else(|_| next.path.clone());
            if !seen_paths.insert(canonical.clone()) {
                continue;
            }
            let model = self.ingest_model(&next, canonical)?;
            // Each import is exactly as explicit as a file named on the
            // command line — a model *wrote* this path, no directory swept
            // it up — so it's never subject to --noimport.
            frontier.extend(model.import_paths.iter().map(|p| explicit(p)));
            ingested.push(model);
        }

        ingested.retain(|m| !(m.from_directory && excluded_ids.contains(&m.id)));
        if let Some(diagnostics) = report_duplicate_ids(&ingested, |m| &m.id, "model") {
            return Err(diagnostics);
        }

        // Every schema any ingested model named for itself, plus whatever
        // --schema supplies. A model's own `schemas:` entry is exactly as
        // explicit as a file named on the command line — wrapped the same
        // way, never subject to --noimport.
        let mut schema_paths: Vec<ExpandedPath> = ingested
            .iter()
            .flat_map(|m| m.schema_paths.iter())
            .map(|p| explicit(p))
            .collect();
        schema_paths.extend(extra_schema_paths.iter().map(|p| ExpandedPath {
            path: p.path.clone(),
            from_directory: p.from_directory,
        }));
        if schema_paths.is_empty() {
            return Err(single(
                "model check requires at least one schema — declared in a model's own \
                 `schemas:` list, or passed via --schema",
            ));
        }
        let schemas = self.load_schemas(&schema_paths, excluded_ids)?;

        // Phase 2 — resolve each model's own closure, then check it. No
        // "missing import" case remains to report here: discovery above
        // already ingested everything any model's `imports:` names, or
        // failed loudly (an ordinary "failed to read" diagnostic) trying.
        let mut diagnostics = DiagnosticDocument::default();
        let mut models = Vec::with_capacity(ingested.len());
        for model in &ingested {
            let closure = model_closure(&model.path, &ingested);

            // The data view is every model in the closure as one graph —
            // not each in turn — so an element declared in an imported
            // model can be a relationship endpoint in the importing model,
            // and the union's own de-duplication is what makes an add of
            // the same triple from two operands harmless (see
            // `checks::GraphView`'s doc comment).
            let data = checks::GraphView::union(closure.iter().map(|m| m.graph.clone()));
            // The shapes view is every resolved schema as one graph — not
            // each in turn — so a shape in one schema may reference a
            // class in another (a profile's `usesProtocol:
            // ApplicationInterface -> Protocol`).
            let shapes = checks::GraphView::union(schemas.iter().map(|s| s.graph.clone()));
            let result = checks::check_model(&self.store, &data, &shapes);
            if !result.diagnostics.is_empty() {
                diagnostics.extend(result.diagnostics.diagnostics);
                continue;
            }

            models.push(Model {
                id: model.id.clone(),
                log: model.log.clone(),
                element_count: result.element_count,
                relationship_count: result.relationship_count,
            });
        }

        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }
        Ok((models, schemas))
    }

    /// Ingests one model's triples into its own named graph without
    /// composing or checking anything — YAML compiled to RDF (`type:`
    /// references resolved against the model's *own* declared `prefixes`,
    /// not `schemas` — see `model_compile`'s doc comment), or Turtle taken
    /// as-is. Part of `load_models`'s discovery walk; `canonical_path` is
    /// computed once by the caller (needed there anyway, for the
    /// discovery walk's own seen-set) and threaded through rather than
    /// recomputed.
    fn ingest_model(
        &self,
        expanded: &ExpandedPath,
        canonical_path: PathBuf,
    ) -> Result<IngestedModel, DiagnosticDocument> {
        let path = expanded.path.as_path();
        match path.extension().and_then(|ext| ext.to_str()) {
            Some("yaml") | Some("yml") => {
                self.ingest_model_yaml(path, canonical_path, expanded.from_directory)
            }
            Some("ttl") | Some("turtle") => {
                self.ingest_model_turtle(path, canonical_path, expanded.from_directory)
            }
            _ => Err(single(format!(
                "unsupported model file extension: {}",
                path.display()
            ))),
        }
    }

    fn ingest_model_yaml(
        &self,
        path: &Path,
        canonical_path: PathBuf,
        from_directory: bool,
    ) -> Result<IngestedModel, DiagnosticDocument> {
        let mut source: ModelSource =
            loader::load_document(path).map_err(|e| single(e.to_string()))?;
        let model_dir = path.parent().unwrap_or_else(|| Path::new(""));
        let (prefixes, default, schema_paths) =
            derive_prefixes_from_schemas(model_dir, &source.schemas)?;
        source.prefixes = prefixes;
        source.default = default;
        // `imports:` entries are file paths, resolved relative to this
        // model's own directory — the same convention as `schemas:` —
        // canonicalized so `model_closure` can match them by path later
        // without re-resolving (falling back to the joined-but-unresolved
        // path if the file doesn't exist yet: `ingest_model` reports that
        // clearly on its own when discovery gets to it).
        let import_paths: Vec<PathBuf> = source
            .imports
            .iter()
            .map(|entry| {
                let joined = model_dir.join(entry);
                joined.canonicalize().unwrap_or(joined)
            })
            .collect();
        let turtle_text =
            model_compile::compile_to_turtle(&source).map_err(DiagnosticDocument::from_iter)?;
        let graph = model_graph_iri(&source.id).map_err(|e| single(e.to_string()))?;
        self.ingest_turtle(&graph, &turtle_text)
            .map_err(|e| single(e.to_string()))?;
        Ok(IngestedModel {
            id: source.id,
            path: canonical_path,
            import_paths,
            log: source.log,
            graph,
            from_directory,
            schema_paths,
        })
    }

    /// Turtle path: no `ModelSource`/compile step, so no schema-resolution
    /// happens up front — every model instance's `rdf:type` is checked
    /// against `schemas`' vocabulary as part of `checks::check_model`
    /// itself instead, same as a hand-authored Turtle schema relies on
    /// `checks::check_schema` for everything the YAML compiler would
    /// otherwise have caught first. There's no YAML envelope to carry
    /// `imports`/`log`/`schemas`, so a Turtle-authored model always has all
    /// three empty — it can still be *imported by* another model, just
    /// never imports one itself, and needs `--schema` to be checked at all.
    fn ingest_model_turtle(
        &self,
        path: &Path,
        canonical_path: PathBuf,
        from_directory: bool,
    ) -> Result<IngestedModel, DiagnosticDocument> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| single(format!("failed to read {}: {e}", path.display())))?;
        let id = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("model")
            .to_string();
        let graph = model_graph_iri(&id).map_err(|e| single(e.to_string()))?;
        self.ingest_turtle(&graph, &text)
            .map_err(|e| single(e.to_string()))?;
        Ok(IngestedModel {
            id,
            path: canonical_path,
            import_paths: Vec::new(),
            log: Vec::new(),
            graph,
            from_directory,
            schema_paths: Vec::new(),
        })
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

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}

/// One schema's triples in the store, before any checking — phase 1 of
/// `load_schemas`. Carries the `imports` list so phase 2 can resolve each
/// schema's closure without re-reading the file, and `from_directory` so
/// `--noimport` and duplicate-id detection know which entries came from
/// expanding a directory argument.
struct IngestedSchema {
    id: String,
    version: String,
    imports: Vec<String>,
    graph: NamedNode,
    from_directory: bool,
}

/// Groups `ingested` by id and reports one diagnostic per id claimed by
/// more than one file — a directory argument makes this newly possible
/// (two files in it, or a directory entry and an explicit override that
/// `--noimport` didn't end up excluding, declaring the same id), and it
/// has to be caught *before* any closure walk: `import_closure`/
/// `model_closure`'s `find` would otherwise silently pick whichever
/// happened to come first, masking the very ambiguity this exists to
/// catch. `kind` is just "schema" or "model", for the message.
fn report_duplicate_ids<T>(
    ingested: &[T],
    id_of: impl Fn(&T) -> &String,
    kind: &str,
) -> Option<DiagnosticDocument> {
    let mut by_id: HashMap<&str, Vec<&T>> = HashMap::new();
    for item in ingested {
        by_id.entry(id_of(item).as_str()).or_default().push(item);
    }
    let mut diagnostics = DiagnosticDocument::default();
    let mut ids: Vec<&&str> = by_id.keys().collect();
    ids.sort();
    for id in ids {
        let entries = &by_id[id];
        if entries.len() > 1 {
            diagnostics.push(Diagnostic::new(format!(
                "{kind} id {id:?} was loaded from {} files — use --noimport to drop the one \
                 discovered from a directory, or remove the duplicate",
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
fn import_closure(start: &str, available: &[IngestedSchema]) -> Result<Vec<String>, String> {
    let mut closure = Vec::new();
    let mut seen = std::collections::HashSet::new();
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

/// One model's triples in the store, before any composition/checking —
/// discovered by `load_models`'s breadth-first walk. `path` is this
/// model's own canonical path (how `model_closure` finds it again) and
/// `import_paths` are its `imports:` entries already resolved to canonical
/// paths (see `ingest_model_yaml`) — together they're what make discovery
/// a plain graph walk over the filesystem, no id lookup needed until
/// `report_duplicate_ids`. `log` survives into the `Model` handle
/// untouched; `from_directory` is why `IngestedSchema` carries it too; and
/// `schema_paths` — this model's own resolved schema needs (see
/// `derive_prefixes_from_schemas`) — is gathered by `load_models` into the
/// set every model here is checked against.
struct IngestedModel {
    id: String,
    path: PathBuf,
    import_paths: Vec<PathBuf>,
    log: Vec<String>,
    graph: NamedNode,
    from_directory: bool,
    schema_paths: Vec<PathBuf>,
}

/// Every ingested model reachable from `start`'s own `import_paths`,
/// transitively — the model-side data-view closure, walked by *path*
/// rather than id (that's the graph `imports:` actually describes; an id
/// only exists once a path has already resolved to one). Unlike
/// `import_closure`, there's no "missing" case to report here in the
/// normal course of things: `load_models`'s discovery walk has already
/// ingested every path any model's `imports:` names before this ever
/// runs, or already failed loudly (an ordinary "failed to read"
/// diagnostic) trying to. A lookup that still misses — it shouldn't — is
/// simply skipped rather than treated as an error.
///
/// The seen-set makes an import cycle terminate rather than hang, same
/// rationale as `import_closure`.
fn model_closure<'a>(start: &Path, available: &'a [IngestedModel]) -> Vec<&'a IngestedModel> {
    let mut result = Vec::new();
    let mut seen = std::collections::HashSet::new();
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
    /// `load_model`/`check_model` to query its shapes, but not the kind of
    /// thing a command ever prints, so it stays `pub(crate)` rather than
    /// `pub`: `oxigraph::model::NamedNode` must not leak past this module.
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
    pub element_count: usize,
    pub relationship_count: usize,
}
