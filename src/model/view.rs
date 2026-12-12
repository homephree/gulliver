//! Query-selected diagrams over already-loaded graphs (Roadmap item 8;
//! design record: `dev_log/PHASE-8.md`).
//!
//! `extract` turns a [`GraphView`] (which named graphs — a scope decision
//! made by the caller, workspace.rs/session.rs) plus a [`Selection`]
//! (which nodes/edges within them) into a [`ViewGraph`] — front-end
//! agnostic, the same split `checks.rs`'s `check_schema`/`check_model`
//! keep between "which graphs" and "what they mean". Rendering
//! (`to_dot`/`to_mermaid`) is a separate, independent step off the same
//! `ViewGraph` — neither is "the" intermediate form, `ViewGraph` is.
//!
//! Extraction is two or three bounded-predicate scans (`rdf:type`,
//! `gul:source`, `gul:target`), each proportional to how many triples
//! match that predicate in the view, never to the whole store —
//! `checks.rs`'s own access pattern (`subjects_of_type`, pattern queries
//! per predicate). Property triples (for `--label-property`) are read
//! only for the already-filtered, already-small surviving node set.

use crate::model::checks::{
    GraphView, RDF_TYPE, class_and_descendants, link_predicates, nn, objects_for,
    reference_properties, relationship_endpoints,
};
use oxigraph::model::{NamedOrBlankNode, Term};
use oxigraph::store::Store;
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};

pub(crate) const GUL_SOURCE: &str = "https://humphries.tech/gulliver#source";
pub(crate) const GUL_TARGET: &str = "https://humphries.tech/gulliver#target";

/// A `--type`/`--focus`/`--depth`/`--label-property` argument set exactly
/// as typed (bare, or `prefix:Name`/`label:id`) — one value so a front
/// end has a single thing to build and `workspace.rs` a single thing to
/// resolve into a `Selection`, rather than four parallel parameters.
#[derive(Debug, Clone, Default)]
pub struct RawSelection {
    pub types: Vec<String>,
    pub focus: Vec<String>,
    pub depth: Option<usize>,
    pub label_property: Option<String>,
    pub detail_properties: Vec<String>,
    /// Include every literal property of each element (`--properties`).
    pub all_properties: bool,
    /// Keep only elements whose full IRI is in this set (a query's answer); `None` keeps all.
    pub only: Option<HashSet<String>>,
}

/// What to draw, in terms already resolved to full IRIs — resolving a
/// possibly-prefixed `--type`/`--focus` argument (`prefix:Name`,
/// `label:id`) against a model's own prefixes/namespaces is the caller's
/// job (workspace.rs), the same split `model_compile.rs` already keeps
/// between "what the author typed" and "what it means".
#[derive(Debug, Clone, Default)]
pub struct Selection {
    /// Kept if an element's type is one of these **or a descendant of
    /// one** (a stereotype extending a base class) — empty
    /// means no type filter at all.
    pub type_iris: Vec<String>,
    /// BFS start point(s); empty means no traversal restriction.
    pub focus_iris: Vec<String>,
    /// Hop limit from `focus_iris`; only meaningful alongside it.
    pub depth: Option<usize>,
    /// A property whose value becomes each surviving node's label,
    /// falling back to the node's own (short) id when absent or unset.
    pub label_property: Option<String>,
    /// Properties whose values are listed under each node (text format only).
    pub detail_properties: Vec<String>,
    /// Include every literal property of each node, not just the named ones.
    pub all_properties: bool,
    /// Keep only these elements (full IRIs) — what `--select` computes; `None` keeps all.
    pub only: Option<HashSet<String>>,
    /// A viewpoint's selection, applied in addition to everything above: a
    /// node must satisfy both `type_iris` and the viewpoint's classes.
    pub viewpoint: Option<ViewpointFilter>,
}

/// A viewpoint, resolved to full IRIs.
#[derive(Debug, Clone, Default)]
pub struct ViewpointFilter {
    /// Node types kept (descendants and packages already expanded); `None`
    /// keeps every type.
    pub types: Option<HashSet<String>>,
    /// Relationship types kept; `None` keeps every one.
    pub relationships: Option<HashSet<String>>,
    pub label_property: Option<String>,
    /// How many links away from what is selected to draw as well, as setting (`around:`); 0 draws none.
    pub around: usize,
    /// The viewpoint's `where:` tests, resolved. The workspace applies them to a model and narrows `only`.
    pub tests: Vec<WhereTest>,
    /// The viewpoint's `select:` query and the prefixes it is written with (label, namespace). The workspace
    /// runs it over a model and puts the answer in `only`.
    pub select: Option<(String, Vec<(String, String)>)>,
    /// The elements the viewpoint's query kept (full IRIs); `None` when it has no query, or on a schema,
    /// where a query over elements does not apply.
    pub only: Option<HashSet<String>>,
}

/// One entry of a viewpoint's `where:`, with its names resolved to IRIs.
#[derive(Debug, Clone)]
pub enum WhereTest {
    /// The element's value for a property is one of `values` (`equal`), or is none of them.
    Value {
        property: String,
        values: Vec<String>,
        equal: bool,
    },
    /// The element states the property, or does not.
    Present { property: String, present: bool },
    /// Some property's text contains `text` (already lower case); `within`: only these properties.
    Says {
        text: String,
        within: Option<HashSet<String>>,
    },
    /// The element is (`has`) or is not at `end` of a relationship of one of `types`, or of the
    /// element-valued property `reference`.
    Link {
        types: HashSet<String>,
        reference: Option<String>,
        end: crate::model::viewpoint::End,
        has: bool,
    },
}

