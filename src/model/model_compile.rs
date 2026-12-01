//! Compiles a `ModelSource` (YAML-facing) into Turtle text.
//!
//! Deliberately does the *least* work necessary to produce valid RDF, and
//! nothing more — it is a translator, not a validator. Type resolution
//! (`resolved_reference`) is pure string concatenation against this file's
//! own declared `prefixes` — no lookup against any loaded `Schema` at all.
//! Whether a resolved type actually exists in whatever `--schema` files are
//! given at `model check` time is entirely `checks::check_model`'s
//! question, the same pass that's the *only* thing validating a
//! hand-authored Turtle model (which has no compile step at all). One
//! validation path, not two: see the "one validation path, not two"
//! principle in `CLAUDE.md`.
//!
//! Output uses `@prefix`-qualified CURIEs (`arch:Capability`), not full
//! bracketed IRIs, using the exact labels the model's own `prefixes:` map
//! declares — this is purely a readability choice for the emitted Turtle
//! text: a CURIE and the full IRI it expands to parse to the identical RDF
//! term, so nothing downstream (`checks::check_model`) can tell the
//! difference. See "dev_log/RDF wrapping design.md".
//!
//! What *does* stay a hard compile-time check is narrower than any of that:
//! checks needed so the output is even valid, safe RDF — not business-logic
//! checks. RDF is a set, so a duplicate id would silently vanish into one
//! triple rather than being caught as the authoring mistake it is; an id,
//! property name, or `type:` reference containing characters that break
//! Turtle syntax would corrupt the output outright. Both are
//! translation-correctness concerns, not schema conformance ones.

use crate::diagnostic::Diagnostic;
use crate::model::model_source::ModelSource;
use crate::model::turtle::{is_valid_label, is_valid_local_name, turtle_string_literal};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

