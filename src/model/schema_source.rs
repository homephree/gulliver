//! The YAML/JSON-facing shape of a schema, before it is compiled to RDF.
//! See "RDF wrapping design.md" for the mapping onto RDF/SHACL.
//!
//! These are *pre-validation, as-authored* shapes — deserialize targets only
//! (`Deserialize`, no `Serialize`), never printed or round-tripped. They are
//! compiled (`turtle::compile_to_turtle`) and checked (`checks::check_schema`)
//! into the *post-validation domain handle*, `Schema` in `mod.rs`.

use serde::Deserialize;

/// Top-level deserialization target for one schema YAML/JSON file.
#[derive(Debug, Deserialize)]
pub struct SchemaSource {
    pub id: String,
    pub version: String,
    /// Base IRI for this schema's vocabulary; local names below are appended to it.
    pub namespace: String,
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