/// What a schema view declares: its classes, relationship types, and each
/// class's `package`.
pub struct Vocabulary {
    pub classes: HashSet<String>,
    pub relationships: HashSet<String>,
    /// Element-valued properties (drawn as edges, and nameable in a viewpoint's `relationships`).
    pub references: HashSet<String>,
    pub packages: HashMap<String, String>,
}

pub fn vocabulary(store: &Store, schema: &GraphView) -> Vocabulary {
    let mut classes = HashSet::new();
    let mut relationships = HashSet::new();
    for (subject, object) in schema.pairs_for_predicate(store, RDF_TYPE) {
        let (NamedOrBlankNode::NamedNode(subject), Term::NamedNode(object)) = (subject, object)
        else {
            continue;
        };
        match object.as_str() {
            RDFS_CLASS => {
                classes.insert(subject.as_str().to_string());
            }
            GUL_RELATIONSHIP_TYPE => {
                relationships.insert(subject.as_str().to_string());
            }
            _ => {}
        }
    }
    for relationship in &relationships {
        classes.remove(relationship);
    }
    let packages = schema
        .pairs_for_predicate(store, GUL_PACKAGE)
        .into_iter()
        .filter_map(|(subject, object)| match (subject, object) {
            (NamedOrBlankNode::NamedNode(s), Term::Literal(l)) => {
                Some((s.as_str().to_string(), l.value().to_string()))
            }
            _ => None,
        })
        .collect();
    Vocabulary {
        classes,
        relationships,
        references: reference_properties(store, schema),
        packages,
    }
}

#[derive(Debug, Serialize)]
pub struct ViewNode {
    /// Full IRI — stable identity, unique even across the union of
    /// several graphs (a model's own parts and what it imports).
    pub id: String,
    /// The node's first type (in IRI order, so a drawing is the same every time).
    pub type_iri: String,
    /// Its other types, when it has several (`type: [A, B]` in a model), in IRI order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub also_types: Vec<String>,
    /// Display text: `label_property`'s value if requested and present,
    /// otherwise this node's own short (local) id.
    pub label: String,
    /// The requested `detail_properties` this node has, with their values.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub details: std::collections::BTreeMap<String, Vec<String>>,
    /// Not selected: drawn because it is near something that is (a viewpoint's `around:`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub setting: bool,
}

#[derive(Debug, Serialize)]
pub struct ViewEdge {
    pub id: String,
    pub type_iri: String,
    /// A kept node's `id`.
    pub source: String,
    /// A kept node's `id`.
    pub target: String,
    /// A relationship's own literal properties (`--properties`), drawn under its label.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub details: std::collections::BTreeMap<String, Vec<String>>,
    /// One of its ends is setting, not selected (a viewpoint's `around:`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub setting: bool,
}

#[derive(Debug, Serialize, Default)]
pub struct ViewGraph {
    pub nodes: Vec<ViewNode>,
    pub edges: Vec<ViewEdge>,
}

