//! RDF-level semantic checks run after a schema (however it was authored —
//! compiled from YAML or ingested directly as Turtle) has been loaded into
//! its named graph. These are the checks that only the store can answer:
//! shape/class references and inheritance cycles.

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use oxigraph::model::{NamedNode, NamedOrBlankNode, Term};
use oxigraph::store::Store;
use std::collections::{HashMap, HashSet};

// The RDF/RDFS/SHACL vocabulary these checks recognize. This is also,
// de facto, the required vocabulary for a hand-authored Turtle schema (see
// "ttl-schema.md") — anything using different predicates for the same idea
// simply won't be seen by these checks.
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDF_FIRST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#first";
const RDF_REST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#rest";
const RDF_NIL: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#nil";
const RDFS_CLASS: &str = "http://www.w3.org/2000/01/rdf-schema#Class";
const RDFS_SUBCLASS_OF: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";
const SH_NODE_SHAPE: &str = "http://www.w3.org/ns/shacl#NodeShape";
const SH_TARGET_CLASS: &str = "http://www.w3.org/ns/shacl#targetClass";
const SH_PROPERTY: &str = "http://www.w3.org/ns/shacl#property";
const SH_OR: &str = "http://www.w3.org/ns/shacl#or";
const SH_CLASS: &str = "http://www.w3.org/ns/shacl#class";
const SH_PATH: &str = "http://www.w3.org/ns/shacl#path";
const SH_MIN_COUNT: &str = "http://www.w3.org/ns/shacl#minCount";
const SH_MAX_COUNT: &str = "http://www.w3.org/ns/shacl#maxCount";
const SH_DATATYPE: &str = "http://www.w3.org/ns/shacl#datatype";
const SH_IN: &str = "http://www.w3.org/ns/shacl#in";
const XSD_INTEGER: &str = "http://www.w3.org/2001/XMLSchema#integer";
const XSD_BOOLEAN: &str = "http://www.w3.org/2001/XMLSchema#boolean";
pub const GUL_RELATIONSHIP_TYPE: &str = "https://gulliver.dev/ns#RelationshipType";

/// Internal result of `check_schema`: the element/relationship names found,
/// paired with whatever diagnostics the checks raised. Not itself a command
/// output type — `ArchitectureGraph::finish_load` (`mod.rs`) consumes it to
/// build a `Schema` on success, or returns the diagnostics on failure. It
/// never reaches a command's printed output directly.
pub struct SchemaCheck {
    pub element_types: Vec<String>,
    pub relationship_types: Vec<String>,
    pub diagnostics: DiagnosticDocument,
}

/// Entry point for the RDF-level checks: queries `graph` in `store` for its
/// classes and relationship types, then validates SHACL shape/class
/// references and `rdfs:subClassOf` inheritance for cycles. Runs after
/// `ArchitectureGraph::ingest_turtle` has already put the triples in place.
pub fn check_schema(store: &Store, graph: &NamedNode) -> SchemaCheck {
    let mut diagnostics = DiagnosticDocument::default();

    let all_classes = subjects_of_type(store, graph, RDFS_CLASS);
    let class_set: HashSet<&str> = all_classes.iter().map(String::as_str).collect();

    let relationship_types = subjects_of_type(store, graph, GUL_RELATIONSHIP_TYPE);
    let relationship_set: HashSet<&str> = relationship_types.iter().map(String::as_str).collect();

    let element_types: Vec<String> = all_classes
        .iter()
        .filter(|c| !relationship_set.contains(c.as_str()))
        .cloned()
        .collect();

    for class in &all_classes {
        let subject = NamedOrBlankNode::NamedNode(nn(class));
        for parent in objects_for(store, graph, &subject, RDFS_SUBCLASS_OF) {
            if let Term::NamedNode(parent) = &parent
                && !class_set.contains(parent.as_str())
            {
                diagnostics.push(Diagnostic::new(format!(
                    "{class} extends undeclared class {}",
                    parent.as_str()
                )));
            }
        }
    }

    if let Some(cycle) = find_subclass_cycle(store, graph, &all_classes) {
        diagnostics.push(Diagnostic::new(format!(
            "inheritance cycle detected: {}",
            cycle.join(" -> ")
        )));
    }

    let shapes = subjects_of_type(store, graph, SH_NODE_SHAPE);
    for shape in &shapes {
        let shape_node = NamedOrBlankNode::NamedNode(nn(shape));

        for target in objects_for(store, graph, &shape_node, SH_TARGET_CLASS) {
            if let Term::NamedNode(target) = &target
                && !class_set.contains(target.as_str())
            {
                diagnostics.push(Diagnostic::new(format!(
                    "shape {shape} targets undeclared class {}",
                    target.as_str()
                )));
            }
        }

        for property_shape in objects_for(store, graph, &shape_node, SH_PROPERTY) {
            let Some(property_shape) = as_subject(&property_shape) else {
                continue;
            };
            check_class_refs(
                store,
                graph,
                &property_shape,
                shape,
                &class_set,
                &mut diagnostics,
            );

            for or_head in objects_for(store, graph, &property_shape, SH_OR) {
                for item in walk_rdf_list(store, graph, &or_head) {
                    let Some(item_node) = as_subject(&item) else {
                        continue;
                    };
                    check_class_refs(
                        store,
                        graph,
                        &item_node,
                        shape,
                        &class_set,
                        &mut diagnostics,
                    );
                }
            }
        }
    }

    SchemaCheck {
        element_types,
        relationship_types,
        diagnostics,
    }
}

