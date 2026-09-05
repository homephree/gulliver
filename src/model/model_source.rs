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

use serde::Deserialize;
use std::collections::BTreeMap;

/// Top-level deserialization target for one model YAML/JSON file.
#[derive(Debug, Deserialize)]
pub struct ModelSource {
    pub id: String,
    /// Base IRI this model's element/relationship ids are appended to —
    /// the model-side equivalent of `SchemaSource::namespace`.
    pub namespace: String,
    #[serde(default)]
    pub elements: Vec<ElementSource>,
    #[serde(default)]
    pub relationships: Vec<RelationshipSource>,
}

/// One `elements:` entry — an instance of a class declared in one of the
/// schemas this model is checked against (via `--schema`, not a field here;
/// see "yaml-model.md" on why the mapping is a command-line concern).
#[derive(Debug, Deserialize)]
pub struct ElementSource {
    pub id: String,
    /// The local name of a class declared in one of the given schemas —
    /// resolved (and disambiguated, if more than one schema declares the
    /// same local name) in `model_compile::compile_to_turtle`.
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(default)]
    pub properties: BTreeMap<String, Vec<String>>,
}

/// One `relationships:` entry — an instance of a relationship type declared
/// in one of the given schemas, connecting two elements declared elsewhere
/// in *this* model file (not the schema).
#[derive(Debug, Deserialize)]
pub struct RelationshipSource {
    pub id: String,
    #[serde(rename = "type")]
    pub type_name: String,
    pub source: String,
    pub target: String,
}