/// Extracts a `ViewGraph` from `data` (the model/change-set graph(s) being
/// drawn), consulting `vocab` (the schema graph(s)) only to expand a
/// `--type` name to its stereotypes via `class_and_descendants`
/// (`rdfs:subClassOf`).
pub fn extract(
    store: &Store,
    data: &GraphView,
    vocab: &GraphView,
    selection: &Selection,
) -> ViewGraph {
    let typed = data.pairs_for_predicate(store, RDF_TYPE);
    let sources = data.pairs_for_predicate(store, GUL_SOURCE);
    let targets = data.pairs_for_predicate(store, GUL_TARGET);

    // The maps below are for lookup only. What is drawn follows the order the store returned the pairs in
    // (first occurrence), so nothing here sorts or buffers to order, and a lazy or paged reader could follow.
    let relationship_source = pair_map(&sources);
    let relationship_target = pair_map(&targets);
    // An element may have several types; they are kept in IRI order so what is drawn does not depend on the store's order.
    let mut typed_map: HashMap<String, Vec<String>> = HashMap::new();
    for (subject, object) in &typed {
        if let (NamedOrBlankNode::NamedNode(subject), Term::NamedNode(object)) = (subject, object) {
            let types = typed_map.entry(subject.as_str().to_string()).or_default();
            if !types.iter().any(|t| t == object.as_str()) {
                types.push(object.as_str().to_string());
            }
        }
    }
    for types in typed_map.values_mut() {
        types.sort();
    }

    let allowed_types: Option<HashSet<String>> = if selection.type_iris.is_empty() {
        None
    } else {
        let mut allowed = HashSet::new();
        for type_iri in &selection.type_iris {
            allowed.extend(class_and_descendants(store, vocab, type_iri));
        }
        Some(allowed)
    };

    let around = selection.viewpoint.as_ref().map_or(0, |v| v.around);
    let mut unselected: HashSet<String> = HashSet::new();
    let mut node_order: Vec<String> = Vec::new();
    let mut nodes: HashMap<String, Vec<String>> = HashMap::new();
    for (subject, _) in &typed {
        let NamedOrBlankNode::NamedNode(subject) = subject else {
            continue;
        };
        let id = subject.as_str();
        let Some(types) = typed_map.get(id) else {
            continue;
        };
        if nodes.contains_key(id)
            || relationship_source.contains_key(id)
            || relationship_target.contains_key(id)
        {
            continue;
        }
        if let Some(allowed) = &allowed_types
            && !types.iter().any(|t| allowed.contains(t))
        {
            continue;
        }
        if let Some(only) = &selection.only
            && !only.contains(id)
        {
            continue;
        }
        // What the viewpoint does not select is dropped, unless it asks for the setting of what it does
        // select: then it stays for now, to be kept only if it turns out to be near enough.
        let selected = selection.viewpoint.as_ref().is_none_or(|viewpoint| {
            viewpoint
                .types
                .as_ref()
                .is_none_or(|allowed| types.iter().any(|t| allowed.contains(t)))
                && viewpoint.only.as_ref().is_none_or(|only| only.contains(id))
        });
        if !selected {
            if around == 0 {
                continue;
            }
            unselected.insert(id.to_string());
        }
        node_order.push(id.to_string());
        nodes.insert(id.to_string(), types.clone());
    }

    let mut edges: Vec<(String, String, String, String)> = Vec::new();
    let mut seen_relationships: HashSet<&str> = HashSet::new();
    for (subject, _) in &sources {
        let NamedOrBlankNode::NamedNode(subject) = subject else {
            continue;
        };
        let id = subject.as_str();
        if !seen_relationships.insert(id) {
            continue;
        }
        let (Some(source), Some(target)) =
            (relationship_source.get(id), relationship_target.get(id))
        else {
            continue;
        };
        if !nodes.contains_key(source) || !nodes.contains_key(target) {
            continue;
        }
        let Some(type_iri) = typed_map.get(id).and_then(|types| types.first()) else {
            continue;
        };
        if let Some(allowed) = selection
            .viewpoint
            .as_ref()
            .and_then(|v| v.relationships.as_ref())
            && !allowed.contains(type_iri)
        {
            continue;
        }
        edges.push((
            id.to_string(),
            type_iri.clone(),
            source.clone(),
            target.clone(),
        ));
    }

    // An element-valued property links two elements just as a relationship does.
    let mut linked: Vec<String> = link_predicates(store, vocab).into_iter().collect();
    linked.sort();
    for property in linked {
        if let Some(allowed) = selection
            .viewpoint
            .as_ref()
            .and_then(|v| v.relationships.as_ref())
            && !allowed.contains(&property)
        {
            continue;
        }
        for (source, target) in data.pairs_for_predicate(store, &property) {
            let (NamedOrBlankNode::NamedNode(source), Term::NamedNode(target)) = (source, target)
            else {
                continue;
            };
            let (source, target) = (source.as_str(), target.as_str());
            if nodes.contains_key(source) && nodes.contains_key(target) {
                edges.push((
                    format!("{source}|{property}|{target}"),
                    property.clone(),
                    source.to_string(),
                    target.to_string(),
                ));
            }
        }
    }

    // The setting: of what the viewpoint did not select, only what is within `around` links of what it did.
    if !unselected.is_empty() {
        let selected: Vec<String> = node_order
            .iter()
            .filter(|id| !unselected.contains(*id))
            .cloned()
            .collect();
        let near = reachable(&nodes, &edges, &selected, Some(around));
        nodes.retain(|id, _| near.contains(id));
        node_order.retain(|id| near.contains(id));
        edges.retain(|(_, _, source, target)| near.contains(source) && near.contains(target));
    }

    if !selection.focus_iris.is_empty() {
        let visited = reachable(&nodes, &edges, &selection.focus_iris, selection.depth);
        nodes.retain(|id, _| visited.contains(id));
        node_order.retain(|id| visited.contains(id));
        edges.retain(|(_, _, source, target)| visited.contains(source) && visited.contains(target));
    }

    let view_nodes = node_order
        .into_iter()
        .filter_map(|id| nodes.remove(&id).map(|types| (id, types)))
        .map(|(id, mut types)| {
            let type_iri = types.remove(0);
            let also_types = types;
            let label = selection
                .label_property
                .as_deref()
                .and_then(|property| label_value(store, data, &id, &type_iri, property))
                .unwrap_or_else(|| short_name(&id).to_string());
            let mut details: std::collections::BTreeMap<String, Vec<String>> = selection
                .detail_properties
                .iter()
                .filter_map(|property| {
                    let values = label_values(store, data, &id, &type_iri, property);
                    (!values.is_empty()).then(|| (property.clone(), values))
                })
                .collect();
            if selection.all_properties {
                for (name, values) in all_literals(store, data, &id) {
                    details.entry(name).or_insert(values);
                }
            }
            ViewNode {
                setting: unselected.contains(&id),
                id,
                type_iri,
                also_types,
                label,
                details,
            }
        })
        .collect();
    let view_edges = edges
        .into_iter()
        .map(|(id, type_iri, source, target)| {
            // Only a relationship node has triples of its own; a reference edge's id is not a node.
            let details = if selection.all_properties {
                all_literals(store, data, &id).into_iter().collect()
            } else {
                Default::default()
            };
            ViewEdge {
                setting: unselected.contains(&source) || unselected.contains(&target),
                id,
                type_iri,
                source,
                target,
                details,
            }
        })
        .collect();
    ViewGraph {
        nodes: view_nodes,
        edges: view_edges,
    }
}

const RDFS_CLASS: &str = "http://www.w3.org/2000/01/rdf-schema#Class";
const RDFS_SUBCLASS_OF: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";
const GUL_RELATIONSHIP_TYPE: &str = "https://humphries.tech/gulliver#RelationshipType";
const GUL_PACKAGE: &str = "https://humphries.tech/gulliver#package";