/// Result of `check_model`: how many elements/relationships were found (for
/// the success summary), paired with whatever diagnostics the shape
/// evaluation raised.
pub struct ModelCheck {
    pub element_count: usize,
    pub relationship_count: usize,
    pub diagnostics: DiagnosticDocument,
}

/// Validates a model graph against one or more schema graphs: every model
/// instance's declared type must be a class or relationship type declared in
/// one of the schemas, and every SHACL shape those schemas declare is
/// evaluated against the model instances it targets.
///
/// This is "Option A" from the RDF-wrapping design's fork: rather than a
/// general SHACL engine, `check_property_shape` below hand-evaluates exactly
/// the property-shape constructs `turtle::compile_to_turtle` emits —
/// `sh:minCount`/`sh:maxCount`, `sh:datatype`, `sh:class` (direct or via
/// `sh:or`), `sh:in`. A relationship's `gul:source`/`gul:target` endpoints
/// are ordinary property shapes in this representation (see
/// "RDF wrapping design.md"), so this one evaluator checks both element
/// properties and relationship endpoints — no special-casing needed.
pub fn check_model(
    store: &Store,
    model_graph: &NamedNode,
    schema_graphs: &[&NamedNode],
) -> ModelCheck {
    let mut diagnostics = DiagnosticDocument::default();

    let mut all_classes: HashSet<String> = HashSet::new();
    let mut all_relationship_types: HashSet<String> = HashSet::new();
    for schema_graph in schema_graphs.iter().copied() {
        all_classes.extend(subjects_of_type(store, schema_graph, RDFS_CLASS));
        all_relationship_types.extend(subjects_of_type(store, schema_graph, GUL_RELATIONSHIP_TYPE));
    }

    let instances = subjects_with_predicate(store, model_graph, RDF_TYPE);
    for (subject, type_iri) in &instances {
        if !all_classes.contains(type_iri) {
            diagnostics.push(Diagnostic::new(format!(
                "{subject} has undeclared type {type_iri} (not found in any given schema)"
            )));
        }
    }
    let element_count = instances
        .iter()
        .filter(|(_, type_iri)| !all_relationship_types.contains(type_iri))
        .count();
    let relationship_count = instances.len() - element_count;

    for schema_graph in schema_graphs.iter().copied() {
        for shape in subjects_of_type(store, schema_graph, SH_NODE_SHAPE) {
            let shape_node = NamedOrBlankNode::NamedNode(nn(&shape));
            let Some(target_class) = objects_for(store, schema_graph, &shape_node, SH_TARGET_CLASS)
                .into_iter()
                .next()
                .and_then(|t| as_named_node_string(&t))
            else {
                continue;
            };

            // Per SHACL's sh:targetClass semantics, a shape targeting a
            // class also targets instances of every class that (transitively)
            // extends it — so a subclass's instances still see the parent
            // shape's constraints, even ones the subclass doesn't repeat.
            let mut target_elements: Vec<String> =
                class_and_descendants(store, schema_graph, &target_class)
                    .into_iter()
                    .flat_map(|class| subjects_of_type(store, model_graph, &class))
                    .collect();
            target_elements.sort();
            target_elements.dedup();

            for element_iri in target_elements {
                let focus = NamedOrBlankNode::NamedNode(nn(&element_iri));
                for property_shape in objects_for(store, schema_graph, &shape_node, SH_PROPERTY) {
                    let Some(property_shape_node) = as_subject(&property_shape) else {
                        continue;
                    };
                    check_property_shape(
                        store,
                        schema_graph,
                        model_graph,
                        &property_shape_node,
                        &focus,
                        &element_iri,
                        &mut diagnostics,
                    );
                }
            }
        }
    }

    ModelCheck {
        element_count,
        relationship_count,
        diagnostics,
    }
}

/// `target_class` plus every class that (transitively) extends it via
/// `rdfs:subClassOf`, within `schema_graph`. The traversal is a plain
/// worklist with a seen-set (`result.insert` returning `false` stops
/// reprocessing) rather than the three-state DFS `find_subclass_cycle` uses
/// — that one exists to *detect* cycles in a graph that might have them;
/// this one only ever runs on a schema graph `check_schema` has already
/// confirmed is acyclic, so a simple seen-set is sufficient and cannot loop.
fn class_and_descendants(
    store: &Store,
    schema_graph: &NamedNode,
    target_class: &str,
) -> HashSet<String> {
    let mut result = HashSet::new();
    result.insert(target_class.to_string());
    let mut frontier = vec![target_class.to_string()];
    while let Some(class) = frontier.pop() {
        for child in subjects_for_object(store, schema_graph, RDFS_SUBCLASS_OF, &class) {
            if result.insert(child.clone()) {
                frontier.push(child);
            }
        }
    }
    result
}

