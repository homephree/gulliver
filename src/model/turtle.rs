//! Compiles a `SchemaSource` (YAML-facing) into Turtle text: RDFS vocabulary
//! plus SHACL shapes, per "dev_log/RDF wrapping design.md". Identifier-safety
//! and duplicate names are checked here, before any Turtle is emitted,
//! because RDF is a set and silently dedupes triples — a duplicate
//! *declaration* can only be caught before it becomes RDF.
//!
//! Cross-references (`extends`, relationship endpoints, property ranges) may
//! be qualified (`label:LocalName`) against any entry in
//! `SchemaSource::prefixes`, or bare (`LocalName`, the file's own schema).
//! Whether a reference names anything that exists is **not** decided here: a
//! schema may be spread over several files (parts of one id), and a name may
//! be declared in another part or in an import, so this file's own
//! declarations can neither confirm nor deny it. It is emitted as written (or
//! as an unmatchable placeholder, for an undeclared label) and
//! `checks::check_schema` reports it — the "one validation path, not two"
//! principle in `CLAUDE.md`. One consequence: a bare `range:` naming an enum
//! compiles to `sh:in` only if the enum is declared in *this* file; an enum
//! used from another part must be declared here too (identical declarations in
//! several parts union).

use crate::diagnostic::Diagnostic;
use crate::model::schema_source::{PropertySource, SchemaSource};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

pub const GULLIVER_NS: &str = "https://humphries.tech/gulliver#";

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
        for described in e.value_descriptions.keys() {
            if !e.values.contains(described) {
                diagnostics.push(Diagnostic::new(format!(
                    "enum {:?} describes {described:?}, which is not one of its values",
                    e.name
                )));
            }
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
        for parent in &class.extends {
            check_class_reference(parent, &source.default, &mut diagnostics, || {
                format!("class {:?} extends {parent:?}, which", class.name)
            });
        }
        check_properties(
            &class.properties,
            "class",
            &class.name,
            &source.default,
            &mut diagnostics,
        );
    }

    for relationship in &source.relationships {
        check_properties(
            &relationship.properties,
            "relationship",
            &relationship.name,
            &source.default,
            &mut diagnostics,
        );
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
            check_class_reference(endpoint, &source.default, &mut diagnostics, || {
                format!(
                    "relationship {:?} references {endpoint:?}, which",
                    relationship.name
                )
            });
        }
    }

    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }

    Ok(emit_turtle(source, &enum_values))
}