/// Draws a **schema**: every class a node (typed by its `package`, else
/// `Class`), an `extends` edge from each class to each parent, and a
/// relationship-type edge from every permitted source class to every
/// permitted target class. `selection.type_iris` keep a class and its
/// descendants; `focus_iris`/`depth` restrict to a neighbourhood, as for a
/// model. `schema` is the view of the schema's graphs (all its parts, and
/// optionally what it imports).
pub fn extract_schema(store: &Store, schema: &GraphView, selection: &Selection) -> ViewGraph {
    let mut classes: HashSet<String> = HashSet::new();
    let mut relationships: Vec<String> = Vec::new();
    for (subject, object) in schema.pairs_for_predicate(store, RDF_TYPE) {
        let (NamedOrBlankNode::NamedNode(subject), Term::NamedNode(object)) = (subject, object)
        else {
            continue;
        };
        match object.as_str() {
            RDFS_CLASS => {
                classes.insert(subject.as_str().to_string());
            }
            GUL_RELATIONSHIP_TYPE => relationships.push(subject.as_str().to_string()),
            _ => {}
        }
    }
    for relationship in &relationships {
        classes.remove(relationship);
    }
    relationships.sort();
    if let Some(filter) = &selection.viewpoint {
        if let Some(allowed) = &filter.relationships {
            relationships.retain(|relationship| allowed.contains(relationship));
        }
        if let Some(types) = &filter.types {
            classes.retain(|class| types.contains(class));
        }
    }

    let packages: HashMap<String, String> = schema
        .pairs_for_predicate(store, GUL_PACKAGE)
        .into_iter()
        .filter_map(|(subject, object)| match (subject, object) {
            (NamedOrBlankNode::NamedNode(s), Term::Literal(l)) => {
                Some((s.as_str().to_string(), l.value().to_string()))
            }
            _ => None,
        })
        .collect();

    if !selection.type_iris.is_empty() {
        let mut keep = HashSet::new();
        for type_iri in &selection.type_iris {
            keep.extend(class_and_descendants(store, schema, type_iri));
        }
        classes.retain(|class| keep.contains(class));
    }
    if let Some(only) = &selection.only {
        classes.retain(|class| only.contains(class));
    }

    let mut edges: Vec<(String, String, String, String)> = Vec::new();
    let mut parents: Vec<(String, String)> = schema
        .pairs_for_predicate(store, RDFS_SUBCLASS_OF)
        .into_iter()
        .filter_map(|(child, parent)| match (child, parent) {
            (NamedOrBlankNode::NamedNode(c), Term::NamedNode(p)) => {
                Some((c.as_str().to_string(), p.as_str().to_string()))
            }
            _ => None,
        })
        .filter(|(child, parent)| classes.contains(child) && classes.contains(parent))
        .collect();
    parents.sort();
    for (child, parent) in parents {
        edges.push((
            format!("{child}>{parent}"),
            "extends".to_string(),
            child,
            parent,
        ));
    }
    for relationship in &relationships {
        let (mut sources, mut targets) = relationship_endpoints(store, schema, relationship);
        sources.sort();
        sources.dedup();
        targets.sort();
        targets.dedup();
        for source in &sources {
            for target in &targets {
                if classes.contains(source) && classes.contains(target) {
                    edges.push((
                        format!("{relationship}|{source}|{target}"),
                        relationship.clone(),
                        source.clone(),
                        target.clone(),
                    ));
                }
            }
        }
    }

    let mut nodes: HashMap<String, String> = classes
        .into_iter()
        .map(|class| {
            let kind = packages
                .get(&class)
                .cloned()
                .unwrap_or_else(|| "Class".to_string());
            (class, kind)
        })
        .collect();
    if !selection.focus_iris.is_empty() {
        let visited = reachable(&nodes, &edges, &selection.focus_iris, selection.depth);
        nodes.retain(|id, _| visited.contains(id));
        edges.retain(|(_, _, source, target)| visited.contains(source) && visited.contains(target));
    }

    let mut view_nodes: Vec<ViewNode> = nodes
        .into_iter()
        .map(|(id, type_iri)| ViewNode {
            label: short_name(&id).to_string(),
            id,
            type_iri,
            also_types: Vec::new(),
            details: Default::default(),
            setting: false,
        })
        .collect();
    view_nodes.sort_by(|a, b| a.id.cmp(&b.id));
    edges.sort();
    ViewGraph {
        nodes: view_nodes,
        edges: edges
            .into_iter()
            .map(|(id, type_iri, source, target)| ViewEdge {
                id,
                type_iri,
                source,
                target,
                details: Default::default(),
                setting: false,
            })
            .collect(),
    }
}

/// `subject -> object` for a set of `(subject, object)` pairs, keeping
/// only `NamedNode`/`NamedNode` pairs (a literal object, or a blank-node
/// subject, never arises from `rdf:type`/`gul:source`/`gul:target` on a
/// well-formed compiled model — see `model_compile.rs` — so this is a
/// best-effort filter, not a rejection).
fn pair_map(pairs: &[(NamedOrBlankNode, Term)]) -> HashMap<String, String> {
    pairs
        .iter()
        .filter_map(|(subject, object)| {
            let NamedOrBlankNode::NamedNode(subject) = subject else {
                return None;
            };
            let Term::NamedNode(object) = object else {
                return None;
            };
            Some((subject.as_str().to_string(), object.as_str().to_string()))
        })
        .collect()
}

