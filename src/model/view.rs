//! Query-selected diagrams over already-loaded graphs (Roadmap item 8;
//! design record: `PHASE-8.md`).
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

use crate::model::checks::{GraphView, RDF_TYPE, class_and_descendants, nn, objects_for};
use oxigraph::model::{NamedOrBlankNode, Term};
use oxigraph::store::Store;
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};

const GUL_SOURCE: &str = "https://gulliver.dev/ns#source";
const GUL_TARGET: &str = "https://gulliver.dev/ns#target";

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
}

/// What to draw, in terms already resolved to full IRIs — resolving a
/// possibly-prefixed `--type`/`--focus` argument (`prefix:Name`,
/// `label:id`) against a model's own prefixes/namespaces is the caller's
/// job (workspace.rs), the same split `model_compile.rs` already keeps
/// between "what the author typed" and "what it means".
#[derive(Debug, Clone, Default)]
pub struct Selection {
    /// Kept if an element's type is one of these **or a descendant of
    /// one** (an ArchiMate stereotype extending a base class) — empty
    /// means no type filter at all.
    pub type_iris: Vec<String>,
    /// BFS start point(s); empty means no traversal restriction.
    pub focus_iris: Vec<String>,
    /// Hop limit from `focus_iris`; only meaningful alongside it.
    pub depth: Option<usize>,
    /// A property whose value becomes each surviving node's label,
    /// falling back to the node's own (short) id when absent or unset.
    pub label_property: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ViewNode {
    /// Full IRI — stable identity, unique even across a `--model`/`--all`
    /// union of several graphs.
    pub id: String,
    pub type_iri: String,
    /// Display text: `label_property`'s value if requested and present,
    /// otherwise this node's own short (local) id.
    pub label: String,
}

#[derive(Debug, Serialize)]
pub struct ViewEdge {
    pub id: String,
    pub type_iri: String,
    /// A kept node's `id`.
    pub source: String,
    /// A kept node's `id`.
    pub target: String,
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

    let relationship_source = pair_map(&sources);
    let relationship_target = pair_map(&targets);
    let mut relationship_ids: HashSet<String> = HashSet::new();
    relationship_ids.extend(relationship_source.keys().cloned());
    relationship_ids.extend(relationship_target.keys().cloned());

    let typed_map = pair_map(&typed);

    let allowed_types: Option<HashSet<String>> = if selection.type_iris.is_empty() {
        None
    } else {
        let mut allowed = HashSet::new();
        for type_iri in &selection.type_iris {
            allowed.extend(class_and_descendants(store, vocab, type_iri));
        }
        Some(allowed)
    };

    let mut nodes: HashMap<String, String> = HashMap::new();
    for (id, type_iri) in &typed_map {
        if relationship_ids.contains(id) {
            continue;
        }
        if let Some(allowed) = &allowed_types
            && !allowed.contains(type_iri)
        {
            continue;
        }
        nodes.insert(id.clone(), type_iri.clone());
    }

    let mut edges: Vec<(String, String, String, String)> = Vec::new();
    for id in &relationship_ids {
        let (Some(source), Some(target)) =
            (relationship_source.get(id), relationship_target.get(id))
        else {
            continue;
        };
        if !nodes.contains_key(source) || !nodes.contains_key(target) {
            continue;
        }
        let Some(type_iri) = typed_map.get(id) else {
            continue;
        };
        edges.push((id.clone(), type_iri.clone(), source.clone(), target.clone()));
    }

    if !selection.focus_iris.is_empty() {
        let visited = reachable(&nodes, &edges, &selection.focus_iris, selection.depth);
        nodes.retain(|id, _| visited.contains(id));
        edges.retain(|(_, _, source, target)| visited.contains(source) && visited.contains(target));
    }

