//! The shared core behind both the REPL (`repl.rs`) and the MCP server
//! (`mcp.rs`, feature-gated): an in-progress change set, built up one
//! operation at a time, checked against a long-lived `Workspace`.
//!
//! **A `Session` is a `Workspace` plus an in-progress
//! `model::model_source::ModelSource`.** `load_model`/`load_schema` push
//! onto `imports`/`schemas` *and* load the file into the workspace — parsed,
//! compiled and ingested once, for the whole session; `add_element`/
//! `add_relationship` push onto `elements`/`relationships`; `retract` onto
//! `retract`. `check` recompiles only the change set itself (replacing its
//! previous graph) and reuses everything it names. Files edited on disk
//! mid-session are picked up by `reload`, never silently.
//!
//! Paths are stored absolute, so a saved change set works wherever it's
//! written. Deliberately *not* duplicated here: label-collision, charset
//! and conformance checks — `check` is the single place those are decided
//! (CLAUDE.md: "one validation path, not two"). A `Session` only rejects
//! things eagerly when the mistake is unambiguous and would otherwise
//! surface as a confusing failure inside `check` (an unreadable file, a
//! duplicate id, retracting something you added this session).

use crate::ModelCheckSummary;
use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use crate::model::files::{self, ModelFile, SchemaFile};
use crate::model::model_source::{ElementSource, ModelSource, RelationshipSource};
use crate::model::workspace::Workspace;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The label a `load_schema` entry gets, mirroring `schemas:`'s own
/// `"<default|label>:<path>"` grammar (`model_source::ModelSource::schemas`).
pub enum SchemaLabel {
    /// This becomes *the* default — a bare `type:` resolves against it.
    Default,
    /// Reachable only as `label:Name`.
    Named(String),
}

/// Read-only snapshot of a `Session`'s current state — what `list` prints.
#[derive(Debug, Serialize)]
pub struct SessionSummary {
    pub id: String,
    pub namespace: String,
    pub schemas: Vec<String>,
    pub imports: Vec<String>,
    pub element_count: usize,
    pub relationship_count: usize,
    pub retract: Vec<String>,
    pub log: Vec<String>,
}

pub struct Session {
    workspace: Workspace,
    source: ModelSource,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    /// A fresh, empty change set — no id/namespace/schemas/imports yet.
    pub fn new() -> Self {
        Self {
            workspace: Workspace::new().expect("an in-memory store always opens"),
            source: ModelSource {
                id: String::new(),
                namespace: String::new(),
                schemas: Vec::new(),
                prefixes: BTreeMap::new(),
                default: String::new(),
                imports: Vec::new(),
                import_prefixes: BTreeMap::new(),
                log: Vec::new(),
                retract: Vec::new(),
                elements: Vec::new(),
                relationships: Vec::new(),
            },
        }
    }

    /// Loads the model at `path` — and everything it names — into the
    /// workspace, then adds it to `imports:`, optionally labeled so
    /// `source:`/`target:`/`retract:` can reach into it as `label:id`.
    /// Loading the exact same entry twice is a no-op.
    ///
    /// An *unlabeled* load (the common case: "I'm extending this model")
    /// is treated as adopting a baseline: if this change set hasn't yet
    /// chosen its own namespace, it adopts the loaded model's; if it
    /// hasn't yet loaded a schema of its own, it loads that model's own
    /// `default` schema as this change set's `default` too — the same
    /// two steps (`set namespace`/`load schema default`) you'd otherwise
    /// have to do by hand before `add`/`view`/`check` did anything
    /// useful. Returns what it did, if anything, so the caller can show
    /// it; `None` adoption only happens once, never overriding an
    /// earlier deliberate choice, so a *second* unlabeled load with a
    /// genuinely different namespace instead gets a warning about the
    /// mismatch `check` will hit.
    pub fn load_model(
        &mut self,
        path: &Path,
        label: Option<&str>,
    ) -> Result<Option<String>, Diagnostic> {
        let absolute = canonicalize(path)?;
        self.workspace
            .load_model_tree(std::slice::from_ref(&absolute), &[])
            .map_err(flatten)?;
        let entry = match label {
            Some(label) => format!("{label}:{}", absolute.display()),
            None => absolute.display().to_string(),
        };
        if !self.source.imports.contains(&entry) {
            self.source.imports.push(entry);
        }
        if label.is_some() {
            return Ok(None);
        }
        Ok(self
            .adopt_unlabeled_baseline(&absolute)
            .or_else(|| self.unlabeled_namespace_warning(&absolute)))
    }

