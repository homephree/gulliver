//! Compiles a `ModelSource` (YAML-facing) into Turtle text.
//!
//! Deliberately does the *least* work necessary to produce valid RDF, and
//! nothing more — it is a translator, not a validator. Type resolution
//! (`resolve_type`) and relationship endpoints are **not** checked against
//! the given schemas here; they're resolved on a best-effort basis, falling
//! back to a placeholder that's guaranteed not to match anything real, and
//! left for `checks::check_model` to judge once the triples are in the
//! store — the same pass that's the *only* thing validating a hand-authored
//! Turtle model (which has no compile step at all). One validation path,
//! not two: see the "let SHACL do the tests" note in project history.
//!
//! What *does* stay here is narrower than that: checks needed so the output
//! is even valid, safe RDF — not business-logic checks. RDF is a set, so a
//! duplicate id would silently vanish into one triple rather than being
//! caught as the authoring mistake it is; an id or property name containing
//! characters that break Turtle syntax would corrupt the output outright.
//! Both are translation-correctness concerns, not schema conformance ones.

use crate::diagnostic::Diagnostic;
use crate::model::Schema;
use crate::model::model_source::ModelSource;
use crate::model::turtle::{is_valid_local_name, turtle_string_literal};
use std::collections::HashSet;
use std::fmt::Write as _;

pub const GULLIVER_NS: &str = "https://gulliver.dev/ns#";

/// Element/relationship *ids* are instance identifiers, not type names —
/// unlike a schema's class/relationship/property names (`is_valid_local_name`,
/// documented as ASCII-alnum-and-underscore-only in "yaml-schema.md"),
/// they're commonly natural kebab-case (e.g. `cap-integrated-record`, per
/// "Example of design.md"), which Turtle's own local-name grammar allows.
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
/// `type:` names or relationship endpoints are actually meaningful.
pub fn compile_to_turtle(
    source: &ModelSource,
    schemas: &[&Schema],
) -> Result<String, Vec<Diagnostic>> {
    let mut diagnostics = Vec::new();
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
        if !is_valid_local_name(&element.type_name) {
            diagnostics.push(Diagnostic::new(format!(
                "type name {:?} on element {:?} is not a valid identifier",
                element.type_name, element.id
            )));
        }
        for property_name in element.properties.keys() {
            if !is_valid_local_name(property_name) {
                diagnostics.push(Diagnostic::new(format!(
                    "property name {property_name:?} on element {:?} is not a valid identifier",
                    element.id
                )));
            }
        }
    }

    for relationship in &source.relationships {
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
        if !is_valid_local_name(&relationship.type_name) {
            diagnostics.push(Diagnostic::new(format!(
                "type name {:?} on relationship {:?} is not a valid identifier",
                relationship.type_name, relationship.id
            )));
        }
    }

    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }

    Ok(emit_turtle(source, schemas))
}

fn emit_turtle(source: &ModelSource, schemas: &[&Schema]) -> String {
    let mut out = String::new();

    for element in &source.elements {
        let subject = full_iri(&source.namespace, &element.id);
        let class_iri = resolve_type(&element.type_name, schemas, |s| &s.element_types);
        writeln!(out, "<{subject}> a <{class_iri}> .").unwrap();

        // Property predicates live in the *class's* namespace, not the
        // model's — they must match the exact IRI the schema's `sh:path`
        // uses, or `checks::check_model` would never find them. If
        // `class_iri` is itself an unresolved placeholder (see
        // `resolve_type`), this still produces a well-formed — just
        // unmatchable-by-any-shape — namespace, which is fine: an element
        // whose type didn't resolve isn't covered by any schema's shapes
        // anyway, so no property of its would be checked regardless.
        let class_namespace = namespace_of(&class_iri);
        for (property_name, values) in &element.properties {
            for value in values {
                writeln!(
                    out,
                    "<{subject}> <{class_namespace}{property_name}> {} .",
                    turtle_string_literal(value)
                )
                .unwrap();
            }
        }
    }

    for relationship in &source.relationships {
        let subject = full_iri(&source.namespace, &relationship.id);
        let rel_iri = resolve_type(&relationship.type_name, schemas, |s| &s.relationship_types);
        // Endpoints are emitted verbatim from whatever id was written, with
        // no check that it names a declared element in this model — a
        // dangling or nonexistent endpoint just becomes an IRI with no
        // `rdf:type` triple, which `checks::check_model`'s endpoint-class
        // check already reports (an empty/wrong type set fails the same
        // way a wrong-type one does).
        let source_iri = full_iri(&source.namespace, &relationship.source);
        let target_iri = full_iri(&source.namespace, &relationship.target);
        writeln!(
            out,
            "<{subject}> a <{rel_iri}> ;\n    <{GULLIVER_NS}source> <{source_iri}> ;\n    <{GULLIVER_NS}target> <{target_iri}> ."
        )
        .unwrap();
    }

    out
}

