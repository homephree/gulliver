//! The YAML/JSON-facing shape of a schema, before it is compiled to RDF.
//! See "RDF wrapping design.md" for the mapping onto RDF/SHACL.
//!
//! These are *pre-validation, as-authored* shapes — deserialize targets only
//! (`Deserialize`, no `Serialize`), never printed or round-tripped. They are
//! compiled (`turtle::compile_to_turtle`) and checked (`checks::check_schema`)
//! into the *post-validation domain handle*, `Schema` in `mod.rs`.

use serde::Deserialize;
use std::collections::BTreeMap;

/// Top-level deserialization target for one schema YAML/JSON file.
#[derive(Debug, Deserialize)]
pub struct SchemaSource {
    pub id: String,
    pub version: String,
    /// Named namespaces this schema's vocabulary may reference — a schema
    /// has no separate "identity" concept the way a model does (it has no
    /// instances of its own), so this fully replaces what used to be a
    /// single `namespace:` field. Every class/relationship/enum this file
    /// *declares* lives under `prefixes[default]`; a `prefix:LocalName`
    /// reference anywhere below (e.g. `extends:`) uses a different entry —
    /// forward-looking for schema composition (Roadmap item 5), though
    /// nothing resolves such a cross-schema reference yet (`check_schema`
    /// correctly reports it as an undeclared class in the meantime).
    pub prefixes: BTreeMap<String, String>,
    /// Which key in `prefixes` is implicit for any name written without a
    /// `prefix:` qualifier. Must be a key that actually exists in `prefixes`.
    pub default: String,
    /// Schema `id`s this schema's own declarations may reference — a
    /// profile importing `archimate-epr` may constrain `arch:`-qualified
    /// classes, for example. Imports are transitive (the closure), resolved
    /// by `id` against whatever schemas are loaded alongside this one; they
    /// are never fetched, over the network or otherwise (see the
    /// dereferencing note in "yaml-schema.md").
    ///
    /// Distinct from `prefixes`: a prefix says how to *write* a name in
    /// this file, an import says whose vocabulary is *in scope* when
    /// checking it. Both are usually needed together.
    #[serde(default)]
    pub imports: Vec<String>,
    #[serde(default)]
    pub classes: Vec<ClassSource>,
    #[serde(default)]
    pub relationships: Vec<RelationshipSource>,
    #[serde(default)]
    pub enums: Vec<EnumSource>,
}

/// One `classes:` entry — an element type as authored, pre-inheritance-
/// resolution.
#[derive(Debug, Deserialize)]
pub struct ClassSource {
    pub name: String,
    #[serde(default)]
    pub extends: Option<String>,
    #[serde(default)]
    pub properties: Vec<PropertySource>,
}

/// One property on a `ClassSource`.
#[derive(Debug, Deserialize)]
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
#[derive(Debug, Deserialize)]
pub struct RelationshipSource {
    pub name: String,
    pub source: Vec<String>,
    pub target: Vec<String>,
}

/// One `enums:` entry — a named set of permissible values.
#[derive(Debug, Deserialize)]
pub struct EnumSource {
    pub name: String,
    pub values: Vec<String>,
}
