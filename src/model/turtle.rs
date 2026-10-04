//! Compiles a `SchemaSource` (YAML-facing) into Turtle text: RDFS vocabulary
//! plus SHACL shapes, per "dev_log/RDF wrapping design.md". Cross-references
//! (`extends`, relationship endpoints, property ranges) and duplicate names
//! are checked here, before any Turtle is emitted, because RDF is a set and
//! silently dedupes triples — a duplicate *declaration* can only be caught
//! before it becomes RDF.
//!
//! References may be qualified (`prefix:LocalName`) against any entry in
//! `SchemaSource::prefixes`, or bare (`LocalName`, implying `default`). Only
//! a *local* reference (its prefix is `default`) can actually be checked
//! here — this file's own declarations are all we have. A foreign-prefixed
//! reference (or one naming a prefix not declared at all) is emitted as-is
//! and deferred to `checks::check_schema` — cross-schema composition isn't
//! built yet (Roadmap item 5), so nothing *could* validate it further right
//! now, but the shape is there for when it lands. Consistent with the "one
//! validation path, not two" principle in `CLAUDE.md`.

use crate::diagnostic::Diagnostic;
use crate::model::schema_source::SchemaSource;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

pub const GULLIVER_NS: &str = "https://gulliver.dev/ns#";

/// Compiles a schema source into Turtle. Returns all cross-reference and
/// duplicate-name problems found, if any, instead of emitting Turtle.
pub fn compile_to_turtle(source: &SchemaSource) -> Result<String, Vec<Diagnostic>> {
    let mut diagnostics = Vec::new();

    if !source.prefixes.contains_key(source.default.as_str()) {
        diagnostics.push(Diagnostic::new(format!(
            "default prefix {:?} is not declared in `prefixes`",
            source.default
        )));
    }

    let mut class_names: HashSet<&str> = HashSet::new();
    let mut relationship_names: HashSet<&str> = HashSet::new();
    let mut enum_values: HashMap<&str, &[String]> = HashMap::new();

    for class in &source.classes {
        if !is_valid_local_name(&class.name) {
            diagnostics.push(Diagnostic::new(format!(
                "class name {:?} is not a valid identifier",
                class.name
            )));
            continue;
        }
        if !class_names.insert(class.name.as_str()) {
            diagnostics.push(Diagnostic::new(format!(
                "duplicate class name: {}",
                class.name
            )));
        }
    }

    for relationship in &source.relationships {
        if !is_valid_local_name(&relationship.name) {
            diagnostics.push(Diagnostic::new(format!(
                "relationship name {:?} is not a valid identifier",
                relationship.name
            )));
            continue;
        }
        if class_names.contains(relationship.name.as_str())
            || !relationship_names.insert(relationship.name.as_str())
        {
            diagnostics.push(Diagnostic::new(format!(
                "duplicate type name: {}",
                relationship.name
            )));
        }
    }

    for e in &source.enums {
        if !is_valid_local_name(&e.name) {
            diagnostics.push(Diagnostic::new(format!(
                "enum name {:?} is not a valid identifier",
                e.name
            )));
            continue;
        }
        if class_names.contains(e.name.as_str())
            || relationship_names.contains(e.name.as_str())
            || enum_values
                .insert(e.name.as_str(), e.values.as_slice())
                .is_some()
        {
            diagnostics.push(Diagnostic::new(format!("duplicate type name: {}", e.name)));
        }
    }

    for class in &source.classes {
        if let Some(parent) = &class.extends {
            check_local_class_reference(
                parent,
                &source.default,
                &class_names,
                &mut diagnostics,
                || format!("class {:?} extends {parent:?}, which", class.name),
            );
        }
        for property in &class.properties {
            if !is_valid_local_name(&property.name) {
                diagnostics.push(Diagnostic::new(format!(
                    "property name {:?} on class {:?} is not a valid identifier",
                    property.name, class.name
                )));
                continue;
            }
            if !is_builtin_range(&property.range) {
                let (prefix, local) = split_qualified(&property.range, &source.default);
                if !is_valid_local_name(prefix) || !is_valid_local_name(local) {
                    diagnostics.push(Diagnostic::new(format!(
                        "property {:?} on class {:?} has range {:?}, which is not a valid reference",
                        property.name, class.name, property.range
                    )));
                } else if prefix == source.default
                    && !class_names.contains(local)
                    && !enum_values.contains_key(local)
                {
                    diagnostics.push(Diagnostic::new(format!(
                        "property {:?} on class {:?} has unresolved range {:?}",
                        property.name, class.name, property.range
                    )));
                }
                // A foreign or undeclared prefix is deferred — see the module doc comment.
            }
        }
    }

    for relationship in &source.relationships {
        if relationship.source.is_empty() {
            diagnostics.push(Diagnostic::new(format!(
                "relationship {:?} has no source types",
                relationship.name
            )));
        }
        if relationship.target.is_empty() {
            diagnostics.push(Diagnostic::new(format!(
                "relationship {:?} has no target types",
                relationship.name
            )));
        }
        for endpoint in relationship.source.iter().chain(relationship.target.iter()) {
            check_local_class_reference(
                endpoint,
                &source.default,
                &class_names,
                &mut diagnostics,
                || {
                    format!(
                        "relationship {:?} references {endpoint:?}, which",
                        relationship.name
                    )
                },
            );
        }
    }

    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }

    Ok(emit_turtle(source, &enum_values))
}