/// Every node reachable from `focus` within `depth` hops over `edges`
/// (undirected — architecture relationships aren't always meaningfully
/// directional for navigation, though direction is kept on the edge
/// itself for rendering), cycle-safe via the visited set. A focus id not
/// present in `nodes` (already filtered by type) is silently skipped —
/// best-effort, matching how a dangling reference elsewhere in Gulliver
/// is reported downstream (here: it just contributes nothing) rather
/// than rejected up front.
fn reachable<T>(
    nodes: &HashMap<String, T>,
    edges: &[(String, String, String, String)],
    focus: &[String],
    depth: Option<usize>,
) -> HashSet<String> {
    let mut adjacency: HashMap<&str, Vec<&str>> = HashMap::new();
    for (_, _, source, target) in edges {
        adjacency
            .entry(source.as_str())
            .or_default()
            .push(target.as_str());
        adjacency
            .entry(target.as_str())
            .or_default()
            .push(source.as_str());
    }

    let mut visited: HashSet<String> = HashSet::new();
    let mut frontier: VecDeque<(String, usize)> = VecDeque::new();
    for id in focus {
        if nodes.contains_key(id) && visited.insert(id.clone()) {
            frontier.push_back((id.clone(), 0));
        }
    }
    while let Some((current, at_depth)) = frontier.pop_front() {
        if depth.is_some_and(|limit| at_depth >= limit) {
            continue;
        }
        let Some(neighbors) = adjacency.get(current.as_str()) else {
            continue;
        };
        for &neighbor in neighbors {
            if visited.insert(neighbor.to_string()) {
                frontier.push_back((neighbor.to_string(), at_depth + 1));
            }
        }
    }
    visited
}

/// `property`'s literal value on the node `id` (whose type is
/// `type_iri`) — the predicate lives in the same namespace as the type
/// itself, exactly how `model_compile.rs`'s `property_predicate` encodes
/// it, so no schema lookup is needed here beyond string-splitting the
/// type's own IRI. `None` if the node has no such property, so the caller
/// falls back to the node's own id.
fn label_values(
    store: &Store,
    data: &GraphView,
    id: &str,
    type_iri: &str,
    property: &str,
) -> Vec<String> {
    let predicate = format!("{}{property}", namespace_of(type_iri));
    let subject = NamedOrBlankNode::NamedNode(nn(id));
    let mut values: Vec<String> = objects_for(store, data, &subject, &predicate)
        .into_iter()
        .filter_map(|term| match term {
            Term::Literal(literal) => Some(literal.value().to_string()),
            _ => None,
        })
        .collect();
    values.sort();
    values
}

/// Every literal property of the node `id`, by the predicate's short name (a name carried by the
/// element's own type namespace or by another schema's, as an inherited property is), values sorted.
fn all_literals(store: &Store, data: &GraphView, id: &str) -> Vec<(String, Vec<String>)> {
    let subject = NamedOrBlankNode::NamedNode(nn(id));
    let mut found: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        Default::default();
    for graph in data.graphs() {
        for quad in store
            .quads_for_pattern(Some(subject.as_ref()), None, None, Some(graph.into()))
            .filter_map(Result::ok)
        {
            if let Term::Literal(literal) = quad.object {
                found
                    .entry(short_name(quad.predicate.as_str()).to_string())
                    .or_default()
                    .insert(literal.value().to_string());
            }
        }
    }
    found
        .into_iter()
        .map(|(name, values)| (name, values.into_iter().collect()))
        .collect()
}

fn label_value(
    store: &Store,
    data: &GraphView,
    id: &str,
    type_iri: &str,
    property: &str,
) -> Option<String> {
    let predicate = format!("{}{property}", namespace_of(type_iri));
    let subject = NamedOrBlankNode::NamedNode(nn(id));
    objects_for(store, data, &subject, &predicate)
        .into_iter()
        .find_map(|term| match term {
            Term::Literal(literal) => Some(literal.value().to_string()),
            _ => None,
        })
}

/// The namespace part of `iri` — everything up to and including the last
/// `#` or `/`. Falls back to the whole IRI if neither appears (never
/// expected for a compiled element/type IRI, but best-effort rather than
/// a panic).
fn namespace_of(iri: &str) -> &str {
    let cut = iri.rfind(['#', '/']).map(|i| i + 1);
    match cut {
        Some(i) => &iri[..i],
        None => iri,
    }
}

/// The local (short) part of `iri` — everything after the last `#` or
/// `/`. The default node label, and what both renderers show as the
/// short type name.
fn short_name(iri: &str) -> &str {
    let cut = iri.rfind(['#', '/']).map(|i| i + 1);
    match cut {
        Some(i) => &iri[i..],
        None => iri,
    }
}

/// `digraph gulliver { ... }` — one node per element, one edge per
/// relationship, labeled with the relationship's short type name. Needs
/// Graphviz (`dot -Tsvg`) to become an image; the raw text is the point
/// of this format (pipeable, diffable).
/// How DOT draws the setting of a selection (`around:`): dashed and grey.
const DOT_SETTING: &str = ", style=dashed, color=gray50, fontcolor=gray50";

