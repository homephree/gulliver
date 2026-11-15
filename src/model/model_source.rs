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
//! `namespace` is this model's own *identity* space (where element/
//! relationship ids live — nothing else uses it) — a genuinely different
//! thing from `schemas`, which names *vocabulary*: the schema files a
//! `type:` reference resolves against. See "yaml-model.md" for the full
//! explanation and worked examples.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Top-level deserialization target for one model YAML/JSON file — also
/// `Serialize`, so `run_describe_command` (`lib.rs`) can render one
/// straight back out as YAML for the REPL/MCP `describe <path>` command.
/// A change set is just a model file like any other (its own `imports:`/
/// `retract:` do everything composition needs) — authored directly, by
/// hand or by an agent, not built up through a REPL/MCP command. The
/// derived fields (`prefixes`, `default`, `import_prefixes`) are
/// `#[serde(skip)]`, which applies to serialization too, so they never
/// appear when a file is described — only what was actually authored
/// round-trips.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ModelSource {
    pub id: String,
    /// Base IRI this model's own element/relationship ids are appended to.
    /// Optional: omitted, it is derived from the id
    /// (`https://humphries.tech/model/<id>#`). Parts of one id must agree on
    /// a stated namespace; a part that omits it takes the id's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub namespace: String,
    /// Schemas this model is based on, by id: each entry is
    /// `"<default|label>:@<id>"`, split on the first `:@`. Exactly one entry
    /// must say the literal keyword `default` (a bare `type:` resolves
    /// against it); every other entry supplies its own label, **chosen by
    /// this model** — `type: fhir:Patient` reaches whichever entry said
    /// `fhir`. A label maps to exactly one id. These schemas are also what
    /// the model is checked against. Resolved through the library path; see
    /// `dev_log/PHASE-9.md`.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::model::entry::deserialize_entries"
    )]
    pub schemas: Vec<String>,
    /// Derived from `schemas` by the workspace before compiling (never read
    /// from YAML): `label -> schema namespace`, and the label standing for
    /// `default`. `#[serde(skip)]`, so a described file shows only what was
    /// authored.
    #[serde(skip)]
    pub prefixes: BTreeMap<String, String>,
    #[serde(skip)]
    pub default: String,
    /// Other models, by id, this model composes data from: each entry is
    /// `"<label>:@<id>"` — or `"@<id>"`, in which case the label is the id.
    /// That id's elements and relationships (everything its parts declare,
    /// and what it in turn imports) join this model's view. The label is a
    /// local name for that one id: `target: hosp:summary-service` reaches the
    /// import labelled `hosp`. Scope is explicit and not transitive. A bare
    /// reference means this model's own id (all its parts).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::model::entry::deserialize_entries"
    )]
    pub imports: Vec<String>,
    /// Derived from `imports` by the workspace before compiling:
    /// `label -> that id's namespace`. `#[serde(skip)]` for the same reason
    /// `prefixes` is.
    #[serde(skip)]
    pub import_prefixes: BTreeMap<String, String>,
    /// Free-text provenance notes — a record of the commands or reasoning
    /// that produced this model/change set from whatever it imports (e.g.
    /// `["retracted epic-epr (cascade)", "added cerner-epr-a"]`). Not
    /// interpreted or replayed by anything today: purely carried through to
    /// `Model::log` and printed in `ModelCheckSummary`, so a change set
    /// built by hand or by a future REPL export can say how it came to be,
    /// alongside the `imports`/`retract` that say what it actually is. See
    /// `dev_log/PHASE-5.md`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<String>,
    /// Element or relationship ids, from this model's own resolved import
    /// closure, whose triples should be excluded from the view before
    /// checking — see `dev_log/PHASE-5.md` and "yaml-model.md"'s `retract:`
    /// section for the full design. Resolved to literal triples (the same
    /// subject/predicate/object being removed, not a bespoke marker) once
    /// the closure is loaded — see `change_set::resolve_retractions`. Each
    /// entry may be a bare id (resolved against this model's own
    /// `namespace`) or `label:id` (resolved against a labeled `imports:`
    /// entry's own namespace instead — see that field's doc comment).
    /// Optional, defaults to `[]`: a model with nothing retracted is
    /// exactly today's ordinary model, unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retract: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<ElementSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relationships: Vec<RelationshipSource>,
    /// Element-valued property links added *to elements declared elsewhere*: another part
    /// of this id, or an import. A link on an element declared in this file is written under
    /// that element's `references:` instead. A link has no identity of its own, so it is
    /// taken back only by retracting its source element.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<LinkSource>,
}

/// One `links:` entry: `source`'s `property` is `target`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LinkSource {
    /// An element id: bare (this model's own namespace) or `label:id` (an import).
    pub source: String,
    /// A property name declared by the schema, bare (the default schema) or `label:name`.
    pub property: String,
    /// Same resolution rule as `source`.
    pub target: String,
}

/// One `elements:` entry — an instance of a class declared under one of
/// this file's `prefixes`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ElementSource {
    pub id: String,
    /// A class name, optionally qualified (`prefix:LocalName`); bare names
    /// resolve against `ModelSource::default`. Resolved to a full IRI in
    /// `model_compile::compile_to_turtle` — see that module's doc comment
    /// for what "resolved" means here (never rejected, always produces
    /// *some* IRI).
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, Vec<String>>,
    /// Properties whose value is another element: property name -> ids (a bare id
    /// in this model, or `label:id` from an import). The schema declares such a
    /// property with a class as its `range`. Emitted as a direct triple to the
    /// element, not as a literal, so a query follows it without a relationship node.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub references: BTreeMap<String, Vec<String>>,
}

/// One `relationships:` entry — an instance of a relationship type declared
/// under one of this file's `prefixes`, connecting two elements declared
/// elsewhere in *this* model file (not the schema).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RelationshipSource {
    pub id: String,
    #[serde(rename = "type")]
    pub type_name: String,
    /// A bare id resolves against this model's own `namespace`;
    /// `label:id` resolves against a labeled `imports:` entry's own
    /// namespace instead — see that field's doc comment.
    pub source: String,
    /// Same resolution rule as `source` above.
    pub target: String,
    /// Literal-valued properties of the relationship, as on an element (the schema declares them
    /// on the relationship type).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, Vec<String>>,
    /// Properties whose value is an element, as on an element.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub references: BTreeMap<String, Vec<String>>,
}