/// Validates one reference (an `extends` target or a relationship endpoint)
/// — identifier-safety always, and local existence (in `class_names`) only
/// when it's a *local* reference (its prefix is `default`). A foreign or
/// undeclared-prefix reference is left unchecked here — see the module doc
/// comment on why that's deferred rather than rejected.
fn check_local_class_reference(
    reference: &str,
    default: &str,
    class_names: &HashSet<&str>,
    diagnostics: &mut Vec<Diagnostic>,
    describe: impl FnOnce() -> String,
) {
    let (prefix, local) = split_qualified(reference, default);
    if !is_valid_local_name(prefix) || !is_valid_local_name(local) {
        diagnostics.push(Diagnostic::new(format!(
            "{} is not a valid reference",
            describe()
        )));
    } else if prefix == default && !class_names.contains(local) {
        diagnostics.push(Diagnostic::new(format!(
            "{} is not a declared class",
            describe()
        )));
    }
}

fn emit_turtle(source: &SchemaSource, enum_values: &HashMap<&str, &[String]>) -> String {
    let mut out = String::new();
    for (prefix, namespace) in &source.prefixes {
        writeln!(out, "@prefix {prefix}: <{namespace}> .").unwrap();
    }
    writeln!(
        out,
        "@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> ."
    )
    .unwrap();
    writeln!(
        out,
        "@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> ."
    )
    .unwrap();
    writeln!(out, "@prefix sh: <http://www.w3.org/ns/shacl#> .").unwrap();
    writeln!(out, "@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .").unwrap();
    writeln!(out, "@prefix gul: <{GULLIVER_NS}> .").unwrap();
    out.push('\n');

    let default = source.default.as_str();

    for class in &source.classes {
        let this_class = curie(default, &class.name);
        writeln!(out, "{this_class} a rdfs:Class .").unwrap();
        if let Some(parent) = &class.extends {
            let parent_ref = reference_turtle(parent, &source.prefixes, default);
            writeln!(out, "{this_class} rdfs:subClassOf {parent_ref} .").unwrap();
        }
        write!(
            out,
            "{this_class}Shape a sh:NodeShape ;\n    sh:targetClass {this_class}"
        )
        .unwrap();
        for property in &class.properties {
            write!(
                out,
                " ;\n    sh:property [ sh:path {default}:{} ; {}",
                property.name,
                range_constraint(&property.range, &source.prefixes, default, enum_values)
            )
            .unwrap();
            if property.required {
                write!(out, " ; sh:minCount 1").unwrap();
            }
            if !property.multivalued {
                write!(out, " ; sh:maxCount 1").unwrap();
            }
            write!(out, " ]").unwrap();
        }
        writeln!(out, " .\n").unwrap();
    }

    for relationship in &source.relationships {
        let this_rel = curie(default, &relationship.name);
        writeln!(out, "{this_rel} a rdfs:Class, gul:RelationshipType .").unwrap();
        writeln!(
            out,
            "{this_rel}Shape a sh:NodeShape ;\n    sh:targetClass {this_rel} ;\n    sh:property [ sh:path gul:source ; sh:or ( {} ) ] ;\n    sh:property [ sh:path gul:target ; sh:or ( {} ) ] .\n",
            endpoint_list(&relationship.source, &source.prefixes, default),
            endpoint_list(&relationship.target, &source.prefixes, default),
        )
        .unwrap();
    }

    out
}