/// Resolves `type_name` against `schemas`' combined vocabulary, but never
/// fails — the compiler's job is to emit valid RDF, not to judge whether
/// the model is correct. Exactly one matching schema resolves normally
/// (ordinary, unavoidable name -> IRI translation: there's no judgment
/// call when there's only one candidate). Zero matches, or more than one
/// (two given schemas both declaring the name — no syntax exists yet to
/// say which was meant), fall back to a `gulliver:` placeholder IRI that,
/// by construction, cannot equal any schema's declared class or
/// relationship type — so `checks::check_model`'s "instance type not
/// declared in any given schema" check reports it downstream, uniformly
/// with how the same mistake is caught in a hand-authored Turtle model.
fn resolve_type(
    type_name: &str,
    schemas: &[&Schema],
    types: fn(&Schema) -> &Vec<String>,
) -> String {
    let mut matches = schemas
        .iter()
        .flat_map(|schema| types(schema).iter())
        .filter(|iri| local_name(iri) == type_name);

    match (matches.next(), matches.next()) {
        (Some(iri), None) => iri.clone(),
        _ => format!("gulliver:unresolved-type/{type_name}"),
    }
}

fn full_iri(namespace: &str, local_name: &str) -> String {
    format!("{namespace}{local_name}")
}

/// The part of an IRI after the last `#` — schema namespaces always end in
/// `#` (see "yaml-schema.md"), so this recovers the identifier a model's
/// `type:` field names.
fn local_name(iri: &str) -> &str {
    iri.rsplit('#').next().unwrap_or(iri)
}