/// Evaluates one SHACL property shape against `focus_node`'s actual values
/// in `model_graph`. `focus_label` is just the focus node's IRI, threaded
/// through for readable diagnostics.
fn check_property_shape(
    store: &Store,
    schema_graph: &NamedNode,
    model_graph: &NamedNode,
    property_shape: &NamedOrBlankNode,
    focus_node: &NamedOrBlankNode,
    focus_label: &str,
    diagnostics: &mut DiagnosticDocument,
) {
    let Some(path_iri) = objects_for(store, schema_graph, property_shape, SH_PATH)
        .into_iter()
        .next()
        .and_then(|t| as_named_node_string(&t))
    else {
        return; // malformed shape — the owning schema was already checked by check_schema
    };

    let values = objects_for(store, model_graph, focus_node, &path_iri);

    if let Some(min) = count_constraint(store, schema_graph, property_shape, SH_MIN_COUNT)
        && values.len() < min
    {
        diagnostics.push(Diagnostic::new(format!(
            "{focus_label} has {} value(s) for {path_iri}, expected at least {min}",
            values.len()
        )));
    }
    if let Some(max) = count_constraint(store, schema_graph, property_shape, SH_MAX_COUNT)
        && values.len() > max
    {
        diagnostics.push(Diagnostic::new(format!(
            "{focus_label} has {} value(s) for {path_iri}, expected at most {max}",
            values.len()
        )));
    }

    let datatype = objects_for(store, schema_graph, property_shape, SH_DATATYPE)
        .into_iter()
        .next()
        .and_then(|t| as_named_node_string(&t));
    let allowed_classes = allowed_classes_for(store, schema_graph, property_shape);
    let permitted_values = objects_for(store, schema_graph, property_shape, SH_IN)
        .into_iter()
        .next()
        .map(|head| walk_rdf_list(store, schema_graph, &head));

    for value in &values {
        if let Some(datatype_iri) = &datatype {
            check_datatype(datatype_iri, value, &path_iri, focus_label, diagnostics);
        }
        if !allowed_classes.is_empty() {
            check_value_class(
                store,
                model_graph,
                value,
                &allowed_classes,
                &path_iri,
                focus_label,
                diagnostics,
            );
        }
        if let Some(list) = &permitted_values
            && !list.contains(value)
        {
            diagnostics.push(Diagnostic::new(format!(
                "{focus_label} value for {path_iri} is not one of the permitted values"
            )));
        }
    }
}

/// Reads `sh:minCount`/`sh:maxCount` (whichever `predicate_iri` names) off a
/// property shape as a `usize`. Absent means "no constraint" — SHACL treats
/// a missing cardinality bound as unconstrained on that side, not zero.
fn count_constraint(
    store: &Store,
    graph: &NamedNode,
    property_shape: &NamedOrBlankNode,
    predicate_iri: &str,
) -> Option<usize> {
    objects_for(store, graph, property_shape, predicate_iri)
        .into_iter()
        .next()
        .and_then(|t| match t {
            Term::Literal(literal) => literal.value().parse().ok(),
            _ => None,
        })
}

/// Every class a property shape's value is allowed to be: from a direct
/// `sh:class`, or from `[ sh:class :X ]` alternatives nested in an `sh:or`
/// list. Relationship endpoints are always written as `sh:or` (see
/// "ttl-schema.md"); a plain object-valued element property would use a
/// direct `sh:class` — this checks both the same way `check_class_refs`
/// (schema-shape validation) does, but collecting rather than reporting.
fn allowed_classes_for(
    store: &Store,
    graph: &NamedNode,
    property_shape: &NamedOrBlankNode,
) -> Vec<String> {
    let mut classes: Vec<String> = objects_for(store, graph, property_shape, SH_CLASS)
        .into_iter()
        .filter_map(|t| as_named_node_string(&t))
        .collect();

    for or_head in objects_for(store, graph, property_shape, SH_OR) {
        for item in walk_rdf_list(store, graph, &or_head) {
            let Some(item_node) = as_subject(&item) else {
                continue;
            };
            classes.extend(
                objects_for(store, graph, &item_node, SH_CLASS)
                    .into_iter()
                    .filter_map(|t| as_named_node_string(&t)),
            );
        }
    }
    classes
}

/// Checks one value against `sh:datatype` — a value that isn't even a
/// literal (e.g. a reference where a literal was expected) is reported
/// directly; otherwise, for the datatypes `turtle.rs` ever emits, checks the
/// literal's text actually parses as that type (values are always stored as
/// plain strings — see "yaml-model.md" — so this is a parse check, not a
/// stored-datatype-tag check).
fn check_datatype(
    datatype_iri: &str,
    value: &Term,
    path: &str,
    focus_label: &str,
    diagnostics: &mut DiagnosticDocument,
) {
    let Term::Literal(literal) = value else {
        diagnostics.push(Diagnostic::new(format!(
            "{focus_label} value for {path} should be a literal, not a reference"
        )));
        return;
    };
    let parses = match datatype_iri {
        XSD_INTEGER => literal.value().parse::<i64>().is_ok(),
        XSD_BOOLEAN => literal.value().parse::<bool>().is_ok(),
        _ => true, // xsd:string (or anything else) — any literal text is valid
    };
    if !parses {
        diagnostics.push(Diagnostic::new(format!(
            "{focus_label} value {:?} for {path} is not a valid value for {datatype_iri}",
            literal.value()
        )));
    }
}

