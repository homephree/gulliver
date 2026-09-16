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

use serde::Deserialize;
use std::collections::BTreeMap;

/// Top-level deserialization target for one model YAML/JSON file.
#[derive(Debug, Deserialize)]
pub struct ModelSource {
    pub id: String,
    /// Base IRI this model's own element/relationship ids are appended to.
    pub namespace: String,
    /// Schema file paths this model is based on, resolved relative to
    /// *this file's own directory* (portable regardless of `model check`'s
    /// working directory) — in order, since the **first** one is this
    /// model's implicit default (a bare `type:` resolves against it; every
    /// other listed schema's own prefix label qualifies a reference to it,
    /// e.g. `type: fhir:Patient`). `ArchitectureGraph::derive_prefixes_from_schemas`
    /// reads each one's own `id`/`prefixes`/`default` header — not a full
    /// compile or check — and populates `prefixes`/`default` below from
    /// them; this field itself is never read by `model_compile.rs`. Two
    /// schemas that happen to use the same internal label can't both be
    /// named here (reported, not silently shadowed) — see "yaml-model.md".
    /// These schemas are also what `model check` validates this model
    /// against, without needing `--schema` at all — see that flag's own
    /// doc comment for how it still adds to (or, with `--noimport`,
    /// narrows) this list.
    #[serde(default)]
    pub schemas: Vec<String>,
    /// Derived from `schemas` immediately after this file is loaded (see
    /// `ArchitectureGraph::ingest_model_yaml`), never read directly from
    /// YAML — `#[serde(skip)]` so a model file that still tried to declare
    /// `prefixes`/`default` itself would simply have them ignored rather
    /// than erroring, and so `model_compile.rs`'s own resolution logic
    /// (`resolved_reference`, `split_qualified`) needs no change at all:
    /// it only ever reads these two fields, indifferent to how they came
    /// to be populated.
    #[serde(skip)]
    pub prefixes: BTreeMap<String, String>,
    #[serde(skip)]
    pub default: String,
    /// Other model *files* this model composes data from (Phase 5),
    /// resolved relative to this file's own directory — the same
    /// convention as `schemas` above, just naming models instead of
    /// schemas: that model's elements and relationships, and everything it
    /// in turn imports, join this model's own view before checking.
    /// `ArchitectureGraph::load_models` discovers and ingests every path
    /// named here automatically — no `--model` flag needed for the common
    /// case, mirroring exactly how `schemas` removed the need for
    /// `--schema`. `--model` still exists, purely additive: a way to make
    /// an extra model available (for ad hoc composition at the command
    /// line) without editing this file to reference it.
    ///
    /// A schema need is declared via `schemas` above instead — the two
    /// lists are genuinely separate fields, resolved differently (schema
    /// header vs. full model ingest). This is what makes a plain model and
    /// a change set the same kind of file: a model whose only content is
    /// `imports: [baseline.yaml]` is a change set with nothing added or
    /// retracted yet.
    #[serde(default)]
    pub imports: Vec<String>,
    /// Free-text provenance notes — a record of the commands or reasoning
    /// that produced this model/change set from whatever it imports (e.g.
    /// `["retracted epic-epr (cascade)", "added cerner-epr-a"]`). Not
    /// interpreted or replayed by anything today: purely carried through to
    /// `Model::log` and printed in `ModelCheckSummary`, so a change set
    /// built by hand or by a future REPL export can say how it came to be,
    /// alongside the `imports`/`retract` that say what it actually is. See
    /// `PHASE-5.md`.
    #[serde(default)]
    pub log: Vec<String>,
    /// Element or relationship ids, from this model's own resolved import
    /// closure, whose triples should be excluded from the view before
    /// checking — see `PHASE-5.md` and "yaml-model.md"'s `retract:`
    /// section for the full design. Resolved to literal triples (the same
    /// subject/predicate/object being removed, not a bespoke marker) once
    /// the closure is loaded — see `change_set::resolve_retractions`.
    /// Optional, defaults to `[]`: a model with nothing retracted is
    /// exactly today's ordinary model, unchanged.
    #[serde(default)]
    pub retract: Vec<String>,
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
