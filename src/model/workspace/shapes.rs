//! The shapes a model is checked against (`dev_log/PHASE-13.md`, "Merge", for schemas).
//!
//! The loaded schemas are merged, imports before importers and each id's parts in library order. As for models, the
//! merge is a union, with one rule where names are **exactly the same**: a slot in a schema is *(class, property
//! name)*, and a **later declaration of the slot replaces the earlier** (its range, required and multivalued). A
//! property only one part declares is kept, a different property is added, and a relationship type's source and
//! target classes are merged as a union. Replacing is done on the SHACL: the earlier property shape (a blank node
//! and what hangs from it) is left out of the merged graph.

use super::*;
use crate::model::checks::{nn, objects_for};
use crate::model::workspace::canonical::canonical_text;

const SH_PROPERTY: &str = "http://www.w3.org/ns/shacl#property";
const SH_PATH: &str = "http://www.w3.org/ns/shacl#path";
const GUL_SOURCE: &str = "https://gulliver.dev/ns#source";
const GUL_TARGET: &str = "https://gulliver.dev/ns#target";
const SHAPES_GRAPH: &str = "gulliver:shapes/resolved";

/// One property declaration that a later part replaced.
pub(super) struct SchemaOverwrite {
    pub class_shape: String,
    pub property: String,
    pub winner: NamedNode,
    /// What each replaced declaration said, and which graph held it.
    pub replaced: Vec<(NamedNode, String)>,
}

struct Declaration {
    index: usize,
    node: NamedOrBlankNode,
}

impl Workspace {
    /// The loaded schema ids, imports before importers; each id otherwise in the order loaded.
    fn schema_order(&self) -> Vec<String> {
        fn visit(
            workspace: &Workspace,
            id: &str,
            done: &mut Vec<String>,
            visiting: &mut HashSet<String>,
        ) {
            if done.iter().any(|d| d == id) || !visiting.insert(id.to_string()) {
                return;
            }
            for entry in &workspace.loaded(Kind::Schema, id).header.imports {
                if workspace.is_loaded(Kind::Schema, &entry.id) {
                    visit(workspace, &entry.id, done, visiting);
                }
            }
            done.push(id.to_string());
        }
        let mut done = Vec::new();
        let mut visiting = HashSet::new();
        for loaded in &self.schemas {
            visit(self, &loaded.header.id, &mut done, &mut visiting);
        }
        done
    }

    /// The part graphs of every loaded schema, in the order described above.
    fn ordered_schema_graphs(&self) -> Vec<NamedNode> {
        self.schema_order()
            .iter()
            .flat_map(|id| self.part_graphs(Kind::Schema, id))
            .collect()
    }

    /// The property declarations a later part replaces, earliest first.
    pub(super) fn schema_overwrites(&self) -> Vec<SchemaOverwrite> {
        self.schema_slots(&self.ordered_schema_graphs()).0
    }

    /// The overwrites among `graphs`, and the triples of the replaced declarations (to leave out).
    fn schema_slots(
        &self,
        graphs: &[NamedNode],
    ) -> (
        Vec<SchemaOverwrite>,
        HashSet<(NamedOrBlankNode, NamedNode, oxigraph::model::Term)>,
    ) {
        let store = &self.store.store;
        let property = nn(SH_PROPERTY);
        let mut groups: BTreeMap<(String, String), Vec<Declaration>> = BTreeMap::new();
        for (index, graph) in graphs.iter().enumerate() {
            let view = GraphView::single(graph.clone());
            for quad in store
                .quads_for_pattern(None, Some(property.as_ref()), None, Some(graph.into()))
                .filter_map(Result::ok)
            {
                let (NamedOrBlankNode::NamedNode(shape), oxigraph::model::Term::BlankNode(node)) =
                    (&quad.subject, &quad.object)
                else {
                    continue;
                };
                let node = NamedOrBlankNode::BlankNode(node.clone());
                let Some(path) = objects_for(store, &view, &node, SH_PATH)
                    .into_iter()
                    .find_map(|t| match t {
                        oxigraph::model::Term::NamedNode(n) => Some(n.into_string()),
                        _ => None,
                    })
                else {
                    continue;
                };
                // A relationship's ends are merged, not replaced.
                if path == GUL_SOURCE || path == GUL_TARGET {
                    continue;
                }
                groups
                    .entry((shape.as_str().to_string(), path))
                    .or_default()
                    .push(Declaration { index, node });
            }
        }
        let mut overwrites = Vec::new();
        let mut dropped = HashSet::new();
        for ((shape, path), declarations) in groups {
            let latest = declarations.iter().map(|d| d.index).max().unwrap_or(0);
            let winners: Vec<&Declaration> =
                declarations.iter().filter(|d| d.index == latest).collect();
            let winner_text: BTreeSet<String> = winners
                .iter()
                .map(|d| self.declaration_text(&graphs[d.index], &d.node))
                .collect();
            let mut replaced = Vec::new();
            for earlier in declarations.iter().filter(|d| d.index != latest) {
                let text = self.declaration_text(&graphs[earlier.index], &earlier.node);
                if winner_text.contains(&text) {
                    continue; // an identical redeclaration changes nothing
                }
                self.collect_subtree(&graphs[earlier.index], &earlier.node, &mut dropped);
                dropped.insert((
                    NamedOrBlankNode::NamedNode(nn(&shape)),
                    nn(SH_PROPERTY),
                    match &earlier.node {
                        NamedOrBlankNode::BlankNode(b) => {
                            oxigraph::model::Term::BlankNode(b.clone())
                        }
                        NamedOrBlankNode::NamedNode(n) => {
                            oxigraph::model::Term::NamedNode(n.clone())
                        }
                    },
                ));
                replaced.push((graphs[earlier.index].clone(), text));
            }
            if !replaced.is_empty() {
                replaced.sort();
                overwrites.push(SchemaOverwrite {
                    class_shape: shape,
                    property: path,
                    winner: graphs[latest].clone(),
                    replaced,
                });
            }
        }
        (overwrites, dropped)
    }