/// Checks one value against an `allowed` class list — a value that isn't a
/// reference (e.g. a literal where a reference was expected) is reported
/// directly; otherwise its `rdf:type` in `model_graph` must include at least
/// one of `allowed`.
fn check_value_class(
    store: &Store,
    model_graph: &NamedNode,
    value: &Term,
    allowed: &[String],
    path: &str,
    focus_label: &str,
    diagnostics: &mut DiagnosticDocument,
) {
    let Some(subject) = as_subject(value) else {
        diagnostics.push(Diagnostic::new(format!(
            "{focus_label} value for {path} should be a reference, not a literal"
        )));
        return;
    };
    let actual_types: Vec<String> = objects_for(store, model_graph, &subject, RDF_TYPE)
        .into_iter()
        .filter_map(|t| as_named_node_string(&t))
        .collect();
    if !actual_types.iter().any(|t| allowed.contains(t)) {
        diagnostics.push(Diagnostic::new(format!(
            "{focus_label} value for {path} has type(s) {actual_types:?}, expected one of {allowed:?}"
        )));
    }
}

/// All `(subject, object)` pairs for `?s <predicate_iri> ?o` in `graph`,
/// restricted to IRI-to-IRI triples — used to enumerate every model
/// instance's declared type (`rdf:type`), regardless of what that type
/// turns out to be (unlike `subjects_of_type`, which already knows the type
/// it's looking for).
fn subjects_with_predicate(
    store: &Store,
    graph: &NamedNode,
    predicate_iri: &str,
) -> Vec<(String, String)> {
    let predicate = nn(predicate_iri);
    store
        .quads_for_pattern(None, Some(predicate.as_ref()), None, Some(graph.into()))
        .filter_map(Result::ok)
        .filter_map(|q| match (q.subject, q.object) {
            (NamedOrBlankNode::NamedNode(s), Term::NamedNode(o)) => {
                Some((s.into_string(), o.into_string()))
            }
            _ => None,
        })
        .collect()
}

/// All subjects `?s` such that `?s <predicate_iri> <object_iri>` holds in
/// `graph` — the mirror of `objects_for` (which walks a subject's outgoing
/// edges): this walks a *known object's* incoming edges along one
/// predicate. Used to find a class's direct subclasses
/// (`?child rdfs:subClassOf <class>`).
fn subjects_for_object(
    store: &Store,
    graph: &NamedNode,
    predicate_iri: &str,
    object_iri: &str,
) -> Vec<String> {
    let predicate = nn(predicate_iri);
    let object = nn(object_iri);
    store
        .quads_for_pattern(
            None,
            Some(predicate.as_ref()),
            Some(object.as_ref().into()),
            Some(graph.into()),
        )
        .filter_map(Result::ok)
        .filter_map(|q| match q.subject {
            NamedOrBlankNode::NamedNode(n) => Some(n.into_string()),
            NamedOrBlankNode::BlankNode(_) => None,
        })
        .collect()
}

fn as_named_node_string(term: &Term) -> Option<String> {
    match term {
        Term::NamedNode(n) => Some(n.clone().into_string()),
        _ => None,
    }
}

/// Checks every `sh:class` object hanging off `subject` against `class_set`,
/// reporting any that aren't a declared class. Shared by the two places a
/// class reference can appear: directly on a property shape, and on each
/// alternative inside that property shape's `sh:or` list (relationship
/// endpoints are always written as `sh:or` even for a single permitted
/// type — see "ttl-schema.md").
fn check_class_refs(
    store: &Store,
    graph: &NamedNode,
    subject: &NamedOrBlankNode,
    owning_shape: &str,
    class_set: &HashSet<&str>,
    diagnostics: &mut DiagnosticDocument,
) {
    for class_ref in objects_for(store, graph, subject, SH_CLASS) {
        if let Term::NamedNode(class_ref) = &class_ref
            && !class_set.contains(class_ref.as_str())
        {
            diagnostics.push(Diagnostic::new(format!(
                "shape {owning_shape} references undeclared class {}",
                class_ref.as_str()
            )));
        }
    }
}

/// Unpacks a Turtle `( a b c )` list starting at `head` into its elements.
/// RDF has no native list type — `( ... )` syntax is sugar for a chain of
/// blank-node cons cells linked by `rdf:first`/`rdf:rest`, terminated by
/// `rdf:nil` — so reading one back out means walking that chain one link at
/// a time rather than a single query. Used to reach the individual
/// `[ sh:class :X ]` alternatives inside an `sh:or (...)`.
fn walk_rdf_list(store: &Store, graph: &NamedNode, head: &Term) -> Vec<Term> {
    let mut items = Vec::new();
    let mut current = head.clone();
    while let Some(current_subject) = as_subject(&current) {
        let Some(first) = objects_for(store, graph, &current_subject, RDF_FIRST)
            .into_iter()
            .next()
        else {
            break;
        };
        items.push(first);

        let Some(rest) = objects_for(store, graph, &current_subject, RDF_REST)
            .into_iter()
            .next()
        else {
            break;
        };
        if matches!(&rest, Term::NamedNode(n) if n.as_str() == RDF_NIL) {
            break;
        }
        current = rest;
    }
    items
}

