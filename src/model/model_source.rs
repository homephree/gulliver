//! The YAML/JSON-facing shape of a model, before it is compiled to RDF. The
//! model-side mirror of `schema_source.rs`.
//!
//! Property values are always written as a list — even a single-valued
//! property — so this file's types don't need to know per-property
//! cardinality (that's a schema fact, checked later at the RDF level by
//! `checks::check_model` against the schema's `sh:minCount`/`sh:maxCount`).
//! Values are always plain strings: reference-typed properties (a schema
//! property whose `range` is another class) aren't populated this way in
//! Phase 3 — connect two elements with a `relationships:` entry instead. See
//! "yaml-model.md" for the on-disk shape and this limitation in context.
//!
//! `namespace` and `prefixes`/`default` are two genuinely different things,
//! kept separate deliberately: `namespace` is this model's own *identity*
//! space (where element/relationship ids live — nothing else uses it),
//! while `prefixes`/`default` name *vocabulary* — the schema(s) a `type:`
//! reference resolves against. Conflating them would make the common case
//! *more* verbose, not less: whichever one wasn't `default` would need every
//! reference qualified. See "yaml-model.md" for the full explanation.

use serde::Deserialize;
use std::collections::BTreeMap;

/// Top-level deserialization target for one model YAML/JSON file.
#[derive(Debug, Deserialize)]
pub struct ModelSource {
    pub id: String,
    /// Base IRI this model's own element/relationship ids are appended to.
    pub namespace: String,
    /// Named namespaces a `type:` reference may be qualified against
    /// (`prefix:LocalName`); an unqualified `LocalName` implies `default`.
    pub prefixes: BTreeMap<String, String>,
    /// Which key in `prefixes` is implicit for an unqualified `type:` name.
    pub default: String,
    /// Schema `id`s this model declares it needs. Unlike a schema's
    /// `imports` (which widens what that schema's own shapes may
    /// reference), a model's imports are a *presence check*: `model check`
    /// verifies each named schema — and everything it transitively imports
    /// — was actually supplied via `--schema`, so forgetting one is a clear
    /// diagnostic rather than a pile of "undeclared type" errors. The model
    /// is still checked against every schema given.
    #[serde(default)]
    pub imports: Vec<String>,
    #[serde(default)]
    pub elements: Vec<ElementSource>,
    #[serde(default)]
    pub relationships: Vec<RelationshipSource>,
}

/// One `elements:` entry — an instance of a class declared under one of
/// this file's `prefixes`.
#[derive(Debug, Deserialize)]
pub struct ElementSource {
    pub id: String,
    /// A class name, optionally qualified (`prefix:LocalName`); bare names
    /// resolve against `ModelSource::default`. Resolved to a full IRI in
    /// `model_compile::compile_to_turtle` — see that module's doc comment
    /// for what "resolved" means here (never rejected, always produces
    /// *some* IRI).
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(default)]
    pub properties: BTreeMap<String, Vec<String>>,
}

/// One `relationships:` entry — an instance of a relationship type declared
/// under one of this file's `prefixes`, connecting two elements declared
/// elsewhere in *this* model file (not the schema).
#[derive(Debug, Deserialize)]
pub struct RelationshipSource {
    pub id: String,
    #[serde(rename = "type")]
    pub type_name: String,
    pub source: String,
    pub target: String,
}
