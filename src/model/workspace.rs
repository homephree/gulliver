//! A command's compiled state: one store holding a graph per *file* (a
//! *part* of an id), with an id presented as the union of its parts — the
//! id-based loading of `dev_log/PHASE-9.md`.
//!
//! Opening a workspace resolves the library path and reads every selected
//! file's header (`library::Index`) — that is how ids are learned. Loading
//! then walks only what a command needs: from a root id, the model ids it
//! imports (transitively), the schema ids those name, and the schema ids
//! those import — compiling and ingesting each part once. Resolving is by
//! id; files are never keys.
//!
//! A model id's **resolved view** is its own parts plus the resolved views of
//! the ids it imports, minus whatever it retracts — so a retraction changes
//! the id that declares it, for everyone who imports that id. An id with
//! nothing to retract needs no copy (its view is just a list of graphs); one
//! that retracts gets a materialised graph.

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use crate::model::checks::{self, GraphView, SchemaCheck};
use crate::model::entry::{Entry, parse_entry};
use crate::model::files::{FileCache, Kind, ModelFile, SchemaFile};
use crate::model::library::{Index, Library, LibraryRequest, Skipped};
use crate::model::{
    ArchitectureStore, Model, ModelError, Schema, change_set, model_compile, turtle, view,
};
use oxigraph::model::{NamedNode, NamedOrBlankNode, Quad, Term};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The base every derived namespace hangs off — one constant, so it can
/// later become a project setting. An absolute IRI ending in `#`, so label
/// resolution stays pure concatenation.
mod canonical;
mod explain;
mod merge;
mod query;
mod schema_fold;
mod shapes;
mod viewpoint;
pub(crate) use canonical::fnv1a_bytes as content_hash;
pub use explain::{Explanation, RetractionReport};
pub use query::{Cell, QueryAnswer, QueryOutcome, QueryRequest};
pub use viewpoint::{ApplicableViewpoint, ViewpointSummary};

pub const DERIVED_NAMESPACE_BASE: &str = "https://humphries.tech";

/// The reserved label of the `schemas:` entry a model's bare `type:` resolves against.
const DEFAULT_LABEL: &str = "default";

pub struct Workspace {
    store: ArchitectureStore,
    files: FileCache,
    library: Library,
    index: Index,
    /// Library files that would not parse, left out of the index.
    skipped: Vec<Skipped>,
    /// Loaded ids, in the order they were discovered.
    schemas: Vec<LoadedId>,
    models: Vec<LoadedId>,
    /// Each model id's resolved view (see the module doc), once computed.
    resolved: HashMap<String, Vec<NamedNode>>,
    /// Each schema id's fold (`schema_fold.rs`), built when it is loaded.
    schema_resolved: HashMap<String, schema_fold::ResolvedSchema>,
    /// The merged shapes of each list of named schemas asked for (the list is the key).
    shapes: HashMap<Vec<String>, NamedNode>,
}

/// An id with its merged header and the graph each part was ingested into.
struct LoadedId {
    header: Header,
    parts: Vec<LoadedPart>,
}

struct LoadedPart {
    path: PathBuf,
    graph: NamedNode,
}

/// What every part of an id says, merged: they *agree* on the namespace and
/// *union* on the lists.
#[derive(Clone)]
struct Header {
    kind: Kind,
    id: String,
    /// Stated by some part, else derived from kind and id.
    namespace: String,
    /// A model's `schemas:`.
    schemas: Vec<Entry>,
    /// A model's `imports:` (of models), or a schema's (of schemas).
    imports: Vec<Entry>,
    retract: Vec<String>,
    log: Vec<String>,
}

/// How an id's own references resolve: the labels its files may write.
struct Scope {
    namespace: String,
    /// `label -> namespace` for vocabulary (`type:` references).
    prefixes: BTreeMap<String, String>,
    default: String,
    /// `label -> namespace` for imported models' objects.
    import_prefixes: BTreeMap<String, String>,
}

impl Scope {
    fn names(&self) -> change_set::Names<'_> {
        change_set::Names {
            namespace: &self.namespace,
            import_prefixes: &self.import_prefixes,
            prefixes: &self.prefixes,
            default: &self.default,
        }
    }
}

/// The namespace an id gets when no part states one:
/// `https://humphries.tech/<kind>/<id>#`.
pub fn derived_namespace(base: &str, kind: Kind, id: &str) -> String {
    format!("{}/{}/{id}#", base.trim_end_matches('/'), kind.word())
}

impl Workspace {
    /// Resolves the library (from `flags`, the project file, or the
    /// environment) and reads every selected file's header. `root` is the file
    /// named on the command line, and what the command says it is — it is on the
    /// library, and a part of its id, whatever it's called.
    pub fn open(root: Option<(&Path, Kind)>, flags: &[String]) -> Result<Self, DiagnosticDocument> {
        Self::open_with(root, flags, &[])
    }

    /// `open`, with `also` entries added to the library whatever its source — a
    /// glob named on the command line adds to the project file, not replaces it.
    pub fn open_with(
        root: Option<(&Path, Kind)>,
        flags: &[String],
        also: &[String],
    ) -> Result<Self, DiagnosticDocument> {
        let cwd = std::env::current_dir()
            .map_err(|e| single(format!("can't read the working directory: {e}")))?;
        Self::open_in(&cwd, root, flags, also)
    }

    /// `open_with`, relative to `cwd` rather than the process's working directory (a standing workspace
    /// fixes it when it opens).
    pub fn open_in(
        cwd: &Path,
        root: Option<(&Path, Kind)>,
        flags: &[String],
        also: &[String],
    ) -> Result<Self, DiagnosticDocument> {
        let cwd = cwd.to_path_buf();
        let library = Library::resolve(
            &LibraryRequest {
                flags: flags.to_vec(),
                root_file: root.map(|(path, _)| path.to_path_buf()),
                also: also.to_vec(),
            },
            &cwd,
        )?;
        let mut files = FileCache::default();
        let (mut index, skipped) = Index::build_tolerant(&mut files, &library)?;
        if let Some((path, kind)) = root {
            index.include(&mut files, path, kind)?;
        }
        Ok(Self {
            store: ArchitectureStore::new_in_memory()?,
            files,
            library,
            index,
            skipped,
            schemas: Vec::new(),
            models: Vec::new(),
            resolved: HashMap::new(),
            schema_resolved: HashMap::new(),
            shapes: HashMap::new(),
        })
    }

