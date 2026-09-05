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
}