/// Element/relationship *ids* are instance identifiers, not type names —
/// unlike a schema's class/relationship/property names (`is_valid_local_name`,
/// documented as ASCII-alnum-and-underscore-only in "yaml-schema.md"),
/// they're commonly natural kebab-case (e.g. `cap-integrated-record`, per
/// "dev_log/Example of design.md"), which Turtle's own local-name grammar allows.
/// So model ids get their own, slightly more permissive rule: still no
/// leading hyphen (Turtle disallows that too), but `-` is fine after the
/// first character.
fn is_valid_model_id(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Compiles a model source into Turtle. The only things checked up front
/// are syntax-safety concerns (see the module doc comment) — not whether
/// `type:` references are actually meaningful.
pub fn compile_to_turtle(source: &ModelSource) -> Result<String, Vec<Diagnostic>> {
    let mut diagnostics = Vec::new();

    // A non-empty `default` that isn't in `prefixes` is a genuine
    // authoring mistake — every bare reference in the file would be
    // meaningless — so it's still a hard compile-time error. An *empty*
    // `default` (and empty `prefixes`) means `schemas:` named nothing at
    // all: not necessarily a mistake (a model can be empty and legitimately
    // schema-less, e.g. one under construction), so it's not rejected here
    // — any bare `type:` in that case just falls through to the ordinary
    // unresolved-placeholder path in `resolved_reference`, exactly like an
    // unrecognized prefix, deferred to `checks::check_model` downstream.
    if !source.default.is_empty() && !source.prefixes.contains_key(source.default.as_str()) {
        diagnostics.push(Diagnostic::new(format!(
            "default prefix {:?} is not declared in `prefixes`",
            source.default
        )));
    }

    let mut ids: HashSet<&str> = HashSet::new();

    for element in &source.elements {
        if !is_valid_model_id(&element.id) {
            diagnostics.push(Diagnostic::new(format!(
                "element id {:?} is not a valid identifier",
                element.id
            )));
            continue;
        }
        if !ids.insert(element.id.as_str()) {
            diagnostics.push(Diagnostic::new(format!("duplicate id: {}", element.id)));
        }
        if element.types.is_empty() {
            diagnostics.push(Diagnostic::new(format!(
                "element {:?} has no type",
                element.id
            )));
        }
        for type_name in &element.types {
            check_reference_is_safe(type_name, &source.default, &mut diagnostics, || {
                format!("type {type_name:?} on element {:?}", element.id)
            });
        }
        for (property_name, targets) in &element.references {
            for target in targets {
                check_endpoint_is_safe(target, &mut diagnostics, || {
                    format!(
                        "reference {target:?} in {property_name:?} on element {:?}",
                        element.id
                    )
                });
            }
        }
        check_property_keys(
            element.properties.keys().chain(element.references.keys()),
            "element",
            &element.id,
            source,
            &mut diagnostics,
        );
    }

    for relationship in &source.relationships {
        check_property_keys(
            relationship
                .properties
                .keys()
                .chain(relationship.references.keys()),
            "relationship",
            &relationship.id,
            source,
            &mut diagnostics,
        );
        for (property_name, targets) in &relationship.references {
            for target in targets {
                check_endpoint_is_safe(target, &mut diagnostics, || {
                    format!(
                        "reference {target:?} in {property_name:?} on relationship {:?}",
                        relationship.id
                    )
                });
            }
        }
        if !is_valid_model_id(&relationship.id) {
            diagnostics.push(Diagnostic::new(format!(
                "relationship id {:?} is not a valid identifier",
                relationship.id
            )));
            continue;
        }
        if !ids.insert(relationship.id.as_str()) {
            diagnostics.push(Diagnostic::new(format!(
                "duplicate id: {}",
                relationship.id
            )));
        }
        check_reference_is_safe(
            &relationship.type_name,
            &source.default,
            &mut diagnostics,
            || {
                format!(
                    "type {:?} on relationship {:?}",
                    relationship.type_name, relationship.id
                )
            },
        );
        check_endpoint_is_safe(&relationship.source, &mut diagnostics, || {
            format!(
                "source {:?} on relationship {:?}",
                relationship.source, relationship.id
            )
        });
        check_endpoint_is_safe(&relationship.target, &mut diagnostics, || {
            format!(
                "target {:?} on relationship {:?}",
                relationship.target, relationship.id
            )
        });
    }

    for link in &source.links {
        let describe = || format!("link {} -{}-> {}", link.source, link.property, link.target);
        let (prefix, local) = split_qualified(&link.property, &source.default);
        if !is_valid_label(prefix) || !is_valid_local_name(local) {
            diagnostics.push(Diagnostic::new(format!(
                "property {:?} in {} is not a valid identifier",
                link.property,
                describe()
            )));
        }
        check_endpoint_is_safe(&link.source, &mut diagnostics, || {
            format!("source {:?} in {}", link.source, describe())
        });
        check_endpoint_is_safe(&link.target, &mut diagnostics, || {
            format!("target {:?} in {}", link.target, describe())
        });
    }

    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }

    Ok(emit_turtle(source))
}

/// A `type:` reference may be qualified (`prefix:LocalName`); this only
/// checks that both parts are safe to embed in Turtle — *not* that the
/// prefix is declared or the name exists anywhere. See the module doc
/// comment: that judgment is deferred to `checks::check_model` entirely.
fn check_reference_is_safe(
    reference: &str,
    default: &str,
    diagnostics: &mut Vec<Diagnostic>,
    describe: impl FnOnce() -> String,
) {
    // A bare name resolves against the default schema: with none, say so, rather than
    // calling a perfectly good name an invalid identifier.
    if default.is_empty() && !reference.contains(':') && is_valid_local_name(reference) {
        diagnostics.push(Diagnostic::new(format!(
            "{} is a bare name, but this model has no default schema to resolve it against — \
             declare one with `schemas: [default:@<schema-id>]` (or qualify the name with a \
             label: `label:{reference}`)",
            describe()
        )));
        return;
    }
    let (prefix, local) = split_qualified(reference, default);
    if !is_valid_label(prefix) || !is_valid_local_name(local) {
        diagnostics.push(Diagnostic::new(format!(
            "{} is not a valid identifier",
            describe()
        )));
    }
}