    /// See `load_model`'s doc comment. Best-effort: a model file that
    /// fails to (re-)read just adopts nothing, same as any other
    /// best-effort hint in this file.
    fn adopt_unlabeled_baseline(&mut self, path: &Path) -> Option<String> {
        let ModelFile::Yaml(source) = &*self.model_file(path).ok()? else {
            return None;
        };
        let model_namespace = source.namespace.clone();
        let default_schema_entry = source
            .schemas
            .iter()
            .find(|entry| entry_label(entry) == "default")
            .cloned();

        let mut adopted = Vec::new();
        if self.source.namespace.is_empty() && !model_namespace.is_empty() {
            self.source.namespace = model_namespace.clone();
            adopted.push(format!("namespace set to {model_namespace:?}"));
        }
        if self.source.schemas.is_empty()
            && let Some(entry) = default_schema_entry
        {
            let dir = path.parent().unwrap_or(Path::new(""));
            let schema_path = dir.join(entry_path(&entry));
            if self.load_schema(&schema_path, SchemaLabel::Default).is_ok() {
                adopted.push(format!(
                    "schema {} loaded as default",
                    schema_path.display()
                ));
            }
        }
        if adopted.is_empty() {
            None
        } else {
            Some(format!(
                "note: adopted this model as the baseline to extend — {}",
                adopted.join("; ")
            ))
        }
    }

    /// An *unlabeled* import whose own namespace differs from this change
    /// set's current one (and so couldn't be adopted — this change set
    /// already has a namespace of its own) is a trap `check`/`view`/a
    /// bare-id `add` will reject the moment they run
    /// (`derive_import_labels`, `PHASE-5.md`: "a bare id always resolves
    /// against this model's own namespace, never a search") — surfaced
    /// here, at `load`, rather than left for the user to hit only once
    /// they try something else. Best-effort: `None` on any failure to
    /// read the file, or if there's nothing to warn about.
    fn unlabeled_namespace_warning(&self, path: &Path) -> Option<String> {
        let ModelFile::Yaml(source) = &*self.model_file(path).ok()? else {
            return None;
        };
        if source.namespace == self.source.namespace {
            return None;
        }
        Some(format!(
            "note: this model's own namespace is {:?}, different from this change set's \
             current namespace ({:?}) — `check`/an unqualified `add` will fail, and `view` \
             won't show this import's own content, until you either `set namespace {:?}` to \
             match it, or load it again with a label (`load model <label> {}`) and reach its \
             content with `view --model <label>` or `label:id`",
            source.namespace,
            self.source.namespace,
            source.namespace,
            path.display()
        ))
    }

    /// The schema-side mirror of `load_model` — loads the schema and adds it
    /// to `schemas:`. Whether its label collides with an existing one is
    /// left to `check`.
    pub fn load_schema(&mut self, path: &Path, label: SchemaLabel) -> Result<(), Diagnostic> {
        let absolute = canonicalize(path)?;
        self.workspace
            .load_schemas(std::slice::from_ref(&absolute))
            .map_err(flatten)?;
        let label = match label {
            SchemaLabel::Default => "default".to_string(),
            SchemaLabel::Named(label) => label,
        };
        let entry = format!("{label}:{}", absolute.display());
        if !self.source.schemas.contains(&entry) {
            self.source.schemas.push(entry);
        }
        Ok(())
    }

    /// Drops every cached file, graph and check result, then loads what
    /// the change set names again — how edits made on disk mid-session are
    /// picked up.
    pub fn reload(&mut self) -> Result<(), DiagnosticDocument> {
        self.workspace.reload()?;
        let schemas: Vec<PathBuf> = self
            .source
            .schemas
            .iter()
            .map(|e| entry_path(e).into())
            .collect();
        let imports: Vec<PathBuf> = self
            .source
            .imports
            .iter()
            .map(|e| entry_path(e).into())
            .collect();
        self.workspace.load_schemas(&schemas)?;
        self.workspace.load_model_tree(&imports, &[])
    }