/// Three-state DFS (depth-first search) over `rdfs:subClassOf` edges (child
/// -> parent), reporting the actual cycle path — per the cycle-handling
/// convention in `CLAUDE.md`.
///
/// A plain visited-set can't tell a cycle apart from a valid diamond (`D`
/// reachable from `A` via both `B` and `C` — legitimate, not a cycle):
/// both look like "revisiting a seen node." Three colors disambiguate:
/// **White** = never visited; **Gray** = an ancestor of the node currently
/// being explored (still open, on the path from the root); **Black** =
/// fully explored, nothing more to find there. Reaching a Gray node is a
/// genuine back-edge — you've looped onto your own ancestor, i.e. a cycle.
/// Reaching a Black node (the diamond's `D`, the second time it's reached)
/// is safe: it's already been fully checked via another branch.
///
/// Implemented iteratively rather than as a recursive function: each stack
/// entry is `(node, next_idx)` — "next_idx" is which of `node`'s parents to
/// look at when this entry is next popped, standing in for where a
/// recursive call would resume after a child call returns.
fn find_subclass_cycle(
    store: &Store,
    graph: &NamedNode,
    classes: &[String],
) -> Option<Vec<String>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Color {
        /// Not yet reached by any traversal.
        White,
        /// An ancestor of the node currently being explored — still "open."
        /// Reaching a Gray node again is the back-edge that means a cycle.
        Gray,
        /// Fully explored: it and everything reachable from it is clear.
        Black,
    }

    let mut color: HashMap<String, Color> =
        classes.iter().map(|c| (c.clone(), Color::White)).collect();

    for start in classes {
        if color[start] != Color::White {
            continue;
        }
        let mut path: Vec<String> = vec![start.clone()];
        let mut stack: Vec<(String, usize)> = vec![(start.clone(), 0)];
        color.insert(start.clone(), Color::Gray);

        while let Some((node, next_idx)) = stack.pop() {
            let subject = NamedOrBlankNode::NamedNode(nn(&node));
            let parents: Vec<String> = objects_for(store, graph, &subject, RDFS_SUBCLASS_OF)
                .into_iter()
                .filter_map(|t| match t {
                    Term::NamedNode(n) => Some(n.into_string()),
                    _ => None,
                })
                .collect();

            match parents.get(next_idx) {
                Some(parent) => {
                    stack.push((node, next_idx + 1));
                    match color.get(parent).copied() {
                        Some(Color::Gray) => {
                            path.push(parent.clone());
                            return Some(path);
                        }
                        Some(Color::White) => {
                            color.insert(parent.clone(), Color::Gray);
                            path.push(parent.clone());
                            stack.push((parent.clone(), 0));
                        }
                        _ => {}
                    }
                }
                None => {
                    color.insert(node, Color::Black);
                    path.pop();
                }
            }
        }
    }

    None
}

/// A query result (`Term`, which may be a literal) can only be reused as
/// the subject of a further query if it's a `NamedNode` or `BlankNode` —
/// literals can't head triples in RDF. `None` for the (never-expected-here)
/// literal case just means "nothing more to walk from this value."
fn as_subject(term: &Term) -> Option<NamedOrBlankNode> {
    match term {
        Term::NamedNode(n) => Some(NamedOrBlankNode::NamedNode(n.clone())),
        Term::BlankNode(b) => Some(NamedOrBlankNode::BlankNode(b.clone())),
        _ => None,
    }
}

/// Rebuilds a `NamedNode` from an IRI string already read back out of the
/// store (e.g. from `subjects_of_type`). `new_unchecked` skips IRI syntax
/// validation deliberately — the text was only ever accepted into the store
/// as a valid IRI in the first place, so re-validating it here would be
/// pure overhead.
fn nn(iri: &str) -> NamedNode {
    NamedNode::new_unchecked(iri)
}

/// All subjects `?s` such that `?s rdf:type <type_iri>` holds in `graph` —
/// e.g. every declared class, or every declared SHACL shape. `Store` keeps a
/// hash-indexed list per term position (subject/predicate/object/graph), so
/// this walks only the quads containing `type_iri`, not the whole store.
/// Converts straight to owned `String`s: the RDF term types stop here and
/// don't spread into the rest of this file's checking logic, and the result
/// ends up as plain `Vec<String>` either way (`SchemaCheck`'s
/// `element_types`/`relationship_types`, ultimately serialized as YAML).
fn subjects_of_type(store: &Store, graph: &NamedNode, type_iri: &str) -> Vec<String> {
    let rdf_type = nn(RDF_TYPE);
    let target_type = nn(type_iri);
    store
        .quads_for_pattern(
            None,
            Some(rdf_type.as_ref()),
            Some(target_type.as_ref().into()),
            Some(graph.into()),
        )
        .filter_map(Result::ok)
        .filter_map(|q| match q.subject {
            NamedOrBlankNode::NamedNode(n) => Some(n.into_string()),
            NamedOrBlankNode::BlankNode(_) => None,
        })
        .collect()
}