    /// Library files that could not be read and were left out of this workspace.
    pub fn skipped(&self) -> &[Skipped] {
        &self.skipped
    }

    /// Fails, with the original reasons, if any library file had to be skipped: what a command that verifies calls, so
    /// that "it checks" means the whole library is readable.
    pub fn require_complete(&self) -> Result<(), DiagnosticDocument> {
        let mut problems = DiagnosticDocument::default();
        for skipped in &self.skipped {
            problems.extend(skipped.diagnostics.diagnostics.iter().cloned());
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems)
        }
    }

    /// The retractions in force, for every model id the library has and every schema id that retracts something:
    /// what each entry matched and which files asserted what it removed.
    pub fn retractions(&mut self) -> Result<Vec<RetractionReport>, DiagnosticDocument> {
        let ids = self.all_ids();
        for (kind, id) in &ids {
            if *kind == Kind::Model {
                self.load_models_from(id, &[])?;
            }
        }
        let mut retracting = Vec::new();
        for (kind, id) in &ids {
            if *kind != Kind::Schema {
                continue;
            }
            for path in self.part_paths(Kind::Schema, id) {
                if let SchemaFile::Yaml(source) = &*self.files.schema(&path)?
                    && !(source.retract.is_empty() && source.unset.is_empty())
                    && !retracting.contains(id)
                {
                    retracting.push(id.clone());
                }
            }
        }
        if !retracting.is_empty() {
            self.load_schemas_from(&retracting, "the retractions command")?;
        }
        self.retraction_reports()
    }

    /// Every file the library selects, in library order.
    pub fn library_files(&self) -> Vec<PathBuf> {
        self.library.files()
    }

    /// The schema and model ids that the given files are parts of.
    pub fn ids_declared_by(&self, paths: &[PathBuf]) -> Vec<(Kind, String)> {
        let wanted: HashSet<PathBuf> = paths
            .iter()
            .map(|p| crate::model::files::canonical(p))
            .collect();
        let mut ids: Vec<(Kind, String)> = self
            .index
            .ids()
            .filter(|(kind, _, parts)| {
                *kind != Kind::Viewpoint
                    && parts
                        .iter()
                        .any(|part| wanted.contains(&crate::model::files::canonical(&part.path)))
            })
            .map(|(kind, id, _)| (kind, id.to_string()))
            .collect();
        ids.sort_by(|a, b| (a.0.word(), &a.1).cmp(&(b.0.word(), &b.1)));
        ids
    }

    /// The id the file at `path` declares, as `kind`.
    pub fn id_of(&mut self, path: &Path, kind: Kind) -> Result<String, DiagnosticDocument> {
        Ok(match kind {
            Kind::Schema => match &*self.files.schema(path)? {
                SchemaFile::Yaml(source) => source.id.clone(),
                SchemaFile::Turtle { id, .. } => id.clone(),
            },
            Kind::Model => match &*self.files.model(path)? {
                ModelFile::Yaml(source) => source.id.clone(),
                ModelFile::Turtle { id, .. } => id.clone(),
            },
            Kind::Viewpoint => self.files.viewpoint(path)?.id.clone(),
        })
    }

    /// `gulliver schema <path>`: loads the schema `path` is a part of and the
    /// schemas it imports, checks them all, and reports on the one asked for.
    pub fn check_schema_file(&mut self, path: &Path) -> Result<Schema, DiagnosticDocument> {
        let root = self.id_of(path, Kind::Schema)?;
        self.check_schema_id(&root)
    }

    /// The same, naming the schema by id — every part of it, wherever the
    /// library finds them.
    pub fn check_schema_id(&mut self, root: &str) -> Result<Schema, DiagnosticDocument> {
        let root = root.to_string();
        self.load_schemas_from(std::slice::from_ref(&root), "the command line")?;
        let scope = self.schema_scope(std::slice::from_ref(&root));
        let mut checked = self.check_schemas(&scope)?;
        let position = checked
            .iter()
            .position(|schema| schema.id == root)
            .expect("the root schema was loaded");
        Ok(checked.swap_remove(position))
    }

    /// `gulliver model <path>`: loads the model `path` is a part of, the
    /// models it imports (transitively) and every schema they name or import,
    /// plus `extra_schemas` (ids), then checks the lot.
    pub fn check_model_file(
        &mut self,
        path: &Path,
        extra_schemas: &[String],
    ) -> Result<(Model, Vec<Schema>), DiagnosticDocument> {
        let root = self.id_of(path, Kind::Model)?;
        self.check_model_id(&root, extra_schemas)
    }

    /// The same, naming the model by id.
    pub fn check_model_id(
        &mut self,
        root: &str,
        extra_schemas: &[String],
    ) -> Result<(Model, Vec<Schema>), DiagnosticDocument> {
        let root = root.to_string();
        self.load_models_from(&root, extra_schemas)?;
        if self.model_schema_ids(&root, extra_schemas).is_empty() {
            return Err(single(
                "model check requires at least one schema — named in the model's own \
                 `schemas:` list, or passed as `--schema <id>`",
            ));
        }
        let scope = self.model_schema_ids(&root, extra_schemas);
        let schemas = self.check_schemas(&scope)?;

        let mut diagnostics = DiagnosticDocument::default();
        let mut root_counts = None;
        for id in self.model_closure(&root) {
            match self.check_model(&id, extra_schemas) {
                Ok(counts) if id == root => root_counts = Some(counts),
                Ok(_) => {}
                Err(found) => diagnostics.extend(found.diagnostics),
            }
        }
        if !diagnostics.is_empty() {
            return Err(self.name_files(diagnostics));
        }
        let header = &self.loaded(Kind::Model, &root).header;
        let (element_count, relationship_count) =
            root_counts.expect("the root is first in its own closure");
        Ok((
            Model {
                id: header.id.clone(),
                log: header.log.clone(),
                retracted: header.retract.clone(),
                element_count,
                relationship_count,
            },
            schemas,
        ))
    }

    /// `gulliver view <path>`: loads what `path` names — nothing here needs a
    /// prior `check` — then draws it. By default the scope is the model's
    /// resolved view (its parts, what it imports, minus what it retracts);
    /// `own` narrows it to its own parts alone. Type/focus arguments resolve
    /// against the model's own labels, the same resolution `check` relies on.
    pub fn view_model_file(
        &mut self,
        path: &Path,
        extra_schemas: &[String],
        own: bool,
        raw: view::RawSelection,
    ) -> Result<view::ViewGraph, DiagnosticDocument> {
        let root = self.id_of(path, Kind::Model)?;
        self.view_model_id(&root, extra_schemas, own, raw, None)
    }

    /// The same, naming the model by id.
    pub fn view_model_id(
        &mut self,
        root: &str,
        extra_schemas: &[String],
        own: bool,
        raw: view::RawSelection,
        viewpoint: Option<&str>,
    ) -> Result<view::ViewGraph, DiagnosticDocument> {
        let root = root.to_string();
        self.load_models_from(&root, extra_schemas)?;
        let header = self.loaded(Kind::Model, &root).header.clone();
        if self.loaded(Kind::Model, &root).parts.iter().all(|part| {
            matches!(
                self.files.cached_model(&part.path).as_deref(),
                Some(ModelFile::Turtle { .. })
            )
        }) {
            return Err(single(
                "a Turtle model has no `type:`/id prefixes to resolve `--type`/`--focus` \
                 against — view it with no selection, or convert it to YAML first",
            ));
        }
        let scope = self.scope(&header);
        let mut selection = resolve_selection(&scope, raw)?;
        if let Some(id) = viewpoint {
            let filter = self.viewpoint_filter_for_model(id, &root, extra_schemas, own)?;
            if selection.label_property.is_none() {
                selection.label_property = filter.label_property.clone();
            }
            selection.viewpoint = Some(filter);
        }
        let graphs = if own {
            self.part_graphs(Kind::Model, &root)
        } else {
            self.resolved_graphs(&root)?
        };
        let schema_ids = self.model_schema_roots(&root, extra_schemas);
        Ok(self.extract_view(GraphView::union(graphs), &schema_ids, &selection))
    }

    /// Every file loaded so far — what `view --live` watches, so editing an
    /// import or a schema regenerates the view too.
    pub fn loaded_paths(&self) -> Vec<PathBuf> {
        self.models
            .iter()
            .chain(&self.schemas)
            .flat_map(|id| id.parts.iter().map(|part| part.path.clone()))
            .collect()
    }

    /// `gulliver view` of a **schema** (by id; `--viewpoint` keeps the classes and
    /// relationship types that viewpoint selects): its classes as nodes, `extends`
    /// as edges from a class to each parent, and every relationship type as an
    /// edge from each permitted source class to each permitted target class.
    /// By default the id's own parts and the schemas it imports; `own` narrows
    /// it to its own parts. `--type`/`--focus` name classes (bare, or
    /// `label:Name` through an import), and `--type` keeps a class and its
    /// descendants.
    pub fn view_schema_id(
        &mut self,
        root: &str,
        own: bool,
        raw: view::RawSelection,
        viewpoint: Option<&str>,
    ) -> Result<view::ViewGraph, DiagnosticDocument> {
        let root = root.to_string();
        self.load_schemas_from(std::slice::from_ref(&root), "the command line")?;
        let header = self.loaded(Kind::Schema, &root).header.clone();
        let scope = self.scope(&header);
        // Classes are what `--type` and `--focus` both name here.
        let resolve = |name: &String| {
            resolve_type_iri(&scope, name).ok_or_else(|| {
                single(format!(
                    "unknown class {name:?} — no such label is imported"
                ))
            })
        };
        let mut selection = view::Selection {
            type_iris: raw.types.iter().map(resolve).collect::<Result<_, _>>()?,
            focus_iris: raw.focus.iter().map(resolve).collect::<Result<_, _>>()?,
            depth: raw.depth,
            label_property: None,
            detail_properties: Vec::new(),
            all_properties: false,
            only: raw.only.clone(),
            viewpoint: None,
        };
        if let Some(id) = viewpoint {
            let filter = self.viewpoint_filter(id)?.0;
            if filter.select.is_some() || !filter.tests.is_empty() || filter.around > 0 {
                // They are about elements, and a schema has none: say so, and show what it is written against.
                crate::diagnostic::warn(format!(
                    "viewpoint {id:?}: its `where:`, `select:` and `around:` apply to a model, and are not \
                     applied to a schema"
                ));
            }
            selection.viewpoint = Some(filter);
        }
        let graphs = vec![self.schema_graph(&root, own)];
        Ok(view::extract_schema(
            &self.store.store,
            &GraphView::union(graphs),
            &selection,
        ))
    }

    /// The files that are parts of `id` on the library, in path order.
    pub fn part_paths(&self, kind: Kind, id: &str) -> Vec<PathBuf> {
        self.index
            .parts(kind, id)
            .iter()
            .map(|part| part.path.clone())
            .collect()
    }

    /// The kinds an id exists as on the library (`@x` may be both a schema
    /// and a model).
    pub fn kinds_of(&self, id: &str) -> Vec<Kind> {
        [Kind::Schema, Kind::Model, Kind::Viewpoint]
            .into_iter()
            .filter(|kind| !self.index.parts(*kind, id).is_empty())
            .collect()
    }

    /// Every id on the library path whose name `matches`, schemas and models and viewpoints alike.
    pub fn ids_matching(&self, matches: &dyn Fn(&str) -> bool) -> Vec<(Kind, String)> {
        self.index
            .ids()
            .filter(|(_, id, _)| matches(id))
            .map(|(kind, id, _)| (kind, id.to_string()))
            .collect()
    }

    /// Every id any file selected by the library entry `expression` declares.
    pub fn ids_selected_by(&self, expression: &str) -> Vec<(Kind, String)> {
        let Some(entry) = self
            .library
            .entries
            .iter()
            .find(|entry| entry.expression == expression)
        else {
            return Vec::new();
        };
        let selected: HashSet<PathBuf> = entry
            .files
            .iter()
            .map(|file| crate::model::files::canonical(file))
            .collect();
        self.index
            .ids()
            .filter(|(_, _, parts)| {
                parts
                    .iter()
                    .any(|part| selected.contains(&crate::model::files::canonical(&part.path)))
            })
            .map(|(kind, id, _)| (kind, id.to_string()))
            .collect()
    }

    /// `gulliver convert` of a whole id: each part's Turtle in turn, headed by
    /// the file it came from.
    pub fn convert_id(&mut self, kind: Kind, id: &str) -> Result<String, DiagnosticDocument> {
        self.require_known(kind, id, "the command line")?;
        let header = self.header(kind, id)?;
        let scope = self.scope(&header);
        let paths: Vec<PathBuf> = self
            .index
            .parts(kind, id)
            .iter()
            .map(|part| part.path.clone())
            .collect();
        let mut out = String::new();
        for path in paths {
            out.push_str(&format!("# part: {}\n", path.display()));
            out.push_str(&self.compile_part(&header, &scope, &path)?);
            out.push('\n');
        }
        Ok(out)
    }

    /// `gulliver convert schema`: the file's Turtle, without ingesting or
    /// checking anything. Only the namespaces of what it names are needed.
    pub fn convert_schema(&mut self, path: &Path) -> Result<String, DiagnosticDocument> {
        let id = self.id_of(path, Kind::Schema)?;
        let header = self.header(Kind::Schema, &id)?;
        let scope = self.scope(&header);
        self.compile_part(&header, &scope, path)
    }

    /// `gulliver convert model`: the file's Turtle, without ingesting or
    /// checking anything.
    pub fn convert_model(&mut self, path: &Path) -> Result<String, DiagnosticDocument> {
        let id = self.id_of(path, Kind::Model)?;
        let header = self.header(Kind::Model, &id)?;
        let scope = self.scope(&header);
        self.compile_part(&header, &scope, path)
    }

    // -----------------------------------------------------------------
    // Headers and scopes
    // -----------------------------------------------------------------

    /// The namespace of an id: stated by a part, else derived.
    fn namespace_of(&self, kind: Kind, id: &str) -> String {
        self.index
            .parts(kind, id)
            .iter()
            .find_map(|part| part.namespace.clone())
            .unwrap_or_else(|| {
                derived_namespace(
                    self.library
                        .namespace_base
                        .as_deref()
                        .unwrap_or(DERIVED_NAMESPACE_BASE),
                    kind,
                    id,
                )
            })
    }

    /// Merges the headers of every part of `id`.
    fn header(&mut self, kind: Kind, id: &str) -> Result<Header, DiagnosticDocument> {
        let paths: Vec<PathBuf> = self
            .index
            .parts(kind, id)
            .iter()
            .map(|part| part.path.clone())
            .collect();
        let mut schemas: Vec<(PathBuf, Entry)> = Vec::new();
        let mut imports: Vec<(PathBuf, Entry)> = Vec::new();
        let mut retract = Vec::new();
        let mut log = Vec::new();
        for path in &paths {
            let (schema_entries, import_entries): (Vec<String>, Vec<String>) = match kind {
                Kind::Schema => match &*self.files.schema(path)? {
                    SchemaFile::Yaml(source) => (Vec::new(), source.imports.clone()),
                    SchemaFile::Turtle { .. } => (Vec::new(), Vec::new()),
                },
                Kind::Model => match &*self.files.model(path)? {
                    ModelFile::Yaml(source) => {
                        for entry in &source.retract {
                            if !retract.contains(entry) {
                                retract.push(entry.clone());
                            }
                        }
                        log.extend(source.log.iter().cloned());
                        (source.schemas.clone(), source.imports.clone())
                    }
                    ModelFile::Turtle { .. } => (Vec::new(), Vec::new()),
                },
                Kind::Viewpoint => {
                    return Err(single(
                        "a viewpoint has no imports to merge — it is not loaded as a graph",
                    ));
                }
            };
            for (raw, into) in [
                (&schema_entries, &mut schemas),
                (&import_entries, &mut imports),
            ] {
                for text in raw {
                    let entry = parse_entry(text).map_err(|e| {
                        single(format!("{} {id:?} ({}): {e}", kind.word(), path.display()))
                    })?;
                    into.push((path.clone(), entry));
                }
            }
        }
        let schemas = merge_entries(kind, id, "schemas", schemas)?;
        let imports = merge_entries(kind, id, "imports", imports)?;
        check_labels(kind, id, &schemas, &imports)?;
        Ok(Header {
            kind,
            id: id.to_string(),
            namespace: self.namespace_of(kind, id),
            schemas,
            imports,
            retract,
            log,
        })
    }

    /// How `header`'s files resolve what they write. The schema a model
    /// calls `default` is *also* reachable under its own id (when that label
    /// is free), purely so compiled Turtle stays readable — `arch:Node`, not
    /// `default:Node`.
    fn scope(&self, header: &Header) -> Scope {
        let mut prefixes = BTreeMap::new();
        let mut import_prefixes = BTreeMap::new();
        let default = match header.kind {
            Kind::Schema => {
                prefixes.insert(header.id.clone(), header.namespace.clone());
                for entry in &header.imports {
                    prefixes.insert(
                        entry.label.clone(),
                        self.namespace_of(Kind::Schema, &entry.id),
                    );
                }
                header.id.clone()
            }
            Kind::Model => {
                for entry in &header.schemas {
                    prefixes.insert(
                        entry.label.clone(),
                        self.namespace_of(Kind::Schema, &entry.id),
                    );
                }
                for entry in &header.imports {
                    import_prefixes.insert(
                        entry.label.clone(),
                        self.namespace_of(Kind::Model, &entry.id),
                    );
                }
                match header
                    .schemas
                    .iter()
                    .find(|entry| entry.label == DEFAULT_LABEL)
                {
                    Some(entry) => {
                        let taken = header
                            .schemas
                            .iter()
                            .chain(&header.imports)
                            .any(|other| other.label == entry.id);
                        let key = if taken {
                            DEFAULT_LABEL
                        } else {
                            entry.id.as_str()
                        };
                        prefixes
                            .insert(key.to_string(), self.namespace_of(Kind::Schema, &entry.id));
                        key.to_string()
                    }
                    None => String::new(),
                }
            }
            Kind::Viewpoint => unreachable!("a viewpoint has no scope of its own"),
        };
        Scope {
            namespace: header.namespace.clone(),
            prefixes,
            default,
            import_prefixes,
        }
    }

    // -----------------------------------------------------------------
    // Loading
    // -----------------------------------------------------------------

    /// Loads `root` and every model it imports (breadth-first, cycle-safe),
    /// then the schemas those name plus `extra_schemas`.
    fn load_models_from(
        &mut self,
        root: &str,
        extra_schemas: &[String],
    ) -> Result<(), DiagnosticDocument> {
        let mut headers: Vec<Header> = Vec::new();
        let mut seen = HashSet::new();
        let mut frontier: VecDeque<(String, String)> =
            VecDeque::from([(root.to_string(), "the command line".to_string())]);
        while let Some((id, from)) = frontier.pop_front() {
            if !seen.insert(id.clone()) {
                continue;
            }
            self.require_known(Kind::Model, &id, &from)?;
            let header = self.header(Kind::Model, &id)?;
            for entry in &header.imports {
                frontier.push_back((entry.id.clone(), format!("model {id:?}")));
            }
            headers.push(header);
        }
        let mut schema_roots: Vec<(String, String)> = Vec::new();
        for header in &headers {
            for entry in &header.schemas {
                schema_roots.push((entry.id.clone(), format!("model {:?}", header.id)));
            }
        }
        for id in extra_schemas {
            schema_roots.push((id.clone(), "`--schema`".to_string()));
        }
        let schema_headers = self.discover_schemas(&schema_roots)?;
        self.ingest_all(schema_headers, headers)
    }

    /// Loads each of `roots` and the schemas they import.
    fn load_schemas_from(
        &mut self,
        roots: &[String],
        from: &str,
    ) -> Result<(), DiagnosticDocument> {
        let roots: Vec<(String, String)> = roots
            .iter()
            .map(|id| (id.clone(), from.to_string()))
            .collect();
        let schema_headers = self.discover_schemas(&roots)?;
        self.ingest_all(schema_headers, Vec::new())
    }

    fn discover_schemas(
        &mut self,
        roots: &[(String, String)],
    ) -> Result<Vec<Header>, DiagnosticDocument> {
        let mut headers = Vec::new();
        let mut seen = HashSet::new();
        let mut frontier: VecDeque<(String, String)> = roots.iter().cloned().collect();
        while let Some((id, from)) = frontier.pop_front() {
            if !seen.insert(id.clone()) {
                continue;
            }
            self.require_known(Kind::Schema, &id, &from)?;
            let header = self.header(Kind::Schema, &id)?;
            for entry in &header.imports {
                frontier.push_back((entry.id.clone(), format!("schema {id:?}")));
            }
            headers.push(header);
        }
        Ok(headers)
    }

    /// An id something refers to must be on the library path.
    fn require_known(&self, kind: Kind, id: &str, from: &str) -> Result<(), DiagnosticDocument> {
        if self.index.parts(kind, id).is_empty() {
            return Err(single(format!(
                "{from} names {} @{id}, which no file on the library path declares \
                 (see `gulliver list`; add where it lives with `--library <file, \
                 directory or glob>`, a gulliver.yaml, or GULLIVER_LIBRARY — a file's own \
                 directory is not searched)",
                kind.word()
            )));
        }
        Ok(())
    }

    /// Compiles and ingests every part of every header, schemas first.
    fn ingest_all(
        &mut self,
        schemas: Vec<Header>,
        models: Vec<Header>,
    ) -> Result<(), DiagnosticDocument> {
        for header in schemas.into_iter().chain(models) {
            let kind = header.kind;
            if self.is_loaded(kind, &header.id) {
                continue;
            }
            let scope = self.scope(&header);
            let paths: Vec<PathBuf> = self
                .index
                .parts(kind, &header.id)
                .iter()
                .map(|part| part.path.clone())
                .collect();
            let mut parts = Vec::new();
            for (n, path) in paths.into_iter().enumerate() {
                let turtle = self.compile_part(&header, &scope, &path)?;
                let graph = part_graph_iri(kind, &header.id, n).map_err(to_doc)?;
                self.store.ingest_turtle(&graph, &turtle).map_err(to_doc)?;
                parts.push(LoadedPart { path, graph });
            }
            let loaded = LoadedId { header, parts };
            match kind {
                Kind::Schema => self.schemas.push(loaded),
                Kind::Model => self.models.push(loaded),
                Kind::Viewpoint => unreachable!("viewpoints are never ingested"),
            }
        }
        self.resolve_loaded_schemas()
            .map_err(|doc| self.name_files(doc))
    }

    /// One part's Turtle: a YAML/JSON file compiled against its id's scope;
    /// a Turtle file as it is.
    fn compile_part(
        &mut self,
        header: &Header,
        scope: &Scope,
        path: &Path,
    ) -> Result<String, DiagnosticDocument> {
        match header.kind {
            Kind::Schema => match &*self.files.schema(path)? {
                SchemaFile::Yaml(source) => {
                    let mut prepared = (**source).clone();
                    prepared.namespace = scope.namespace.clone();
                    prepared.prefixes = scope.prefixes.clone();
                    prepared.default = scope.default.clone();
                    turtle::compile_to_turtle(&prepared).map_err(DiagnosticDocument::from_iter)
                }
                SchemaFile::Turtle { text, .. } => Ok(text.clone()),
            },
            Kind::Model => match &*self.files.model(path)? {
                ModelFile::Yaml(source) => {
                    let mut prepared = (**source).clone();
                    prepared.namespace = scope.namespace.clone();
                    prepared.prefixes = scope.prefixes.clone();
                    prepared.default = scope.default.clone();
                    prepared.import_prefixes = scope.import_prefixes.clone();
                    model_compile::compile_to_turtle(&prepared)
                        .map_err(DiagnosticDocument::from_iter)
                }
                ModelFile::Turtle { text, .. } => Ok(text.clone()),
            },
            Kind::Viewpoint => Err(single("a viewpoint has no Turtle form")),
        }
    }

    // -----------------------------------------------------------------
    // Views and checks
    // -----------------------------------------------------------------

    /// Graph IRI → the path of the file whose triples it holds.
    fn graph_files(&self) -> HashMap<String, String> {
        self.schemas
            .iter()
            .chain(&self.models)
            .flat_map(|loaded| &loaded.parts)
            .map(|part| {
                (
                    part.graph.as_str().to_string(),
                    part.path.display().to_string(),
                )
            })
            .collect()
    }

    /// Replaces graph IRIs in diagnostics with the files they stand for.
    fn name_files(&self, mut doc: DiagnosticDocument) -> DiagnosticDocument {
        let files = self.graph_files();
        for diagnostic in &mut doc.diagnostics {
            for (graph, path) in &files {
                if diagnostic.message.contains(graph.as_str()) {
                    diagnostic.message = diagnostic.message.replace(graph.as_str(), path);
                }
            }
        }
        doc
    }

    fn is_loaded(&self, kind: Kind, id: &str) -> bool {
        let list = match kind {
            Kind::Schema => &self.schemas,
            Kind::Model => &self.models,
            Kind::Viewpoint => return false,
        };
        list.iter().any(|loaded| loaded.header.id == id)
    }

    fn loaded(&self, kind: Kind, id: &str) -> &LoadedId {
        let list = match kind {
            Kind::Schema => &self.schemas,
            Kind::Model => &self.models,
            Kind::Viewpoint => unreachable!("viewpoints are never loaded"),
        };
        list.iter()
            .find(|loaded| loaded.header.id == id)
            .expect("only loaded ids are looked up")
    }

    /// Schema `id`'s resolved graph (`schema_fold.rs`): with what it imports, or (`own`) its own parts alone.
    fn schema_graph(&self, id: &str, own: bool) -> NamedNode {
        let resolved = self
            .schema_resolved
            .get(id)
            .expect("a loaded schema is folded when it is loaded");
        if own {
            resolved.own.clone()
        } else {
            resolved.graph.clone()
        }
    }

    fn part_graphs(&self, kind: Kind, id: &str) -> Vec<NamedNode> {
        self.loaded(kind, id)
            .parts
            .iter()
            .map(|part| part.graph.clone())
            .collect()
    }

    /// Checks the schemas in `ids` (each against its own import closure) and returns them in discovery
    /// order if all are clean. Others that happen to be loaded are not this command's business.
    fn check_schemas(&mut self, ids: &[String]) -> Result<Vec<Schema>, DiagnosticDocument> {
        let mut diagnostics = DiagnosticDocument::default();
        let mut results: Vec<(String, SchemaCheck)> = Vec::new();
        for loaded in self.schemas.iter().filter(|l| ids.contains(&l.header.id)) {
            let id = &loaded.header.id;
            let own = GraphView::single(self.schema_graph(id, true));
            let vocab = GraphView::single(self.schema_graph(id, false));
            let retracted = self.schema_retractions(std::slice::from_ref(id));
            let mut check = checks::check_schema_with(&self.store.store, &own, &vocab, &retracted);
            // What this id's retractions leave pointing at nothing in what it imports (a class of the import that
            // extends a retracted one, an end left with no class) is this id's problem too.
            let own_retracted = &self.schema_resolved[id].own_retracted;
            if !own_retracted.is_empty() {
                let whole =
                    checks::check_schema_with(&self.store.store, &vocab, &vocab, &retracted);
                for diagnostic in whole.diagnostics.diagnostics {
                    if own_retracted
                        .keys()
                        .any(|iri| mentions(&diagnostic.message, iri))
                        && !check.diagnostics.diagnostics.contains(&diagnostic)
                    {
                        check.diagnostics.push(diagnostic);
                    }
                }
            }
            // Reported in the order the parts declare them, as when the parts were read one by one.
            let declared = checks::subjects_of_type(
                &self.store.store,
                &GraphView::union(self.part_graphs(Kind::Schema, id)),
                checks::RDFS_CLASS,
            );
            let rank = |iri: &String| declared.iter().position(|d| d == iri).unwrap_or(usize::MAX);
            check.element_types.sort_by_key(rank);
            check.relationship_types.sort_by_key(rank);
            diagnostics.extend(check.diagnostics.diagnostics.iter().cloned());
            results.push((id.clone(), check));
        }
        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }
        Ok(results
            .into_iter()
            .map(|(id, check)| Schema {
                id,
                element_types: check.element_types,
                relationship_types: check.relationship_types,
            })
            .collect())
    }

    /// Schema ids reachable from `start` through `imports`, `start` included.
    fn schema_closure(&self, start: &str) -> Vec<String> {
        self.closure(Kind::Schema, start)
    }

    /// Model ids reachable from `start` through `imports`, `start` first.
    fn model_closure(&self, start: &str) -> Vec<String> {
        self.closure(Kind::Model, start)
    }

    /// Breadth-first, cycle-safe (`CLAUDE.md`: every traversal carries a
    /// visited set).
    fn closure(&self, kind: Kind, start: &str) -> Vec<String> {
        let mut order = Vec::new();
        let mut seen = HashSet::new();
        let mut frontier = VecDeque::from([start.to_string()]);
        while let Some(id) = frontier.pop_front() {
            if !seen.insert(id.clone()) {
                continue;
            }
            frontier.extend(
                self.loaded(kind, &id)
                    .header
                    .imports
                    .iter()
                    .map(|entry| entry.id.clone()),
            );
            order.push(id);
        }
        order
    }

    /// One model's resolved view, checked against the shapes of the schemas it needs (`extra` are
    /// `--schema` ids), and of no others, however many are loaded.
    fn check_model(
        &mut self,
        id: &str,
        extra: &[String],
    ) -> Result<(usize, usize), DiagnosticDocument> {
        let parts: Vec<NamedNode> = self
            .model_closure(id)
            .iter()
            .flat_map(|member| self.part_graphs(Kind::Model, member))
            .collect();
        let data = GraphView::union(self.resolved_graphs(id)?).with_parts(parts);
        let schema_ids = self.model_schema_roots(id, extra);
        let shapes = self.shapes_for(&schema_ids)?;
        let mut result = checks::check_model(&self.store.store, &data, &shapes);
        if !result.diagnostics.is_empty() {
            // Say so when what is missing was retracted by a schema (`dev_log/Retraction.md`, section 4).
            let retracted = self.schema_retractions(&schema_ids);
            for diagnostic in &mut result.diagnostics.diagnostics {
                let notes: Vec<String> = retracted
                    .iter()
                    .filter(|(iri, _)| mentions(&diagnostic.message, iri))
                    .map(|(iri, file)| format!("{file} retracts {iri}"))
                    .collect();
                if !notes.is_empty() {
                    diagnostic.message = format!("{} ({})", diagnostic.message, notes.join("; "));
                }
            }
            return Err(result.diagnostics);
        }
        Ok((result.element_count, result.relationship_count))
    }

    /// The graphs whose union is `id`'s resolved view:
    ///
    /// ```text
    /// view(i) = own(i) ∪ ⋃ view(j) over i's imports − retract(i)
    /// ```
    ///
    /// The union is always materialised into a graph of its own (one graph
    /// per id), because each id subtracts different things: a model importing
    /// both this id and one it retracted from must still see the retracted
    /// thing via the latter.
    /// A cycle contributes its members' own parts (a mutual import is
    /// coherent; this keeps it finite).
    fn resolved_graphs(&mut self, id: &str) -> Result<Vec<NamedNode>, DiagnosticDocument> {
        let mut visiting = HashSet::new();
        self.resolve(id, &mut visiting)
    }

    fn resolve(
        &mut self,
        id: &str,
        visiting: &mut HashSet<String>,
    ) -> Result<Vec<NamedNode>, DiagnosticDocument> {
        if let Some(done) = self.resolved.get(id) {
            return Ok(done.clone());
        }
        if !visiting.insert(id.to_string()) {
            return Ok(self.part_graphs(Kind::Model, id));
        }
        let header = self.loaded(Kind::Model, id).header.clone();
        // Library order, earliest first: what the id imports, then its own parts, so a later graph wins a slot clash.
        let mut graphs: Vec<NamedNode> = Vec::new();
        for entry in &header.imports {
            for graph in self.resolve(&entry.id, visiting)? {
                if !graphs.contains(&graph) {
                    graphs.push(graph);
                }
            }
        }
        for graph in self.part_graphs(Kind::Model, id) {
            if !graphs.contains(&graph) {
                graphs.push(graph);
            }
        }
        visiting.remove(id);
        // Always one graph per id (`dev_log/PHASE-13.md`): built once, with what the id retracts left out.
        let schema_ids = self.model_schema_roots(id, &[]);
        let shapes = self.shapes_for(&schema_ids)?;
        graphs = vec![self.materialise_view(&header, &graphs, &shapes)?];
        self.resolved.insert(id.to_string(), graphs.clone());
        Ok(graphs)
    }

    /// Each part's `retract:`, `unset:`, `unlink:` and `restore:` entries with where its graph sits in `graphs` (the id's library order).
    fn part_statements(&self, id: &str, graphs: &[NamedNode]) -> Vec<change_set::PartStatements> {
        self.loaded(Kind::Model, id)
            .parts
            .iter()
            .filter_map(|part| {
                let file = self.files.cached_model(&part.path);
                let Some(ModelFile::Yaml(source)) = file.as_deref() else {
                    return None;
                };
                let position = graphs.iter().position(|graph| *graph == part.graph)?;
                let retract = change_set::RetractEntry::of(source);
                (!retract.is_empty() || !source.restore.is_empty()).then(|| {
                    change_set::PartStatements {
                        position,
                        retract,
                        restore: source.restore.clone(),
                    }
                })
            })
            .collect()
    }

    /// What `header`'s parts retract and restore, resolved against `graphs` (`change_set::fold`).
    fn fold_retractions(
        &self,
        header: &Header,
        graphs: &[NamedNode],
    ) -> Result<change_set::Retractions, DiagnosticDocument> {
        let scope = self.scope(header);
        let own = self.part_graphs(Kind::Model, &header.id);
        change_set::fold(
            &self.store.store,
            graphs,
            graphs.iter().map(|graph| !own.contains(graph)).collect(),
            &scope.names(),
            &self.part_statements(&header.id, graphs),
        )
    }

    /// Copies `graphs` into one graph (the id's resolved graph), in library order: a part's
    /// retraction removes what earlier graphs say of an element, and what the same or a later part
    /// says of it stands (`dev_log/Retraction.md`).
    fn materialise_view(
        &self,
        header: &Header,
        graphs: &[NamedNode],
        shapes: &GraphView,
    ) -> Result<NamedNode, DiagnosticDocument> {
        let resolved = derived_graph_iri(&header.id, "resolved").map_err(to_doc)?;
        self.store.clear_graph(&resolved).map_err(to_doc)?;

        let retractions = self.fold_retractions(header, graphs)?;
        // A later graph's value replaces an earlier one in a single-valued slot.
        let mut removed: HashSet<(NamedOrBlankNode, NamedNode, Term)> = HashSet::new();
        for overwrite in self.slot_overwrites(shapes, graphs, &retractions) {
            for (_, value) in overwrite.replaced {
                removed.insert((
                    overwrite.subject.clone(),
                    overwrite.predicate.clone(),
                    value,
                ));
            }
        }
        for (index, graph) in graphs.iter().enumerate() {
            for quad in self
                .store
                .store
                .quads_for_pattern(None, None, None, Some(graph.into()))
                .filter_map(Result::ok)
            {
                if !retractions.survives(index, &quad.subject, &quad.predicate, &quad.object) {
                    continue;
                }
                let key = (quad.subject, quad.predicate, quad.object);
                if removed.contains(&key) {
                    continue;
                }
                self.store
                    .store
                    .insert(&Quad::new(key.0, key.1, key.2, resolved.clone()))
                    .map_err(|e| single(e.to_string()))?;
            }
        }
        Ok(resolved)
    }

    /// Wraps `view::extract` with the model's schemas as the vocabulary view (for stereotype expansion).
    fn extract_view(
        &self,
        data: GraphView,
        schema_ids: &[String],
        selection: &view::Selection,
    ) -> view::ViewGraph {
        let vocab = self.vocabulary_for(schema_ids);
        view::extract(&self.store.store, &data, &vocab, selection)
    }
}