pub fn to_dot(graph: &ViewGraph, show_type: bool) -> String {
    let mut out = String::from("digraph gulliver {\n");
    for node in &graph.nodes {
        // `\n` below is DOT's own line-break escape, so it goes in *after*
        // the parts are escaped — quoting the finished label would turn it
        // into a literal backslash-n.
        let label = node_label(
            &dot_escape(&node.label),
            &dot_escape(&type_names(node)),
            show_type,
            "\\n",
        );
        let label = label + &detail_lines(node, dot_escape, "\\n");
        out.push_str(&format!(
            "  \"{}\" [label=\"{label}\"{}];\n",
            dot_escape(&node.id),
            if node.setting { DOT_SETTING } else { "" }
        ));
    }
    for edge in &graph.edges {
        out.push_str(&format!(
            "  \"{}\" -> \"{}\" [label=\"{}\"{}];\n",
            dot_escape(&edge.source),
            dot_escape(&edge.target),
            dot_escape(short_name(&edge.type_iri))
                + &detail_lines_of(&edge.details, dot_escape, "\\n"),
            if edge.setting { DOT_SETTING } else { "" }
        ));
    }
    out.push_str("}\n");
    out
}

/// A node's label: `«Type»` on the line above the name (the UML-style
/// stereotype convention), or just the name when `show_type` is off.
/// `line_break` is the target syntax's own escape (`\n` in DOT and Mermaid
/// quoted labels); both parts arrive already escaped for it.
fn node_label(name: &str, type_name: &str, show_type: bool, line_break: &str) -> String {
    if show_type {
        format!("«{type_name}»{line_break}{name}")
    } else {
        name.to_string()
    }
}

/// A node's type names as drawn: `Objective` or, for an element of several types, `Need, Objective`.
fn type_names(node: &ViewNode) -> String {
    std::iter::once(&node.type_iri)
        .chain(&node.also_types)
        .map(|iri| short_name(iri))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The lines drawn under a node's name for its details (`--properties`, `--detail-property`): one
/// `name: value, value` line each, a long one cut with an ellipsis. Each arrives escaped by `escape`.
fn detail_lines(node: &ViewNode, escape: fn(&str) -> String, line_break: &str) -> String {
    detail_lines_of(&node.details, escape, line_break)
}

fn detail_lines_of(
    details: &std::collections::BTreeMap<String, Vec<String>>,
    escape: fn(&str) -> String,
    line_break: &str,
) -> String {
    const MAX: usize = 48;
    let mut out = String::new();
    for (name, values) in details {
        let mut line = format!("{name}: {}", values.join(", "));
        if line.chars().count() > MAX {
            line = line.chars().take(MAX - 1).collect::<String>() + "…";
        }
        out.push_str(line_break);
        out.push_str(&escape(&line));
    }
    out
}

/// Escapes text for the inside of a double-quoted DOT string: backslash and
/// quote are backslash-escaped, and a real newline becomes DOT's `\n`.
fn dot_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

/// `flowchart TD` — Mermaid's own small text DSL, renders directly in a
/// browser or Markdown viewer (mermaid.js), no Graphviz install needed.
/// Neither this nor `to_dot` is privileged over the other; both are thin
/// leaf renderers off the same `ViewGraph`.
pub fn to_mermaid(graph: &ViewGraph, show_type: bool) -> String {
    let mut out = String::from("flowchart TD\n");
    for node in &graph.nodes {
        out.push_str(&format!(
            "    {}[\"{}\"]
",
            mermaid_id(&node.id),
            node_label(
                &escape_mermaid(&node.label),
                &escape_mermaid(&type_names(node)),
                show_type,
                "\\n"
            ) + &detail_lines(node, escape_mermaid, "\\n")
        ));
    }
    for edge in &graph.edges {
        let label = escape_mermaid(short_name(&edge.type_iri))
            + &detail_lines_of(&edge.details, escape_mermaid, "\\n");
        out.push_str(&format!(
            "    {} {}|\"{label}\"| {}\n",
            mermaid_id(&edge.source),
            if edge.setting { "-.->" } else { "-->" },
            mermaid_id(&edge.target)
        ));
    }
    // The setting of a selection (`around:`): dashed and grey.
    let setting: Vec<String> = graph
        .nodes
        .iter()
        .filter(|node| node.setting)
        .map(|node| mermaid_id(&node.id))
        .collect();
    if !setting.is_empty() {
        out.push_str("    classDef setting stroke-dasharray: 4 3,color:#777,stroke:#999\n");
        out.push_str(&format!("    class {} setting\n", setting.join(",")));
    }
    out
}

/// A plain HTML page embedding `to_mermaid`'s text, rendered in the browser
/// by mermaid.js (loaded from a CDN — the page needs network access the
/// first time, nothing else). A static artefact: it never refreshes itself.
/// For a self-updating page, `view --serve` builds on `html_page`.
pub fn to_html(graph: &ViewGraph, show_type: bool) -> String {
    html_page(&to_mermaid(graph, show_type), None)
}

/// What `view --serve` bakes into a page: the version it was rendered at
/// (the page reloads when the server announces a different one), and the
/// last render's error, if the most recent attempt failed.
pub struct ServedPage<'a> {
    pub version: u64,
    pub error: Option<&'a str>,
}

