//! The YAML/JSON-facing shape of a schema, before it is compiled to RDF.
//! See "RDF wrapping design.md" for the mapping onto RDF/SHACL.

use serde::Deserialize;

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

#[derive(Debug, Deserialize)]
pub struct ClassSource {
    pub name: String,
    #[serde(default)]
    pub extends: Option<String>,
    #[serde(default)]
    pub properties: Vec<PropertySource>,
}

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

#[derive(Debug, Deserialize)]
pub struct RelationshipSource {
    pub name: String,
    pub source: Vec<String>,
    pub target: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct EnumSource {
    pub name: String,
    pub values: Vec<String>,
}
