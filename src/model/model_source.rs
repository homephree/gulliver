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
    /// Element or relationship ids this part takes away, whole, from what
    /// the id's imports and its earlier parts assert (`dev_log/Retraction.md`,
    /// "yaml-model.md"'s `retract:` section). An id is bare (this model's own
    /// `namespace`) or `label:id` (a labelled `imports:` entry). Resolved once
    /// the closure is loaded, in `change_set`. Optional, defaults to `[]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retract: Vec<String>,
    /// Property values this part takes away from an element that stays: every
    /// value of a property, or one. The opposite of `properties:`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unset: Vec<UnsetSource>,
    /// Links this part takes away, each written as the `links:` or
    /// `references:` entry that made it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unlink: Vec<LinkSource>,
    /// Imported elements an earlier part of this id retracted (whole or in
    /// part) that this part puts back. Ids, as in `retract:`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub restore: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<ElementSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relationships: Vec<RelationshipSource>,
    /// Element-valued property links added *to elements declared elsewhere*: another part
    /// of this id, or an import. A link on an element declared in this file is written under
    /// that element's `references:` instead. A link has no identity of its own: a later part
    /// takes it back with the same entry under `unlink:`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<LinkSource>,
}

/// One `unset:` entry: `id`'s `property` loses `value`, or every value when none is given.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UnsetSource {
    /// An element or relationship id: bare, or `label:id`.
    pub id: String,
    /// A property name declared by the schema: bare (the default schema) or
    /// `label:name`, the rule `links:` follows.
    pub property: String,
    /// One value, read as text like a property value. Left out, every value goes.
    #[serde(
        default,
        deserialize_with = "optional_scalar",
        skip_serializing_if = "Option::is_none"
    )]
    pub value: Option<String>,
}

/// One scalar read as text, as a property value is.
fn optional_scalar<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let mut values = OneOrMany::deserialize(d)?.into_vec();
    if values.len() == 1 {
        Ok(values.pop())
    } else {
        Err(serde::de::Error::custom(
            "`value` is one value; write one `unset:` entry for each",
        ))
    }
}

/// One `links:` or `unlink:` entry: `source`'s `property` is (or is no longer) `target`.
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
    ///
    /// One name, or a list of them (`type: [Objective, Need]`): the first is the element's primary type, which says whose
    /// namespace its bare property keys are in; every one is an `rdf:type` of it.
    #[serde(
        rename = "type",
        deserialize_with = "one_or_many",
        serialize_with = "serialize_types"
    )]
    pub types: Vec<String>,
    #[serde(
        default,
        deserialize_with = "values_map",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub properties: BTreeMap<String, Vec<String>>,
    /// Properties whose value is another element: property name -> ids (a bare id
    /// in this model, or `label:id` from an import). The schema declares such a
    /// property with a class as its `range`. Emitted as a direct triple to the
    /// element, not as a literal, so a query follows it without a relationship node.
    #[serde(
        default,
        deserialize_with = "values_map",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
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
    #[serde(
        default,
        deserialize_with = "values_map",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub properties: BTreeMap<String, Vec<String>>,
    /// Properties whose value is an element, as on an element.
    #[serde(
        default,
        deserialize_with = "values_map",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub references: BTreeMap<String, Vec<String>>,
}

/// Accepts `"x"` or `["x", "y"]`.
fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(OneOrMany::deserialize(d)?.into_vec())
}

/// A map whose values are each `"x"` or `["x", "y"]`: a property written with one value needs no brackets.
fn values_map<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
    Ok(BTreeMap::<String, OneOrMany>::deserialize(d)?
        .into_iter()
        .map(|(key, values)| (key, values.into_vec()))
        .collect())
}

/// One value or a list of them, each a scalar read as text (`7`, `true` and `2019-04` are all fine).
struct OneOrMany(Vec<String>);

impl OneOrMany {
    fn into_vec(self) -> Vec<String> {
        self.0
    }
}

impl<'de> Deserialize<'de> for OneOrMany {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::{SeqAccess, Visitor};
        struct Many;
        impl<'de> Visitor<'de> for Many {
            type Value = OneOrMany;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a value, or a list of values")
            }
            fn visit_str<E>(self, v: &str) -> Result<OneOrMany, E> {
                Ok(OneOrMany(vec![v.to_string()]))
            }
            fn visit_i64<E>(self, v: i64) -> Result<OneOrMany, E> {
                Ok(OneOrMany(vec![v.to_string()]))
            }
            fn visit_u64<E>(self, v: u64) -> Result<OneOrMany, E> {
                Ok(OneOrMany(vec![v.to_string()]))
            }
            // A bare number keeps its shortest form (`1.10` reads as `1.1`); quote it to keep it as written.
            fn visit_f64<E>(self, v: f64) -> Result<OneOrMany, E> {
                Ok(OneOrMany(vec![v.to_string()]))
            }
            fn visit_bool<E>(self, v: bool) -> Result<OneOrMany, E> {
                Ok(OneOrMany(vec![v.to_string()]))
            }
            // The elements are read as text, so each keeps the form it was written in.
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<OneOrMany, A::Error> {
                let mut out = Vec::new();
                while let Some(value) = seq.next_element::<String>()? {
                    out.push(value);
                }
                Ok(OneOrMany(out))
            }
        }
        d.deserialize_any(Many)
    }
}

/// One type is written as a plain name, several as a list.
fn serialize_types<S: serde::Serializer>(types: &[String], s: S) -> Result<S::Ok, S::Error> {
    match types {
        [one] => s.serialize_str(one),
        many => serde::Serialize::serialize(many, s),
    }
}