/// Validates a relationship's `source`/`target` reference is safe to
/// embed in Turtle. Unlike `check_reference_is_safe` (used for `type:`,
/// which names a *class* — validated with `is_valid_local_name`), an
/// endpoint reference names an *instance id* (kebab-case allowed, per
/// `is_valid_model_id`): a bare (unqualified) endpoint is validated with
/// `is_valid_model_id` directly; a qualified `label:id` validates the
/// label with `is_valid_local_name` (labels are plain identifiers, the
/// same convention as a schema prefix) and the id half with
/// `is_valid_model_id`.
fn check_endpoint_is_safe(
    reference: &str,
    diagnostics: &mut Vec<Diagnostic>,
    describe: impl FnOnce() -> String,
) {
    let safe = match reference.split_once(':') {
        Some((label, id)) => is_valid_label(label) && is_valid_model_id(id),
        None => is_valid_model_id(reference),
    };
    if !safe {
        diagnostics.push(Diagnostic::new(format!(
            "{} is not a valid identifier",
            describe()
        )));
    }
}

/// Used only when `source.namespace` is empty — a fresh REPL/MCP session
/// that hasn't called `set namespace` yet (a hand-authored model file's
/// own `namespace:` field is required, so this never arises there).
/// Turtle has no way to declare an empty base IRI and have a bare `:id`
/// (equivalently `<>`) resolve without one — emitting `@prefix : <> .`
/// verbatim is a hard parser failure on line 1, not a late, reportable
/// diagnostic the way an unresolved `type:` gets. Substituting this
/// placeholder here — never written back to `source.namespace` itself,
/// so `list`/`show` keep showing exactly what was actually set — is what
/// lets `add`/`view`/`check` work immediately in a fresh session,
/// consistent with how an unresolved type reference already gets a
/// placeholder rather than rejecting compilation outright.
const UNSET_NAMESPACE: &str = "https://gulliver.invalid/unset-namespace#";

fn emit_turtle(source: &ModelSource) -> String {
    let mut out = String::new();
    let namespace = if source.namespace.is_empty() {
        UNSET_NAMESPACE
    } else {
        source.namespace.as_str()
    };
    writeln!(out, "@prefix : <{namespace}> .").unwrap();
    for (prefix, namespace) in &source.prefixes {
        writeln!(out, "@prefix {prefix}: <{namespace}> .").unwrap();
    }
    for (label, namespace) in &source.import_prefixes {
        writeln!(out, "@prefix {label}: <{namespace}> .").unwrap();
    }
    writeln!(out, "@prefix gul: <{GULLIVER_NS}> .").unwrap();
    out.push('\n');

    for element in &source.elements {
        let subject = format!(":{}", element.id);
        let primary = element.types.first().map_or("", String::as_str);
        let resolved = resolved_reference(primary, &source.prefixes, &source.default);
        let type_refs: Vec<String> = element
            .types
            .iter()
            .map(|t| resolved_reference(t, &source.prefixes, &source.default).type_ref)
            .collect();
        writeln!(out, "{subject} a {} .", type_refs.join(", ")).unwrap();

        // Property predicates live in the *class's* own prefix, not the
        // model's — they must match the exact IRI the schema's `sh:path`
        // uses, or `checks::check_model` would never find them. If the type
        // didn't resolve to a known prefix, this still produces a
        // well-formed — just unmatchable-by-any-shape — predicate, which is
        // fine: an element whose type didn't resolve isn't covered by any
        // schema's shapes anyway, so no property of its would be checked
        // regardless.
        for (property_name, values) in &element.properties {
            let predicate = element_predicate(property_name, &resolved, &source.prefixes);
            for value in values {
                writeln!(
                    out,
                    "{subject} {predicate} {} .",
                    turtle_string_literal(value)
                )
                .unwrap();
            }
        }
        for (property_name, targets) in &element.references {
            let predicate = element_predicate(property_name, &resolved, &source.prefixes);
            for target in targets {
                let target_ref = resolved_endpoint(target, &source.import_prefixes);
                writeln!(out, "{subject} {predicate} {target_ref} .").unwrap();
            }
        }
    }

    for relationship in &source.relationships {
        let subject = format!(":{}", relationship.id);
        let resolved =
            resolved_reference(&relationship.type_name, &source.prefixes, &source.default);
        // Endpoints are emitted from whatever id was written, resolved
        // against this model's own namespace (bare) or a labeled import's
        // (`label:id`) — with no check that the result names a declared
        // element anywhere: a dangling or nonexistent endpoint just
        // becomes an IRI with no `rdf:type` triple, which
        // `checks::check_model`'s endpoint-class check already reports
        // (an empty/wrong type set fails the same way a wrong-type one
        // does).
        let source_ref = resolved_endpoint(&relationship.source, &source.import_prefixes);
        let target_ref = resolved_endpoint(&relationship.target, &source.import_prefixes);
        writeln!(
            out,
            "{subject} a {} ;\n    gul:source {source_ref} ;\n    gul:target {target_ref} .",
            resolved.type_ref
        )
        .unwrap();
        for (property_name, values) in &relationship.properties {
            let predicate = element_predicate(property_name, &resolved, &source.prefixes);
            for value in values {
                writeln!(
                    out,
                    "{subject} {predicate} {} .",
                    turtle_string_literal(value)
                )
                .unwrap();
            }
        }
        for (property_name, targets) in &relationship.references {
            let predicate = element_predicate(property_name, &resolved, &source.prefixes);
            for target in targets {
                let target_ref = resolved_endpoint(target, &source.import_prefixes);
                writeln!(out, "{subject} {predicate} {target_ref} .").unwrap();
            }
        }
    }

    for link in &source.links {
        let (prefix, local) = split_qualified(&link.property, &source.default);
        let predicate = if source.prefixes.contains_key(prefix) {
            format!("{prefix}:{local}")
        } else {
            format!("<gulliver:unresolved-type/{prefix}:{local}>")
        };
        let subject = resolved_endpoint(&link.source, &source.import_prefixes);
        let object = resolved_endpoint(&link.target, &source.import_prefixes);
        writeln!(out, "{subject} {predicate} {object} .").unwrap();
    }

    out
}