/// Validates one reference (an `extends` target or a relationship endpoint) is
/// safe to embed — identifier-safety only. Whether it names a declared class is
/// left to `checks::check_schema`: a schema may be spread over several files
/// (parts of one id), so nothing in this file alone can confirm or deny it.
fn check_class_reference(
    reference: &str,
    default: &str,
    diagnostics: &mut Vec<Diagnostic>,
    describe: impl FnOnce() -> String,
) {
    let (prefix, local) = split_qualified(reference, default);
    if !is_valid_label(prefix) || !is_valid_local_name(local) {
        diagnostics.push(Diagnostic::new(format!(
            "{} is not a valid reference",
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

    // Every typed node must be typed with a declared class. (The schema's own nodes are typed
    // with these three, so the shape also holds when schema and data share a graph.)
    writeln!(
        out,
        "gul:DeclaredTypeShape a sh:NodeShape ;\n    sh:targetSubjectsOf rdf:type ;\n    \
         sh:property [ sh:path rdf:type ; sh:or ( [ sh:class rdfs:Class ] \
         [ sh:in ( rdfs:Class sh:NodeShape gul:RelationshipType ) ] ) ; \
         sh:message \"has a type that is not declared in any given schema\" ] .\n"
    )
    .unwrap();

    for class in &source.classes {
        let this_class = curie(default, &class.name);
        writeln!(out, "{this_class} a rdfs:Class .").unwrap();
        for parent in &class.extends {
            let parent_ref = reference_turtle(parent, &source.prefixes, default);
            writeln!(out, "{this_class} rdfs:subClassOf {parent_ref} .").unwrap();
        }
        if class.r#abstract {
            writeln!(out, "{this_class} gul:abstract true .").unwrap();
        }
        if let Some(package) = class.package.as_ref().or(source.package.as_ref()) {
            writeln!(
                out,
                "{this_class} gul:package {} .",
                turtle_string_literal(package)
            )
            .unwrap();
        }
        if let Some(description) = &class.description {
            writeln!(
                out,
                "{this_class} rdfs:comment {} .",
                turtle_string_literal(description)
            )
            .unwrap();
        }
        write!(
            out,
            "{this_class}Shape a sh:NodeShape ;\n    sh:targetClass {this_class}"
        )
        .unwrap();
        if class.r#abstract {
            write!(
                out,
                " ;\n    sh:property [ sh:path rdf:type ; sh:not [ sh:hasValue {this_class} ] ; \
                 sh:message {} ]",
                turtle_string_literal(&format!(
                    "{} is abstract: use one of its concrete subclasses",
                    class.name
                ))
            )
            .unwrap();
        }
        for property in &class.properties {
            write_property_shape(&mut out, property, source, default, enum_values);
        }
        writeln!(out, " .\n").unwrap();
    }

    for relationship in &source.relationships {
        let this_rel = curie(default, &relationship.name);
        writeln!(out, "{this_rel} a rdfs:Class, gul:RelationshipType .").unwrap();
        if let Some(description) = &relationship.description {
            writeln!(
                out,
                "{this_rel} rdfs:comment {} .",
                turtle_string_literal(description)
            )
            .unwrap();
        }
        write!(
            out,
            "{this_rel}Shape a sh:NodeShape ;\n    sh:targetClass {this_rel} ;\n    sh:property [ sh:path gul:source ; sh:or ( {} ) ] ;\n    sh:property [ sh:path gul:target ; sh:or ( {} ) ]",
            endpoint_list(&relationship.source, &source.prefixes, default),
            endpoint_list(&relationship.target, &source.prefixes, default),
        )
        .unwrap();
        for property in &relationship.properties {
            write_property_shape(&mut out, property, source, default, enum_values);
        }
        writeln!(out, " .\n").unwrap();
    }

    out
}

/// The shared checks on the properties declared on a class or a relationship type: a valid name, and a range that is
/// a built-in or a valid reference (whether that name exists is `check_schema`'s question).
fn check_properties(
    properties: &[PropertySource],
    owner_kind: &str,
    owner: &str,
    default: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for property in properties {
        if !is_valid_local_name(&property.name) {
            diagnostics.push(Diagnostic::new(format!(
                "property name {:?} on {owner_kind} {owner:?} is not a valid identifier",
                property.name
            )));
            continue;
        }
        if !is_builtin_range(&property.range) {
            let (prefix, local) = split_qualified(&property.range, default);
            if !is_valid_label(prefix) || !is_valid_local_name(local) {
                diagnostics.push(Diagnostic::new(format!(
                    "property {:?} on {owner_kind} {owner:?} has range {:?}, which is not a valid reference",
                    property.name, property.range
                )));
            }
        }
    }
}

/// ` ;\n    sh:property [ sh:path … ]` for one declared property.
fn write_property_shape(
    out: &mut String,
    property: &PropertySource,
    source: &SchemaSource,
    default: &str,
    enum_values: &HashMap<&str, &[String]>,
) {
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
    if let Some(description) = &property.description {
        write!(
            out,
            " ; sh:description {}",
            turtle_string_literal(description)
        )
        .unwrap();
    }
    write!(out, " ]").unwrap();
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
        "integer" => text_pattern(INTEGER_PATTERN, "an integer"),
        "boolean" => text_pattern(BOOLEAN_PATTERN, "a boolean (true or false)"),
        "date" => text_pattern(DATE_PATTERN, "a date (YYYY, YYYY-MM or YYYY-MM-DD)"),
        "datetime" => text_pattern(
            DATETIME_PATTERN,
            "a date, or a date and time (YYYY-MM-DDThh:mm[:ss][Z|+hh:mm])",
        ),
        "decimal" => text_pattern(DECIMAL_PATTERN, "a decimal number"),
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

// A model's values are text, so a typed scalar is checked with `sh:pattern` over an
// `xsd:string`: standard SHACL that any engine reads the same way (an `xsd:integer`
// datatype would reject every value, since none is written as a typed literal). A day
// that does not exist in its month (2019-02-30) is not caught.
pub(crate) const INTEGER_PATTERN: &str = "^[+-]?[0-9]+$";
pub(crate) const BOOLEAN_PATTERN: &str = "^(true|false)$";
pub(crate) const DECIMAL_PATTERN: &str = "^[+-]?([0-9]+([.][0-9]*)?|[.][0-9]+)$";
pub(crate) const DATE_PATTERN: &str = "^[0-9]{4}(-(0[1-9]|1[0-2])(-(0[1-9]|[12][0-9]|3[01]))?)?$";
pub(crate) const DATETIME_PATTERN: &str = "^[0-9]{4}(-(0[1-9]|1[0-2])(-(0[1-9]|[12][0-9]|3[01])(T([01][0-9]|2[0-3]):[0-5][0-9](:[0-5][0-9]([.][0-9]+)?)?(Z|[+-]([01][0-9]|2[0-3]):[0-5][0-9])?)?)?)?$";

fn text_pattern(pattern: &str, meaning: &str) -> String {
    format!(
        "sh:datatype xsd:string ; sh:pattern {} ; sh:message {}",
        turtle_string_literal(pattern),
        turtle_string_literal(&format!("not {meaning}"))
    )
}

fn is_builtin_range(range: &str) -> bool {
    matches!(
        range,
        "string" | "integer" | "boolean" | "date" | "datetime" | "decimal"
    )
}

pub(crate) fn is_valid_local_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A label or id — becomes a Turtle `@prefix`, so: starts with a letter or
/// `_`, then letters, digits, `_` or `-` (Turtle allows `-` inside a prefix).
/// Wider than `is_valid_local_name`, which stays strict for class and
/// property names.
pub(crate) fn is_valid_label(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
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
            namespace: "https://example.org/test#".to_string(),
            prefixes: [("sch".to_string(), "https://example.org/test#".to_string())]
                .into_iter()
                .collect(),
            default: "sch".to_string(),
            imports: vec![],
            package: None,
            classes: vec![],
            relationships: vec![],
            enums: vec![],
            retract: vec![],
            unset: vec![],
        }
    }

    #[test]
    fn compiles_well_formed_schema() {
        let mut source = base_source();
        source.classes = vec![
            ClassSource {
                r#abstract: false,
                name: "Capability".to_string(),
                extends: vec![],
                package: None,
                description: None,
                properties: vec![],
            },
            ClassSource {
                r#abstract: false,
                name: "BusinessActor".to_string(),
                extends: vec![],
                package: None,
                description: None,
                properties: vec![PropertySource {
                    name: "name".to_string(),
                    range: "string".to_string(),
                    required: true,
                    multivalued: false,
                    description: None,
                }],
            },
        ];
        source.relationships = vec![RelationshipSource {
            name: "serving".to_string(),
            source: vec!["BusinessActor".to_string()],
            target: vec!["Capability".to_string()],
            properties: vec![],
            description: None,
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
                r#abstract: false,
                name: "Capability".to_string(),
                extends: vec![],
                package: None,
                description: None,
                properties: vec![],
            },
            ClassSource {
                r#abstract: false,
                name: "Capability".to_string(),
                extends: vec![],
                package: None,
                description: None,
                properties: vec![],
            },
        ];
        let diagnostics = compile_to_turtle(&source).unwrap_err();
        assert!(diagnostics.iter().any(|d| d.message.contains("duplicate")));
    }

    #[test]
    fn a_description_compiles_to_a_comment_and_changes_nothing_else() {
        let mut source = base_source();
        source.classes = vec![ClassSource {
            r#abstract: false,
            name: "Thing".to_string(),
            extends: vec![],
            package: None,
            description: Some("A \"thing\".\nTwo lines.".to_string()),
            properties: vec![PropertySource {
                name: "label".to_string(),
                range: "string".to_string(),
                required: false,
                multivalued: false,
                description: Some("what it is called".to_string()),
            }],
        }];
        let turtle = compile_to_turtle(&source).expect("should compile");
        assert!(turtle.contains("rdfs:comment"), "{turtle}");
        assert!(
            turtle.contains("sh:description \"what it is called\""),
            "{turtle}"
        );
    }

    #[test]
    fn a_value_description_for_a_value_the_enum_lacks_is_reported() {
        let mut source = base_source();
        source.enums = vec![crate::model::schema_source::EnumSource {
            name: "Level".to_string(),
            values: vec!["low".to_string(), "high".to_string()],
            value_descriptions: [("mid".to_string(), "between".to_string())].into(),
            description: None,
        }];
        let diagnostics = compile_to_turtle(&source).unwrap_err();
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("not one of its values")),
            "{diagnostics:?}"
        );
    }

    #[test]
    fn an_undeclared_extends_target_compiles_and_is_left_to_check_schema() {
        let mut source = base_source();
        source.classes = vec![ClassSource {
            r#abstract: false,
            name: "ApplicationComponent".to_string(),
            extends: vec!["Nonexistent".to_string()],
            package: None,
            description: None,
            properties: vec![],
        }];
        let turtle = compile_to_turtle(&source).expect("it may live in another part");
        assert!(turtle.contains("sch:ApplicationComponent rdfs:subClassOf sch:Nonexistent ."));
    }

    #[test]
    fn a_files_default_package_applies_to_classes_that_state_none() {
        let mut source = base_source();
        source.package = Some("Delivery".to_string());
        let class = |name: &str, package: Option<&str>| ClassSource {
            r#abstract: false,
            name: name.to_string(),
            extends: vec![],
            package: package.map(str::to_string),
            description: None,
            properties: vec![],
        };
        source.classes = vec![class("Plain", None), class("Own", Some("Other"))];
        let turtle = compile_to_turtle(&source).unwrap();
        assert!(turtle.contains("sch:Plain gul:package \"Delivery\" ."));
        assert!(turtle.contains("sch:Own gul:package \"Other\" ."));
        assert!(!turtle.contains("sch:Own gul:package \"Delivery\" ."));
    }

    #[test]
    fn extends_may_name_several_parents_and_a_package_is_recorded() {
        let mut source = base_source();
        source.classes = vec![ClassSource {
            r#abstract: false,
            name: "Both".to_string(),
            extends: vec!["A".to_string(), "B".to_string()],
            package: Some("Operational::Structure".to_string()),
            description: None,
            properties: vec![],
        }];
        let turtle = compile_to_turtle(&source).unwrap();
        assert!(turtle.contains("sch:Both rdfs:subClassOf sch:A ."));
        assert!(turtle.contains("sch:Both rdfs:subClassOf sch:B ."));
        assert!(turtle.contains("sch:Both gul:package \"Operational::Structure\" ."));
    }

    #[test]
    fn extends_accepts_one_name_or_a_list_in_yaml() {
        #[derive(serde::Deserialize)]
        struct Wrapper {
            classes: Vec<ClassSource>,
        }
        let one: Wrapper =
            serde_json::from_str(r#"{"classes":[{"name":"A","extends":"B"}]}"#).unwrap();
        assert_eq!(one.classes[0].extends, vec!["B"]);
        let many: Wrapper =
            serde_json::from_str(r#"{"classes":[{"name":"A","extends":["B","C"]}]}"#).unwrap();
        assert_eq!(many.classes[0].extends, vec!["B", "C"]);
        let none: Wrapper = serde_json::from_str(r#"{"classes":[{"name":"A"}]}"#).unwrap();
        assert!(none.classes[0].extends.is_empty());
    }

    #[test]
    fn an_undeclared_relationship_endpoint_compiles_and_is_left_to_check_schema() {
        let mut source = base_source();
        source.relationships = vec![RelationshipSource {
            name: "serving".to_string(),
            source: vec!["Nonexistent".to_string()],
            target: vec!["Capability".to_string()],
            properties: vec![],
            description: None,
        }];
        assert!(compile_to_turtle(&source).is_ok());
    }

    #[test]
    fn an_unsafe_reference_is_still_rejected() {
        let mut source = base_source();
        source.classes = vec![ClassSource {
            r#abstract: false,
            name: "A".to_string(),
            extends: vec!["not valid".to_string()],
            package: None,
            description: None,
            properties: vec![],
        }];
        let diagnostics = compile_to_turtle(&source).unwrap_err();
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("not a valid reference"))
        );
    }

    #[test]
    fn accumulates_multiple_diagnostics() {
        let mut source = base_source();
        source.classes = vec![ClassSource {
            r#abstract: false,
            name: "bad name".to_string(),
            extends: vec![],
            package: None,
            description: None,
            properties: vec![PropertySource {
                name: "also bad".to_string(),
                range: "string".to_string(),
                required: false,
                multivalued: false,
                description: None,
            }],
        }];
        let diagnostics = compile_to_turtle(&source).unwrap_err();
        assert!(!diagnostics.is_empty());
        source.classes.push(ClassSource {
            r#abstract: false,
            name: "worse name".to_string(),
            extends: vec![],
            package: None,
            description: None,
            properties: vec![],
        });
        assert!(compile_to_turtle(&source).unwrap_err().len() >= 2);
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
            r#abstract: false,
            name: "LocalRecord".to_string(),
            extends: vec!["fhir:Patient".to_string()],
            package: None,
            description: None,
            properties: vec![],
        }];
        let turtle = compile_to_turtle(&source).expect("a foreign reference should still compile");
        assert!(turtle.contains("sch:LocalRecord rdfs:subClassOf fhir:Patient ."));
    }

    #[test]
    fn undeclared_prefix_reference_defers_with_a_placeholder() {
        let mut source = base_source();
        source.classes = vec![ClassSource {
            r#abstract: false,
            name: "LocalRecord".to_string(),
            extends: vec!["ghost:Patient".to_string()],
            package: None,
            description: None,
            properties: vec![],
        }];
        let turtle = compile_to_turtle(&source).expect("should still compile");
        assert!(turtle.contains("<gulliver:unresolved-type/ghost:Patient>"));
    }
}