/// Merges one list across the parts of an id: the same `(label, id)` twice is
/// harmless, but one label for two ids is an error naming both files — a
/// label stands for exactly one id.
fn merge_entries(
    kind: Kind,
    id: &str,
    field: &str,
    entries: Vec<(PathBuf, Entry)>,
) -> Result<Vec<Entry>, DiagnosticDocument> {
    let mut merged: Vec<(PathBuf, Entry)> = Vec::new();
    for (path, entry) in entries {
        match merged.iter().find(|(_, seen)| seen.label == entry.label) {
            Some((_, seen)) if seen.id == entry.id => {}
            Some((first_path, seen)) => {
                return Err(single(format!(
                    "{} {id:?}: the label {:?} in `{field}:` stands for @{} in {} and for @{} in \
                     {} — a label maps to exactly one id",
                    kind.word(),
                    entry.label,
                    seen.id,
                    first_path.display(),
                    entry.id,
                    path.display()
                )));
            }
            None => merged.push((path, entry)),
        }
    }
    Ok(merged.into_iter().map(|(_, entry)| entry).collect())
}

/// Label rules that need the whole merged header: `default` is the schema
/// label, and a model needs exactly one when it names schemas at all; a label
/// cannot be both a schema and a model import (they share one Turtle
/// `@prefix` space).
fn check_labels(
    kind: Kind,
    id: &str,
    schemas: &[Entry],
    imports: &[Entry],
) -> Result<(), DiagnosticDocument> {
    let word = kind.word();
    if imports.iter().any(|entry| entry.label == DEFAULT_LABEL) {
        return Err(single(format!(
            "{word} {id:?}: `default` is reserved for the `schemas:` entry that bare `type:` \
             references resolve against — an import needs another label"
        )));
    }
    if let Some(entry) = schemas
        .iter()
        .find(|entry| imports.iter().any(|import| import.label == entry.label))
    {
        return Err(single(format!(
            "{word} {id:?}: label {:?} is used by both a schema (`schemas:`) and an import \
             (`imports:`) — these share one Turtle `@prefix` space, so one must be renamed",
            entry.label
        )));
    }
    if kind == Kind::Schema && imports.iter().any(|entry| entry.label == id) {
        return Err(single(format!(
            "{word} {id:?}: an import is labelled {id:?}, which is this schema's own name — \
             pick another label"
        )));
    }
    if kind == Kind::Model
        && !schemas.is_empty()
        && !schemas.iter().any(|entry| entry.label == DEFAULT_LABEL)
    {
        return Err(single(format!(
            "{word} {id:?}: `schemas:` must have a `default:@<id>` entry — a model needs an \
             implicit default for bare `type:` references"
        )));
    }
    Ok(())
}