const GULLIVER_NS: &str = "https://humphries.tech/gulliver#";

/// A `type:` reference resolved for emission: the Turtle text to write for
/// `a <this>`, plus enough to build a property predicate in the same
/// namespace.
struct ResolvedReference {
    /// Turtle text for the type itself: `prefix:LocalName` when `prefix` is
    /// a declared entry in this file's `prefixes`; a bracketed
    /// `<gulliver:unresolved-type/...>` placeholder otherwise (deferred to
    /// `checks::check_model` — see the module doc comment).
    type_ref: String,
    base: PredicateBase,
}

enum PredicateBase {
    /// A declared prefix — a property predicate is just `{prefix}:{name}`,
    /// landing in the same namespace as the type itself.
    Prefixed(String),
    /// The placeholder's own IRI text (no angle brackets) — a property
    /// predicate is `<{base}/{name}>`, kept inside the same made-up IRI
    /// space as the placeholder type so it's at least well-formed.
    Placeholder(String),
}

impl ResolvedReference {
    fn property_predicate(&self, property_name: &str) -> String {
        match &self.base {
            PredicateBase::Prefixed(prefix) => format!("{prefix}:{property_name}"),
            PredicateBase::Placeholder(base) => format!("<{base}/{property_name}>"),
        }
    }
}

/// The predicate for an element's property or reference key. A bare `name` lands in the namespace of the
/// element's own type; `label:name` lands in the namespace of the schema this model calls `label`, so a
/// subclass declared in one schema can be given a property its parent declares in another (the shape wants
/// the parent's predicate, not the subclass's). Pure string work, like everything here: a label this model
/// does not declare is reported by validation before this is reached.
fn element_predicate(
    key: &str,
    resolved: &ResolvedReference,
    prefixes: &BTreeMap<String, String>,
) -> String {
    match key.split_once(':') {
        Some((label, name)) if prefixes.contains_key(label) => format!("{label}:{name}"),
        Some((label, name)) => format!("<gulliver:unresolved-type/{label}:{name}>"),
        None => resolved.property_predicate(key),
    }
}