/// The part of a class IRI up to and including its last `#` — the inverse of
/// `local_name`, recovering the namespace a property predicate must be
/// built in to match the class's own schema.
fn namespace_of(class_iri: &str) -> &str {
    match class_iri.rsplit_once('#') {
        Some((namespace, _local)) => &class_iri[..=namespace.len()],
        None => class_iri,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::model_source::{ElementSource, RelationshipSource};

    fn schema(namespace: &str, element_types: &[&str], relationship_types: &[&str]) -> Schema {
        Schema {
            graph: oxigraph::model::NamedNode::new_unchecked("gulliver:schema/test/0.1"),
            id: "test-schema".to_string(),
            version: "0.1".to_string(),
            element_types: element_types
                .iter()
                .map(|name| format!("{namespace}{name}"))
                .collect(),
            relationship_types: relationship_types
                .iter()
                .map(|name| format!("{namespace}{name}"))
                .collect(),
        }
    }

    fn base_source() -> ModelSource {
        ModelSource {
            id: "test-model".to_string(),
            namespace: "https://example.org/model#".to_string(),
            elements: vec![],
            relationships: vec![],
        }
    }

    #[test]
    fn compiles_well_formed_model() {
        let schema = schema(
            "https://example.org/schema#",
            &["Capability", "BusinessActor"],
            &["serving"],
        );
        let mut source = base_source();
        source.elements = vec![
            ElementSource {
                id: "cap1".to_string(),
                type_name: "Capability".to_string(),
                properties: [("name".to_string(), vec!["Do the thing".to_string()])]
                    .into_iter()
                    .collect(),
            },
            ElementSource {
                id: "actor1".to_string(),
                type_name: "BusinessActor".to_string(),
                properties: Default::default(),
            },
        ];
        source.relationships = vec![RelationshipSource {
            id: "r1".to_string(),
            type_name: "serving".to_string(),
            source: "actor1".to_string(),
            target: "cap1".to_string(),
        }];

        let turtle = compile_to_turtle(&source, &[&schema]).expect("should compile");
        assert!(turtle.contains(
            "<https://example.org/model#cap1> a <https://example.org/schema#Capability> ."
        ));
        assert!(turtle.contains("<https://example.org/schema#name> \"Do the thing\""));
        assert!(
            turtle.contains("<https://gulliver.dev/ns#source> <https://example.org/model#actor1>")
        );
        assert!(
            turtle.contains("<https://gulliver.dev/ns#target> <https://example.org/model#cap1>")
        );
    }

    #[test]
    fn undeclared_type_still_compiles_to_an_unresolved_placeholder() {
        // Deferred to checks::check_model, not rejected here — see the
        // module doc comment. `model::checks::tests::reports_undeclared_type_in_model`
        // and `tests/model_command.rs` prove it's still caught downstream.
        let schema = schema("https://example.org/schema#", &["Capability"], &[]);
        let mut source = base_source();
        source.elements = vec![ElementSource {
            id: "e1".to_string(),
            type_name: "Nonexistent".to_string(),
            properties: Default::default(),
        }];
        let turtle = compile_to_turtle(&source, &[&schema]).expect("should still compile");
        assert!(turtle.contains("a <gulliver:unresolved-type/Nonexistent>"));
    }

    #[test]
    fn ambiguous_type_across_schemas_still_compiles_to_an_unresolved_placeholder() {
        let schema_a = schema("https://example.org/a#", &["Capability"], &[]);
        let schema_b = schema("https://example.org/b#", &["Capability"], &[]);
        let mut source = base_source();
        source.elements = vec![ElementSource {
            id: "e1".to_string(),
            type_name: "Capability".to_string(),
            properties: Default::default(),
        }];
        let turtle =
            compile_to_turtle(&source, &[&schema_a, &schema_b]).expect("should still compile");
        assert!(turtle.contains("a <gulliver:unresolved-type/Capability>"));
    }

    #[test]
    fn rejects_duplicate_id_across_elements_and_relationships() {
        // Unlike type/endpoint resolution, this one *does* stay a hard
        // compile-time error: RDF is a set, so two elements sharing an id
        // would silently merge into one triple — the distinct declaration
        // is gone, and there is no later RDF-level check that could ever
        // recover "this id was written twice" from the merged result.
        let schema = schema("https://example.org/schema#", &["Capability"], &["serving"]);
        let mut source = base_source();
        source.elements = vec![
            ElementSource {
                id: "x".to_string(),
                type_name: "Capability".to_string(),
                properties: Default::default(),
            },
            ElementSource {
                id: "x".to_string(),
                type_name: "Capability".to_string(),
                properties: Default::default(),
            },
        ];
        let diagnostics = compile_to_turtle(&source, &[&schema]).unwrap_err();
        assert!(diagnostics.iter().any(|d| d.message.contains("duplicate")));
    }

    #[test]
    fn relationship_endpoint_not_in_this_model_still_compiles() {
        // Deferred to checks::check_model — an endpoint id with no matching
        // element just becomes an IRI with no rdf:type triple, which the
        // endpoint-class check already reports (empty actual types fails
        // the same way a wrong type does). See
        // tests/model_command.rs::non_conforming_model_is_reported_as_diagnostics.
        let schema = schema("https://example.org/schema#", &["Capability"], &["serving"]);
        let mut source = base_source();
        source.elements = vec![ElementSource {
            id: "e1".to_string(),
            type_name: "Capability".to_string(),
            properties: Default::default(),
        }];
        source.relationships = vec![RelationshipSource {
            id: "r1".to_string(),
            type_name: "serving".to_string(),
            source: "e1".to_string(),
            target: "ghost".to_string(),
        }];
        let turtle = compile_to_turtle(&source, &[&schema]).expect("should still compile");
        assert!(
            turtle.contains("<https://gulliver.dev/ns#target> <https://example.org/model#ghost>")
        );
    }

    #[test]
    fn rejects_unsafe_type_name() {
        let schema = schema("https://example.org/schema#", &[], &[]);
        let mut source = base_source();
        source.elements = vec![ElementSource {
            id: "e1".to_string(),
            type_name: "not a valid name".to_string(),
            properties: Default::default(),
        }];
        let diagnostics = compile_to_turtle(&source, &[&schema]).unwrap_err();
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("not a valid identifier"))
        );
    }
}