/// Resolves raw `--type`/`--focus` text (bare, or `prefix:Name`/`label:id`)
/// against `scope` into the full IRIs `view::extract` needs. An argument that
/// doesn't resolve is reported, not silently dropped — unlike a dangling
/// relationship endpoint, a `--type`/`--focus` typo has no later check.
fn resolve_selection(
    scope: &Scope,
    raw: view::RawSelection,
) -> Result<view::Selection, DiagnosticDocument> {
    let type_iris = raw
        .types
        .iter()
        .map(|type_name| {
            resolve_type_iri(scope, type_name).ok_or_else(|| {
                single(format!(
                    "unknown type {type_name:?} — no such label is among this model's `schemas:`"
                ))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let focus_iris = raw
        .focus
        .iter()
        .map(|id| {
            resolve_focus_iri(scope, id)
                .ok_or_else(|| single(format!("unknown import label in {id:?}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(view::Selection {
        type_iris,
        focus_iris,
        depth: raw.depth,
        label_property: raw.label_property,
        detail_properties: raw.detail_properties,
        all_properties: raw.all_properties,
        only: raw.only,
        viewpoint: None,
    })
}

/// A `type:` reference (bare, or `prefix:Name`) as a full IRI — the plain-IRI
/// counterpart to `model_compile.rs`'s `resolved_reference`.
fn resolve_type_iri(scope: &Scope, type_name: &str) -> Option<String> {
    let (prefix, local) = match type_name.split_once(':') {
        Some((prefix, local)) => (prefix, local),
        None => (scope.default.as_str(), type_name),
    };
    scope
        .prefixes
        .get(prefix)
        .map(|namespace| format!("{namespace}{local}"))
}

/// An id reference (bare, or `label:id`) as a full IRI — the counterpart to
/// `model_compile.rs`'s `resolved_endpoint`.
fn resolve_focus_iri(scope: &Scope, id: &str) -> Option<String> {
    match id.split_once(':') {
        Some((label, local)) => scope
            .import_prefixes
            .get(label)
            .map(|namespace| format!("{namespace}{local}")),
        None => Some(format!("{}{}", scope.namespace, id)),
    }
}

/// Names the graph one part's triples live in, e.g.
/// `gulliver:model/hospital/0`. One graph per file keeps provenance: every
/// quad says which part asserted it.
/// Whether `message` names `iri` as a whole (not as the start of a longer IRI).
fn mentions(message: &str, iri: &str) -> bool {
    message.match_indices(iri).any(|(at, _)| {
        !message[at + iri.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-')
    })
}

fn part_graph_iri(kind: Kind, id: &str, part: usize) -> Result<NamedNode, ModelError> {
    graph_iri(format!("gulliver:{}/{id}/{part}", kind.word()), id)
}

/// A graph derived from a model id (`retract`, `resolved`) rather than read
/// from a file.
fn derived_graph_iri(id: &str, what: &str) -> Result<NamedNode, ModelError> {
    graph_iri(format!("gulliver:model/{id}/{what}"), id)
}

fn graph_iri(iri: String, id: &str) -> Result<NamedNode, ModelError> {
    NamedNode::new(iri).map_err(|source| ModelError::InvalidGraphIri {
        id: id.to_string(),
        source,
    })
}

fn to_doc(error: ModelError) -> DiagnosticDocument {
    single(error.to_string())
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}
