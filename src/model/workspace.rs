//! A session's compiled state: one long-lived store holding every loaded
//! schema's and model's graph, each compiled and ingested exactly once, with
//! check results cached alongside them. Reads files only through
//! `files::FileCache`, so nothing is parsed twice either.
//!
//! Loading and checking are separate on purpose. Loading (`load_schemas`,
//! `load_model_tree`) parses, compiles and ingests — a bad file is reported
//! the moment it's named. Checking (`check_schemas`, `check_model_file`,
//! `check_change_set`) needs complete import closures, so it runs only when
//! asked, and caches what it finds: a schema's result never changes once
//! loaded; a model's result is reused until more schemas arrive (they're
//! all part of its shapes view). The one thing recompiled on every check is
//! the in-memory change set — its graph is cleared and re-ingested.

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use crate::model::checks::{self, GraphView, SchemaCheck};
use crate::model::files::{self, FileCache, ModelFile, SchemaFile};
use crate::model::model_source::ModelSource;
use crate::model::schema_source::SchemaSource;
use crate::model::{
    ArchitectureStore, Model, ModelError, Schema, change_set, model_compile, turtle, view,
};
use oxigraph::model::NamedNode;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

pub struct Workspace {
    store: ArchitectureStore,
    files: FileCache,
    /// In load order — which is also the order `schema_ids` are reported.
    schemas: Vec<LoadedSchema>,
    models: Vec<LoadedModel>,
}

struct LoadedSchema {
    path: PathBuf,
    id: String,
    version: String,
    imports: Vec<String>,
    graph: NamedNode,
    /// Set once the schema's import closure was complete enough to check.
    check: Option<SchemaCheck>,
}

struct LoadedModel {
    path: PathBuf,
    header: ModelHeader,
    graph: NamedNode,
    /// `(schemas loaded when checked, result)` — reused while no further
    /// schemas have been loaded.
    check: Option<(usize, ModelResult)>,
}

type ModelResult = Result<(usize, usize), DiagnosticDocument>;

/// What checking a model needs to know about it, beyond its graph.
struct ModelHeader {
    id: String,
    namespace: String,
    import_prefixes: BTreeMap<String, String>,
    import_paths: Vec<PathBuf>,
    log: Vec<String>,
    retract: Vec<String>,
}

/// A file compiled to Turtle but not yet ingested — so duplicate ids are
/// caught before any graph is written.
struct Compiled<H> {
    path: PathBuf,
    header: H,
    graph: NamedNode,
    turtle: String,
}

struct SchemaHeader {
    id: String,
    version: String,
    imports: Vec<String>,
}

impl Workspace {
    pub fn new() -> Result<Self, DiagnosticDocument> {
        Ok(Self {
            store: ArchitectureStore::new_in_memory()?,
            files: FileCache::default(),
            schemas: Vec::new(),
            models: Vec::new(),
        })
    }

    /// Drops every cached file, graph and check result — the next load
    /// reads from disk again.
    pub fn reload(&mut self) -> Result<(), DiagnosticDocument> {
        *self = Self::new()?;
        Ok(())
    }

    pub fn cached_schema(&self, path: &Path) -> Option<std::sync::Arc<SchemaFile>> {
        self.files.cached_schema(path)
    }

    pub fn cached_model(&self, path: &Path) -> Option<std::sync::Arc<ModelFile>> {
        self.files.cached_model(path)
    }

    /// Parses, compiles and ingests each schema in `paths` not already
    /// loaded. Checking is left to `check_schemas`.
    pub fn load_schemas(&mut self, paths: &[PathBuf]) -> Result<(), DiagnosticDocument> {
        let mut compiled = Vec::new();
        let mut seen = HashSet::new();
        for path in paths {
            let key = files::canonical(path);
            if !seen.insert(key.clone()) || self.schemas.iter().any(|s| s.path == key) {
                continue;
            }
            let file = self.files.schema(path)?;
            compiled.push(compile_schema(key, &file)?);
        }
        reject_duplicate_ids(
            self.schemas
                .iter()
                .map(|s| s.id.as_str())
                .chain(compiled.iter().map(|c| c.header.id.as_str())),
            "schema",
        )?;
        for c in compiled {
            self.ingest(&c.graph, &c.turtle)?;
            self.schemas.push(LoadedSchema {
                path: c.path,
                id: c.header.id,
                version: c.header.version,
                imports: c.header.imports,
                graph: c.graph,
                check: None,
            });
        }
        Ok(())
    }