    /// A declaration as text: its triples, with blank nodes labelled by structure, so equal declarations are equal text.
    fn declaration_text(&self, graph: &NamedNode, node: &NamedOrBlankNode) -> String {
        let mut triples = HashSet::new();
        self.collect_subtree(graph, node, &mut triples);
        let triples: Vec<_> = triples.into_iter().collect();
        canonical_text(&triples)
            .lines()
            .map(shorten)
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// The triples of a blank node and of every blank node reachable from it (a list, a nested shape).
    fn collect_subtree(
        &self,
        graph: &NamedNode,
        root: &NamedOrBlankNode,
        into: &mut HashSet<(NamedOrBlankNode, NamedNode, oxigraph::model::Term)>,
    ) {
        let mut todo = vec![root.clone()];
        let mut seen = HashSet::new();
        while let Some(node) = todo.pop() {
            if !seen.insert(node.clone()) {
                continue;
            }
            for quad in self
                .store
                .store
                .quads_for_pattern(Some(node.as_ref()), None, None, Some(graph.into()))
                .filter_map(Result::ok)
            {
                if let oxigraph::model::Term::BlankNode(child) = &quad.object {
                    todo.push(NamedOrBlankNode::BlankNode(child.clone()));
                }
                into.insert((quad.subject, quad.predicate, quad.object));
            }
        }
    }

    /// The merged shapes of every loaded schema, built once for the schemas loaded so far.
    pub(super) fn shapes_graph(&mut self) -> Result<GraphView, DiagnosticDocument> {
        let order = self.schema_order();
        if let Some((built_for, graph)) = &self.shapes
            && *built_for == order
        {
            return Ok(GraphView::single(graph.clone()));
        }
        let graphs = self.ordered_schema_graphs();
        let (_, dropped) = self.schema_slots(&graphs);
        let target = NamedNode::new(SHAPES_GRAPH).expect("a constant, valid IRI");
        self.store.clear_graph(&target).map_err(to_doc)?;
        for graph in &graphs {
            for quad in self
                .store
                .store
                .quads_for_pattern(None, None, None, Some(graph.into()))
                .filter_map(Result::ok)
            {
                let key = (quad.subject, quad.predicate, quad.object);
                if dropped.contains(&key) {
                    continue;
                }
                self.store
                    .store
                    .insert(&Quad::new(key.0, key.1, key.2, target.clone()))
                    .map_err(|e| single(e.to_string()))?;
            }
        }
        self.shapes = Some((order, target.clone()));
        Ok(GraphView::single(target))
    }
}

fn shorten(line: &str) -> String {
    // `<s> <p> o .` -> `p o`, the namespaces dropped: enough to read what a declaration said.
    let cut = |iri: &str| {
        iri.rsplit(['#', '/'])
            .next()
            .unwrap_or(iri)
            .trim_matches(['<', '>'])
            .to_string()
    };
    let mut parts = line.splitn(3, ' ');
    let _subject = parts.next();
    let predicate = parts.next().map(cut).unwrap_or_default();
    let object = parts.next().unwrap_or("").trim_end_matches(" .");
    let object = if object.starts_with('<') {
        cut(object)
    } else {
        object.to_string()
    };
    format!("{predicate} {object}")
}