    /// Adds an element. A bare (unqualified) `type_name` is resolved
    /// against whichever `schemas:` entry is *currently* tagged `default`
    /// and stored fully qualified — `use_default` can move the default
    /// later, and an already-added element must not silently reinterpret
    /// when it does. Rejects a duplicate id immediately.
    pub fn add_element(
        &mut self,
        id: &str,
        type_name: &str,
        properties: BTreeMap<String, Vec<String>>,
    ) -> Result<(), Diagnostic> {
        self.reject_duplicate_id(id)?;
        let type_name = self.qualify_type(type_name);
        self.source.elements.push(ElementSource {
            id: id.to_string(),
            type_name,
            properties,
        });
        Ok(())
    }

    /// The relationship-side mirror of `add_element`. `source`/`target`
    /// are stored exactly as given — bare (this session's own namespace)
    /// or `label:id` (a labeled import).
    pub fn add_relationship(
        &mut self,
        id: &str,
        type_name: &str,
        source: &str,
        target: &str,
    ) -> Result<(), Diagnostic> {
        self.reject_duplicate_id(id)?;
        let type_name = self.qualify_type(type_name);
        self.source.relationships.push(RelationshipSource {
            id: id.to_string(),
            type_name,
            source: source.to_string(),
            target: target.to_string(),
        });
        Ok(())
    }

    /// Removes a session-added element or relationship by id — never
    /// anything from an imported model, which is never copied in.
    pub fn delete(&mut self, id: &str) -> Result<(), Diagnostic> {
        let before = self.source.elements.len() + self.source.relationships.len();
        self.source.elements.retain(|e| e.id != id);
        self.source.relationships.retain(|r| r.id != id);
        let after = self.source.elements.len() + self.source.relationships.len();
        if before == after {
            return Err(Diagnostic::new(format!(
                "{id:?} was not added this session — if it came from an imported model, use \
                 `retract` instead"
            )));
        }
        Ok(())
    }

    /// Adds `id` to `retract:`. Whether it matches anything is `check`'s
    /// question; the one thing caught here is retracting something this
    /// session itself added, which is always a `delete` instead.
    pub fn retract(&mut self, id: &str) -> Result<(), Diagnostic> {
        if !id.contains(':')
            && (self.source.elements.iter().any(|e| e.id == id)
                || self.source.relationships.iter().any(|r| r.id == id))
        {
            return Err(Diagnostic::new(format!(
                "{id:?} was added this session — use `delete` instead of `retract` for it"
            )));
        }
        self.source.retract.push(id.to_string());
        Ok(())
    }

    /// Re-tags which `schemas:` entry is `default`: the current default's
    /// entry takes its schema's own `prefix:` as an explicit label, and
    /// `label`'s entry becomes the new `default`. Elements already added
    /// keep their fully qualified types, so nothing reinterprets.
    pub fn use_default(&mut self, label: &str) -> Result<(), Diagnostic> {
        let target_index = self
            .source
            .schemas
            .iter()
            .position(|entry| entry_label(entry) == label)
            .ok_or_else(|| Diagnostic::new(format!("no loaded schema has label {label:?}")))?;
        if entry_label(&self.source.schemas[target_index]) == "default" {
            return Ok(());
        }

        if let Some(default_index) = self
            .source
            .schemas
            .iter()
            .position(|entry| entry_label(entry) == "default")
        {
            let path = entry_path(&self.source.schemas[default_index]).to_string();
            let prefix = self.schema_prefix(Path::new(&path)).map_err(flatten)?;
            self.source.schemas[default_index] = format!("{prefix}:{path}");
        }

        let path = entry_path(&self.source.schemas[target_index]).to_string();
        self.source.schemas[target_index] = format!("default:{path}");
        Ok(())
    }

    pub fn set_id(&mut self, id: &str) {
        self.source.id = id.to_string();
    }

    pub fn set_namespace(&mut self, namespace: &str) {
        self.source.namespace = namespace.to_string();
    }

    /// Appends a free-text provenance note (`ModelSource::log`).
    pub fn note(&mut self, note: &str) {
        self.source.log.push(note.to_string());
    }

    /// Ids of every element/relationship this session has itself added —
    /// what a bare id in `describe id`/`delete`/`retract` reaches. For tab
    /// completion.
    pub fn own_ids(&self) -> Vec<&str> {
        self.source
            .elements
            .iter()
            .map(|e| e.id.as_str())
            .chain(self.source.relationships.iter().map(|r| r.id.as_str()))
            .collect()
    }

