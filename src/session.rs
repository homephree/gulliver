//! The shared core behind both the REPL (`repl.rs`) and the MCP server
//! (`mcp.rs`, feature-gated): an in-progress change set, built up one
//! operation at a time, that can be checked or saved at any point.
//!
//! **A `Session` *is* an in-progress `model::model_source::ModelSource`.**
//! `load_model`/`load_schema` push onto `imports`/`schemas`; `add_element`/
//! `add_relationship` push onto `elements`/`relationships`; `retract`
//! pushes onto `retract`. Nothing new to invent — `ModelSource` already
//! has every field a change set needs, and it round-trips to YAML exactly
//! (`Serialize`, added alongside this module) via the same
//! `serde_saphyr::to_string` `main.rs::render_yaml` already uses for every
//! other command's output.
//!
//! **`check` reuses `run_model_check_command` unmodified**, via a temp
//! file: serialize the in-progress source, write it to a scratch path,
//! run the exact pipeline every other model check already goes through.
//! `load_model`/`load_schema` resolve their path to an *absolute* one
//! immediately, specifically so this works regardless of where the
//! scratch file (or an eventual `save` target) ends up — see their own
//! doc comments.
//!
//! Deliberately *not* duplicated here: the schemas:/imports: label
//! collision checks, charset validation, and conformance checking that
//! `model::mod::derive_prefixes_from_schemas`/`model_compile`/
//! `checks::check_model` already do. `check` is the single place all of
//! that gets decided (CLAUDE.md: "one validation path, not two") — a
//! `Session` only rejects things eagerly when the mistake is both
//! unambiguous and would otherwise surface as a confusing failure buried
//! inside a `check` run (a nonexistent path, a duplicate id, retracting
//! something you added this session instead of deleting it).

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use crate::loader;
use crate::model::model_source::{ElementSource, ModelSource, RelationshipSource};
use crate::model::schema_source::SchemaSource;
use crate::{ModelCheckSummary, run_model_check_command};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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

