//! Compiles a `SchemaSource` (YAML-facing) into Turtle text: RDFS vocabulary
//! plus SHACL shapes, per "RDF wrapping design.md". Cross-references
//! (`extends`, relationship endpoints, property ranges) and duplicate names
//! are checked here, before any Turtle is emitted, because RDF is a set and
//! silently dedupes triples — a duplicate *declaration* can only be caught
//! before it becomes RDF.

use crate::diagnostic::Diagnostic;
use crate::model::schema_source::SchemaSource;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

pub const GULLIVER_NS: &str = "https://gulliver.dev/ns#";

/// Compiles a schema source into Turtle. Returns all cross-reference and
/// duplicate-name problems found, if any, instead of emitting Turtle.
pub fn compile_to_turtle(source: &SchemaSource) -> Result<String, Vec<Diagnostic>> {
    let mut diagnostics = Vec::new();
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
        if let Some(parent) = &class.extends
            && !class_names.contains(parent.as_str())
        {
            diagnostics.push(Diagnostic::new(format!(
                "class {:?} extends undeclared class {:?}",
                class.name, parent
            )));
        }
        for property in &class.properties {
            if !is_valid_local_name(&property.name) {
                diagnostics.push(Diagnostic::new(format!(
                    "property name {:?} on class {:?} is not a valid identifier",
                    property.name, class.name
                )));
                continue;
            }
            if !is_builtin_range(&property.range)
                && !class_names.contains(property.range.as_str())
                && !enum_values.contains_key(property.range.as_str())
            {
                diagnostics.push(Diagnostic::new(format!(
                    "property {:?} on class {:?} has unresolved range {:?}",
                    property.name, class.name, property.range
                )));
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
            if !class_names.contains(endpoint.as_str()) {
                diagnostics.push(Diagnostic::new(format!(
                    "relationship {:?} references undeclared class {:?}",
                    relationship.name, endpoint
                )));
            }
        }
    }

    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }

    Ok(emit_turtle(source, &class_names, &enum_values))
}

fn emit_turtle(
    source: &SchemaSource,
    class_names: &HashSet<&str>,
    enum_values: &HashMap<&str, &[String]>,
) -> String {
    let mut out = String::new();
    writeln!(out, "@prefix : <{}> .", source.namespace).unwrap();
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

    for class in &source.classes {
        writeln!(out, ":{} a rdfs:Class .", class.name).unwrap();
        if let Some(parent) = &class.extends {
            writeln!(out, ":{} rdfs:subClassOf :{} .", class.name, parent).unwrap();
        }
        write!(
            out,
            ":{}Shape a sh:NodeShape ;\n    sh:targetClass :{}",
            class.name, class.name
        )
        .unwrap();
        for property in &class.properties {
            write!(
                out,
                " ;\n    sh:property [ sh:path :{} ; {}",
                property.name,
                range_constraint(&property.range, class_names, enum_values)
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
        writeln!(
            out,
            ":{} a rdfs:Class, gul:RelationshipType .",
            relationship.name
        )
        .unwrap();
        writeln!(
            out,
            ":{}Shape a sh:NodeShape ;\n    sh:targetClass :{} ;\n    sh:property [ sh:path gul:source ; sh:or ( {} ) ] ;\n    sh:property [ sh:path gul:target ; sh:or ( {} ) ] .\n",
            relationship.name,
            relationship.name,
            endpoint_list(&relationship.source),
            endpoint_list(&relationship.target),
        )
        .unwrap();
    }

    out
}

fn endpoint_list(types: &[String]) -> String {
    types
        .iter()
        .map(|t| format!("[ sh:class :{t} ]"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn range_constraint(
    range: &str,
    class_names: &HashSet<&str>,
    enum_values: &HashMap<&str, &[String]>,
) -> String {
    match range {
        "string" => "sh:datatype xsd:string".to_string(),
        "integer" => "sh:datatype xsd:integer".to_string(),
        "boolean" => "sh:datatype xsd:boolean".to_string(),
        other if class_names.contains(other) => format!("sh:class :{other}"),
        other if enum_values.contains_key(other) => {
            let values = enum_values[other]
                .iter()
                .map(|v| turtle_string_literal(v))
                .collect::<Vec<_>>()
                .join(" ");
            format!("sh:in ( {values} )")
        }
        _ => unreachable!("range already validated by compile_to_turtle"),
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
            namespace: "https://example.org/test#".to_string(),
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
        assert!(turtle.contains(":Capability a rdfs:Class ."));
        assert!(turtle.contains(":serving a rdfs:Class, gul:RelationshipType ."));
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
                .any(|d| d.message.contains("undeclared class"))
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
                .any(|d| d.message.contains("undeclared class"))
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
}
