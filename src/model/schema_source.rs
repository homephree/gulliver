//! The YAML/JSON-facing shape of a schema, before it is compiled to RDF.
//! See "RDF wrapping design.md" for the mapping onto RDF/SHACL.
//!
//! These are *pre-validation, as-authored* shapes. They are compiled
//! (`turtle::compile_to_turtle`) and checked (`checks::check_schema`) into
//! the *post-validation domain handle*, `Schema` in `mod.rs` — but they're
//! also `Serialize`, so `session::Session::describe_schema` can render one
//! straight back out as YAML for a REPL/MCP caller that only has a path,
//! not the file's own text (see that function's doc comment). The derived
//! fields (`prefixes`, `default`) stay `#[serde(skip)]`, which applies to
//! serialization too, so a described schema shows only what was actually
//! authored.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Top-level deserialization target for one schema YAML/JSON file.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SchemaSource {
    pub id: String,
    pub version: String,
    /// This schema's own base IRI — every class/relationship/enum it
    /// *declares* lives here. A schema has no separate "identity" the way
    /// a model does (it has no instances of its own), so there is exactly
    /// one namespace to declare, never a map: `namespace`/`prefix`
    /// together replaced an earlier design (`prefixes: {label: IRI}` +
    /// `default: label`) that let a schema declare several namespaces for
    /// no reason a schema ever actually has — every schema needs exactly
    /// one of its own.
    pub namespace: String,
    /// The short label this schema calls itself by — used for its own
    /// bare declarations (`Capability` compiles under `prefix:Capability`
    /// internally), and the label another file quotes to reference this
    /// schema's vocabulary (`arch:ApplicationInterface`, if this schema's
    /// `prefix` is `arch`). A model naming this schema in its own
    /// `schemas:` reads this exact field to derive its own prefix for it
    /// (see `model_source::ModelSource::schemas`).
    pub prefix: String,
    /// Extra prefix labels for *referencing* another schema's vocabulary
    /// in a qualified `extends:`/`source:`/`target:`/property `range:` —
    /// a profile writing `arch:ApplicationInterface` needs "arch" mapped
    /// to archimate-epr's own namespace IRI somewhere, and until a
    /// schema's `imports:` derives that automatically from the imported
    /// schema's own `namespace`/`prefix` (deferred — see `PHASE-5.md`),
    /// it's declared here instead. Optional, defaults to `{}`: most
    /// schemas reference nothing outside themselves and need this field
    /// only when they do. Deliberately a separate, secondary field from
    /// `namespace`/`prefix` above — those are this schema's own identity,
    /// this is a name for *someone else's*, and hand-copying its IRI here
    /// can go stale if the referenced schema's own namespace ever changes
    /// (the reason this is meant to become derived, later, not hand-typed
    /// forever).
    #[serde(default)]
    pub references: BTreeMap<String, String>,
    /// Derived from `namespace`/`prefix`/`references` immediately after
    /// this file is loaded (see `ArchitectureGraph::ingest_schema`), never
    /// read directly from YAML — `#[serde(skip)]` for the same reason
    /// `model_source::ModelSource::prefixes`/`default` are: so
    /// `turtle.rs`'s resolution logic (`reference_turtle`,
    /// `split_qualified`, …) needs no change at all, indifferent to how
    /// these two got populated.
    #[serde(skip)]
    pub prefixes: BTreeMap<String, String>,
    #[serde(skip)]
    pub default: String,
    /// Schema `id`s this schema's own declarations may reference — a
    /// profile importing `archimate-epr` may constrain `arch:`-qualified
    /// classes, for example. Imports are transitive (the closure), resolved
    /// by `id` against whatever schemas are loaded alongside this one; they
    /// are never fetched, over the network or otherwise (see the
    /// dereferencing note in "yaml-schema.md").
    ///
    /// Distinct from `references`: a reference-prefix says how to *write*
    /// a name in this file, an import says whose vocabulary is *in scope*
    /// when checking it (and controls what the qualified reference is
    /// actually validated against). Both are usually needed together.
    #[serde(default)]
    pub imports: Vec<String>,
    #[serde(default)]
    pub classes: Vec<ClassSource>,
    #[serde(default)]
    pub relationships: Vec<RelationshipSource>,
    #[serde(default)]
    pub enums: Vec<EnumSource>,
}

impl SchemaSource {
    /// Populates the derived `prefixes`/`default` from `namespace`/
    /// `prefix`/`references` — call once, right after deserializing and
    /// before `turtle::compile_to_turtle`. Every caller that loads a
    /// `SchemaSource` from YAML needs this (`ArchitectureGraph::
    /// ingest_schema` for `schema check`/`model check`,
    /// `run_convert_schema_command` for `schema convert`) — it's not done
    /// automatically at deserialize time because `namespace`/`prefix`/
    /// `references` are the only fields serde actually populates from the
    /// file; `prefixes`/`default` stay whatever `#[serde(skip)]`'s
    /// `Default` gives them (empty) until this runs.
    pub fn derive_prefixes(&mut self) {
        let mut prefixes = self.references.clone();
        prefixes.insert(self.prefix.clone(), self.namespace.clone());
        self.default = self.prefix.clone();
        self.prefixes = prefixes;
    }
}

/// One `classes:` entry — an element type as authored, pre-inheritance-
/// resolution.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ClassSource {
    pub name: String,
    #[serde(default)]
    pub extends: Option<String>,
    #[serde(default)]
    pub properties: Vec<PropertySource>,
}

/// One property on a `ClassSource`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PropertySource {
    pub name: String,
    /// `"string"`, `"integer"`, `"boolean"`, or the name of a class/enum
    /// declared elsewhere in this schema.
    pub range: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub multivalued: bool,
}

/// One `relationships:` entry — a named relationship type with its permitted
/// source and target element types.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RelationshipSource {
    pub name: String,
    pub source: Vec<String>,
    pub target: Vec<String>,
}

/// One `enums:` entry — a named set of permissible values.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EnumSource {
    pub name: String,
    pub values: Vec<String>,
}