/// The page itself, from already-rendered Mermaid text (empty text just
/// means "nothing to draw yet", e.g. the very first render failed). With
/// `served`, it also opens an `EventSource` to the server's `/events` and
/// reloads when the announced version differs — no polling, no extra
/// files — and shows the last error above the (last good) diagram.
pub fn html_page(mermaid_text: &str, served: Option<&ServedPage>) -> String {
    let mermaid = escape_html(mermaid_text);
    let (banner, script) = match served {
        Some(served) => (
            served
                .error
                .map(|error| {
                    format!(
                        "<pre style=\"background:#fee;border:1px solid #c33;padding:.75rem;\
                         white-space:pre-wrap\">{}</pre>\n",
                        escape_html(error)
                    )
                })
                .unwrap_or_default(),
            format!(
                "<script>\n\
                 const mine = {};\n\
                 new EventSource(\"/events\").onmessage = (e) => {{\n\
                 \x20 if (Number(e.data) !== mine) location.reload();\n\
                 }};\n\
                 </script>\n",
                served.version
            ),
        ),
        None => (String::new(), String::new()),
    };
    // mermaid.js refuses diagrams over 50,000 characters or 500 edges by default,
    // which a real model passes easily — hence the raised limits below.
    // The diagram only appears once mermaid.js has downloaded and drawn it,
    // which can take a moment (it comes from a CDN). Until then show a
    // status line rather than a blank page or the raw Mermaid source, and
    // report a render failure instead of leaving that status up forever.
    let draw = if mermaid_text.trim().is_empty() {
        "status.remove();\n"
    } else {
        "try {\n\
         \x20 const { default: mermaid } = await import(\"https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs\");\n\
         \x20 mermaid.initialize({ startOnLoad: false, maxTextSize: 5000000, maxEdges: 20000 });\n\
         \x20 await mermaid.run({ nodes: [diagram] });\n\
         \x20 diagram.style.visibility = \"visible\";\n\
         \x20 status.remove();\n\
         } catch (error) {\n\
         \x20 status.textContent = \"Could not draw the diagram (is mermaid.js reachable?): \" + error;\n\
         \x20 diagram.style.visibility = \"visible\";\n\
         }\n"
    };
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <title>Gulliver view</title>\n\
         <style>body {{ font-family: system-ui, sans-serif; margin: 1.5rem; }}</style>\n\
         </head>\n<body>\n{banner}<p id=\"status\">Drawing diagram…</p>\n\
         <pre class=\"mermaid\" id=\"diagram\" style=\"visibility:hidden\">\n{mermaid}</pre>\n\
         <script type=\"module\">\n\
         const status = document.getElementById(\"status\");\n\
         const diagram = document.getElementById(\"diagram\");\n\
         {draw}</script>\n{script}</body>\n</html>\n"
    )
}

/// Escaped so the browser hands mermaid.js back exactly the text
/// `to_mermaid` produced (including its own `&quot;` entities).
fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Mermaid node ids may not contain most punctuation — every non-
/// alphanumeric character in the full IRI becomes `_`. Collisions are
/// not a concern in practice (two distinct IRIs differing only in the
/// characters this replaces would already be a pathological namespace
/// design), and the IRI is never shown — only `label` is.
fn mermaid_id(iri: &str) -> String {
    iri.chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect()
}