/// See `Session::check`'s doc comment.
static SCRATCH_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub struct Session {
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

    /// Resolves `path` to an absolute path (the one validation done here —
    /// canonicalizing requires the file to actually exist — everything
    /// else about whether it's a *usable* model is `check`'s job) and adds
    /// it to `imports:`, optionally labeled so `source:`/`target:`/
    /// `retract:` can reach into it as `label:id` later. Paths are stored
    /// absolute, not relative to this session's own (nonexistent, until
    /// `save`) file location — see the module doc comment.
    pub fn load_model(&mut self, path: &Path, label: Option<&str>) -> Result<(), Diagnostic> {
        let absolute = canonicalize(path)?;
        let entry = match label {
            Some(label) => format!("{label}:{}", absolute.display()),
            None => absolute.display().to_string(),
        };
        // Loading the exact same path under the exact same label twice
        // (e.g. `gulliver repl <path>`'s own initial load, then typing
        // `load model <path>` again out of habit) is harmless — treat it
        // as a no-op rather than a literal duplicate `imports:` entry.
        if !self.source.imports.contains(&entry) {
            self.source.imports.push(entry);
        }
        Ok(())
    }

    /// The schema-side mirror of `load_model` — adds to `schemas:`. Whether
    /// this collides with an existing `default`/label is left to `check`
    /// (see the module doc comment); the only thing validated immediately
    /// is that the path resolves to a real file, and that a plain repeat
    /// of the exact same entry (see `load_model`) is a no-op, not a
    /// duplicate.
    pub fn load_schema(&mut self, path: &Path, label: SchemaLabel) -> Result<(), Diagnostic> {
        let absolute = canonicalize(path)?;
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

    /// Adds an element. A bare (unqualified) `type_name` is resolved
    /// against whichever `schemas:` entry is *currently* tagged `default`
    /// and stored fully qualified — see the module doc comment on why
    /// (`use_default` can move the default later; an already-added
    /// element must not silently reinterpret when it does). Rejects a
    /// duplicate id immediately — `model_compile.rs` would reject it too,
    /// but at `check` time, buried in a temp-file compile; catching it
    /// here is cheap and immediate.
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
    /// or `label:id` (a labeled import) — neither has a "current default"
    /// to resolve against, so nothing needs eager qualification the way
    /// `type_name` does.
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
    /// anything from an imported model, which this `Session` never copies
    /// in (see the module doc comment): there is nothing else `delete`
    /// could ever reach, so no separate check is needed to enforce that.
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

    /// Adds `id` to `retract:`. Whether it actually matches anything in
    /// the resolved import closure is `check`'s question
    /// (`change_set::resolve_retractions`) — the one thing worth catching
    /// immediately is retracting something *this session itself* just
    /// added, which is always a `delete` instead (an unqualified id is
    /// the only ambiguous case; `label:id` unambiguously targets an
    /// import).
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
    /// entry gets its own self-declared schema `prefix:` as an explicit
    /// label (read fresh from its file — the same single field
    /// `derive_prefixes_from_schemas` already reads for exactly this
    /// case), and `label`'s entry becomes the new `default`. Elements
    /// already added under the old default keep working unchanged, since
    /// their `type_name` was stored fully qualified at add-time, not
    /// bare — see the module doc comment.
    pub fn use_default(&mut self, label: &str) -> Result<(), Diagnostic> {
        let target_index = self
            .source
            .schemas
            .iter()
            .position(|entry| entry_label(entry) == label)
            .ok_or_else(|| Diagnostic::new(format!("no loaded schema has label {label:?}")))?;
        if entry_label(&self.source.schemas[target_index]) == "default" {
            return Ok(()); // already the default
        }

        let default_index = self
            .source
            .schemas
            .iter()
            .position(|entry| entry_label(entry) == "default");

        if let Some(default_index) = default_index {
            let path = entry_path(&self.source.schemas[default_index]).to_string();
            let source: SchemaSource = loader::load_document(Path::new(&path))
                .map_err(|e| Diagnostic::new(e.to_string()))?;
            self.source.schemas[default_index] = format!("{}:{path}", source.prefix);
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
    /// the same reach `delete` has, and what a bare id in `describe id`/
    /// `retract` resolves against. For tab completion (`repl.rs`'s
    /// `GulliverHelper`), not anything validated — order matches
    /// insertion, duplicates can't occur (`add_element`/`add_relationship`
    /// reject them).
    pub fn own_ids(&self) -> Vec<&str> {
        self.source
            .elements
            .iter()
            .map(|e| e.id.as_str())
            .chain(self.source.relationships.iter().map(|r| r.id.as_str()))
            .collect()
    }

    /// Every *labeled* loaded import's own label — an unlabeled import
    /// contributes nothing here, since it was never reachable as
    /// `label:id` in the first place (see `ModelSource::imports`'s doc
    /// comment). For tab completion, same as `own_ids`.
    pub fn import_labels(&self) -> Vec<&str> {
        self.source
            .imports
            .iter()
            .filter_map(|entry| entry.split_once(':').map(|(label, _)| label))
            .collect()
    }

    /// Every loaded schema's own label — unlike `import_labels`, every
    /// `schemas:` entry always has one (`load schema` never allows an
    /// unlabeled entry: it's always `default` or a chosen name). For tab
    /// completion, same as `own_ids`.
    pub fn schema_labels(&self) -> Vec<&str> {
        self.source
            .schemas
            .iter()
            .map(|entry| entry_label(entry))
            .collect()
    }

    /// Ids declared directly in a labeled import's own file — the same
    /// file `describe_imported_id` reads, but best-effort for tab
    /// completion: an unknown label or an unreadable/malformed file just
    /// yields no candidates rather than an error.
    pub fn imported_ids(&self, label: &str) -> Vec<String> {
        let Some(entry) = self
            .source
            .imports
            .iter()
            .find(|entry| entry_label(entry) == label)
        else {
            return Vec::new();
        };
        let Ok(source) = loader::load_document::<ModelSource>(Path::new(entry_path(entry))) else {
            return Vec::new();
        };
        source
            .elements
            .iter()
            .map(|e| e.id.clone())
            .chain(source.relationships.iter().map(|r| r.id.clone()))
            .collect()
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

    /// Checks the change set as it stands right now — see the module doc
    /// comment for why this goes through a real (temporary) file rather
    /// than a bespoke in-memory path. The scratch filename mixes the
    /// process id with a per-process counter — concurrent `check()` calls
    /// in the same process (e.g. parallel `cargo test` threads, each with
    /// its own `Session`) must not race on the same path.
    pub fn check(&self) -> Result<ModelCheckSummary, DiagnosticDocument> {
        let yaml = self.to_yaml()?;
        let counter = SCRATCH_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let scratch = std::env::temp_dir().join(format!(
            "gulliver-session-{}-{counter}.yaml",
            std::process::id()
        ));
        std::fs::write(&scratch, yaml)
            .map_err(|e| single(format!("failed to write scratch file for check: {e}")))?;
        let result = run_model_check_command(&scratch, &[]);
        let _ = std::fs::remove_file(&scratch);
        result
    }

    /// Writes the change set to `path` as YAML — always an explicit path,
    /// never implicitly back over whatever `load_model` named: a change
    /// set is a new artifact, not a mutation of its baseline.
    pub fn save(&self, path: &Path) -> Result<(), DiagnosticDocument> {
        let yaml = self.to_yaml()?;
        std::fs::write(path, yaml)
            .map_err(|e| single(format!("failed to write {}: {e}", path.display())))
    }

    /// Renders the change set as it stands right now — exactly the text
    /// `save` would write, without touching disk. For previewing what
    /// you've built so far (`list`'s counts, without the actual
    /// elements/relationships, are often not enough to remember what's
    /// there — see the design discussion this responds to).
    pub fn show(&self) -> Result<String, DiagnosticDocument> {
        self.to_yaml()
    }

    /// Renders a schema file's own declared content as YAML — its
    /// classes, properties, relationship types, enums — whether or not
    /// it's been `load_schema`d into this (or any) session yet. This is
    /// the shallow tier of "list a model": what the file itself says, not
    /// the fully resolved/composed view `check_model` actually evaluates
    /// (that's a bigger, separate capability — see `model::mod`'s doc
    /// comment on views, Roadmap item 8). A `.ttl`/`.turtle` schema has no
    /// YAML to re-render, so its raw text is returned instead — always
    /// *something* readable for a file that exists, never a hard failure
    /// just because it's the other format.
    ///
    /// `arg` is tried as a label this session already loaded a schema
    /// under first (`load schema <label> <path>`'s own `<label>`) — the
    /// common case once something is already loaded, since remembering a
    /// path you typed once is more friction than remembering the label
    /// you chose for it. Only if no loaded schema has that label is `arg`
    /// treated as a literal path instead, so a plain `describe schema
    /// <path>` (nothing loaded yet, or describing a file that was never
    /// loaded at all) keeps working exactly as before.
    pub fn describe_schema(&self, arg: &str) -> Result<String, Diagnostic> {
        match self
            .source
            .schemas
            .iter()
            .find(|entry| entry_label(entry) == arg)
        {
            Some(entry) => describe_source::<SchemaSource>(Path::new(entry_path(entry))),
            None => describe_source::<SchemaSource>(Path::new(arg)),
        }
    }

    /// The model-side mirror of `describe_schema` — a model file's own
    /// `elements:`/`relationships:`, not resolving *its own* `imports:`
    /// (that would mean walking its transitive closure, the same bigger
    /// capability `describe_schema`'s doc comment defers). Same label-
    /// first, then-literal-path resolution as `describe_schema`, against
    /// this session's `imports:` instead of `schemas:`.
    pub fn describe_model(&self, arg: &str) -> Result<String, Diagnostic> {
        match self
            .source
            .imports
            .iter()
            .find(|entry| entry_label(entry) == arg)
        {
            Some(entry) => describe_source::<ModelSource>(Path::new(entry_path(entry))),
            None => describe_source::<ModelSource>(Path::new(arg)),
        }
    }

    /// Looks up one element or relationship by id and renders just that
    /// one declaration as YAML — the "one entity" complement to `show`'s
    /// "the whole change set" and `describe_schema`/`describe_model`'s
    /// "one whole file". A bare id is looked up among what *this session*
    /// has itself added (the same reach `delete` has); `label:id` looks
    /// it up in that labeled import's own file instead — one file's own
    /// declared content, not walking *that* file's own further imports
    /// (the same shallow contract `describe_model` already has).
    pub fn describe_id(&self, id: &str) -> Result<String, Diagnostic> {
        match id.split_once(':') {
            None => self.describe_own_id(id),
            Some((label, rest)) => self.describe_imported_id(label, rest, id),
        }
    }

    fn describe_own_id(&self, id: &str) -> Result<String, Diagnostic> {
        if let Some(element) = self.source.elements.iter().find(|e| e.id == id) {
            return render_one(element);
        }
        if let Some(relationship) = self.source.relationships.iter().find(|r| r.id == id) {
            return render_one(relationship);
        }
        Err(Diagnostic::new(format!(
            "{id:?} was not added this session — if it's from a labeled import, use \
             `label:id`"
        )))
    }

    fn describe_imported_id(
        &self,
        label: &str,
        rest: &str,
        full_id: &str,
    ) -> Result<String, Diagnostic> {
        let entry = self
            .source
            .imports
            .iter()
            .find(|entry| entry_label(entry) == label)
            .ok_or_else(|| Diagnostic::new(format!("no loaded import has label {label:?}")))?;
        let source: ModelSource = loader::load_document(Path::new(entry_path(entry)))
            .map_err(|e| Diagnostic::new(e.to_string()))?;
        if let Some(element) = source.elements.iter().find(|e| e.id == rest) {
            return render_one(element);
        }
        if let Some(relationship) = source.relationships.iter().find(|r| r.id == rest) {
            return render_one(relationship);
        }
        Err(Diagnostic::new(format!(
            "{full_id:?} was not found directly in {label:?}'s own file — it may exist only \
             via that import's own further imports, which this does not walk"
        )))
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

    /// Resolves a bare `type_name` against the currently-default schema's
    /// own label, leaving an already-qualified (`label:Name`) one
    /// untouched. See the module doc comment on why this happens eagerly.
    fn qualify_type(&self, type_name: &str) -> String {
        if type_name.contains(':') {
            return type_name.to_string();
        }
        match self
            .source
            .schemas
            .iter()
            .find(|entry| entry_label(entry) == "default")
        {
            Some(default_entry) => {
                // The default entry's own queryable label is its schema's
                // self-declared prefix, not the literal word "default" —
                // same read `use_default` does when demoting it.
                match entry_default_label(default_entry) {
                    Some(label) => format!("{label}:{type_name}"),
                    None => type_name.to_string(),
                }
            }
            None => type_name.to_string(),
        }
    }
}

/// The label half of a `schemas:`/`imports:` entry — the mirror of
/// `model::mod::entry_path`, for the same `"<label>:<path>"` grammar.
fn entry_label(entry: &str) -> &str {
    entry.split_once(':').map_or(entry, |(label, _)| label)
}

/// The path half — see `entry_label`.
fn entry_path(entry: &str) -> &str {
    entry.split_once(':').map_or(entry, |(_, path)| path)
}

/// Reads a `default`-tagged schema entry's own file to find the label a
/// qualified reference to it would actually use (its self-declared
/// `prefix:` — see `model::mod::derive_prefixes_from_schemas`). Returns
/// `None` on any read failure; callers fall back to leaving the type name
/// bare, deferring the resulting "unresolved prefix" to `check`, same as
/// every other unresolved reference in this codebase.
fn entry_default_label(entry: &str) -> Option<String> {
    let source: SchemaSource = loader::load_document(Path::new(entry_path(entry))).ok()?;
    Some(source.prefix)
}

/// Shared implementation behind `describe_schema`/`describe_model`: for a
/// YAML/JSON file, parse as `T` and re-render as clean YAML (normalizing
/// formatting, dropping comments — the same trade-off `save` already
/// makes for a change set); for a `.ttl`/`.turtle` file, return its raw
/// text unchanged, since there's no YAML form to parse it into at all —
/// always *something* readable for a file that exists, never a hard
/// failure just because it's the other format.
fn describe_source<T>(path: &Path) -> Result<String, Diagnostic>
where
    T: serde::de::DeserializeOwned + Serialize,
{
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("ttl") | Some("turtle") => std::fs::read_to_string(path)
            .map_err(|e| Diagnostic::new(format!("failed to read {}: {e}", path.display()))),
        _ => {
            let source: T =
                loader::load_document(path).map_err(|e| Diagnostic::new(e.to_string()))?;
            serde_saphyr::to_string(&source)
                .map_err(|e| Diagnostic::new(format!("failed to render {}: {e}", path.display())))
        }
    }
}

/// Renders one element/relationship declaration in isolation — the
/// shared tail of `describe_own_id`/`describe_imported_id`.
fn render_one<T: Serialize>(value: &T) -> Result<String, Diagnostic> {
    serde_saphyr::to_string(value)
        .map_err(|e| Diagnostic::new(format!("failed to render this declaration: {e}")))
}

fn canonicalize(path: &Path) -> Result<PathBuf, Diagnostic> {
    path.canonicalize()
        .map_err(|e| Diagnostic::new(format!("failed to read {}: {e}", path.display())))
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}
