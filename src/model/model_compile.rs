//! Compiles a `ModelSource` (YAML-facing) into Turtle text, resolving each
//! element/relationship's `type:` name against the vocabulary of one or more
//! already-loaded `Schema`s — this is the "import relation" from the
//! roadmap: a model doesn't carry its own schema reference in the file, it's
//! given the schemas it maps to on the command line (`--schema`, repeatable)
//! and resolved against their combined vocabulary. See "yaml-model.md".
//!
//! Unlike `turtle::compile_to_turtle`, this can't be fully self-contained:
//! whether a `type:` name is even valid depends on schemas this file knows
//! nothing about by itself. Checks that *are* self-contained (id uniqueness,
//! identifier validity, relationship endpoints referencing a declared
//! element) still run before any RDF is emitted, for the same reason as the
//! schema compiler: RDF is a set, so a duplicate declaration must be caught
//! before it silently vanishes into one triple.

use crate::diagnostic::Diagnostic;
use crate::model::Schema;
use crate::model::model_source::ModelSource;
use crate::model::turtle::{is_valid_local_name, turtle_string_literal};
use std::collections::{HashMap, HashSet};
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

/// Compiles a model source into Turtle, resolving types against `schemas`.
/// Returns all problems found, if any, instead of emitting Turtle.
pub fn compile_to_turtle(
    source: &ModelSource,
    schemas: &[&Schema],
) -> Result<String, Vec<Diagnostic>> {
    let mut diagnostics = Vec::new();
    let mut ids: HashSet<&str> = HashSet::new();
    let mut element_ids: HashSet<&str> = HashSet::new();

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
        element_ids.insert(element.id.as_str());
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
    }

    let mut element_type_iri: HashMap<&str, &str> = HashMap::new();
    for element in &source.elements {
        match resolve_type(&element.type_name, schemas, |s| &s.element_types) {
            Ok(iri) => {
                element_type_iri.insert(element.id.as_str(), iri);
            }
            Err(message) => diagnostics.push(Diagnostic::new(format!(
                "element {:?}: {message}",
                element.id
            ))),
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

    let mut relationship_type_iri: HashMap<&str, &str> = HashMap::new();
    for relationship in &source.relationships {
        match resolve_type(&relationship.type_name, schemas, |s| &s.relationship_types) {
            Ok(iri) => {
                relationship_type_iri.insert(relationship.id.as_str(), iri);
            }
            Err(message) => diagnostics.push(Diagnostic::new(format!(
                "relationship {:?}: {message}",
                relationship.id
            ))),
        }
        if !element_ids.contains(relationship.source.as_str()) {
            diagnostics.push(Diagnostic::new(format!(
                "relationship {:?} references undeclared source element {:?}",
                relationship.id, relationship.source
            )));
        }
        if !element_ids.contains(relationship.target.as_str()) {
            diagnostics.push(Diagnostic::new(format!(
                "relationship {:?} references undeclared target element {:?}",
                relationship.id, relationship.target
            )));
        }
    }

    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }

    Ok(emit_turtle(
        source,
        &element_type_iri,
        &relationship_type_iri,
    ))
}

/// Finds the one schema (among `schemas`) declaring a type whose local name
/// (the part after `#`) matches `type_name`, returning its full IRI. `Err`
/// covers both failure modes: no schema declares it, or more than one does
/// (ambiguous — Phase 3 has no syntax to qualify which schema was meant).
fn resolve_type<'a>(
    type_name: &str,
    schemas: &[&'a Schema],
    types: fn(&Schema) -> &Vec<String>,
) -> Result<&'a str, String> {
    let mut matches = schemas
        .iter()
        .flat_map(|schema| types(schema).iter())
        .filter(|iri| local_name(iri) == type_name);

    match (matches.next(), matches.next()) {
        (None, _) => Err(format!(
            "undeclared type {type_name:?} (not found in any given schema)"
        )),
        (Some(iri), None) => Ok(iri.as_str()),
        (Some(_), Some(_)) => Err(format!(
            "ambiguous type {type_name:?} — declared in more than one given schema"
        )),
    }
}

fn emit_turtle(
    source: &ModelSource,
    element_type_iri: &HashMap<&str, &str>,
    relationship_type_iri: &HashMap<&str, &str>,
) -> String {
    let mut out = String::new();

    for element in &source.elements {
        let subject = full_iri(&source.namespace, &element.id);
        let class_iri = element_type_iri[element.id.as_str()];
        writeln!(out, "<{subject}> a <{class_iri}> .").unwrap();

        // Property predicates live in the *class's* namespace, not the
        // model's — they must match the exact IRI the schema's `sh:path`
        // uses, or `checks::check_model` would never find them.
        let class_namespace = namespace_of(class_iri);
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
        let rel_iri = relationship_type_iri[relationship.id.as_str()];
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
    fn rejects_undeclared_type() {
        let schema = schema("https://example.org/schema#", &["Capability"], &[]);
        let mut source = base_source();
        source.elements = vec![ElementSource {
            id: "e1".to_string(),
            type_name: "Nonexistent".to_string(),
            properties: Default::default(),
        }];
        let diagnostics = compile_to_turtle(&source, &[&schema]).unwrap_err();
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("undeclared type"))
        );
    }

    #[test]
    fn rejects_ambiguous_type_across_schemas() {
        let schema_a = schema("https://example.org/a#", &["Capability"], &[]);
        let schema_b = schema("https://example.org/b#", &["Capability"], &[]);
        let mut source = base_source();
        source.elements = vec![ElementSource {
            id: "e1".to_string(),
            type_name: "Capability".to_string(),
            properties: Default::default(),
        }];
        let diagnostics = compile_to_turtle(&source, &[&schema_a, &schema_b]).unwrap_err();
        assert!(diagnostics.iter().any(|d| d.message.contains("ambiguous")));
    }

    #[test]
    fn rejects_duplicate_id_across_elements_and_relationships() {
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
    fn rejects_relationship_endpoint_not_in_this_model() {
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
        let diagnostics = compile_to_turtle(&source, &[&schema]).unwrap_err();
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("undeclared target element"))
        );
    }
}
