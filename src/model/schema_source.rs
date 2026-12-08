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
#[serde(deny_unknown_fields)]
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
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::model::entry::deserialize_entries"
    )]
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
    /// The `package` of every class in this file that does not state its own —
    /// one line instead of one per class. Applies to this file's classes only
    /// (each part of an id has its own), and is applied when the schema is
    /// compiled, so `describe` still shows only what was authored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<ClassSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relationships: Vec<RelationshipSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enums: Vec<EnumSource>,
    /// Classes and relationship types this id no longer has: each a name, bare for one of this id's own
    /// (declared by an earlier part) or `label:Name` for one it imports. Applied in library order, like a
    /// model's `retract:` (`dev_log/Retraction.md`, section 4): it removes what the imports and earlier parts
    /// declare, and a declaration in the same part or a later one stands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retract: Vec<String>,
    /// Properties this id no longer has, each `{class: Name, property: name}`; `class` may name a
    /// relationship type. The class keeps its other properties.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unset: Vec<SchemaUnsetSource>,
}

/// One `unset:` entry of a schema: a property declaration to take away from a class or relationship type.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaUnsetSource {
    /// The class or relationship type, written as in `retract:`.
    #[serde(alias = "relationship")]
    pub class: String,
    /// The property's name: bare for one declared in the class's own schema, `label:name` otherwise.
    pub property: String,
}

/// One `classes:` entry — an element type as authored, pre-inheritance-
/// resolution.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ClassSource {
    pub name: String,
    /// The class(es) this one specialises: a single name, or a list for
    /// multiple inheritance (`extends: [A, B]`). Each may be qualified
    /// (`label:Name`). Compiles to one `rdfs:subClassOf` per parent.
    #[serde(
        default,
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub extends: Vec<String>,
    /// A grouping class that is never the type of an element itself: elements are
    /// instances of its concrete subclasses. `check` reports an element typed with
    /// an abstract class. Compiled to `gul:abstract true`; RDF and SHACL have no
    /// such notion of their own.
    #[serde(default, rename = "abstract", skip_serializing_if = "is_false")]
    pub r#abstract: bool,
    /// Where this class sits in its source's own organisation — free text,
    /// conventionally `Domain::View` (UAF's `Operational::Structure`).
    /// Compiled to `gul:package`, which `view` templates can select on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    /// What this is, in prose — documentation only; compiled to `rdfs:comment`
    /// (`sh:description` on a property) and never checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<PropertySource>,
}

/// One property on a `ClassSource`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PropertySource {
    pub name: String,
    /// `"string"`, `"integer"`, `"boolean"`, `"decimal"`, `"date"` (`YYYY`,
    /// `YYYY-MM` or `YYYY-MM-DD`), `"datetime"` (`YYYY-MM-DDThh:mm[:ss][Z|±hh:mm]`),
    /// or the name of a class/enum declared elsewhere in this schema.
    pub range: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub multivalued: bool,
    /// What this is, in prose — documentation only; compiled to `rdfs:comment`
    /// (`sh:description` on a property) and never checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// One `relationships:` entry — a named relationship type with its permitted
/// source and target element types.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RelationshipSource {
    pub name: String,
    pub source: Vec<String>,
    pub target: Vec<String>,
    /// Properties each relationship of this type may carry (a start date, a strength): the same
    /// declaration as a class's, written on the relationship entry in a model.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<PropertySource>,
    /// What this is, in prose — documentation only; compiled to `rdfs:comment`
    /// (`sh:description` on a property) and never checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// One `enums:` entry — a named set of permissible values.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EnumSource {
    pub name: String,
    pub values: Vec<String>,
    /// Optional prose for individual values, keyed by value — documentation
    /// only, like `description`; a key that names no value is ignored.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub value_descriptions: BTreeMap<String, String>,
    /// What this is, in prose — documentation only; compiled to `rdfs:comment`
    /// (`sh:description` on a property) and never checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Accepts `field: Name` or `field: [Name, Other]`.
fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }
    Ok(match OneOrMany::deserialize(d)? {
        OneOrMany::One(one) => vec![one],
        OneOrMany::Many(many) => many,
    })
}
