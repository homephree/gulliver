//! RDF-level semantic checks run after a schema or model (however it was
//! authored — compiled from YAML or ingested directly as Turtle) has been
//! loaded into its named graph. These are the checks that only the store
//! can answer: shape/class references and inheritance cycles.
//!
//! Every check reads a [`GraphView`] rather than a single named graph. A
//! view is a *set* of the store's named graphs queried as one RDF graph —
//! SHACL's notion of "a graph" as an argument, as distinct from oxigraph's
//! storage-level named graphs, which stay the store's own organising
//! structure (provenance, and set union/difference for model arithmetic).
//! That distinction is what makes imports work: a schema's shapes are
//! validated against the vocabulary of its whole import closure, so a
//! profile can constrain a class another schema declares.

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use oxigraph::model::{NamedNode, NamedOrBlankNode, Term};
use oxigraph::store::Store;
use std::collections::{BTreeMap, HashMap, HashSet};

// The RDF/RDFS/SHACL vocabulary these checks recognize. This is also,
// de facto, the required vocabulary for a hand-authored Turtle schema (see
// "ttl-schema.md") — anything using different predicates for the same idea
// simply won't be seen by these checks.
pub(crate) const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDF_FIRST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#first";
const RDF_REST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#rest";
const RDF_NIL: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#nil";
pub(crate) const RDFS_CLASS: &str = "http://www.w3.org/2000/01/rdf-schema#Class";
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
const SH_PATTERN: &str = "http://www.w3.org/ns/shacl#pattern";
const SH_MESSAGE: &str = "http://www.w3.org/ns/shacl#message";
const XSD_INTEGER: &str = "http://www.w3.org/2001/XMLSchema#integer";
const XSD_BOOLEAN: &str = "http://www.w3.org/2001/XMLSchema#boolean";
const XSD_DATE: &str = "http://www.w3.org/2001/XMLSchema#date";
const XSD_DATETIME: &str = "http://www.w3.org/2001/XMLSchema#dateTime";
const XSD_DECIMAL: &str = "http://www.w3.org/2001/XMLSchema#decimal";
const GUL_ABSTRACT: &str = "https://humphries.tech/gulliver#abstract";
/// The placeholder IRI prefix `model_compile` emits for a `label:id`
/// endpoint whose label the model doesn't declare.
pub(crate) const UNRESOLVED_MODEL_REF: &str = "gulliver:unresolved-model-ref/";
pub const GUL_RELATIONSHIP_TYPE: &str = "https://humphries.tech/gulliver#RelationshipType";

/// A set of the store's named graphs, read as one RDF graph.
///
/// This is the checker's entire notion of "which triples am I looking at" —
/// it never learns how many schemas or change sets contributed, or which
/// graph holds what. `ArchitectureStore` assembles the views; the checks
/// just query them. A query across a multi-graph view unions the results
/// and de-duplicates, because the union of RDF graphs is a *set* of
/// triples: the same triple asserted in two graphs is one triple, which
/// matters for cardinality counting.
///
/// **Retraction is not here.** A model that retracts gets a graph of its own, built once with the retracted
/// triples left out (`Workspace::materialise_view`), so a view never subtracts anything: it is only
/// "which graphs".
#[derive(Clone, Debug, Default)]
pub struct GraphView {
    graphs: Vec<NamedNode>,
    /// The graphs a diagnostic names when it says who asserted a value: the part graphs (the files) behind a
    /// resolved graph. Empty means the view's own graphs are the parts.
    parts: Vec<NamedNode>,
}

impl GraphView {
    /// The common case: a view over exactly one named graph.
    pub fn single(graph: NamedNode) -> Self {
        Self {
            graphs: vec![graph],
            parts: Vec::new(),
        }
    }

    /// A view over several named graphs at once — a schema's import
    /// closure, or every schema a model is checked against.
    pub fn union(graphs: impl IntoIterator<Item = NamedNode>) -> Self {
        Self {
            graphs: graphs.into_iter().collect(),
            parts: Vec::new(),
        }
    }

    /// Names the part graphs behind this view, so a conflict can be traced to the files that disagree.
    pub fn with_parts(mut self, parts: impl IntoIterator<Item = NamedNode>) -> Self {
        self.parts = parts.into_iter().collect();
        self
    }

    fn explaining_graphs(&self) -> &[NamedNode] {
        if self.parts.is_empty() {
            &self.graphs
        } else {
            &self.parts
        }
    }

    /// This view's graphs — `pub(crate)` so `change_set::resolve_retractions`
    /// can read the triples a retraction is expanding against.
    pub(crate) fn graphs(&self) -> &[NamedNode] {
        &self.graphs
    }

    /// Every `(subject, object)` pair for `predicate_iri` across this
    /// view's graphs, de-duplicated — the fully
    /// unbound counterpart to `subjects_of_type`/`objects_for`/
    /// `subjects_for_object`, each of which binds one side. Used by
    /// `model::view`'s extraction, which needs every `rdf:type`/
    /// `gul:source`/`gul:target` triple, not ones matching one particular
    /// subject or object.
    pub(crate) fn pairs_for_predicate(
        &self,
        store: &Store,
        predicate_iri: &str,
    ) -> Vec<(NamedOrBlankNode, Term)> {
        let predicate = nn(predicate_iri);
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for graph in &self.graphs {
            for quad in store
                .quads_for_pattern(None, Some(predicate.as_ref()), None, Some(graph.into()))
                .filter_map(Result::ok)
            {
                let key = (quad.subject.clone(), quad.object.clone());
                if seen.insert(key) {
                    out.push((quad.subject, quad.object));
                }
            }
        }
        out
    }
}

/// Internal result of `check_schema`: the element/relationship names found,
/// paired with whatever diagnostics the checks raised. Not itself a command
/// output type — `Workspace::check_schemas` (`workspace.rs`) caches it, and
/// builds a `Schema` from it on success or reports its diagnostics.
/// It never reaches a command's printed output directly.
pub struct SchemaCheck {
    pub element_types: Vec<String>,
    pub relationship_types: Vec<String>,
    pub diagnostics: DiagnosticDocument,
}

/// Entry point for the RDF-level schema checks.
///
/// Takes *two* views, and the distinction is the whole point of imports:
///
/// - `own` — just this schema's own graph. Its declarations are what gets
///   reported (`element_types`/`relationship_types`), and its shapes are
///   the ones actually run. Without this split, importing a schema would
///   make its classes show up as if this schema had declared them.
/// - `vocab` — `own` plus the import closure. Every *reference* (an
///   `rdfs:subClassOf` parent, a shape's `sh:targetClass`, an `sh:class`
///   endpoint) resolves against this, so a profile may constrain a class
///   that another schema declared.
///
/// With no imports the two views are identical and this behaves exactly as
/// it did before imports existed.
pub fn check_schema(store: &Store, own: &GraphView, vocab: &GraphView) -> SchemaCheck {
    check_schema_with(store, own, vocab, &BTreeMap::new())
}