fn escape_mermaid(text: &str) -> String {
    text.replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxigraph::io::{RdfFormat, RdfParser};

    fn store_with_view(turtle: &str) -> (Store, GraphView) {
        let store = Store::new().unwrap();
        let graph = nn("https://example.org/g");
        store
            .load_from_reader(
                RdfParser::from_format(RdfFormat::Turtle).with_default_graph(graph.clone()),
                turtle.as_bytes(),
            )
            .unwrap();
        (store, GraphView::single(graph))
    }

    const HOSPITAL: &str = r#"
        @prefix : <https://example.org/hospital#> .
        @prefix arch: <https://humphries.tech/schema/archlang-lite#> .
        @prefix gul: <https://humphries.tech/gulliver#> .

        :epr-system a arch:EPRSystem ;
            arch:name "Patient Records System" .
        :summary-service a arch:BusinessService ;
            arch:name "Retrieve patient summary" .
        :ambulance-clinician a arch:BusinessActor .
        :cap-record a arch:Capability .

        :rel-serving a arch:serving ;
            gul:source :summary-service ;
            gul:target :ambulance-clinician .
        :rel-realization a arch:realization ;
            gul:source :epr-system ;
            gul:target :cap-record .
    "#;

    const VOCAB: &str = r#"
        @prefix arch: <https://humphries.tech/schema/archlang-lite#> .
        @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .

        arch:EPRSystem rdfs:subClassOf arch:ApplicationComponent .
    "#;

    #[test]
    fn extracts_every_node_and_edge_with_no_selection() {
        let (store, data) = store_with_view(HOSPITAL);
        let vocab = GraphView::default();
        let result = extract(&store, &data, &vocab, &Selection::default());
        assert_eq!(result.nodes.len(), 4);
        assert_eq!(result.edges.len(), 2);
    }

    #[test]
    fn relationship_subjects_never_become_nodes() {
        let (store, data) = store_with_view(HOSPITAL);
        let vocab = GraphView::default();
        let result = extract(&store, &data, &vocab, &Selection::default());
        assert!(
            result
                .nodes
                .iter()
                .all(|n| !n.id.ends_with("rel-serving") && !n.id.ends_with("rel-realization"))
        );
    }

    #[test]
    fn type_filter_expands_stereotypes_and_drops_unmatched_edges() {
        let (vocab_store, vocab) = store_with_view(VOCAB);
        // A real `Store` holds both schema and model triples together
        // (different named graphs, one store) — mirrored here by loading
        // the model's triples into `vocab_store` too, under their own
        // graph.
        let data = data_over(&vocab_store, HOSPITAL);
        let selection = Selection {
            type_iris: vec![
                "https://humphries.tech/schema/archlang-lite#ApplicationComponent".to_string(),
            ],
            ..Selection::default()
        };
        let result = extract(&vocab_store, &data, &vocab, &selection);
        assert_eq!(result.nodes.len(), 1);
        assert_eq!(
            result.nodes[0].id,
            "https://example.org/hospital#epr-system"
        );
        // realization's other endpoint (cap-record, a Capability) didn't
        // survive the type filter, so the edge is dropped entirely.
        assert!(result.edges.is_empty());
    }

    /// Loads `turtle` into `store` (which already holds `VOCAB`) under its
    /// own graph, for the case where model and schema triples must be
    /// queried from one `Store`.
    fn data_over(store: &Store, turtle: &str) -> GraphView {
        let graph = nn("https://example.org/data");
        store
            .load_from_reader(
                RdfParser::from_format(RdfFormat::Turtle).with_default_graph(graph.clone()),
                turtle.as_bytes(),
            )
            .unwrap();
        GraphView::single(graph)
    }

    #[test]
    fn label_property_falls_back_to_short_id_when_absent() {
        let (store, data) = store_with_view(HOSPITAL);
        let vocab = GraphView::default();
        let selection = Selection {
            label_property: Some("name".to_string()),
            ..Selection::default()
        };
        let result = extract(&store, &data, &vocab, &selection);
        let epr = result
            .nodes
            .iter()
            .find(|n| n.id.ends_with("epr-system"))
            .unwrap();
        assert_eq!(epr.label, "Patient Records System");
        let clinician = result
            .nodes
            .iter()
            .find(|n| n.id.ends_with("ambulance-clinician"))
            .unwrap();
        assert_eq!(clinician.label, "ambulance-clinician");
    }

    #[test]
    fn focus_and_depth_restrict_to_the_reachable_neighborhood() {
        let (store, data) = store_with_view(HOSPITAL);
        let vocab = GraphView::default();
        let selection = Selection {
            focus_iris: vec!["https://example.org/hospital#summary-service".to_string()],
            depth: Some(1),
            ..Selection::default()
        };
        let result = extract(&store, &data, &vocab, &selection);
        let ids: HashSet<&str> = result.nodes.iter().map(|n| n.id.as_str()).collect();
        assert!(ids.contains("https://example.org/hospital#summary-service"));
        assert!(ids.contains("https://example.org/hospital#ambulance-clinician"));
        assert!(!ids.contains("https://example.org/hospital#epr-system"));
        assert_eq!(result.edges.len(), 1);
    }

    #[test]
    fn dot_and_mermaid_render_every_node_and_edge() {
        let (store, data) = store_with_view(HOSPITAL);
        let vocab = GraphView::default();
        let graph = extract(&store, &data, &vocab, &Selection::default());
        let dot = to_dot(&graph, true);
        assert!(dot.starts_with("digraph gulliver {"));
        assert!(dot.contains("->"));
        let mermaid = to_mermaid(&graph, true);
        assert!(mermaid.starts_with("flowchart TD"));
        assert!(mermaid.contains("-->|"));
    }

    #[test]
    fn html_embeds_escaped_mermaid_and_never_refreshes_by_itself() {
        let (store, data) = store_with_view(HOSPITAL);
        let graph = extract(&store, &data, &GraphView::default(), &Selection::default());
        let page = to_html(&graph, true);
        assert!(page.contains("class=\"mermaid\""));
        assert!(page.contains("flowchart TD"));
        assert!(
            page.contains("Drawing diagram"),
            "status shown until mermaid has drawn"
        );
        assert!(!page.contains("EventSource"));
        assert!(!page.contains("http-equiv"));
    }

    #[test]
    fn served_page_listens_for_its_version_and_shows_an_error_banner() {
        let page = html_page(
            "flowchart TD\n",
            Some(&ServedPage {
                version: 7,
                error: Some("bad <yaml>"),
            }),
        );
        assert!(page.contains("const mine = 7;"));
        assert!(page.contains("new EventSource(\"/events\")"));
        assert!(page.contains("bad &lt;yaml&gt;"));
        let ok = html_page(
            "",
            Some(&ServedPage {
                version: 1,
                error: None,
            }),
        );
        assert!(!ok.contains("border:1px solid #c33"));
    }

    #[test]
    fn html_escaping_protects_markup_and_entities() {
        assert_eq!(escape_html("a<b>&quot;"), "a&lt;b&gt;&amp;quot;");
    }

    #[test]
    fn dot_uses_real_line_breaks_and_escapes_quotes() {
        let graph = ViewGraph {
            nodes: vec![ViewNode {
                id: "https://x#a".to_string(),
                type_iri: "https://s#Thing".to_string(),
                also_types: vec![],
                label: "say \"hi\"".to_string(),
                details: Default::default(),
                setting: false,
            }],
            edges: vec![],
        };
        let dot = to_dot(&graph, true);
        assert!(
            dot.contains(r#"[label="«Thing»\nsay \"hi\""];"#),
            "one backslash-n (DOT's line break), quotes escaped: {dot}"
        );
        assert!(!dot.contains(r"\\n"), "no doubled backslash");
    }

    #[test]
    fn type_sits_above_the_name_and_can_be_omitted() {
        let (store, data) = store_with_view(HOSPITAL);
        let graph = extract(&store, &data, &GraphView::default(), &Selection::default());
        let with = to_mermaid(&graph, true);
        assert!(
            with.contains("«BusinessService»\\nsummary-service"),
            "{with}"
        );
        let without = to_mermaid(&graph, false);
        assert!(!without.contains('«'), "no type annotation: {without}");
        assert!(without.contains("[\"summary-service\"]"));
        assert!(!to_dot(&graph, false).contains('«'));
        assert!(!to_html(&graph, false).contains('«'));
    }
}