/// All objects `?o` such that `subject <predicate_iri> ?o` holds in `graph`
/// — i.e. `subject`'s outgoing edges along one predicate. The other half of
/// the pair with `subjects_of_type`: that one finds nodes by type, this one
/// walks edges from a node already in hand (a class's `rdfs:subClassOf`
/// parents, a shape's `sh:targetClass`/`sh:property`, and so on).
fn objects_for(
    store: &Store,
    graph: &NamedNode,
    subject: &NamedOrBlankNode,
    predicate_iri: &str,
) -> Vec<Term> {
    let predicate = nn(predicate_iri);
    store
        .quads_for_pattern(
            Some(subject.as_ref()),
            Some(predicate.as_ref()),
            None,
            Some(graph.into()),
        )
        .filter_map(Result::ok)
        .map(|q| q.object)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxigraph::io::{RdfFormat, RdfParser};
    use oxigraph::store::Store;

    fn store_with_graph(turtle: &str) -> (Store, NamedNode) {
        let store = Store::new().unwrap();
        let graph = NamedNode::new_unchecked("gulliver:schema/test/0.1");
        store
            .load_from_reader(
                RdfParser::from_format(RdfFormat::Turtle).with_default_graph(graph.clone()),
                turtle.as_bytes(),
            )
            .unwrap();
        (store, graph)
    }

    /// For `check_model` tests: one store holding a schema graph and a
    /// model graph side by side, as `ArchitectureGraph` would set up.
    fn store_with_schema_and_model(
        schema_turtle: &str,
        model_turtle: &str,
    ) -> (Store, NamedNode, NamedNode) {
        let store = Store::new().unwrap();
        let schema_graph = NamedNode::new_unchecked("gulliver:schema/test/0.1");
        let model_graph = NamedNode::new_unchecked("gulliver:model/test");
        store
            .load_from_reader(
                RdfParser::from_format(RdfFormat::Turtle).with_default_graph(schema_graph.clone()),
                schema_turtle.as_bytes(),
            )
            .unwrap();
        store
            .load_from_reader(
                RdfParser::from_format(RdfFormat::Turtle).with_default_graph(model_graph.clone()),
                model_turtle.as_bytes(),
            )
            .unwrap();
        (store, schema_graph, model_graph)
    }

    const PREFIXES: &str = "\
@prefix : <https://example.org/test#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix gul: <https://gulliver.dev/ns#> .
";

    #[test]
    fn enumerates_element_and_relationship_types() {
        let turtle = format!(
            "{PREFIXES}
:Capability a rdfs:Class .
:BusinessActor a rdfs:Class .
:serving a rdfs:Class, gul:RelationshipType .
"
        );
        let (store, graph) = store_with_graph(&turtle);
        let result = check_schema(&store, &graph);
        assert!(result.diagnostics.is_empty());
        assert_eq!(result.element_types.len(), 2);
        assert_eq!(result.relationship_types.len(), 1);
        assert!(
            result
                .relationship_types
                .iter()
                .any(|t| t.ends_with("#serving"))
        );
    }

    #[test]
    fn reports_shape_targeting_undeclared_class() {
        let turtle = format!(
            "{PREFIXES}
:Capability a rdfs:Class .
:GhostShape a sh:NodeShape ; sh:targetClass :Ghost .
"
        );
        let (store, graph) = store_with_graph(&turtle);
        let result = check_schema(&store, &graph);
        assert!(
            result
                .diagnostics
                .diagnostics
                .iter()
                .any(|d| d.message.contains("undeclared class"))
        );
    }

    #[test]
    fn reports_undeclared_relationship_endpoint_via_or_list() {
        let turtle = format!(
            "{PREFIXES}
:Capability a rdfs:Class .
:BusinessActor a rdfs:Class .
:serving a rdfs:Class, gul:RelationshipType .
:servingShape a sh:NodeShape ;
    sh:targetClass :serving ;
    sh:property [ sh:path gul:source ; sh:or ( [ sh:class :BusinessActor ] [ sh:class :Missing ] ) ] ;
    sh:property [ sh:path gul:target ; sh:or ( [ sh:class :Capability ] ) ] .
"
        );
        let (store, graph) = store_with_graph(&turtle);
        let result = check_schema(&store, &graph);
        assert_eq!(result.diagnostics.diagnostics.len(), 1);
        assert!(
            result.diagnostics.diagnostics[0]
                .message
                .contains("Missing")
        );
    }

    #[test]
    fn reports_self_cycle_with_path() {
        let turtle = format!(
            "{PREFIXES}
:A a rdfs:Class ; rdfs:subClassOf :A .
"
        );
        let (store, graph) = store_with_graph(&turtle);
        let result = check_schema(&store, &graph);
        assert_eq!(result.diagnostics.diagnostics.len(), 1);
        assert!(result.diagnostics.diagnostics[0].message.contains("cycle"));
    }

    #[test]
    fn reports_two_hop_cycle_with_path() {
        let turtle = format!(
            "{PREFIXES}
:A a rdfs:Class ; rdfs:subClassOf :B .
:B a rdfs:Class ; rdfs:subClassOf :A .
"
        );
        let (store, graph) = store_with_graph(&turtle);
        let result = check_schema(&store, &graph);
        assert_eq!(result.diagnostics.diagnostics.len(), 1);
        let message = &result.diagnostics.diagnostics[0].message;
        assert!(message.contains("cycle"));
        assert!(message.contains("#A"));
        assert!(message.contains("#B"));
    }

    #[test]
    fn diamond_inheritance_is_not_a_cycle() {
        let turtle = format!(
            "{PREFIXES}
:A a rdfs:Class .
:B a rdfs:Class ; rdfs:subClassOf :A .
:C a rdfs:Class ; rdfs:subClassOf :A .
:D a rdfs:Class ; rdfs:subClassOf :B, :C .
"
        );
        let (store, graph) = store_with_graph(&turtle);
        let result = check_schema(&store, &graph);
        assert!(result.diagnostics.is_empty());
        assert_eq!(result.element_types.len(), 4);
    }

    #[test]
    fn reports_subclass_of_undeclared_parent() {
        let turtle = format!(
            "{PREFIXES}
:A a rdfs:Class ; rdfs:subClassOf :Ghost .
"
        );
        let (store, graph) = store_with_graph(&turtle);
        let result = check_schema(&store, &graph);
        assert!(
            result
                .diagnostics
                .diagnostics
                .iter()
                .any(|d| d.message.contains("undeclared class"))
        );
    }

    #[test]
    fn accumulates_multiple_diagnostics() {
        let turtle = format!(
            "{PREFIXES}
:A a rdfs:Class ; rdfs:subClassOf :Ghost1 .
:BadShape a sh:NodeShape ; sh:targetClass :Ghost2 .
"
        );
        let (store, graph) = store_with_graph(&turtle);
        let result = check_schema(&store, &graph);
        assert_eq!(result.diagnostics.diagnostics.len(), 2);
    }

    // --- check_model ---
    //
    // One fixed schema, reused across these tests: a `Capability` with a
    // required single-valued `name` string and an enumerated `status`, a
    // plain `BusinessActor`, and a `serving` relationship from BusinessActor
    // to Capability. Only the model graph varies per test.
    const MODEL_TEST_SCHEMA: &str = "\
@prefix : <https://example.org/schema#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
@prefix gul: <https://gulliver.dev/ns#> .

:Capability a rdfs:Class .
:CapabilityShape a sh:NodeShape ;
    sh:targetClass :Capability ;
    sh:property [ sh:path :name ; sh:datatype xsd:string ; sh:minCount 1 ; sh:maxCount 1 ] ;
    sh:property [ sh:path :status ; sh:in ( \"Active\" \"Deprecated\" ) ] .

:BusinessActor a rdfs:Class .
:BusinessActorShape a sh:NodeShape ; sh:targetClass :BusinessActor .

:serving a rdfs:Class, gul:RelationshipType .
:servingShape a sh:NodeShape ;
    sh:targetClass :serving ;
    sh:property [ sh:path gul:source ; sh:or ( [ sh:class :BusinessActor ] ) ] ;
    sh:property [ sh:path gul:target ; sh:or ( [ sh:class :Capability ] ) ] .
";

    #[test]
    fn conformant_model_has_no_diagnostics() {
        let model = "\
@prefix : <https://example.org/model#> .
@prefix schema: <https://example.org/schema#> .
@prefix gul: <https://gulliver.dev/ns#> .

:cap1 a schema:Capability ; schema:name \"Do the thing\" ; schema:status \"Active\" .
:actor1 a schema:BusinessActor .
:r1 a schema:serving ; gul:source :actor1 ; gul:target :cap1 .
";
        let (store, schema_graph, model_graph) =
            store_with_schema_and_model(MODEL_TEST_SCHEMA, model);
        let result = check_model(&store, &model_graph, &[&schema_graph]);
        assert!(result.diagnostics.is_empty());
        assert_eq!(result.element_count, 2);
        assert_eq!(result.relationship_count, 1);
    }

    #[test]
    fn reports_missing_required_property() {
        let model = "\
@prefix : <https://example.org/model#> .
@prefix schema: <https://example.org/schema#> .

:cap1 a schema:Capability .
";
        let (store, schema_graph, model_graph) =
            store_with_schema_and_model(MODEL_TEST_SCHEMA, model);
        let result = check_model(&store, &model_graph, &[&schema_graph]);
        assert!(
            result
                .diagnostics
                .diagnostics
                .iter()
                .any(|d| d.message.contains("expected at least 1"))
        );
    }

    #[test]
    fn reports_too_many_values_for_single_valued_property() {
        let model = "\
@prefix : <https://example.org/model#> .
@prefix schema: <https://example.org/schema#> .

:cap1 a schema:Capability ; schema:name \"One\", \"Two\" .
";
        let (store, schema_graph, model_graph) =
            store_with_schema_and_model(MODEL_TEST_SCHEMA, model);
        let result = check_model(&store, &model_graph, &[&schema_graph]);
        assert!(
            result
                .diagnostics
                .diagnostics
                .iter()
                .any(|d| d.message.contains("expected at most 1"))
        );
    }

    #[test]
    fn reports_value_outside_enum() {
        let model = "\
@prefix : <https://example.org/model#> .
@prefix schema: <https://example.org/schema#> .

:cap1 a schema:Capability ; schema:name \"Thing\" ; schema:status \"Unknown\" .
";
        let (store, schema_graph, model_graph) =
            store_with_schema_and_model(MODEL_TEST_SCHEMA, model);
        let result = check_model(&store, &model_graph, &[&schema_graph]);
        assert!(
            result
                .diagnostics
                .diagnostics
                .iter()
                .any(|d| d.message.contains("not one of the permitted values"))
        );
    }

    #[test]
    fn reports_relationship_endpoint_of_wrong_type() {
        let model = "\
@prefix : <https://example.org/model#> .
@prefix schema: <https://example.org/schema#> .
@prefix gul: <https://gulliver.dev/ns#> .

:cap1 a schema:Capability ; schema:name \"Thing\" .
:cap2 a schema:Capability ; schema:name \"Other\" .
:r1 a schema:serving ; gul:source :cap1 ; gul:target :cap2 .
";
        let (store, schema_graph, model_graph) =
            store_with_schema_and_model(MODEL_TEST_SCHEMA, model);
        let result = check_model(&store, &model_graph, &[&schema_graph]);
        assert!(
            result
                .diagnostics
                .diagnostics
                .iter()
                .any(|d| d.message.contains("expected one of"))
        );
    }

    #[test]
    fn reports_undeclared_type_in_model() {
        let model = "\
@prefix : <https://example.org/model#> .
@prefix schema: <https://example.org/schema#> .

:ghost1 a schema:Ghost .
";
        let (store, schema_graph, model_graph) =
            store_with_schema_and_model(MODEL_TEST_SCHEMA, model);
        let result = check_model(&store, &model_graph, &[&schema_graph]);
        assert!(
            result
                .diagnostics
                .diagnostics
                .iter()
                .any(|d| d.message.contains("undeclared type"))
        );
    }

    #[test]
    fn reports_invalid_integer_datatype() {
        let schema = "\
@prefix : <https://example.org/schema#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .

:Widget a rdfs:Class .
:WidgetShape a sh:NodeShape ;
    sh:targetClass :Widget ;
    sh:property [ sh:path :count ; sh:datatype xsd:integer ] .
";
        let model = "\
@prefix : <https://example.org/model#> .
@prefix schema: <https://example.org/schema#> .

:w1 a schema:Widget ; schema:count \"not-a-number\" .
";
        let (store, schema_graph, model_graph) = store_with_schema_and_model(schema, model);
        let result = check_model(&store, &model_graph, &[&schema_graph]);
        assert!(
            result
                .diagnostics
                .diagnostics
                .iter()
                .any(|d| d.message.contains("not a valid value"))
        );
    }

    #[test]
    fn accumulates_multiple_model_diagnostics() {
        let model = "\
@prefix : <https://example.org/model#> .
@prefix schema: <https://example.org/schema#> .

:cap1 a schema:Capability ; schema:status \"Unknown\" .
";
        let (store, schema_graph, model_graph) =
            store_with_schema_and_model(MODEL_TEST_SCHEMA, model);
        let result = check_model(&store, &model_graph, &[&schema_graph]);
        // Missing required `name` *and* `status` outside its enum.
        assert_eq!(result.diagnostics.diagnostics.len(), 2);
    }

    #[test]
    fn subclass_instance_is_checked_against_parent_shape() {
        let schema = "\
@prefix : <https://example.org/schema#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .

:Capability a rdfs:Class .
:CapabilityShape a sh:NodeShape ;
    sh:targetClass :Capability ;
    sh:property [ sh:path :name ; sh:datatype xsd:string ; sh:minCount 1 ] .

:ApplicationComponent a rdfs:Class ; rdfs:subClassOf :Capability .
:ApplicationComponentShape a sh:NodeShape ; sh:targetClass :ApplicationComponent .
";
        // An ApplicationComponent instance carries no :name — it should
        // still be checked against :CapabilityShape's required property,
        // per SHACL's sh:targetClass covering subclass instances too, even
        // though :ApplicationComponentShape itself doesn't repeat the rule.
        let model = "\
@prefix : <https://example.org/model#> .
@prefix schema: <https://example.org/schema#> .

:widget1 a schema:ApplicationComponent .
";
        let (store, schema_graph, model_graph) = store_with_schema_and_model(schema, model);
        let result = check_model(&store, &model_graph, &[&schema_graph]);
        assert!(
            result
                .diagnostics
                .diagnostics
                .iter()
                .any(|d| d.message.contains("expected at least 1"))
        );
    }
}
