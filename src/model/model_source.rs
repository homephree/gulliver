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
pub struct ModelSource {
    pub id: String,
    /// Base IRI this model's own element/relationship ids are appended to.
    pub namespace: String,
    /// Schema file paths this model is based on, resolved relative to
    /// *this file's own directory* (portable regardless of `model check`'s
    /// working directory). Each entry is a two-part string, `"<default|
    /// label>:<path>"`, split on the first colon only: exactly one
    /// entry must say the literal keyword `default` (a bare `type:`
    /// resolves against it); every other entry supplies its own label,
    /// **chosen by this model, not borrowed from the schema's own
    /// `prefix:` header** — `type: fhir:Patient` reaches whichever entry
    /// said `fhir`. This self-declared-label design mirrors how a
    /// schema's own `references:` map already lets it invent a local label
    /// for *another* schema's vocabulary (`schema_source.rs`) — it means
    /// two independently-authored schemas that happen to declare the same
    /// `prefix:` header can still be composed by one model, since the
    /// model no longer inherits either one's self-declared label.
    /// `workspace.rs`'s `derive_prefixes_from_schemas` parses this grammar and
    /// populates `prefixes`/`default` below from it; this field itself is
    /// never read by `model_compile.rs`. Two entries choosing the same
    /// label for two *different* schemas is rejected (not silently
    /// shadowed); the same label naming the same schema twice is harmless.
    /// These schemas are also what `model check` validates this model
    /// against, without needing `--schema` at all — see that flag's own
    /// doc comment for how it adds to this list.
    #[serde(default)]
    pub schemas: Vec<String>,
    /// Derived from `schemas` immediately after this file is loaded (see
    /// `workspace.rs`'s `derive_prefixes_from_schemas`), never read directly from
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
    /// `Workspace::load_model_tree` discovers and ingests every path named
    /// here automatically — there's no `--model` flag; this field is the
    /// only way one model composes with another.
    ///
    /// Unlike `schemas` above, a bare entry (just a path) stays legal here
    /// — there's no `default` keyword to require, since a model already
    /// has an unambiguous default for bare ids (its own `namespace`,
    /// unchanged) — but only if that import's own `namespace` actually
    /// *is* this model's own: a bare id is always resolved by
    /// concatenating this model's own namespace, never a search, so
    /// `workspace.rs`'s `derive_import_labels` rejects a bare entry whose namespace
    /// differs. An entry may *optionally* take the two-part form,
    /// `"<label>:<path>"`, to make that import reachable by label from
    /// `source:`/`target:`/`retract:` (`label:id`) even when this model's
    /// own `namespace` differs from the imported one's — see those
    /// fields' doc comments. A label only reaches a *direct* entry in
    /// this list, not anything reached only transitively through it.
    /// Duplicate labels within one model's own `imports:` are rejected the
    /// same way duplicate `schemas:` labels are.
    ///
    /// A schema need is declared via `schemas` above instead — the two
    /// lists are genuinely separate fields, resolved differently (schema
    /// header vs. full model ingest). This is what makes a plain model and
    /// a change set the same kind of file: a model whose only content is
    /// `imports: [baseline.yaml]` is a change set with nothing added or
    /// retracted yet.
    #[serde(default)]
    pub imports: Vec<String>,
    /// Derived from `imports` immediately after this file is loaded (see
    /// `workspace.rs`'s `derive_import_labels`) — the model-import mirror of
    /// `prefixes`: `label -> that import's own namespace`, for entries
    /// that opted into the two-token form. `#[serde(skip)]` for the same
    /// reason `prefixes`/`default` are.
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
    #[serde(default)]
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
    #[serde(default)]
    pub retract: Vec<String>,
    #[serde(default)]
    pub elements: Vec<ElementSource>,
    #[serde(default)]
    pub relationships: Vec<RelationshipSource>,
}

/// One `elements:` entry — an instance of a class declared under one of
/// this file's `prefixes`.
#[derive(Debug, Clone, Deserialize, Serialize)]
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
#[derive(Debug, Clone, Deserialize, Serialize)]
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
}