fn curie(prefix: &str, local: &str) -> String {
    format!("{prefix}:{local}")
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

/// Turtle syntax for one class reference — `prefix:LocalName` when `prefix`
/// is `default` or otherwise a declared entry in `prefixes` (both have a
/// matching `@prefix` line, so the CURIE resolves); a bracketed `gulliver:`
/// placeholder otherwise, deferred to `checks::check_schema` exactly like
/// an unresolved model type (`model_compile.rs`) — the reference itself was
/// already proven safe to embed by the validation pass before this runs.
fn reference_turtle(reference: &str, prefixes: &BTreeMap<String, String>, default: &str) -> String {
    let (prefix, local) = split_qualified(reference, default);
    if prefix == default || prefixes.contains_key(prefix) {
        curie(prefix, local)
    } else {
        format!("<gulliver:unresolved-type/{prefix}:{local}>")
    }
}

fn endpoint_list(types: &[String], prefixes: &BTreeMap<String, String>, default: &str) -> String {
    types
        .iter()
        .map(|t| format!("[ sh:class {} ]", reference_turtle(t, prefixes, default)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Note: relies on `compile_to_turtle`'s validation pass having already
/// guaranteed that a *local* (`prefix == default`) reference not found in
/// `enum_values` is a declared class — so, unlike the validation pass, this
/// doesn't need `class_names` at all to make that call correctly.
fn range_constraint(
    range: &str,
    prefixes: &BTreeMap<String, String>,
    default: &str,
    enum_values: &HashMap<&str, &[String]>,
) -> String {
    match range {
        "string" => "sh:datatype xsd:string".to_string(),
        "integer" => "sh:datatype xsd:integer".to_string(),
        "boolean" => "sh:datatype xsd:boolean".to_string(),
        other => {
            let (prefix, local) = split_qualified(other, default);
            // A *local* name resolves to sh:in when it's a declared enum,
            // sh:class otherwise (already proven to be one or the other by
            // the validation pass). A foreign/undeclared-prefix reference
            // can't be told apart from an enum without that schema's own
            // declarations, so it's always treated as sh:class — a known
            // limitation until schema composition (Roadmap item 5) exists
            // to resolve it properly.
            if prefix == default
                && let Some(values) = enum_values.get(local)
            {
                let rendered = values
                    .iter()
                    .map(|v| turtle_string_literal(v))
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("sh:in ( {rendered} )")
            } else {
                format!("sh:class {}", reference_turtle(other, prefixes, default))
            }
        }
    }
}

fn is_builtin_range(range: &str) -> bool {
    matches!(range, "string" | "integer" | "boolean")
}

pub(crate) fn is_valid_local_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub(crate) fn turtle_string_literal(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::schema_source::{ClassSource, PropertySource, RelationshipSource};

    fn base_source() -> SchemaSource {
        SchemaSource {
            id: "test-schema".to_string(),
            version: "0.1".to_string(),
            // `namespace`/`prefix` aren't read by `compile_to_turtle` at
            // all — only the derived `prefixes`/`default` below are (real
            // callers populate those two from `namespace`/`prefix`/
            // `references`, see `SchemaSource::derive_prefixes`) — so
            // these two are left at plausible-but-unused placeholder
            // values for these compiler-only unit tests.
            namespace: "https://example.org/test#".to_string(),
            prefix: "sch".to_string(),
            references: BTreeMap::new(),
            prefixes: [("sch".to_string(), "https://example.org/test#".to_string())]
                .into_iter()
                .collect(),
            default: "sch".to_string(),
            imports: vec![],
            classes: vec![],
            relationships: vec![],
            enums: vec![],
        }
    }

    #[test]
    fn compiles_well_formed_schema() {
        let mut source = base_source();
        source.classes = vec![
            ClassSource {
                name: "Capability".to_string(),
                extends: None,
                properties: vec![],
            },
            ClassSource {
                name: "BusinessActor".to_string(),
                extends: None,
                properties: vec![PropertySource {
                    name: "name".to_string(),
                    range: "string".to_string(),
                    required: true,
                    multivalued: false,
                }],
            },
        ];
        source.relationships = vec![RelationshipSource {
            name: "serving".to_string(),
            source: vec!["BusinessActor".to_string()],
            target: vec!["Capability".to_string()],
        }];

        let turtle = compile_to_turtle(&source).expect("should compile");
        assert!(turtle.contains("@prefix sch: <https://example.org/test#> ."));
        assert!(turtle.contains("sch:Capability a rdfs:Class ."));
        assert!(turtle.contains("sch:serving a rdfs:Class, gul:RelationshipType ."));
        assert!(turtle.contains("sh:minCount 1"));
        assert!(turtle.contains("sh:maxCount 1"));
    }

    #[test]
    fn rejects_duplicate_class_name() {
        let mut source = base_source();
        source.classes = vec![
            ClassSource {
                name: "Capability".to_string(),
                extends: None,
                properties: vec![],
            },
            ClassSource {
                name: "Capability".to_string(),
                extends: None,
                properties: vec![],
            },
        ];
        let diagnostics = compile_to_turtle(&source).unwrap_err();
        assert!(diagnostics.iter().any(|d| d.message.contains("duplicate")));
    }

    #[test]
    fn rejects_undeclared_extends_target() {
        let mut source = base_source();
        source.classes = vec![ClassSource {
            name: "ApplicationComponent".to_string(),
            extends: Some("Nonexistent".to_string()),
            properties: vec![],
        }];
        let diagnostics = compile_to_turtle(&source).unwrap_err();
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("not a declared class"))
        );
    }

    #[test]
    fn rejects_undeclared_relationship_endpoint() {
        let mut source = base_source();
        source.classes = vec![ClassSource {
            name: "Capability".to_string(),
            extends: None,
            properties: vec![],
        }];
        source.relationships = vec![RelationshipSource {
            name: "serving".to_string(),
            source: vec!["Nonexistent".to_string()],
            target: vec!["Capability".to_string()],
        }];
        let diagnostics = compile_to_turtle(&source).unwrap_err();
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("not a declared class"))
        );
    }

    #[test]
    fn rejects_unresolved_property_range() {
        let mut source = base_source();
        source.classes = vec![ClassSource {
            name: "Capability".to_string(),
            extends: None,
            properties: vec![PropertySource {
                name: "status".to_string(),
                range: "Nonexistent".to_string(),
                required: false,
                multivalued: false,
            }],
        }];
        let diagnostics = compile_to_turtle(&source).unwrap_err();
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("unresolved range"))
        );
    }

    #[test]
    fn accumulates_multiple_diagnostics() {
        let mut source = base_source();
        source.classes = vec![ClassSource {
            name: "ApplicationComponent".to_string(),
            extends: Some("Nonexistent".to_string()),
            properties: vec![PropertySource {
                name: "status".to_string(),
                range: "AlsoNonexistent".to_string(),
                required: false,
                multivalued: false,
            }],
        }];
        let diagnostics = compile_to_turtle(&source).unwrap_err();
        assert_eq!(diagnostics.len(), 2);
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

    #[test]
    fn foreign_prefixed_reference_defers_instead_of_rejecting() {
        let mut source = base_source();
        source
            .prefixes
            .insert("fhir".to_string(), "https://example.org/fhir#".to_string());
        source.classes = vec![ClassSource {
            name: "LocalRecord".to_string(),
            extends: Some("fhir:Patient".to_string()),
            properties: vec![],
        }];
        let turtle = compile_to_turtle(&source).expect("a foreign reference should still compile");
        assert!(turtle.contains("sch:LocalRecord rdfs:subClassOf fhir:Patient ."));
    }

    #[test]
    fn undeclared_prefix_reference_defers_with_a_placeholder() {
        let mut source = base_source();
        source.classes = vec![ClassSource {
            name: "LocalRecord".to_string(),
            extends: Some("ghost:Patient".to_string()),
            properties: vec![],
        }];
        let turtle = compile_to_turtle(&source).expect("should still compile");
        assert!(turtle.contains("<gulliver:unresolved-type/ghost:Patient>"));
    }
}