/// Resolves a `type:` reference against this file's own `prefixes` — pure
/// string concatenation, never a lookup against any schema, and never
/// fails: the compiler's job is to emit valid RDF, not to judge whether the
/// model is correct. A known prefix resolves normally; an unqualified name
/// resolves against `default`; anything else (an unknown prefix — no
/// schema-matching search happens here at all) falls back to a `gulliver:`
/// placeholder that, by construction, cannot equal any real schema's
/// declared type — so `checks::check_model`'s "instance type not declared
/// in any given schema" check reports it downstream.
fn resolved_reference(
    type_name: &str,
    prefixes: &BTreeMap<String, String>,
    default: &str,
) -> ResolvedReference {
    let (prefix, local) = split_qualified(type_name, default);
    if prefixes.contains_key(prefix) {
        ResolvedReference {
            type_ref: format!("{prefix}:{local}"),
            base: PredicateBase::Prefixed(prefix.to_string()),
        }
    } else {
        let placeholder = format!("gulliver:unresolved-type/{prefix}:{local}");
        ResolvedReference {
            type_ref: format!("<{placeholder}>"),
            base: PredicateBase::Placeholder(placeholder),
        }
    }
}

/// Resolves a relationship's `source`/`target` reference for emission —
/// the endpoint-reference mirror of `resolved_reference`. A bare id
/// resolves against this model's own namespace (the `:` CURIE prefix,
/// unchanged from before qualified endpoints existed); `label:id`
/// resolves against a labeled `imports:` entry's own namespace instead,
/// emitted as `{label}:{id}` alongside that label's own `@prefix` line
/// (see `emit_turtle`); a label not found in `import_prefixes` falls back
/// to the same kind of `gulliver:unresolved-*` placeholder
/// `resolved_reference` uses for an unknown schema prefix — deferred to
/// `checks::check_model`'s existing dangling-endpoint diagnostic, never
/// rejected here (see the module doc comment: one validation path, not
/// two).
fn resolved_endpoint(reference: &str, import_prefixes: &BTreeMap<String, String>) -> String {
    match reference.split_once(':') {
        Some((label, id)) if import_prefixes.contains_key(label) => format!("{label}:{id}"),
        Some((label, id)) => format!(
            "<{}{label}:{id}>",
            crate::model::checks::UNRESOLVED_MODEL_REF
        ),
        None => format!(":{reference}"),
    }
}

/// Splits a possibly-qualified reference into `(prefix, local)`:
/// `prefix:LocalName` uses that prefix explicitly; a bare `LocalName`
/// implies `default`.
fn split_qualified<'a>(reference: &'a str, default: &'a str) -> (&'a str, &'a str) {
    match reference.split_once(':') {
        Some((prefix, local)) => (prefix, local),
        None => (default, reference),
    }
}

