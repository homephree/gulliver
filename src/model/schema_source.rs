//! The YAML/JSON-facing shape of a schema, before it is compiled to RDF.
//! See "dev_log/RDF wrapping design.md" for the mapping onto RDF/SHACL.
//!
//! These are *pre-validation, as-authored* shapes. They are compiled
//! (`turtle::compile_to_turtle`) and checked (`checks::check_schema`) into
//! the *post-validation domain handle*, `Schema` in `mod.rs` — but they're
//! also `Serialize`, so `run_describe_command` (`lib.rs`) can render one
//! straight back out as YAML for the REPL/MCP `describe <path>` command.
//! The derived fields (`prefixes`, `default`) stay `#[serde(skip)]`, which
//! applies to serialization too, so a described schema shows only what was
//! actually authored.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Top-level deserialization target for one schema YAML/JSON file.
///
/// A schema file is one *part* of the schema named by `id` (see
/// `dev_log/PHASE-9.md`): every file declaring the same id is unioned.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SchemaSource {
    pub id: String,
    /// This schema's own base IRI — every class/relationship/enum it
    /// *declares* lives here. Optional: when omitted it is derived from the
    /// id (`https://humphries.tech/schema/<id>#`, see `derive_namespace`).
    /// A published vocabulary should state it, since renaming the id would
    /// otherwise change every derived IRI. Parts of one id must agree on a
    /// stated namespace.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub namespace: String,
    /// Schemas whose vocabulary this one's declarations may reference
    /// (`extends:`, `source:`/`target:`, property `range:`), each written
    /// `"<label>:@<id>"` — or `"@<id>"`, in which case the label is the id.
    /// The label is this file's own local name for that id: `extends:
    /// arch:Node` reaches the entry labelled `arch`. Scope is explicit and
    /// not transitive; the check still sees the whole closure.
    #[serde(default)]
    pub imports: Vec<String>,
    /// Derived by the workspace before compiling (never read from YAML):
    /// `label -> namespace` for this schema's own declarations (the
    /// reserved label `default`) and each import. `#[serde(skip)]` so
    /// `turtle.rs`'s resolution logic needs no change, indifferent to how
    /// these got populated.
    #[serde(skip)]
    pub prefixes: BTreeMap<String, String>,
    #[serde(skip)]
    pub default: String,
    #[serde(default)]
    pub classes: Vec<ClassSource>,
    #[serde(default)]
    pub relationships: Vec<RelationshipSource>,
    #[serde(default)]
    pub enums: Vec<EnumSource>,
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