    let view_nodes = nodes
        .into_iter()
        .map(|(id, type_iri)| {
            let label = selection
                .label_property
                .as_deref()
                .and_then(|property| label_value(store, data, &id, &type_iri, property))
                .unwrap_or_else(|| short_name(&id).to_string());
            ViewNode {
                id,
                type_iri,
                label,
            }
        })
        .collect();
    let view_edges = edges
        .into_iter()
        .map(|(id, type_iri, source, target)| ViewEdge {
            id,
            type_iri,
            source,
            target,
        })
        .collect();
    ViewGraph {
        nodes: view_nodes,
        edges: view_edges,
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
fn reachable(
    nodes: &HashMap<String, String>,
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
pub fn to_dot(graph: &ViewGraph) -> String {
    let mut out = String::from("digraph gulliver {\n");
    for node in &graph.nodes {
        out.push_str(&format!(
            "  {:?} [label={:?}];\n",
            node.id,
            format!("{}\\n«{}»", node.label, short_name(&node.type_iri))
        ));
    }
    for edge in &graph.edges {
        out.push_str(&format!(
            "  {:?} -> {:?} [label={:?}];\n",
            edge.source,
            edge.target,
            short_name(&edge.type_iri)
        ));
    }
    out.push_str("}\n");
    out
}

/// `flowchart TD` — Mermaid's own small text DSL, renders directly in a
/// browser or Markdown viewer (mermaid.js), no Graphviz install needed.
/// Neither this nor `to_dot` is privileged over the other; both are thin
/// leaf renderers off the same `ViewGraph`.
pub fn to_mermaid(graph: &ViewGraph) -> String {
    let mut out = String::from("flowchart TD\n");
    for node in &graph.nodes {
        out.push_str(&format!(
            "    {}[\"{}\\n«{}»\"]\n",
            mermaid_id(&node.id),
            escape_mermaid(&node.label),
            short_name(&node.type_iri)
        ));
    }
    for edge in &graph.edges {
        out.push_str(&format!(
            "    {} -->|{}| {}\n",
            mermaid_id(&edge.source),
            escape_mermaid(short_name(&edge.type_iri)),
            mermaid_id(&edge.target)
        ));
    }
    out
}

/// Wires a page to a sidecar file so `view --live` can reload it only
/// when the diagram actually changed (see `to_html`).
pub struct LiveReload {
    /// Identifies this rendering — changes iff the diagram does.
    pub version: String,
    /// File name (next to the page) of the script that announces the
    /// current version.
    pub sidecar: String,
}

/// `version` for a rendering: a hash of its Mermaid text, so it changes iff
/// the diagram does.
pub fn live_version(graph: &ViewGraph) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    to_mermaid(graph).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// The sidecar's content: a one-line script announcing the current version.
pub fn live_sidecar_script(version: &str) -> String {
    format!("window.gulliverVersion = \"{version}\";\n")
}

/// A plain, self-contained HTML page embedding `to_mermaid`'s text,
/// rendered in the browser by mermaid.js (loaded from a CDN — the page
/// needs network access the first time, nothing else).
///
/// With `live`, the page polls its sidecar once a second and reloads only
/// when the announced version differs from the one baked into the page.
/// That is a `<script src>` rather than `fetch`/XHR because browsers
/// refuse those on `file://` pages, but happily load a sibling script; and
/// it replaces an earlier unconditional `<meta http-equiv="refresh">`,
/// which reloaded (re-downloading and re-rendering) every few seconds
/// whether or not anything had changed.
pub fn to_html(graph: &ViewGraph, live: Option<&LiveReload>) -> String {
    let reload = live
        .map(|live| {
            format!(
                "<script>\n\
                 const mine = {version:?};\n\
                 setInterval(() => {{\n\
                 \x20 const probe = document.createElement(\"script\");\n\
                 \x20 probe.src = {sidecar:?} + \"?t=\" + Date.now();\n\
                 \x20 probe.onload = () => {{\n\
                 \x20   if (window.gulliverVersion && window.gulliverVersion !== mine) location.reload();\n\
                 \x20   probe.remove();\n\
                 \x20 }};\n\
                 \x20 probe.onerror = () => probe.remove();\n\
                 \x20 document.head.appendChild(probe);\n\
                 }}, 1000);\n\
                 </script>\n",
                version = live.version,
                sidecar = live.sidecar
            )
        })
        .unwrap_or_default();
    let mermaid = escape_html(&to_mermaid(graph));
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <title>Gulliver view</title>\n\
         <style>body {{ font-family: system-ui, sans-serif; margin: 1.5rem; }}</style>\n\
         </head>\n<body>\n<pre class=\"mermaid\">\n{mermaid}</pre>\n\
         <script type=\"module\">\n\
         import mermaid from \"https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs\";\n\
         mermaid.initialize({{ startOnLoad: true }});\n\
         </script>\n{reload}</body>\n</html>\n"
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
        @prefix arch: <https://gulliver.dev/schema/archimate-lite#> .
        @prefix gul: <https://gulliver.dev/ns#> .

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
        @prefix arch: <https://gulliver.dev/schema/archimate-lite#> .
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
                "https://gulliver.dev/schema/archimate-lite#ApplicationComponent".to_string(),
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
        let dot = to_dot(&graph);
        assert!(dot.starts_with("digraph gulliver {"));
        assert!(dot.contains("->"));
        let mermaid = to_mermaid(&graph);
        assert!(mermaid.starts_with("flowchart TD"));
        assert!(mermaid.contains("-->|"));
    }

    #[test]
    fn html_embeds_escaped_mermaid_and_optionally_polls_for_changes() {
        let (store, data) = store_with_view(HOSPITAL);
        let graph = extract(&store, &data, &GraphView::default(), &Selection::default());
        let page = to_html(&graph, None);
        assert!(page.contains("<pre class=\"mermaid\">"));
        assert!(page.contains("flowchart TD"));
        assert!(!page.contains("setInterval"));
        assert!(
            !page.contains("http-equiv"),
            "no blind meta-refresh any more"
        );
        let live = LiveReload {
            version: live_version(&graph),
            sidecar: "out.html.version.js".to_string(),
        };
        let live_page = to_html(&graph, Some(&live));
        assert!(live_page.contains(&live.version));
        assert!(live_page.contains("out.html.version.js"));
        assert!(live_page.contains("location.reload()"));
        assert_eq!(
            live_version(&graph),
            live.version,
            "stable for an unchanged graph"
        );
    }

    #[test]
    fn html_escaping_protects_markup_and_entities() {
        assert_eq!(escape_html("a<b>&quot;"), "a&lt;b&gt;&amp;quot;");
    }
}