    /// Checks every loaded schema not yet checked, then returns all of them
    /// (in load order) if every one is clean. A schema whose `imports:`
    /// aren't all loaded yet is reported and left unchecked.
    pub fn check_schemas(&mut self) -> Result<Vec<Schema>, DiagnosticDocument> {
        let mut diagnostics = DiagnosticDocument::default();
        for index in 0..self.schemas.len() {
            if self.schemas[index].check.is_none() {
                let closure = match import_closure(&self.schemas[index].id, &self.schemas) {
                    Ok(closure) => closure,
                    Err(missing) => {
                        diagnostics.push(Diagnostic::new(format!(
                            "schema {:?} imports {missing:?}, which was not supplied — pass it with --schema",
                            self.schemas[index].id
                        )));
                        continue;
                    }
                };
                let own = GraphView::single(self.schemas[index].graph.clone());
                let vocab = GraphView::union(closure);
                self.schemas[index].check =
                    Some(checks::check_schema(&self.store.store, &own, &vocab));
            }
            if let Some(check) = &self.schemas[index].check {
                diagnostics.extend(check.diagnostics.diagnostics.iter().cloned());
            }
        }
        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }
        Ok(self
            .schemas
            .iter()
            .filter_map(|schema| {
                let check = schema.check.as_ref()?;
                Some(Schema {
                    id: schema.id.clone(),
                    version: schema.version.clone(),
                    element_types: check.element_types.clone(),
                    relationship_types: check.relationship_types.clone(),
                })
            })
            .collect())
    }

    /// Loads every model reachable from `roots` via `imports:` (roots first,
    /// then breadth-first), plus every schema they name and `extra_schemas`.
    /// Nothing is checked.
    pub fn load_model_tree(
        &mut self,
        roots: &[PathBuf],
        extra_schemas: &[PathBuf],
    ) -> Result<(), DiagnosticDocument> {
        let discovered = self.discover_models(roots)?;
        let mut schema_paths = extra_schemas.to_vec();
        for (path, file) in &discovered {
            if let ModelFile::Yaml(source) = &**file {
                schema_paths.extend(schema_paths_of(source, parent(path)));
            }
        }
        self.load_schemas(&schema_paths)?;

        let mut compiled = Vec::new();
        for (path, file) in discovered {
            compiled.push(self.compile_model(path, &file)?);
        }
        reject_duplicate_ids(
            self.models
                .iter()
                .map(|m| m.header.id.as_str())
                .chain(compiled.iter().map(|c| c.header.id.as_str())),
            "model",
        )?;
        for c in compiled {
            self.ingest(&c.graph, &c.turtle)?;
            self.models.push(LoadedModel {
                path: c.path,
                header: c.header,
                graph: c.graph,
                check: None,
            });
        }
        Ok(())
    }

    /// `gulliver model <path>`: loads `root` and everything it names, then
    /// checks it and every model it transitively imports.
    pub fn check_model_file(
        &mut self,
        root: &Path,
        extra_schemas: &[PathBuf],
    ) -> Result<(Model, Vec<Schema>), DiagnosticDocument> {
        self.load_model_tree(&[root.to_path_buf()], extra_schemas)?;
        require_a_schema(&self.schemas)?;
        let schemas = self.check_schemas()?;

        let root = files::canonical(root);
        let mut diagnostics = DiagnosticDocument::default();
        let mut root_counts = None;
        for path in self.closure_order(std::slice::from_ref(&root)) {
            match self.check_loaded_model(&path) {
                Ok(counts) if path == root => root_counts = Some(counts),
                Ok(_) => {}
                Err(found) => diagnostics.extend(found.diagnostics),
            }
        }
        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }
        let header = &self.model(&root).expect("root was just loaded").header;
        let counts = root_counts.expect("root is first in its own closure");
        Ok((model_handle(header, counts), schemas))
    }

    /// Checks an in-memory change set (a REPL/MCP session's). Everything it
    /// names is loaded once and reused; only the change set itself is
    /// recompiled, into graphs of its own (`change_set_graphs`) that are
    /// replaced rather than added to. Relative `schemas:`/`imports:`
    /// entries resolve against `dir`.
    pub fn check_change_set(
        &mut self,
        source: &ModelSource,
        dir: &Path,
    ) -> Result<(Model, Vec<Schema>), DiagnosticDocument> {
        let imports: Vec<PathBuf> = source
            .imports
            .iter()
            .map(|entry| dir.join(entry_path(entry)))
            .collect();
        self.load_model_tree(&imports, &schema_paths_of(source, dir))?;
        require_a_schema(&self.schemas)?;
        let schemas = self.check_schemas()?;

        let prepared = prepare_model(&mut self.files, source, dir)?;
        let turtle =
            model_compile::compile_to_turtle(&prepared).map_err(DiagnosticDocument::from_iter)?;
        reject_duplicate_ids(
            self.models
                .iter()
                .map(|m| m.header.id.as_str())
                .chain([prepared.id.as_str()]),
            "model",
        )?;
        let [graph, retract_graph] = change_set_graphs();
        self.store.clear_graph(&graph).map_err(to_doc)?;
        self.ingest(&graph, &turtle)?;

        let header = model_header(&prepared, dir);
        let mut diagnostics = DiagnosticDocument::default();
        let own = self.run_model_check(&header, &graph, &retract_graph);
        if let Err(found) = &own {
            diagnostics.extend(found.diagnostics.iter().cloned());
        }
        let import_roots: Vec<PathBuf> = imports.iter().map(|p| files::canonical(p)).collect();
        for path in self.closure_order(&import_roots) {
            if let Err(found) = self.check_loaded_model(&path) {
                diagnostics.extend(found.diagnostics);
            }
        }
        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }
        let counts = own.expect("no diagnostics means the change set checked cleanly");
        Ok((model_handle(&header, counts), schemas))
    }

    /// `gulliver view <path>`: loads `root` (and, transitively, its own
    /// `imports:`/`schemas:` — nothing here needs a prior `check`), then
    /// draws it. Default (`own: false`) scope is `root`'s own graph
    /// unioned with every model it transitively imports (its resolved
    /// `imports:` closure) — "show me what this actually contains" is
    /// the useful default for a file you haven't built up a session
    /// around; `own: true` narrows to `root`'s own graph alone. See
    /// `PHASE-8.md`'s scope table. Type/focus arguments are resolved
    /// against `root`'s own derived prefixes/namespace before
    /// extraction, the same resolution `check_model_file` implicitly
    /// relies on for `type:` references.
    pub fn view_model_file(
        &mut self,
        root: &Path,
        extra_schemas: &[PathBuf],
        own: bool,
        raw: view::RawSelection,
    ) -> Result<view::ViewGraph, DiagnosticDocument> {
        self.load_model_tree(&[root.to_path_buf()], extra_schemas)?;
        let root = files::canonical(root);
        let prepared = match &*self.files.model(&root)? {
            ModelFile::Yaml(source) => prepare_model(&mut self.files, source, parent(&root))?,
            ModelFile::Turtle { .. } => {
                return Err(single(
                    "a Turtle model has no `type:`/id prefixes to resolve `--type`/`--focus` \
                     against — view it with no selection, or convert it to YAML first",
                ));
            }
        };
        let selection = self.resolve_selection(&prepared, raw)?;

        let mut graphs = vec![
            self.model(&root)
                .expect("root was just loaded")
                .graph
                .clone(),
        ];
        if !own {
            for path in self.closure_order(std::slice::from_ref(&root)) {
                if path != root
                    && let Some(model) = self.model(&path)
                {
                    graphs.push(model.graph.clone());
                }
            }
        }
        Ok(self.extract_view(GraphView::union(graphs), &selection))
    }

    /// Compiles and ingests the change set's own graph, replacing it —
    /// `view`'s equivalent of `check_change_set`'s first half, minus
    /// running `check_model`: a view doesn't need SHACL conformance, just
    /// the current triples, and should reflect the session's latest edits
    /// whether or not `check` has been run since. Returns the graph
    /// written and the prepared source (derived prefixes/namespace), so
    /// callers can resolve `--type`/`--focus` against the same prefixes
    /// `check_change_set` would use.
    pub fn ingest_change_set(
        &mut self,
        source: &ModelSource,
        dir: &Path,
    ) -> Result<(NamedNode, ModelSource), DiagnosticDocument> {
        let imports: Vec<PathBuf> = source
            .imports
            .iter()
            .map(|entry| dir.join(entry_path(entry)))
            .collect();
        self.load_model_tree(&imports, &schema_paths_of(source, dir))?;
        let prepared = prepare_model(&mut self.files, source, dir)?;
        let turtle =
            model_compile::compile_to_turtle(&prepared).map_err(DiagnosticDocument::from_iter)?;
        let [graph, _retract_graph] = change_set_graphs();
        self.store.clear_graph(&graph).map_err(to_doc)?;
        self.ingest(&graph, &turtle)?;
        Ok((graph, prepared))
    }

    /// `view` for a REPL/MCP session's change set. Default (`own: false`,
    /// `model_labels` empty) draws the change set unioned with **every**
    /// loaded import — the useful default right after a plain `load
    /// model`, before you've added anything of your own yet. Naming
    /// `model_labels` narrows to just those imports *alongside* the
    /// change set, and implies `own` (you don't also need to pass it —
    /// naming any label already means "not everything"); `own` alone
    /// with no labels means the change set by itself. See
    /// `PHASE-8.md`'s scope table.
    pub fn view_change_set(
        &mut self,
        source: &ModelSource,
        dir: &Path,
        own: bool,
        model_labels: &[String],
        raw: view::RawSelection,
    ) -> Result<view::ViewGraph, DiagnosticDocument> {
        let (change_set_graph, prepared) = self.ingest_change_set(source, dir)?;
        let selection = self.resolve_selection(&prepared, raw)?;

        let mut graphs = vec![change_set_graph];
        if own || !model_labels.is_empty() {
            for label in model_labels {
                let entry = source
                    .imports
                    .iter()
                    .find(|entry| entry_label(entry) == label)
                    .ok_or_else(|| single(format!("no loaded import has label {label:?}")))?;
                let path = files::canonical(&dir.join(entry_path(entry)));
                let model = self.model(&path).ok_or_else(|| {
                    single(format!("import {label:?} was not found in the workspace"))
                })?;
                graphs.push(model.graph.clone());
            }
        } else {
            let import_paths: Vec<PathBuf> = source
                .imports
                .iter()
                .map(|entry| files::canonical(&dir.join(entry_path(entry))))
                .collect();
            for path in self.closure_order(&import_paths) {
                if let Some(model) = self.model(&path) {
                    graphs.push(model.graph.clone());
                }
            }
        }
        Ok(self.extract_view(GraphView::union(graphs), &selection))
    }

    /// Resolves raw `--type`/`--focus` text (bare, or `prefix:Name`/
    /// `label:id`) against `prepared`'s own derived prefixes/namespace
    /// into the full IRIs `model::view::extract` needs — the same
    /// resolution `model_compile.rs` does for Turtle emission, just
    /// producing plain IRI strings instead of prefixed Turtle text. An
    /// argument that doesn't resolve (an unknown prefix/label) is
    /// reported, not silently dropped — unlike a dangling relationship
    /// endpoint, a `--type`/`--focus` typo has no later check to catch it.
    fn resolve_selection(
        &self,
        prepared: &ModelSource,
        raw: view::RawSelection,
    ) -> Result<view::Selection, DiagnosticDocument> {
        let type_iris = raw
            .types
            .iter()
            .map(|type_name| {
                resolve_type_iri(prepared, type_name).ok_or_else(|| {
                    single(format!(
                        "unknown type {type_name:?} — no such prefix/schema is loaded"
                    ))
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let focus_iris = raw
            .focus
            .iter()
            .map(|id| {
                resolve_focus_iri(prepared, id)
                    .ok_or_else(|| single(format!("unknown import label in {id:?}")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(view::Selection {
            type_iris,
            focus_iris,
            depth: raw.depth,
            label_property: raw.label_property,
        })
    }

    /// Wraps `view::extract` with this workspace's store and every loaded
    /// schema's graph as the vocabulary view (for stereotype expansion) —
    /// the one thing `view_model_file`/`view_change_set` share once
    /// they've each built their own `data` view.
    fn extract_view(&self, data: GraphView, selection: &view::Selection) -> view::ViewGraph {
        let vocab = GraphView::union(self.schemas.iter().map(|s| s.graph.clone()));
        view::extract(&self.store.store, &data, &vocab, selection)
    }

    /// `gulliver convert schema`: the schema's Turtle, without ingesting or
    /// checking anything.
    pub fn convert_schema(&mut self, path: &Path) -> Result<String, DiagnosticDocument> {
        match &*self.files.schema(path)? {
            SchemaFile::Yaml(source) => schema_turtle(source),
            SchemaFile::Turtle { text, .. } => Ok(text.clone()),
        }
    }

    /// `gulliver convert model`: the model's Turtle, reading only the
    /// headers of what it names — nothing is ingested or checked.
    pub fn convert_model(&mut self, path: &Path) -> Result<String, DiagnosticDocument> {
        match &*self.files.model(path)? {
            ModelFile::Yaml(source) => {
                let prepared = prepare_model(&mut self.files, source, parent(path))?;
                model_compile::compile_to_turtle(&prepared).map_err(DiagnosticDocument::from_iter)
            }
            ModelFile::Turtle { text, .. } => Ok(text.clone()),
        }
    }

    /// Breadth-first over `imports:` from `roots`, parsing each model not
    /// already loaded — an already-loaded model's own imports were loaded
    /// with it.
    fn discover_models(
        &mut self,
        roots: &[PathBuf],
    ) -> Result<Vec<(PathBuf, std::sync::Arc<ModelFile>)>, DiagnosticDocument> {
        let mut discovered = Vec::new();
        let mut seen = HashSet::new();
        let mut frontier: VecDeque<PathBuf> = roots.iter().cloned().collect();
        while let Some(path) = frontier.pop_front() {
            let key = files::canonical(&path);
            if !seen.insert(key.clone()) || self.model(&key).is_some() {
                continue;
            }
            let file = self.files.model(&path)?;
            if let ModelFile::Yaml(source) = &*file {
                let dir = parent(&key);
                frontier.extend(
                    source
                        .imports
                        .iter()
                        .map(|entry| dir.join(entry_path(entry))),
                );
            }
            discovered.push((key, file));
        }
        Ok(discovered)
    }

    fn compile_model(
        &mut self,
        path: PathBuf,
        file: &ModelFile,
    ) -> Result<Compiled<ModelHeader>, DiagnosticDocument> {
        match file {
            ModelFile::Yaml(source) => {
                let dir = parent(&path).to_path_buf();
                let prepared = prepare_model(&mut self.files, source, &dir)?;
                let turtle = model_compile::compile_to_turtle(&prepared)
                    .map_err(DiagnosticDocument::from_iter)?;
                let graph = model_graph_iri(&prepared.id).map_err(to_doc)?;
                Ok(Compiled {
                    header: model_header(&prepared, &dir),
                    path,
                    graph,
                    turtle,
                })
            }
            ModelFile::Turtle { id, text } => Ok(Compiled {
                graph: model_graph_iri(id).map_err(to_doc)?,
                header: ModelHeader {
                    id: id.clone(),
                    namespace: String::new(),
                    import_prefixes: BTreeMap::new(),
                    import_paths: Vec::new(),
                    log: Vec::new(),
                    retract: Vec::new(),
                },
                path,
                turtle: text.clone(),
            }),
        }
    }

    fn model(&self, path: &Path) -> Option<&LoadedModel> {
        self.models.iter().find(|m| m.path == path)
    }

    /// A loaded model's check result, reused while no further schemas have
    /// been loaded since it was computed.
    fn check_loaded_model(&mut self, path: &Path) -> ModelResult {
        let schema_count = self.schemas.len();
        let index = self
            .models
            .iter()
            .position(|m| m.path == path)
            .expect("only loaded models are checked");
        if let Some((checked_against, result)) = &self.models[index].check
            && *checked_against == schema_count
        {
            return result.clone();
        }
        let model = &self.models[index];
        let retract_graph = model_retract_graph_iri(&model.header.id).map_err(to_doc)?;
        let result = self.run_model_check(&model.header, &model.graph, &retract_graph);
        self.models[index].check = Some((schema_count, result.clone()));
        result
    }

    /// Checks one model's data view — its own graph plus everything it
    /// transitively imports, minus its own retractions — against every
    /// loaded schema's shapes.
    fn run_model_check(
        &self,
        header: &ModelHeader,
        graph: &NamedNode,
        retract_graph: &NamedNode,
    ) -> ModelResult {
        let mut graphs = vec![graph.clone()];
        for path in self.closure_order(&header.import_paths) {
            if let Some(model) = self.model(&path) {
                graphs.push(model.graph.clone());
            }
        }
        let mut data = GraphView::union(graphs);
        self.store.clear_graph(retract_graph).map_err(to_doc)?;
        if !header.retract.is_empty() {
            change_set::resolve_retractions(
                &self.store.store,
                &data,
                retract_graph,
                &header.namespace,
                &header.import_prefixes,
                &header.retract,
            )?;
            data = data.with_retracted([retract_graph.clone()]);
        }
        let shapes = GraphView::union(self.schemas.iter().map(|s| s.graph.clone()));
        let result = checks::check_model(&self.store.store, &data, &shapes);
        if !result.diagnostics.is_empty() {
            return Err(result.diagnostics);
        }
        Ok((result.element_count, result.relationship_count))
    }

    /// Loaded models reachable from `roots` (inclusive) via `imports:`,
    /// breadth-first — cycle-safe, as `CLAUDE.md` requires of every
    /// traversal.
    fn closure_order(&self, roots: &[PathBuf]) -> Vec<PathBuf> {
        let mut order = Vec::new();
        let mut seen = HashSet::new();
        let mut frontier: VecDeque<PathBuf> = roots.iter().cloned().collect();
        while let Some(path) = frontier.pop_front() {
            if !seen.insert(path.clone()) {
                continue;
            }
            let Some(model) = self.model(&path) else {
                continue;
            };
            frontier.extend(model.header.import_paths.iter().cloned());
            order.push(path);
        }
        order
    }

    fn ingest(&self, graph: &NamedNode, turtle: &str) -> Result<(), DiagnosticDocument> {
        self.store.ingest_turtle(graph, turtle).map_err(to_doc)
    }
}

fn compile_schema(
    path: PathBuf,
    file: &SchemaFile,
) -> Result<Compiled<SchemaHeader>, DiagnosticDocument> {
    match file {
        SchemaFile::Yaml(source) => Ok(Compiled {
            turtle: schema_turtle(source)?,
            graph: schema_graph_iri(&source.id, &source.version).map_err(to_doc)?,
            header: SchemaHeader {
                id: source.id.clone(),
                version: source.version.clone(),
                imports: source.imports.clone(),
            },
            path,
        }),
        SchemaFile::Turtle { id, text } => Ok(Compiled {
            turtle: text.clone(),
            graph: schema_graph_iri(id, "").map_err(to_doc)?,
            header: SchemaHeader {
                id: id.clone(),
                version: String::new(),
                imports: Vec::new(),
            },
            path,
        }),
    }
}

fn schema_turtle(source: &SchemaSource) -> Result<String, DiagnosticDocument> {
    let mut source = source.clone();
    source.derive_prefixes();
    turtle::compile_to_turtle(&source).map_err(DiagnosticDocument::from_iter)
}

/// A copy of `source` with its derived fields (`prefixes`/`default`/
/// `import_prefixes`) filled in from the headers of what it names — the one
/// preparation step compiling, converting and change-set checking share.
fn prepare_model(
    files: &mut FileCache,
    source: &ModelSource,
    dir: &Path,
) -> Result<ModelSource, DiagnosticDocument> {
    let mut prepared = source.clone();
    let (prefixes, default) = derive_prefixes_from_schemas(files, dir, &source.schemas)?;
    prepared.prefixes = prefixes;
    prepared.default = default;
    prepared.import_prefixes =
        derive_import_labels(files, dir, &source.imports, &source.namespace)?;
    check_label_spaces_disjoint(&prepared.prefixes, &prepared.import_prefixes)?;
    Ok(prepared)
}

fn model_header(prepared: &ModelSource, dir: &Path) -> ModelHeader {
    ModelHeader {
        id: prepared.id.clone(),
        namespace: prepared.namespace.clone(),
        import_prefixes: prepared.import_prefixes.clone(),
        import_paths: prepared
            .imports
            .iter()
            .map(|entry| files::canonical(&dir.join(entry_path(entry))))
            .collect(),
        log: prepared.log.clone(),
        retract: prepared.retract.clone(),
    }
}

fn model_handle(
    header: &ModelHeader,
    (element_count, relationship_count): (usize, usize),
) -> Model {
    Model {
        id: header.id.clone(),
        log: header.log.clone(),
        retracted: header.retract.clone(),
        element_count,
        relationship_count,
    }
}

fn schema_paths_of(source: &ModelSource, dir: &Path) -> Vec<PathBuf> {
    source
        .schemas
        .iter()
        .map(|entry| dir.join(entry_path(entry)))
        .collect()
}

fn require_a_schema(schemas: &[LoadedSchema]) -> Result<(), DiagnosticDocument> {
    if schemas.is_empty() {
        return Err(single(
            "model check requires at least one schema — declared in the model's own \
             `schemas:` list, or passed via --schema",
        ));
    }
    Ok(())
}

fn parent(path: &Path) -> &Path {
    path.parent().unwrap_or(Path::new(""))
}

/// The path half of a `schemas:`/`imports:` entry — `"<label>:<path>"`
/// splits on the first colon; a bare entry with no colon (legal only for
/// `imports:` — see `ModelSource::imports`) is all path.
fn entry_path(raw: &str) -> &str {
    raw.split_once(':').map_or(raw, |(_label, path)| path)
}

/// The label half of a `schemas:`/`imports:` entry — `"<label>:<path>"`,
/// or the whole entry when it has no label (legal only for `imports:`).
fn entry_label(raw: &str) -> &str {
    raw.split_once(':').map_or(raw, |(label, _path)| label)
}

/// Resolves a `type:` reference (bare, or `prefix:Name`) to a full IRI
/// against `prepared`'s own derived `prefixes`/`default` — the plain-IRI
/// counterpart to `model_compile.rs`'s `resolved_reference`, which
/// produces prefixed Turtle text instead. `None` if the prefix (or the
/// implied default) isn't one of `prepared`'s loaded schemas.
fn resolve_type_iri(prepared: &ModelSource, type_name: &str) -> Option<String> {
    let (prefix, local) = match type_name.split_once(':') {
        Some((prefix, local)) => (prefix, local),
        None => (prepared.default.as_str(), type_name),
    };
    prepared
        .prefixes
        .get(prefix)
        .map(|namespace| format!("{namespace}{local}"))
}

/// Resolves an element/relationship id reference (bare, or `label:id`) to
/// a full IRI against `prepared`'s own `namespace`/`import_prefixes` —
/// the plain-IRI counterpart to `model_compile.rs`'s `resolved_endpoint`.
/// `None` if `label` isn't one of `prepared`'s labeled imports.
fn resolve_focus_iri(prepared: &ModelSource, id: &str) -> Option<String> {
    match id.split_once(':') {
        Some((label, local)) => prepared
            .import_prefixes
            .get(label)
            .map(|namespace| format!("{namespace}{local}")),
        None => Some(format!("{}{}", prepared.namespace, id)),
    }
}

/// One diagnostic per id claimed by more than one loaded file — caught
/// before anything is ingested, since both would otherwise land in the same
/// named graph and silently merge.
fn reject_duplicate_ids<'a>(
    ids: impl IntoIterator<Item = &'a str>,
    kind: &str,
) -> Result<(), DiagnosticDocument> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for id in ids {
        *counts.entry(id).or_default() += 1;
    }
    let diagnostics: DiagnosticDocument = counts
        .into_iter()
        .filter(|(_, count)| *count > 1)
        .map(|(id, count)| {
            Diagnostic::new(format!(
                "{kind} id {id:?} was loaded from {count} files — rename or remove the duplicate"
            ))
        })
        .collect();
    if diagnostics.is_empty() {
        Ok(())
    } else {
        Err(diagnostics)
    }
}

/// The graphs of every schema id reachable from `start` by following
/// `imports`, `start` included. `Err(id)` names the first import not
/// loaded. The seen-set makes an import cycle terminate — a mutual import
/// is coherent; only inheritance must stay acyclic (`CLAUDE.md`).
fn import_closure(start: &str, loaded: &[LoadedSchema]) -> Result<Vec<NamedNode>, String> {
    let mut closure = Vec::new();
    let mut seen = HashSet::new();
    let mut frontier = vec![start.to_string()];
    while let Some(id) = frontier.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(schema) = loaded.iter().find(|s| s.id == id) else {
            return Err(id);
        };
        closure.push(schema.graph.clone());
        frontier.extend(schema.imports.iter().cloned());
    }
    Ok(closure)
}

/// Inserts `(label, namespace)` into `map`, rejecting the same label
/// already mapped to a *different* namespace (the same pair twice is
/// harmless). Shared by schema labels and import labels — both are "this
/// file's own labels must be locally unique".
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

/// A model's `schemas:` labels and `imports:` labels are two separate label
/// spaces, but both become `@prefix` lines in the same compiled Turtle —
/// so the same label in both would silently redeclare one over the other.
fn check_label_spaces_disjoint(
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
/// entry is `"<default|label>:<path>"` — exactly one entry must say the
/// literal keyword `default`; every other entry supplies its own label,
/// chosen by this model rather than borrowed from the schema's own
/// `prefix:` header. The `default` entry is the one exception: it reuses
/// the schema's own `prefix:` internally, purely so `gulliver convert`
/// keeps emitting a readable CURIE like `arch:Capability`. Reads only each
/// schema's header, from the cache. Two entries choosing the same label for
/// two different schemas is rejected; zero entries is legitimate (a change
/// set that only composes an already-schema'd import needs no default).
fn derive_prefixes_from_schemas(
    files: &mut FileCache,
    dir: &Path,
    entries: &[String],
) -> Result<(BTreeMap<String, String>, String), DiagnosticDocument> {
    let mut prefixes = BTreeMap::new();
    let mut default = String::new();

    for entry in entries {
        let (label, path) = entry.split_once(':').ok_or_else(|| {
            single(format!(
                "schema entry {entry:?} must be `default:<path>` or `<label>:<path>`"
            ))
        })?;
        let file = files.schema(&dir.join(path))?;
        let SchemaFile::Yaml(source) = &*file else {
            return Err(single(format!(
                "schema entry {entry:?} names a Turtle schema, which has no header to derive a \
                 prefix from — supply it with --schema instead"
            )));
        };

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
    }

    if !entries.is_empty() && default.is_empty() {
        return Err(single(
            "`schemas:` must name exactly one `default` entry — a model needs an implicit \
             default for bare `type:` references",
        ));
    }
    Ok((prefixes, default))
}

/// Derives `label -> namespace` for every labeled `imports:` entry, and
/// checks every *unlabeled* one shares `own_namespace` — a bare
/// `source:`/`target:`/`retract:` id always resolves by concatenating this
/// model's own namespace (never a search), so an unlabeled import in a
/// different namespace would silently produce wrong IRIs. Two labeled
/// entries choosing the same label for different imports is rejected.
fn derive_import_labels(
    files: &mut FileCache,
    dir: &Path,
    entries: &[String],
    own_namespace: &str,
) -> Result<BTreeMap<String, String>, DiagnosticDocument> {
    let mut labels = BTreeMap::new();
    for entry in entries {
        let (label, path) = match entry.split_once(':') {
            Some((label, path)) => (Some(label), path),
            None => (None, entry.as_str()),
        };
        let file = files.model(&dir.join(path))?;
        let ModelFile::Yaml(source) = &*file else {
            return Err(single(format!(
                "import {entry:?} is a Turtle model, which has no namespace header to resolve \
                 ids against"
            )));
        };
        match label {
            Some(label) => insert_unique_label(&mut labels, label, &source.namespace)
                .map_err(|e| single(format!("import entry {entry:?}: {e}")))?,
            None if source.namespace != own_namespace => {
                return Err(single(format!(
                    "import {entry:?} has its own namespace {:?}, different from this model's \
                     own namespace {own_namespace:?} — an unlabeled import must share this \
                     model's namespace (a bare id always resolves against it directly); give \
                     this import its own label instead: \"<label>:{entry}\"",
                    source.namespace
                )));
            }
            None => {}
        }
    }
    Ok(labels)
}

/// Names the graph a schema's triples live in, e.g.
/// `gulliver:schema/archimate-lite/0.1`.
fn schema_graph_iri(id: &str, version: &str) -> Result<NamedNode, ModelError> {
    NamedNode::new(format!("gulliver:schema/{id}/{version}")).map_err(|source| {
        ModelError::InvalidGraphIri {
            id: id.to_string(),
            version: version.to_string(),
            source,
        }
    })
}

/// Names the graph a model's triples live in, e.g.
/// `gulliver:model/hospital-baseline`. Models have no `version`.
fn model_graph_iri(id: &str) -> Result<NamedNode, ModelError> {
    NamedNode::new(format!("gulliver:model/{id}")).map_err(|source| {
        ModelError::InvalidModelGraphIri {
            id: id.to_string(),
            source,
        }
    })
}

/// The in-memory change set's own graph and retraction graph — fixed,
/// rather than named by its id like an on-disk model's, so changing the id
/// between checks can never leave a stale graph behind, or share one with
/// a model loaded later under the same id.
fn change_set_graphs() -> [NamedNode; 2] {
    [
        NamedNode::new_unchecked("gulliver:session/change-set"),
        NamedNode::new_unchecked("gulliver:session/change-set/retract"),
    ]
}

/// The graph a model's *retraction* triples live in — kept separate from
/// its own graph so they stay ordinary positive assertions, excludable as
/// one unit via `GraphView::with_retracted` (see `change_set`).
fn model_retract_graph_iri(id: &str) -> Result<NamedNode, ModelError> {
    NamedNode::new(format!("gulliver:model/{id}/retract")).map_err(|source| {
        ModelError::InvalidModelGraphIri {
            id: id.to_string(),
            source,
        }
    })
}

fn to_doc(error: ModelError) -> DiagnosticDocument {
    single(error.to_string())
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}