    /// Every *labeled* import's label — an unlabeled import was never
    /// reachable as `label:id`. For tab completion.
    pub fn import_labels(&self) -> Vec<&str> {
        self.source
            .imports
            .iter()
            .filter_map(|entry| entry.split_once(':').map(|(label, _)| label))
            .collect()
    }

    /// Every loaded schema's label (always present: `default` or a chosen
    /// name). For tab completion.
    pub fn schema_labels(&self) -> Vec<&str> {
        self.source
            .schemas
            .iter()
            .map(|entry| entry_label(entry))
            .collect()
    }

    /// Every element/relationship type declared by a loaded schema,
    /// qualified as `label:Name` so it's visible *which* loaded schema
    /// each came from — plus the bare `Name` form for whichever entry is
    /// currently `default`, since that's what a bare `--type`/`type:`
    /// actually resolves against. For `add element`/`add relationship`/
    /// `view --type` tab completion. Best-effort: a schema that fails to
    /// parse just contributes nothing, rather than failing completion
    /// entirely.
    pub fn type_candidates(&self) -> Vec<String> {
        let mut candidates = Vec::new();
        for entry in &self.source.schemas {
            let label = entry_label(entry);
            let Ok(file) = self.schema_file(Path::new(entry_path(entry))) else {
                continue;
            };
            let SchemaFile::Yaml(source) = &*file else {
                continue;
            };
            let names = source
                .classes
                .iter()
                .map(|class| class.name.as_str())
                .chain(source.relationships.iter().map(|rel| rel.name.as_str()));
            for name in names {
                candidates.push(format!("{label}:{name}"));
                if label == "default" {
                    candidates.push(name.to_string());
                }
            }
        }
        candidates.sort();
        candidates.dedup();
        candidates
    }