/// A property key is a bare `name` (in the namespace of the owner's own type) or `label:name` (in the namespace of the
/// schema this model calls `label`): the way to write a property a class inherits from a schema other than its own.
/// The same rule `links:` follows. `owner_kind` is "element" or "relationship".
fn check_property_keys<'a>(
    keys: impl Iterator<Item = &'a String>,
    owner_kind: &str,
    owner: &str,
    source: &ModelSource,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for property_name in keys {
        match property_name.split_once(':') {
            None if is_valid_local_name(property_name) => {}
            Some((label, name)) if is_valid_label(label) && is_valid_local_name(name) => {
                if !source.prefixes.contains_key(label) {
                    let known: Vec<&str> = source.prefixes.keys().map(String::as_str).collect();
                    diagnostics.push(Diagnostic::new(format!(
                        "property name {property_name:?} on {owner_kind} {owner:?} uses the schema label {label:?}, which this model's `schemas:` does not declare (labels: {})",
                        known.join(", ")
                    )));
                }
            }
            _ => diagnostics.push(Diagnostic::new(format!(
                "property name {property_name:?} on {owner_kind} {owner:?} is not a valid identifier"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::model_source::{ElementSource, RelationshipSource};

    fn base_source() -> ModelSource {
        ModelSource {
            id: "test-model".to_string(),
            namespace: "https://example.org/model#".to_string(),
            // `model_compile::compile_to_turtle` reads `prefixes`/`default`
            // directly and doesn't care how they were populated — real
            // callers derive them from `schemas` (see `workspace.rs`'s
            // `Workspace::scope`), but these unit tests exercise
            // the compiler in isolation, so they're set directly here and
            // `schemas` itself is left empty.
            schemas: vec![],
            prefixes: [("sch".to_string(), "https://example.org/schema#".to_string())]
                .into_iter()
                .collect(),
            default: "sch".to_string(),
            imports: vec![],
            import_prefixes: BTreeMap::new(),
            log: vec![],
            retract: vec![],
            restore: vec![],
            unset: vec![],
            unlink: vec![],
            elements: vec![],
            relationships: vec![],
            links: vec![],
        }
    }

    fn element_with(property: &str) -> ElementSource {
        ElementSource {
            id: "w".to_string(),
            types: vec!["Widget".to_string()],
            properties: [(property.to_string(), vec!["x".to_string()])]
                .into_iter()
                .collect(),
            references: Default::default(),
        }
    }

    #[test]
    fn a_qualified_property_key_lands_in_the_namespace_of_that_label() {
        let mut source = base_source();
        source
            .prefixes
            .insert("b".to_string(), "https://example.org/base#".to_string());
        source.elements = vec![element_with("b:name"), element_with("colour")];
        source.elements[1].id = "v".to_string();
        let turtle = compile_to_turtle(&source).expect("compiles");
        assert!(turtle.contains(":w b:name \"x\""), "{turtle}");
        assert!(turtle.contains(":v sch:colour \"x\""), "{turtle}");
    }

    #[test]
    fn a_property_key_with_an_undeclared_label_or_a_bad_name_is_reported() {
        for key in ["zz:name", "b:", ":name", "a:b:c", "b:na me"] {
            let mut source = base_source();
            source
                .prefixes
                .insert("b".to_string(), "https://example.org/base#".to_string());
            source.elements = vec![element_with(key)];
            let err = compile_to_turtle(&source).expect_err(key);
            let text = format!("{err:?}");
            assert!(
                text.contains("does not declare") || text.contains("not a valid identifier"),
                "{key}: {text}"
            );
        }
    }

    #[test]
    fn compiles_well_formed_model() {
        let mut source = base_source();
        source.elements = vec![
            ElementSource {
                id: "cap1".to_string(),
                types: vec!["Capability".to_string()],
                properties: [("name".to_string(), vec!["Do the thing".to_string()])]
                    .into_iter()
                    .collect(),
                references: Default::default(),
            },
            ElementSource {
                id: "actor1".to_string(),
                types: vec!["BusinessActor".to_string()],
                properties: Default::default(),
                references: Default::default(),
            },
        ];
        source.relationships = vec![RelationshipSource {
            id: "r1".to_string(),
            type_name: "serving".to_string(),
            source: "actor1".to_string(),
            target: "cap1".to_string(),
            properties: Default::default(),
            references: Default::default(),
        }];

        let turtle = compile_to_turtle(&source).expect("should compile");
        assert!(turtle.contains("@prefix : <https://example.org/model#> ."));
        assert!(turtle.contains("@prefix sch: <https://example.org/schema#> ."));
        assert!(turtle.contains(":cap1 a sch:Capability ."));
        assert!(turtle.contains("sch:name \"Do the thing\""));
        assert!(turtle.contains(":r1 a sch:serving ;"));
        assert!(turtle.contains("gul:source :actor1"));
        assert!(turtle.contains("gul:target :cap1"));
    }

    #[test]
    fn empty_namespace_compiles_to_a_resolvable_placeholder_not_an_empty_iri() {
        // A fresh REPL/MCP session has an empty `namespace` until `set
        // namespace` is called — `@prefix : <> .` would be a hard Turtle
        // parse failure (no base IRI to resolve `<>` against), not a
        // reportable diagnostic, the moment anything tried to ingest it.
        // See the reported repro: load schema, add an element, `view`/
        // `check` — with no `set namespace` step at all.
        let mut source = base_source();
        source.namespace = String::new();
        source.elements = vec![ElementSource {
            id: "e1".to_string(),
            types: vec!["Capability".to_string()],
            properties: Default::default(),
            references: Default::default(),
        }];

        let turtle = compile_to_turtle(&source).expect("should still compile");
        assert!(!turtle.contains("@prefix : <> ."));
        assert!(turtle.contains("@prefix : <https://gulliver.invalid/unset-namespace#> ."));
        assert!(turtle.contains(":e1 a sch:Capability ."));
    }

    #[test]
    fn qualified_type_reference_resolves_against_the_named_prefix() {
        let mut source = base_source();
        source
            .prefixes
            .insert("fhir".to_string(), "https://example.org/fhir#".to_string());
        source.elements = vec![ElementSource {
            id: "patient1".to_string(),
            types: vec!["fhir:Patient".to_string()],
            properties: Default::default(),
            references: Default::default(),
        }];
        let turtle = compile_to_turtle(&source).expect("should compile");
        assert!(turtle.contains(":patient1 a fhir:Patient ."));
    }

    #[test]
    fn undeclared_prefix_still_compiles_to_an_unresolved_placeholder() {
        // Deferred to checks::check_model, not rejected here — see the
        // module doc comment.
        let mut source = base_source();
        source.elements = vec![ElementSource {
            id: "e1".to_string(),
            types: vec!["ghost:Nonexistent".to_string()],
            properties: Default::default(),
            references: Default::default(),
        }];
        let turtle = compile_to_turtle(&source).expect("should still compile");
        assert!(turtle.contains(":e1 a <gulliver:unresolved-type/ghost:Nonexistent> ."));
    }

    #[test]
    fn rejects_duplicate_id_across_elements_and_relationships() {
        // Unlike type/endpoint resolution, this one *does* stay a hard
        // compile-time error: RDF is a set, so two elements sharing an id
        // would silently merge into one triple — the distinct declaration
        // is gone, and there is no later RDF-level check that could ever
        // recover "this id was written twice" from the merged result.
        let mut source = base_source();
        source.elements = vec![
            ElementSource {
                id: "x".to_string(),
                types: vec!["Capability".to_string()],
                properties: Default::default(),
                references: Default::default(),
            },
            ElementSource {
                id: "x".to_string(),
                types: vec!["Capability".to_string()],
                properties: Default::default(),
                references: Default::default(),
            },
        ];
        let diagnostics = compile_to_turtle(&source).unwrap_err();
        assert!(diagnostics.iter().any(|d| d.message.contains("duplicate")));
    }

    #[test]
    fn relationship_endpoint_not_in_this_model_still_compiles() {
        // Deferred to checks::check_model — an endpoint id with no matching
        // element just becomes an IRI with no rdf:type triple, which the
        // endpoint-class check already reports (empty actual types fails
        // the same way a wrong type does). See
        // tests/model_command.rs::non_conforming_model_is_reported_as_diagnostics.
        let mut source = base_source();
        source.elements = vec![ElementSource {
            id: "e1".to_string(),
            types: vec!["Capability".to_string()],
            properties: Default::default(),
            references: Default::default(),
        }];
        source.relationships = vec![RelationshipSource {
            id: "r1".to_string(),
            type_name: "serving".to_string(),
            source: "e1".to_string(),
            target: "ghost".to_string(),
            properties: Default::default(),
            references: Default::default(),
        }];
        let turtle = compile_to_turtle(&source).expect("should still compile");
        assert!(turtle.contains("gul:target :ghost"));
    }

    #[test]
    fn rejects_unsafe_type_reference() {
        let mut source = base_source();
        source.elements = vec![ElementSource {
            id: "e1".to_string(),
            types: vec!["not a valid name".to_string()],
            properties: Default::default(),
            references: Default::default(),
        }];
        let diagnostics = compile_to_turtle(&source).unwrap_err();
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("not a valid identifier"))
        );
    }

    #[test]
    fn rejects_undeclared_default_prefix() {
        let mut source = base_source();
        source.default = "ghost".to_string();
        let diagnostics = compile_to_turtle(&source).unwrap_err();
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("default prefix"))
        );
    }
}