/// `check_schema`, knowing which classes a `retract:` took away (IRI -> the file that retracts it,
/// `dev_log/Retraction.md` section 4). A reference to one is reported as before, saying who retracted it;
/// a relationship end that lists other classes as well simply loses it, and one left with none is reported.
pub fn check_schema_with(
    store: &Store,
    own: &GraphView,
    vocab: &GraphView,
    retracted: &BTreeMap<String, String>,
) -> SchemaCheck {
    let mut diagnostics = DiagnosticDocument::default();
    let because = |iri: &str| {
        retracted
            .get(iri)
            .map(|file| format!(" ({file} retracts it)"))
            .unwrap_or_default()
    };

    // Reported types come from `own`; reference resolution uses `vocab`.
    let own_classes = subjects_of_type(store, own, RDFS_CLASS);
    let known_classes: HashSet<String> = subjects_of_type(store, vocab, RDFS_CLASS)
        .into_iter()
        .collect();

    let relationship_types = subjects_of_type(store, own, GUL_RELATIONSHIP_TYPE);
    let relationship_set: HashSet<&str> = relationship_types.iter().map(String::as_str).collect();

    let element_types: Vec<String> = own_classes
        .iter()
        .filter(|c| !relationship_set.contains(c.as_str()))
        .cloned()
        .collect();

    for class in &own_classes {
        let subject = NamedOrBlankNode::NamedNode(nn(class));
        for parent in objects_for(store, vocab, &subject, RDFS_SUBCLASS_OF) {
            if let Term::NamedNode(parent) = &parent
                && !known_classes.contains(parent.as_str())
            {
                diagnostics.push(Diagnostic::new(format!(
                    "{class} extends undeclared class {}{}",
                    parent.as_str(),
                    because(parent.as_str())
                )));
            }
        }
    }

    // Cycle detection starts from this schema's own classes but traverses
    // the whole vocabulary — a cycle that closes through an imported class
    // is still a cycle. A cycle wholly inside an import was already
    // reported when that schema was checked, so it isn't re-reported here.
    if let Some(cycle) = find_subclass_cycle(store, vocab, &own_classes) {
        diagnostics.push(Diagnostic::new(format!(
            "inheritance cycle detected: {}",
            cycle.join(" -> ")
        )));
    }

    for shape in subjects_of_type(store, own, SH_NODE_SHAPE) {
        let shape_node = NamedOrBlankNode::NamedNode(nn(&shape));

        for target in objects_for(store, vocab, &shape_node, SH_TARGET_CLASS) {
            if let Term::NamedNode(target) = &target
                && !known_classes.contains(target.as_str())
            {
                diagnostics.push(Diagnostic::new(format!(
                    "shape {shape} targets undeclared class {}{}",
                    target.as_str(),
                    because(target.as_str())
                )));
            }
        }

        for property_shape in objects_for(store, vocab, &shape_node, SH_PROPERTY) {
            let Some(property_shape) = as_subject(&property_shape) else {
                continue;
            };
            let refs = References {
                store,
                vocab,
                owning_shape: &shape,
                known_classes: &known_classes,
                retracted,
            };
            refs.check(&property_shape, None, &mut diagnostics);

            for or_head in objects_for(store, vocab, &property_shape, SH_OR) {
                let items: Vec<NamedOrBlankNode> = walk_rdf_list(store, vocab, &or_head)
                    .iter()
                    .filter_map(as_subject)
                    .collect();
                // A retracted class leaves a list that still names a declared one.
                let standing = items.iter().any(|item| {
                    objects_for(store, vocab, item, SH_CLASS)
                        .iter()
                        .any(|class| {
                            matches!(class, Term::NamedNode(c)
                            if c.as_str() == RDFS_CLASS || known_classes.contains(c.as_str()))
                        })
                });
                let end = objects_for(store, vocab, &property_shape, SH_PATH)
                    .into_iter()
                    .find_map(|path| match path {
                        Term::NamedNode(n) => Some(
                            n.as_str()
                                .rsplit(['#', '/'])
                                .next()
                                .unwrap_or("")
                                .to_string(),
                        ),
                        _ => None,
                    })
                    .unwrap_or_default();
                for item in &items {
                    refs.check(item, Some((standing, end.as_str())), &mut diagnostics);
                }
            }
        }
    }

    diagnostics
        .diagnostics
        .sort_by(|a, b| a.message.cmp(&b.message));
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

/// Two checks on triples no shape targets:
///
/// * a relationship type written as a property (`references: {memberOf: [t1]}`) is a link, so its ends must be what the type's
///   source and target say — unless the element's own class declares a property of that name, which then wins (and its own shape
///   has already checked it);
/// * a predicate in a schema's namespace that the element's class (with its ancestors) does not declare is reported as a warning,
///   once per class and key, naming where the name is declared if it is. It is a warning because a Turtle model may carry
///   what it likes.
fn check_links_and_keys(
    store: &Store,
    model: &GraphView,
    shapes: &GraphView,
    instances: &[(String, String)],
    relationship_types: &HashSet<String>,
    diagnostics: &mut DiagnosticDocument,
) {
    let declared = slots_by_class(store, shapes, false);
    let mut types_of: HashMap<&str, Vec<&str>> = HashMap::new();
    for (subject, type_iri) in instances {
        types_of.entry(subject).or_default().push(type_iri);
    }
    let owns = |subject: &str, predicate: &str| {
        types_of.get(subject).is_some_and(|types| {
            types.iter().any(|t| {
                declared
                    .get(*t)
                    .is_some_and(|slots| slots.contains(predicate))
            })
        })
    };

    // Relationship types used as properties.
    let mut descendants: HashMap<String, HashSet<String>> = HashMap::new();
    let mut sorted_types: Vec<&String> = relationship_types.iter().collect();
    sorted_types.sort();
    for relationship in sorted_types {
        let pairs = model.pairs_for_predicate(store, relationship);
        if pairs.is_empty() {
            continue;
        }
        let (sources, targets) = relationship_endpoints(store, shapes, relationship);
        let mut accepted_for = |classes: &[String]| -> HashSet<String> {
            classes
                .iter()
                .flat_map(|class| {
                    descendants
                        .entry(class.clone())
                        .or_insert_with(|| class_and_descendants(store, shapes, class))
                        .iter()
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .collect()
        };
        let accepted_sources = accepted_for(&sources);
        let accepted_targets = accepted_for(&targets);
        let local = |iri: &str| iri.rsplit(['#', '/']).next().unwrap_or(iri).to_string();
        for (subject, object) in pairs {
            let NamedOrBlankNode::NamedNode(subject_node) = &subject else {
                continue;
            };
            let subject_iri = subject_node.as_str();
            if owns(subject_iri, relationship) {
                continue;
            }
            let wrong_source = !sources.is_empty()
                && !types_of
                    .get(subject_iri)
                    .is_some_and(|types| types.iter().any(|t| accepted_sources.contains(*t)));
            if wrong_source {
                diagnostics.push(Diagnostic::new(format!(
                    "{subject_iri} uses the relationship type {relationship} as a property, but it is not a {} (a source of {})",
                    sources.iter().map(|c| local(c)).collect::<Vec<_>>().join(" or "),
                    local(relationship)
                )));
            }
            if !targets.is_empty() {
                check_value_class(
                    store,
                    model,
                    &object,
                    &targets,
                    &accepted_targets,
                    relationship,
                    subject_iri,
                    diagnostics,
                );
            }
        }
    }

    // Undeclared keys.
    let mut namespaces: HashSet<String> = HashSet::new();
    for iri in subjects_of_type(store, shapes, RDFS_CLASS)
        .into_iter()
        .chain(relationship_types.iter().cloned())
    {
        let end = iri.rfind(['#', '/']).map_or(0, |i| i + 1);
        namespaces.insert(iri[..end].to_string());
    }
    let mut unknown: std::collections::BTreeMap<(String, String), Vec<String>> = Default::default();
    for (subject, type_iri) in instances {
        let subject_node = NamedOrBlankNode::NamedNode(nn(subject));
        let mut predicates: HashSet<String> = HashSet::new();
        for graph in model.graphs() {
            for quad in store
                .quads_for_pattern(Some(subject_node.as_ref()), None, None, Some(graph.into()))
                .filter_map(Result::ok)
            {
                predicates.insert(quad.predicate.as_str().to_string());
            }
        }
        let declared_here = declared.get(type_iri);
        for predicate in predicates {
            let end = predicate.rfind(['#', '/']).map_or(0, |i| i + 1);
            if !namespaces.contains(&predicate[..end])
                || declared_here.is_some_and(|slots| slots.contains(&predicate))
                || owns(subject, &predicate)
                || relationship_types.contains(&predicate)
            {
                continue;
            }
            unknown
                .entry((type_iri.clone(), predicate))
                .or_default()
                .push(subject.clone());
        }
    }
    for ((type_iri, predicate), mut subjects) in unknown {
        subjects.sort();
        subjects.dedup();
        let local = |iri: &str| iri.rsplit(['#', '/']).next().unwrap_or(iri).to_string();
        let wanted = local(&predicate);
        let mut elsewhere: Vec<String> = declared
            .iter()
            .filter(|(_, slots)| slots.iter().any(|slot| local(slot) == wanted))
            .map(|(class, _)| local(class))
            .collect();
        elsewhere.sort();
        elsewhere.dedup();
        let hint = if elsewhere.is_empty() {
            String::new()
        } else {
            format!(
                " (a property of {}; write it with that schema's label if that is what you meant)",
                elsewhere.join(", ")
            )
        };
        let shown = subjects
            .iter()
            .take(3)
            .map(|s| local(s))
            .collect::<Vec<_>>()
            .join(", ");
        crate::diagnostic::warn(
            format!(
                "{} {} of type {} {} {predicate}, which {} does not declare{hint}",
                subjects.len(),
                if subjects.len() == 1 {
                    "element"
                } else {
                    "elements"
                },
                local(&type_iri),
                if subjects.len() == 1 { "has" } else { "have" },
                local(&type_iri),
            ) + &format!(" (e.g. {shown})"),
        );
    }
}

/// Validates a model against a shapes view: every model instance's declared
/// type must be a class or relationship type the shapes view declares, and
/// every SHACL shape in that view is evaluated against the instances it
/// targets.
///
/// This mirrors SHACL's own `validate(dataGraph, shapesGraph)` contract —
/// `model` is the data, `shapes` is the union of every schema being checked
/// against. Because `shapes` is one view rather than a list of graphs
/// walked in turn, a shape declared in one schema can legitimately
/// reference a class declared in another: that's what makes a profile's
/// `usesProtocol: ApplicationInterface -> Protocol` resolvable.
///
/// This is "Option A" from the RDF-wrapping design's fork: rather than a
/// general SHACL engine, `check_property_shape` below hand-evaluates exactly
/// the property-shape constructs `turtle::compile_to_turtle` emits —
/// `sh:minCount`/`sh:maxCount`, `sh:datatype`, `sh:class` (direct or via
/// `sh:or`), `sh:in`. A relationship's `gul:source`/`gul:target` endpoints
/// are ordinary property shapes in this representation (see
/// "dev_log/RDF wrapping design.md"), so this one evaluator checks both element
/// properties and relationship endpoints — no special-casing needed.
pub fn check_model(store: &Store, model: &GraphView, shapes: &GraphView) -> ModelCheck {
    let mut diagnostics = DiagnosticDocument::default();

    let all_classes: HashSet<String> = subjects_of_type(store, shapes, RDFS_CLASS)
        .into_iter()
        .collect();
    let all_relationship_types: HashSet<String> =
        subjects_of_type(store, shapes, GUL_RELATIONSHIP_TYPE)
            .into_iter()
            .collect();

    let instances = subjects_with_predicate(store, model, RDF_TYPE);
    for (subject, type_iri) in &instances {
        if !all_classes.contains(type_iri) {
            diagnostics.push(Diagnostic::new(format!(
                "{subject} has undeclared type {type_iri} (not found in any given schema)"
            )));
        }
    }

    // An abstract class only groups: an element must be typed with a concrete subclass.
    let abstract_classes: HashSet<String> = shapes
        .pairs_for_predicate(store, GUL_ABSTRACT)
        .into_iter()
        .filter_map(|(subject, object)| match (subject, object) {
            (NamedOrBlankNode::NamedNode(s), Term::Literal(l)) if l.value() == "true" => {
                Some(s.as_str().to_string())
            }
            _ => None,
        })
        .collect();
    // An element of several types may carry an abstract one (a mixin): only an element with no concrete type is wrong.
    let mut has_concrete_type: HashSet<&str> = HashSet::new();
    for (subject, type_iri) in &instances {
        if !abstract_classes.contains(type_iri) {
            has_concrete_type.insert(subject);
        }
    }
    for (subject, type_iri) in &instances {
        if abstract_classes.contains(type_iri) && !has_concrete_type.contains(subject.as_str()) {
            let local = |iri: &str| iri.rsplit(['#', '/']).next().unwrap_or(iri).to_string();
            let mut concrete: Vec<String> = class_and_descendants(store, shapes, type_iri)
                .into_iter()
                .filter(|c| !abstract_classes.contains(c))
                .map(|c| local(&c))
                .collect();
            concrete.sort();
            let shown = concrete
                .iter()
                .take(8)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            let more = if concrete.len() > 8 {
                format!(", … ({} in all)", concrete.len())
            } else {
                String::new()
            };
            diagnostics.push(Diagnostic::new(format!(
                "{subject} is typed {}, which is abstract: use a concrete subclass ({shown}{more})",
                local(type_iri)
            )));
        }
    }

    // Counted over *distinct subjects*, not `(subject, type)` pairs: a node
    // may legitimately carry more than one type (a stereotype is an extra
    // `rdf:type`), and such a node is still one element.
    let mut element_subjects: HashSet<&str> = HashSet::new();
    let mut relationship_subjects: HashSet<&str> = HashSet::new();
    for (subject, type_iri) in &instances {
        if all_relationship_types.contains(type_iri) {
            relationship_subjects.insert(subject.as_str());
        } else {
            element_subjects.insert(subject.as_str());
        }
    }
    // A node typed as both would otherwise be counted twice; relationships win.
    for subject in &relationship_subjects {
        element_subjects.remove(subject);
    }
    let element_count = element_subjects.len();
    let relationship_count = relationship_subjects.len();

    let mut descendants: HashMap<String, HashSet<String>> = HashMap::new();
    for shape in subjects_of_type(store, shapes, SH_NODE_SHAPE) {
        let shape_node = NamedOrBlankNode::NamedNode(nn(&shape));
        let Some(target_class) = objects_for(store, shapes, &shape_node, SH_TARGET_CLASS)
            .into_iter()
            .next()
            .and_then(|t| as_named_node_string(&t))
        else {
            continue;
        };

        // Per SHACL's sh:targetClass semantics, a shape targeting a class
        // also targets instances of every class that (transitively) extends
        // it — so a subclass's instances still see the parent shape's
        // constraints, even ones the subclass doesn't repeat. With imports,
        // that subclass chain may cross schemas, which is exactly how a
        // stereotype declared as `rdfs:subClassOf` a base metaclass picks up
        // the base metaclass's constraints.
        let mut target_elements: Vec<String> = class_and_descendants(store, shapes, &target_class)
            .into_iter()
            .flat_map(|class| subjects_of_type(store, model, &class))
            .collect();
        target_elements.sort();
        target_elements.dedup();

        for element_iri in target_elements {
            let focus = NamedOrBlankNode::NamedNode(nn(&element_iri));
            for property_shape in objects_for(store, shapes, &shape_node, SH_PROPERTY) {
                let Some(property_shape_node) = as_subject(&property_shape) else {
                    continue;
                };
                check_property_shape(
                    store,
                    shapes,
                    model,
                    &property_shape_node,
                    &focus,
                    &element_iri,
                    &mut descendants,
                    &mut diagnostics,
                );
            }
        }
    }

    check_links_and_keys(
        store,
        model,
        shapes,
        &instances,
        &all_relationship_types,
        &mut diagnostics,
    );

    // Store iteration order is not stable between builds of the store; a report must be (the replay guarantee).
    diagnostics
        .diagnostics
        .sort_by(|a, b| a.message.cmp(&b.message));
    ModelCheck {
        element_count,
        relationship_count,
        diagnostics,
    }
}

/// The element-valued properties a schema declares: every property shape whose value
/// must be an instance of a class (`sh:class` directly on the property, as opposed to a
/// relationship end, which is an `sh:or`). Their model triples link two elements, so a
/// view draws them like relationships.
pub(crate) fn reference_properties(store: &Store, shapes: &GraphView) -> HashSet<String> {
    let mut out = HashSet::new();
    for shape in subjects_of_type(store, shapes, SH_NODE_SHAPE) {
        let shape_node = NamedOrBlankNode::NamedNode(nn(&shape));
        for property_shape in objects_for(store, shapes, &shape_node, SH_PROPERTY) {
            let Some(node) = as_subject(&property_shape) else {
                continue;
            };
            if objects_for(store, shapes, &node, SH_CLASS).is_empty() {
                continue;
            }
            out.extend(
                objects_for(store, shapes, &node, SH_PATH)
                    .into_iter()
                    .filter_map(|t| as_named_node_string(&t)),
            );
        }
    }
    out
}

/// Every predicate whose model triple links two elements: the element-valued properties, and the relationship types (a
/// relationship type written as a property is a link just as a relationship node is).
pub(crate) fn link_predicates(store: &Store, shapes: &GraphView) -> HashSet<String> {
    let mut out = reference_properties(store, shapes);
    out.extend(subjects_of_type(store, shapes, GUL_RELATIONSHIP_TYPE));
    out
}

/// For each class, the properties its instances may hold **only one value of** (`sh:maxCount 1` on a shape that
/// targets the class or one of its ancestors). This is what makes a slot clash: two values in a single-valued
/// slot cannot both stand, so the later part wins (`dev_log/PHASE-13.md`, "Merge").
pub(crate) fn single_valued_slots(
    store: &Store,
    shapes: &GraphView,
) -> HashMap<String, HashSet<String>> {
    slots_by_class(store, shapes, true)
}

/// For each class, every property its instances may hold: the `sh:path` of each property shape that targets the class or one of its
/// ancestors. With `only_single`, just those with `sh:maxCount 1`.
pub(crate) fn slots_by_class(
    store: &Store,
    shapes: &GraphView,
    only_single: bool,
) -> HashMap<String, HashSet<String>> {
    let mut direct: HashMap<String, HashSet<String>> = HashMap::new();
    for shape in subjects_of_type(store, shapes, SH_NODE_SHAPE) {
        let shape_node = NamedOrBlankNode::NamedNode(nn(&shape));
        let Some(class) = objects_for(store, shapes, &shape_node, SH_TARGET_CLASS)
            .into_iter()
            .next()
            .and_then(|t| as_named_node_string(&t))
        else {
            continue;
        };
        for property_shape in objects_for(store, shapes, &shape_node, SH_PROPERTY) {
            let Some(node) = as_subject(&property_shape) else {
                continue;
            };
            if only_single && count_constraint(store, shapes, &node, SH_MAX_COUNT) != Some(1) {
                continue;
            }
            for path in objects_for(store, shapes, &node, SH_PATH) {
                if let Some(path) = as_named_node_string(&path) {
                    direct.entry(class.clone()).or_default().insert(path);
                }
            }
        }
    }
    let mut out: HashMap<String, HashSet<String>> = HashMap::new();
    for (class, properties) in &direct {
        for descendant in class_and_descendants(store, shapes, class) {
            out.entry(descendant)
                .or_default()
                .extend(properties.iter().cloned());
        }
    }
    out
}

/// The classes a relationship type permits at each end, read from its shape:
/// `(sources, targets)`. Empty when the shape isn't found. `schema` is the view
/// the relationship is declared in (all parts of its schema).
pub(crate) fn relationship_endpoints(
    store: &Store,
    schema: &GraphView,
    relationship_iri: &str,
) -> (Vec<String>, Vec<String>) {
    let mut sources = Vec::new();
    let mut targets = Vec::new();
    for shape in subjects_of_type(store, schema, SH_NODE_SHAPE) {
        let shape_node = NamedOrBlankNode::NamedNode(nn(&shape));
        let matches = objects_for(store, schema, &shape_node, SH_TARGET_CLASS)
            .into_iter()
            .filter_map(|t| as_named_node_string(&t))
            .any(|class| class == relationship_iri);
        if !matches {
            continue;
        }
        for property_shape in objects_for(store, schema, &shape_node, SH_PROPERTY) {
            let Some(node) = as_subject(&property_shape) else {
                continue;
            };
            let path = objects_for(store, schema, &node, SH_PATH)
                .into_iter()
                .find_map(|t| as_named_node_string(&t));
            let classes = allowed_classes_for(store, schema, &node);
            match path.as_deref() {
                Some("https://humphries.tech/gulliver#source") => sources.extend(classes),
                Some("https://humphries.tech/gulliver#target") => targets.extend(classes),
                _ => {}
            }
        }
    }
    (sources, targets)
}

/// `target_class` plus every class that (transitively) extends it via
/// `rdfs:subClassOf`, within `vocab`. The traversal is a plain worklist with
/// a seen-set (`result.insert` returning `false` stops reprocessing) rather
/// than the three-state DFS `find_subclass_cycle` uses — that one exists to
/// *detect* cycles in a graph that might have them; this one only ever runs
/// on schema graphs `check_schema` has already confirmed are acyclic, so a
/// simple seen-set is sufficient and cannot loop.
pub(crate) fn class_and_descendants(
    store: &Store,
    vocab: &GraphView,
    target_class: &str,
) -> HashSet<String> {
    let mut result = HashSet::new();
    result.insert(target_class.to_string());
    let mut frontier = vec![target_class.to_string()];
    while let Some(class) = frontier.pop() {
        for child in subjects_for_object(store, vocab, RDFS_SUBCLASS_OF, &class) {
            if result.insert(child.clone()) {
                frontier.push(child);
            }
        }
    }
    result
}

/// Evaluates one SHACL property shape against `focus_node`'s actual values
/// in the model view. `focus_label` is just the focus node's IRI, threaded
/// through for readable diagnostics.
#[allow(clippy::too_many_arguments)] // a bundle struct would only move the list
fn check_property_shape(
    store: &Store,
    shapes: &GraphView,
    model: &GraphView,
    property_shape: &NamedOrBlankNode,
    focus_node: &NamedOrBlankNode,
    focus_label: &str,
    descendants: &mut HashMap<String, HashSet<String>>,
    diagnostics: &mut DiagnosticDocument,
) {
    let Some(path_iri) = objects_for(store, shapes, property_shape, SH_PATH)
        .into_iter()
        .next()
        .and_then(|t| as_named_node_string(&t))
    else {
        return; // malformed shape — the owning schema was already checked by check_schema
    };

    let values = objects_for(store, model, focus_node, &path_iri);

    if let Some(min) = count_constraint(store, shapes, property_shape, SH_MIN_COUNT)
        && values.len() < min
    {
        diagnostics.push(Diagnostic::new(format!(
            "{focus_label} has {} value(s) for {path_iri}, expected at least {min}{}",
            values.len(),
            same_name_in_another_namespace(store, model, focus_node, &path_iri)
        )));
    }
    if let Some(max) = count_constraint(store, shapes, property_shape, SH_MAX_COUNT)
        && values.len() > max
    {
        diagnostics.push(Diagnostic::new(format!(
            "{focus_label} has {} value(s) for {path_iri}, expected at most {max}{}",
            values.len(),
            asserted_in(store, model, focus_node, &path_iri, &values)
        )));
    }

    let datatype = objects_for(store, shapes, property_shape, SH_DATATYPE)
        .into_iter()
        .next()
        .and_then(|t| as_named_node_string(&t));
    let allowed_classes = allowed_classes_for(store, shapes, property_shape);
    // `sh:class` means instance of the class *or of a subclass*: expand once.
    let mut accepted: HashSet<String> = HashSet::new();
    for class in &allowed_classes {
        accepted.extend(
            descendants
                .entry(class.clone())
                .or_insert_with(|| class_and_descendants(store, shapes, class))
                .iter()
                .cloned(),
        );
    }
    let pattern = objects_for(store, shapes, property_shape, SH_PATTERN)
        .into_iter()
        .find_map(|t| match t {
            Term::Literal(l) => regex::Regex::new(l.value()).ok(),
            _ => None,
        });
    let message = objects_for(store, shapes, property_shape, SH_MESSAGE)
        .into_iter()
        .find_map(|t| match t {
            Term::Literal(l) => Some(l.value().to_string()),
            _ => None,
        });
    let permitted_values = objects_for(store, shapes, property_shape, SH_IN)
        .into_iter()
        .next()
        .map(|head| walk_rdf_list(store, shapes, &head));

    for value in &values {
        if let Some(datatype_iri) = &datatype {
            check_datatype(datatype_iri, value, &path_iri, focus_label, diagnostics);
        }
        if let (Some(pattern), Term::Literal(literal)) = (&pattern, value)
            && !pattern.is_match(literal.value())
        {
            diagnostics.push(Diagnostic::new(format!(
                "{focus_label} value {:?} for {path_iri} is {}",
                literal.value(),
                message.as_deref().unwrap_or("not in the required form")
            )));
        }
        if !allowed_classes.is_empty() {
            check_value_class(
                store,
                model,
                value,
                &allowed_classes,
                &accepted,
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
    shapes: &GraphView,
    property_shape: &NamedOrBlankNode,
    predicate_iri: &str,
) -> Option<usize> {
    objects_for(store, shapes, property_shape, predicate_iri)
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
/// direct `sh:class` — this checks both the same way `References::check`
/// (schema-shape validation) does, but collecting rather than reporting.
fn allowed_classes_for(
    store: &Store,
    shapes: &GraphView,
    property_shape: &NamedOrBlankNode,
) -> Vec<String> {
    let mut classes: Vec<String> = objects_for(store, shapes, property_shape, SH_CLASS)
        .into_iter()
        .filter_map(|t| as_named_node_string(&t))
        .collect();

    for or_head in objects_for(store, shapes, property_shape, SH_OR) {
        for item in walk_rdf_list(store, shapes, &or_head) {
            let Some(item_node) = as_subject(&item) else {
                continue;
            };
            classes.extend(
                objects_for(store, shapes, &item_node, SH_CLASS)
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
        XSD_DATE => is_valid_date(literal.value()),
        XSD_DATETIME => is_valid_datetime(literal.value()),
        XSD_DECIMAL => is_valid_decimal(literal.value()),
        _ => true, // xsd:string (or anything else) — any literal text is valid
    };
    if !parses {
        diagnostics.push(Diagnostic::new(format!(
            "{focus_label} value {:?} for {path} is not a valid value for {datatype_iri}",
            literal.value()
        )));
    }
}

/// `YYYY`, `YYYY-MM` or `YYYY-MM-DD` (ISO 8601 calendar date, reduced precision allowed:
/// sources often give only a year or a month).
fn is_valid_date(text: &str) -> bool {
    let mut parts = text.split('-');
    let (Some(year), month, day, None) = (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(year, 4) {
        return false;
    }
    let Some(month) = month else { return true };
    if !digits(month, 2) {
        return false;
    }
    let (y, m): (u32, u32) = (year.parse().unwrap(), month.parse().unwrap());
    if !(1..=12).contains(&m) {
        return false;
    }
    let Some(day) = day else { return true };
    if !digits(day, 2) {
        return false;
    }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let longest = match m {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (1..=longest).contains(&day.parse::<u32>().unwrap())
}

/// A date (any precision `is_valid_date` allows), or `YYYY-MM-DDThh:mm[:ss[.fff]]` with an
/// optional `Z` or `±hh:mm`.
fn is_valid_datetime(text: &str) -> bool {
    let Some((date, time)) = text.split_once('T') else {
        return is_valid_date(text);
    };
    if date.len() != 10 || !is_valid_date(date) {
        return false;
    }
    let (clock, zone) = match time.find(['Z', '+', '-']) {
        Some(at) => time.split_at(at),
        None => (time, ""),
    };
    let zone_ok = match zone {
        "" | "Z" => true,
        z => {
            let b = z.as_bytes();
            z.len() == 6
                && b[3] == b':'
                && z[1..3].bytes().all(|c| c.is_ascii_digit())
                && z[4..].bytes().all(|c| c.is_ascii_digit())
                && z[1..3].parse::<u32>().unwrap() < 24
                && z[4..].parse::<u32>().unwrap() < 60
        }
    };
    let mut fields = clock.split(':');
    let (Some(h), Some(m), seconds, None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return false;
    };
    let two = |s: &str, max: u32| {
        s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u32>().unwrap() <= max
    };
    let seconds_ok = match seconds {
        None => true,
        Some(sec) => {
            let (whole, frac) = sec
                .split_once('.')
                .map_or((sec, None), |(w, f)| (w, Some(f)));
            two(whole, 59)
                && frac.is_none_or(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
        }
    };
    zone_ok && two(h, 23) && two(m, 59) && seconds_ok
}

/// An optionally signed decimal number: `12`, `-3.50`, `.5`.
fn is_valid_decimal(text: &str) -> bool {
    let body = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (whole, frac) = body.split_once('.').map_or((body, ""), |(w, f)| (w, f));
    (!whole.is_empty() || !frac.is_empty())
        && whole.bytes().all(|b| b.is_ascii_digit())
        && frac.bytes().all(|b| b.is_ascii_digit())
}

/// Checks one value against an `allowed` class list — a value that isn't a
/// reference (e.g. a literal where a reference was expected) is reported
/// directly; otherwise its `rdf:type` in the model view must include at
/// least one of `allowed`.
#[allow(clippy::too_many_arguments)]
fn check_value_class(
    store: &Store,
    model: &GraphView,
    value: &Term,
    allowed: &[String],
    accepted: &HashSet<String>,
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
    let actual_types: Vec<String> = objects_for(store, model, &subject, RDF_TYPE)
        .into_iter()
        .filter_map(|t| as_named_node_string(&t))
        .collect();
    if actual_types.is_empty() {
        // Nothing declares this IRI — a different failure from a thing of
        // the wrong type, and worth saying so: the reference itself is what
        // is wrong. `model_compile` marks a `label:id` whose label isn't one
        // of the model's own with a placeholder IRI, so that case can be
        // named exactly.
        let target = as_named_node_string(value).unwrap_or_default();
        let message = match target.strip_prefix(UNRESOLVED_MODEL_REF) {
            Some(reference) => format!(
                "{focus_label} value for {path} is `{reference}`, but `{}` is not one of this \
                 model's import labels",
                reference
                    .split_once(':')
                    .map_or(reference, |(label, _)| label)
            ),
            None => format!(
                "{focus_label} value for {path} is {target}, which this model's view does not \
                 declare — it may have been retracted, or the label and id may not resolve to \
                 what you meant (a label stands for that import's own namespace, so \
                 `label:id` must be declared in that namespace, not merely somewhere in its \
                 imports)"
            ),
        };
        diagnostics.push(Diagnostic::new(message));
    } else if !actual_types.iter().any(|t| accepted.contains(t)) {
        diagnostics.push(Diagnostic::new(format!(
            "{focus_label} value for {path} has type(s) {actual_types:?}, expected one of {allowed:?}"
        )));
    }
}

/// All `(subject, object)` pairs for `?s <predicate_iri> ?o` in `view`,
/// restricted to IRI-to-IRI triples — used to enumerate every model
/// instance's declared type (`rdf:type`), regardless of what that type
/// turns out to be (unlike `subjects_of_type`, which already knows the type
/// it's looking for).
fn subjects_with_predicate(
    store: &Store,
    view: &GraphView,
    predicate_iri: &str,
) -> Vec<(String, String)> {
    let predicate = nn(predicate_iri);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for graph in view.graphs() {
        for quad in store
            .quads_for_pattern(None, Some(predicate.as_ref()), None, Some(graph.into()))
            .filter_map(Result::ok)
        {
            if let (NamedOrBlankNode::NamedNode(s), Term::NamedNode(o)) =
                (quad.subject, quad.object)
            {
                let pair = (s.into_string(), o.into_string());
                if seen.insert(pair.clone()) {
                    out.push(pair);
                }
            }
        }
    }
    out
}

/// All subjects `?s` such that `?s <predicate_iri> <object_iri>` holds in
/// `view` — the mirror of `objects_for` (which walks a subject's outgoing
/// edges): this walks a *known object's* incoming edges along one
/// predicate. Used to find a class's direct subclasses
/// (`?child rdfs:subClassOf <class>`).
fn subjects_for_object(
    store: &Store,
    view: &GraphView,
    predicate_iri: &str,
    object_iri: &str,
) -> Vec<String> {
    let predicate = nn(predicate_iri);
    let object = nn(object_iri);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for graph in view.graphs() {
        for quad in store
            .quads_for_pattern(
                None,
                Some(predicate.as_ref()),
                Some(object.as_ref().into()),
                Some(graph.into()),
            )
            .filter_map(Result::ok)
        {
            if let NamedOrBlankNode::NamedNode(n) = quad.subject {
                let s = n.into_string();
                if seen.insert(s.clone()) {
                    out.push(s);
                }
            }
        }
    }
    out
}

fn as_named_node_string(term: &Term) -> Option<String> {
    match term {
        Term::NamedNode(n) => Some(n.clone().into_string()),
        _ => None,
    }
}

/// Checks every `sh:class` object hanging off `subject` against
/// `known_classes`, reporting any that aren't a declared class anywhere in
/// the vocabulary. Shared by the two places a class reference can appear:
/// directly on a property shape, and on each alternative inside that
/// property shape's `sh:or` list (relationship endpoints are always written
/// as `sh:or` even for a single permitted type — see "ttl-schema.md").
struct References<'a> {
    store: &'a Store,
    vocab: &'a GraphView,
    owning_shape: &'a str,
    known_classes: &'a HashSet<String>,
    retracted: &'a BTreeMap<String, String>,
}

impl References<'_> {
    /// `in_list` is set for an alternative of an `sh:or` list: whether another alternative still names a declared
    /// class, and the end (`source`, `target`) the list is for.
    fn check(
        &self,
        subject: &NamedOrBlankNode,
        in_list: Option<(bool, &str)>,
        diagnostics: &mut DiagnosticDocument,
    ) {
        for class_ref in objects_for(self.store, self.vocab, subject, SH_CLASS) {
            let Term::NamedNode(class_ref) = &class_ref else {
                continue;
            };
            let class = class_ref.as_str();
            if class == RDFS_CLASS || self.known_classes.contains(class) {
                continue;
            }
            let shape = self.owning_shape;
            let message = match (self.retracted.get(class), in_list) {
                (Some(_), Some((true, _))) => continue,
                (Some(file), Some((false, end))) => {
                    format!("shape {shape} has no {end} class left: {file} retracts {class}")
                }
                (Some(file), None) => {
                    format!(
                        "shape {shape} references undeclared class {class} ({file} retracts it)"
                    )
                }
                (None, _) => format!("shape {shape} references undeclared class {class}"),
            };
            diagnostics.push(Diagnostic::new(message));
        }
    }
}

/// Unpacks a Turtle `( a b c )` list starting at `head` into its elements.
/// RDF has no native list type — `( ... )` syntax is sugar for a chain of
/// blank-node cons cells linked by `rdf:first`/`rdf:rest`, terminated by
/// `rdf:nil` — so reading one back out means walking that chain one link at
/// a time rather than a single query. Used to reach the individual
/// `[ sh:class :X ]` alternatives inside an `sh:or (...)`.
fn walk_rdf_list(store: &Store, view: &GraphView, head: &Term) -> Vec<Term> {
    let mut items = Vec::new();
    let mut current = head.clone();
    while let Some(current_subject) = as_subject(&current) {
        let Some(first) = objects_for(store, view, &current_subject, RDF_FIRST)
            .into_iter()
            .next()
        else {
            break;
        };
        items.push(first);

        let Some(rest) = objects_for(store, view, &current_subject, RDF_REST)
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
    vocab: &GraphView,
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
        if color.get(start).copied() != Some(Color::White) {
            continue;
        }
        let mut path: Vec<String> = vec![start.clone()];
        let mut stack: Vec<(String, usize)> = vec![(start.clone(), 0)];
        color.insert(start.clone(), Color::Gray);

        while let Some((node, next_idx)) = stack.pop() {
            let subject = NamedOrBlankNode::NamedNode(nn(&node));
            let parents: Vec<String> = objects_for(store, vocab, &subject, RDFS_SUBCLASS_OF)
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
                        Some(Color::Black) => {}
                        // White, or a class reached through the vocabulary
                        // that wasn't in the starting set (an imported
                        // parent) — both are explored from here.
                        _ => {
                            color.insert(parent.clone(), Color::Gray);
                            path.push(parent.clone());
                            stack.push((parent.clone(), 0));
                        }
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
pub(crate) fn nn(iri: &str) -> NamedNode {
    NamedNode::new_unchecked(iri)
}

/// All subjects `?s` such that `?s rdf:type <type_iri>` holds in `view` —
/// e.g. every declared class, or every declared SHACL shape. `Store` keeps a
/// hash-indexed list per term position (subject/predicate/object/graph), so
/// this walks only the quads containing `type_iri`, not the whole store.
/// Converts straight to owned `String`s: the RDF term types stop here and
/// don't spread into the rest of this file's checking logic, and the result
/// ends up as plain `Vec<String>` either way (`SchemaCheck`'s
/// `element_types`/`relationship_types`, ultimately serialized as YAML).
pub(crate) fn subjects_of_type(store: &Store, view: &GraphView, type_iri: &str) -> Vec<String> {
    let rdf_type = nn(RDF_TYPE);
    let target_type = nn(type_iri);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for graph in view.graphs() {
        for quad in store
            .quads_for_pattern(
                None,
                Some(rdf_type.as_ref()),
                Some(target_type.as_ref().into()),
                Some(graph.into()),
            )
            .filter_map(Result::ok)
        {
            if let NamedOrBlankNode::NamedNode(n) = quad.subject {
                let s = n.into_string();
                if seen.insert(s.clone()) {
                    out.push(s);
                }
            }
        }
    }
    out
}

/// All objects `?o` such that `subject <predicate_iri> ?o` holds in `view`
/// — i.e. `subject`'s outgoing edges along one predicate. The other half of
/// the pair with `subjects_of_type`: that one finds nodes by type, this one
/// walks edges from a node already in hand (a class's `rdfs:subClassOf`
/// parents, a shape's `sh:targetClass`/`sh:property`, and so on).
///
/// De-duplicates across the view's graphs: the union of RDF graphs is a set,
/// so the same triple in two graphs is one value — which matters here,
/// because these results are counted for `sh:minCount`/`sh:maxCount`.
/// `" — asserted by: <graph> = <value>, ..."`: which named graph (a part of
/// an id, so a file) asserts each value, so a conflict between parts can be
/// traced to the files that disagree. The workspace swaps each graph IRI for
/// its file's path. Empty when nothing is found.
/// A hint for a missing value: the element has a value under the same name but in another namespace. That is
/// the signature of a property inherited from a schema other than the element's own type's, written without the
/// label that says which schema (`label:name`), so it landed in the wrong namespace. Empty when there is none.
fn same_name_in_another_namespace(
    store: &Store,
    view: &GraphView,
    subject: &NamedOrBlankNode,
    path_iri: &str,
) -> String {
    let local = |iri: &str| iri.rsplit(['#', '/']).next().unwrap_or(iri).to_string();
    let wanted = local(path_iri);
    let mut found: Vec<String> = Vec::new();
    for graph in view.graphs() {
        for quad in store
            .quads_for_pattern(Some(subject.as_ref()), None, None, Some(graph.into()))
            .filter_map(Result::ok)
        {
            let predicate = quad.predicate.as_str().to_string();
            if predicate != path_iri && local(&predicate) == wanted && !found.contains(&predicate) {
                found.push(predicate);
            }
        }
    }
    if found.is_empty() {
        return String::new();
    }
    format!(
        "; it has a value for {} instead, which is a different property. If {path_iri} is inherited from another schema, write the key with that schema's label from `schemas:` (for example `label:{wanted}`)",
        found.join(", ")
    )
}

fn asserted_in(
    store: &Store,
    view: &GraphView,
    subject: &NamedOrBlankNode,
    predicate_iri: &str,
    values: &[Term],
) -> String {
    let predicate = nn(predicate_iri);
    let mut found = Vec::new();
    for value in values {
        for graph in view.explaining_graphs() {
            if store
                .quads_for_pattern(
                    Some(subject.as_ref()),
                    Some(predicate.as_ref()),
                    Some(value.as_ref()),
                    Some(graph.into()),
                )
                .filter_map(Result::ok)
                .next()
                .is_some()
            {
                found.push(format!("{} = {value}", graph.as_str()));
            }
        }
    }
    if found.is_empty() {
        String::new()
    } else {
        format!(" — asserted by: {}", found.join("; "))
    }
}

pub(crate) fn objects_for(
    store: &Store,
    view: &GraphView,
    subject: &NamedOrBlankNode,
    predicate_iri: &str,
) -> Vec<Term> {
    let predicate = nn(predicate_iri);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for graph in view.graphs() {
        for quad in store
            .quads_for_pattern(
                Some(subject.as_ref()),
                Some(predicate.as_ref()),
                None,
                Some(graph.into()),
            )
            .filter_map(Result::ok)
        {
            if seen.insert(quad.object.clone()) {
                out.push(quad.object);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxigraph::io::{RdfFormat, RdfParser};
    use oxigraph::store::Store;

    /// Loads `turtle` into one named graph and hands back a single-graph
    /// view over it — the no-imports case, where a schema's `own` and
    /// `vocab` views are the same thing.
    fn store_with_graph(turtle: &str) -> (Store, GraphView) {
        let store = Store::new().unwrap();
        let graph = NamedNode::new_unchecked("gulliver:schema/test/0.1");
        ingest(&store, &graph, turtle);
        (store, GraphView::single(graph))
    }

    /// For `check_model` tests: one store holding a schema graph and a
    /// model graph side by side, as `Workspace` sets up.
    fn store_with_schema_and_model(
        schema_turtle: &str,
        model_turtle: &str,
    ) -> (Store, GraphView, GraphView) {
        let store = Store::new().unwrap();
        let schema_graph = NamedNode::new_unchecked("gulliver:schema/test/0.1");
        let model_graph = NamedNode::new_unchecked("gulliver:model/test");
        ingest(&store, &schema_graph, schema_turtle);
        ingest(&store, &model_graph, model_turtle);
        (
            store,
            GraphView::single(schema_graph),
            GraphView::single(model_graph),
        )
    }

    fn ingest(store: &Store, graph: &NamedNode, turtle: &str) {
        store
            .load_from_reader(
                RdfParser::from_format(RdfFormat::Turtle).with_default_graph(graph.clone()),
                turtle.as_bytes(),
            )
            .unwrap();
    }

    const PREFIXES: &str = "\
@prefix : <https://example.org/test#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix gul: <https://humphries.tech/gulliver#> .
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
        let result = check_schema(&store, &graph, &graph);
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
        let result = check_schema(&store, &graph, &graph);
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
        let result = check_schema(&store, &graph, &graph);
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
        let result = check_schema(&store, &graph, &graph);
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
        let result = check_schema(&store, &graph, &graph);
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
        let result = check_schema(&store, &graph, &graph);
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
        let result = check_schema(&store, &graph, &graph);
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
        let result = check_schema(&store, &graph, &graph);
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
@prefix gul: <https://humphries.tech/gulliver#> .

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
@prefix gul: <https://humphries.tech/gulliver#> .

:cap1 a schema:Capability ; schema:name \"Do the thing\" ; schema:status \"Active\" .
:actor1 a schema:BusinessActor .
:r1 a schema:serving ; gul:source :actor1 ; gul:target :cap1 .
";
        let (store, schema_graph, model_graph) =
            store_with_schema_and_model(MODEL_TEST_SCHEMA, model);
        let result = check_model(&store, &model_graph, &schema_graph);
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
        let result = check_model(&store, &model_graph, &schema_graph);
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
        let result = check_model(&store, &model_graph, &schema_graph);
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
        let result = check_model(&store, &model_graph, &schema_graph);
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
@prefix gul: <https://humphries.tech/gulliver#> .

:cap1 a schema:Capability ; schema:name \"Thing\" .
:cap2 a schema:Capability ; schema:name \"Other\" .
:r1 a schema:serving ; gul:source :cap1 ; gul:target :cap2 .
";
        let (store, schema_graph, model_graph) =
            store_with_schema_and_model(MODEL_TEST_SCHEMA, model);
        let result = check_model(&store, &model_graph, &schema_graph);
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
        let result = check_model(&store, &model_graph, &schema_graph);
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
        let result = check_model(&store, &model_graph, &schema_graph);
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
        let result = check_model(&store, &model_graph, &schema_graph);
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
        let result = check_model(&store, &model_graph, &schema_graph);
        assert!(
            result
                .diagnostics
                .diagnostics
                .iter()
                .any(|d| d.message.contains("expected at least 1"))
        );
    }
}