    /// Ids declared directly in a labeled import's own file, for tab
    /// completion — best-effort, so any failure just yields nothing.
    pub fn imported_ids(&self, label: &str) -> Vec<String> {
        let Some(entry) = self.import_entry(label) else {
            return Vec::new();
        };
        match self.model_file(Path::new(entry_path(entry))).as_deref() {
            Ok(ModelFile::Yaml(source)) => source
                .elements
                .iter()
                .map(|e| e.id.clone())
                .chain(source.relationships.iter().map(|r| r.id.clone()))
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn list(&self) -> SessionSummary {
        SessionSummary {
            id: self.source.id.clone(),
            namespace: self.source.namespace.clone(),
            schemas: self.source.schemas.clone(),
            imports: self.source.imports.clone(),
            element_count: self.source.elements.len(),
            relationship_count: self.source.relationships.len(),
            retract: self.source.retract.clone(),
            log: self.source.log.clone(),
        }
    }

    /// Checks the change set as it stands right now. Everything it names
    /// was loaded (and is checked) once; only the change set is recompiled.
    pub fn check(&mut self) -> Result<ModelCheckSummary, DiagnosticDocument> {
        self.workspace
            .check_change_set(&self.source, Path::new(""))
            .map(ModelCheckSummary::from)
    }

    /// Draws the change set as it stands right now (always recompiled
    /// first, so this never shows stale state whether or not `check` has
    /// run since the last edit).
    ///
    /// Default (`own: false`, `model_labels` empty) draws the change set
    /// **plus every loaded import** — "show me everything I'm working
    /// with," matching what `check` itself always validates against, and
    /// what the very first `view` right after a plain `load model` needs
    /// to actually show something. `own: true` narrows to just the
    /// change set's own graph; naming specific `model_labels` narrows
    /// further still (and implies `own`, so naming any label is enough —
    /// you don't also have to say `own`). See `PHASE-8.md`'s scope table.
    pub fn view(
        &mut self,
        own: bool,
        model_labels: &[String],
        raw: crate::model::view::RawSelection,
    ) -> Result<crate::model::view::ViewGraph, DiagnosticDocument> {
        self.workspace
            .view_change_set(&self.source, Path::new(""), own, model_labels, raw)
    }

    /// Writes the change set to `path` as YAML — always an explicit path,
    /// never back over whatever `load_model` named: a change set is a new
    /// artifact, not a mutation of its baseline.
    pub fn save(&self, path: &Path) -> Result<(), DiagnosticDocument> {
        let yaml = self.to_yaml()?;
        std::fs::write(path, yaml)
            .map_err(|e| single(format!("failed to write {}: {e}", path.display())))
    }

    /// Renders the change set as it stands right now — exactly the text
    /// `save` would write, without touching disk.
    pub fn show(&self) -> Result<String, DiagnosticDocument> {
        self.to_yaml()
    }

    /// Renders a schema's own declared content as YAML (a `.ttl` schema's
    /// raw text) — the file's shallow view, not the composed one `check`
    /// evaluates. `arg` is tried first as a label this session loaded a
    /// schema under, then as a path (loaded or not).
    pub fn describe_schema(&self, arg: &str) -> Result<String, Diagnostic> {
        let path = self
            .source
            .schemas
            .iter()
            .find(|entry| entry_label(entry) == arg)
            .map_or(arg, |entry| entry_path(entry));
        match &*self.schema_file(Path::new(path)).map_err(flatten)? {
            SchemaFile::Yaml(source) => render(source.as_ref(), path),
            SchemaFile::Turtle { text, .. } => Ok(text.clone()),
        }
    }

    /// The model-side mirror of `describe_schema` — a model file's own
    /// `elements:`/`relationships:`, not resolving *its* imports. Labels
    /// are looked up among this session's `imports:`.
    pub fn describe_model(&self, arg: &str) -> Result<String, Diagnostic> {
        let path = self
            .import_entry(arg)
            .map_or(arg, |entry| entry_path(entry));
        match &*self.model_file(Path::new(path)).map_err(flatten)? {
            ModelFile::Yaml(source) => render(source.as_ref(), path),
            ModelFile::Turtle { text, .. } => Ok(text.clone()),
        }
    }

    /// `describe`'s single-argument form: tries `arg` as a loaded schema
    /// label, then a loaded import label, then a session id (bare, or
    /// `label:id`), then as a path — schema first, then model — so you
    /// never have to already know which of those four `arg` is. The
    /// explicit `describe schema`/`describe model`/`describe id` forms
    /// still exist for when you *do* know and want to be unambiguous (a
    /// label and a session id can never collide, but a label and a path
    /// that happens to share its text in principle could).
    pub fn describe(&self, arg: &str) -> Result<String, Diagnostic> {
        if self
            .source
            .schemas
            .iter()
            .any(|entry| entry_label(entry) == arg)
        {
            return self.describe_schema(arg);
        }
        if self.import_entry(arg).is_some() {
            return self.describe_model(arg);
        }
        if arg.contains(':') || self.own_ids().contains(&arg) {
            return self.describe_id(arg);
        }
        match self.describe_schema(arg) {
            Ok(text) => Ok(text),
            Err(schema_err) => self.describe_model(arg).map_err(|model_err| {
                Diagnostic::new(format!(
                    "{arg:?} is not a loaded label or session id, and isn't readable as \
                     either a schema ({}) or a model ({})",
                    schema_err.message, model_err.message
                ))
            }),
        }
    }

    /// One element or relationship's own declaration as YAML. A bare id is
    /// looked up among what this session added; `label:id` in that labeled
    /// import's own file — not walking *its* imports.
    pub fn describe_id(&self, id: &str) -> Result<String, Diagnostic> {
        match id.split_once(':') {
            None => self.describe_own_id(id),
            Some((label, rest)) => self.describe_imported_id(label, rest, id),
        }
    }

    fn describe_own_id(&self, id: &str) -> Result<String, Diagnostic> {
        find_declaration(&self.source, id).unwrap_or_else(|| {
            Err(Diagnostic::new(format!(
                "{id:?} was not added this session — if it's from a labeled import, use \
                 `label:id`"
            )))
        })
    }

    fn describe_imported_id(
        &self,
        label: &str,
        rest: &str,
        full_id: &str,
    ) -> Result<String, Diagnostic> {
        let entry = self
            .import_entry(label)
            .ok_or_else(|| Diagnostic::new(format!("no loaded import has label {label:?}")))?;
        let file = self
            .model_file(Path::new(entry_path(entry)))
            .map_err(flatten)?;
        let ModelFile::Yaml(source) = &*file else {
            return Err(Diagnostic::new(format!(
                "{label:?} is a Turtle model — there are no declarations to show"
            )));
        };
        find_declaration(source, rest).unwrap_or_else(|| {
            Err(Diagnostic::new(format!(
                "{full_id:?} was not found directly in {label:?}'s own file — it may exist only \
                 via that import's own further imports, which this does not walk"
            )))
        })
    }

    fn import_entry(&self, label: &str) -> Option<&String> {
        self.source
            .imports
            .iter()
            .find(|entry| entry.split_once(':').is_some_and(|(l, _)| l == label))
    }

    /// The parsed schema at `path` — from the workspace's cache when it's
    /// loaded, otherwise read once without caching (it isn't part of the
    /// session).
    fn schema_file(&self, path: &Path) -> Result<Arc<SchemaFile>, DiagnosticDocument> {
        match self.workspace.cached_schema(path) {
            Some(file) => Ok(file),
            None => files::parse_schema_file(path).map(Arc::new),
        }
    }

    /// The model-side mirror of `schema_file`.
    fn model_file(&self, path: &Path) -> Result<Arc<ModelFile>, DiagnosticDocument> {
        match self.workspace.cached_model(path) {
            Some(file) => Ok(file),
            None => files::parse_model_file(path).map(Arc::new),
        }
    }

    /// A YAML schema's own self-declared `prefix:` — the label a qualified
    /// reference to its default entry actually uses.
    fn schema_prefix(&self, path: &Path) -> Result<String, DiagnosticDocument> {
        match &*self.schema_file(path)? {
            SchemaFile::Yaml(source) => Ok(source.prefix.clone()),
            SchemaFile::Turtle { .. } => Err(single(format!(
                "{} is a Turtle schema, which has no prefix header",
                path.display()
            ))),
        }
    }

    fn to_yaml(&self) -> Result<String, DiagnosticDocument> {
        serde_saphyr::to_string(&self.source)
            .map_err(|e| single(format!("failed to render this session as YAML: {e}")))
    }

    fn reject_duplicate_id(&self, id: &str) -> Result<(), Diagnostic> {
        let duplicate = self.source.elements.iter().any(|e| e.id == id)
            || self.source.relationships.iter().any(|r| r.id == id);
        if duplicate {
            return Err(Diagnostic::new(format!(
                "{id:?} was already added this session — element/relationship ids must be unique"
            )));
        }
        Ok(())
    }

    /// Resolves a bare `type_name` against the current default schema's own
    /// prefix, leaving a qualified (`label:Name`) one untouched. If the
    /// prefix can't be read, the name stays bare and `check` reports it.
    fn qualify_type(&self, type_name: &str) -> String {
        if type_name.contains(':') {
            return type_name.to_string();
        }
        self.source
            .schemas
            .iter()
            .find(|entry| entry_label(entry) == "default")
            .and_then(|entry| self.schema_prefix(Path::new(entry_path(entry))).ok())
            .map_or_else(
                || type_name.to_string(),
                |prefix| format!("{prefix}:{type_name}"),
            )
    }
}

/// The label half of a `schemas:`/`imports:` entry (`"<label>:<path>"`).
fn entry_label(entry: &str) -> &str {
    entry.split_once(':').map_or(entry, |(label, _)| label)
}

/// The path half — see `entry_label`.
fn entry_path(entry: &str) -> &str {
    entry.split_once(':').map_or(entry, |(_, path)| path)
}

/// `id`'s element or relationship in `source`, rendered — `None` if it
/// declares neither.
fn find_declaration(source: &ModelSource, id: &str) -> Option<Result<String, Diagnostic>> {
    if let Some(element) = source.elements.iter().find(|e| e.id == id) {
        return Some(render(element, "this declaration"));
    }
    source
        .relationships
        .iter()
        .find(|r| r.id == id)
        .map(|relationship| render(relationship, "this declaration"))
}

fn render<T: Serialize>(value: &T, what: &str) -> Result<String, Diagnostic> {
    serde_saphyr::to_string(value)
        .map_err(|e| Diagnostic::new(format!("failed to render {what}: {e}")))
}

/// A `DiagnosticDocument` as the single `Diagnostic` the per-operation
/// methods return — one message per line.
fn flatten(document: DiagnosticDocument) -> Diagnostic {
    Diagnostic::new(
        document
            .diagnostics
            .into_iter()
            .map(|d| d.message)
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

fn canonicalize(path: &Path) -> Result<PathBuf, Diagnostic> {
    path.canonicalize()
        .map_err(|e| Diagnostic::new(format!("failed to read {}: {e}", path.display())))
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}
