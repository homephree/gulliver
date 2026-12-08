//! The shapes a model is checked against (`dev_log/PHASE-13.md`, "Merge", for schemas).
//!
//! Each schema id is folded into one resolved graph (`schema_fold.rs`): imports before importers and each id's
//! parts in library order. As for models, the merge is a union, with one rule where names are **exactly the
//! same**: a slot in a schema is *(class, property name)*, and a **later declaration of the slot replaces the
//! earlier** (its range, required and multivalued). A property only one part declares is kept, a different
//! property is added, and a relationship type's source and target classes are merged as a union. Replacing is
//! done on the SHACL: the earlier property shape (a blank node and what hangs from it) is left out of the
//! resolved graph. A model's shapes are the resolved graphs of the schemas it names, together.

use super::*;
use crate::model::checks::{nn, objects_for};
use crate::model::workspace::canonical::canonical_text;

const SH_PROPERTY: &str = "http://www.w3.org/ns/shacl#property";
const SH_PATH: &str = "http://www.w3.org/ns/shacl#path";
const GUL_SOURCE: &str = "https://humphries.tech/gulliver#source";
const GUL_TARGET: &str = "https://humphries.tech/gulliver#target";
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
    /// The schema ids a model needs: those named by the models in its import closure (imports first), then
    /// `extra`; each with what it imports, imports before importers. A command's answer depends on exactly
    /// these and on nothing else that happens to be loaded.
    pub(super) fn model_schema_ids(&self, root: &str, extra: &[String]) -> Vec<String> {
        let mut named: Vec<String> = Vec::new();
        for model in self.model_closure(root).iter().rev() {
            for entry in &self.loaded(Kind::Model, model).header.schemas {
                named.push(entry.id.clone());
            }
        }
        named.extend(extra.iter().cloned());
        self.schema_scope(&named)
    }

    /// The schema ids a model names: in the `schemas:` of the models in its import closure (imports first), then
    /// `extra`; each once. Their resolved graphs, together, are what the model is checked against: a schema
    /// reached only through another's `imports:` contributes what that importer left of it.
    pub(super) fn model_schema_roots(&self, root: &str, extra: &[String]) -> Vec<String> {
        let mut named: Vec<String> = Vec::new();
        for model in self.model_closure(root).iter().rev() {
            for entry in &self.loaded(Kind::Model, model).header.schemas {
                if !named.contains(&entry.id) {
                    named.push(entry.id.clone());
                }
            }
        }
        for id in extra {
            if !named.contains(id) {
                named.push(id.clone());
            }
        }
        named.retain(|id| self.schema_resolved.contains_key(id));
        // A named schema that another named schema imports is reached through that one: naming it gives the model
        // a label to write its names with, not a way round what the importer retracted (`dev_log/Retraction.md`,
        // section 10). Ids that import each other are both kept.
        let closures: Vec<Vec<String>> = named.iter().map(|id| self.schema_closure(id)).collect();
        let reached_through = |index: usize| {
            closures.iter().enumerate().any(|(other, closure)| {
                other != index
                    && closure.contains(&named[index])
                    && !closures[index].contains(&named[other])
            })
        };
        let keep: Vec<bool> = (0..named.len()).map(|i| !reached_through(i)).collect();
        named
            .into_iter()
            .zip(keep)
            .filter_map(|(id, keep)| keep.then_some(id))
            .collect()
    }

    /// The resolved graph of each of `ids` (see `schema_fold.rs`).
    pub(super) fn schema_graphs(&self, ids: &[String]) -> Vec<NamedNode> {
        ids.iter()
            .filter_map(|id| self.schema_resolved.get(id))
            .map(|resolved| resolved.graph.clone())
            .collect()
    }

    /// Every class a schema in `ids` (or one they import) retracts, with the file that retracts it.
    pub(super) fn schema_retractions(&self, ids: &[String]) -> BTreeMap<String, String> {
        ids.iter()
            .filter_map(|id| self.schema_resolved.get(id))
            .flat_map(|resolved| resolved.retracted.clone())
            .collect()
    }

    /// `ids` and everything they import, each id after the ids it imports, otherwise in the order given.
    pub(super) fn schema_scope(&self, ids: &[String]) -> Vec<String> {
        fn visit(
            workspace: &Workspace,
            id: &str,
            done: &mut Vec<String>,
            visiting: &mut HashSet<String>,
        ) {
            if done.iter().any(|d| d == id) || !visiting.insert(id.to_string()) {
                return;
            }
            if workspace.is_loaded(Kind::Schema, id) {
                for entry in &workspace.loaded(Kind::Schema, id).header.imports {
                    visit(workspace, &entry.id, done, visiting);
                }
                done.push(id.to_string());
            }
        }
        let mut done = Vec::new();
        let mut visiting = HashSet::new();
        for id in ids {
            visit(self, id, &mut done, &mut visiting);
        }
        done
    }

    /// What the schemas named in `ids` declare, with what they import, as their resolved graphs leave it: for reading
    /// what classes exist (subclasses, packages), not for checking.
    pub(super) fn vocabulary_for(&self, ids: &[String]) -> GraphView {
        GraphView::union(self.schema_graphs(ids))
    }

    /// The property declarations a later part replaces, for each id in `scope` and earliest first.
    pub(super) fn schema_overwrites(&self, scope: &[String]) -> Vec<&SchemaOverwrite> {
        let mut found: Vec<&SchemaOverwrite> = scope
            .iter()
            .filter_map(|id| self.schema_resolved.get(id))
            .flat_map(|resolved| &resolved.overwrites)
            .collect();
        found.sort_by(|a, b| (&a.class_shape, &a.property).cmp(&(&b.class_shape, &b.property)));
        found
    }

    /// The overwrites among `graphs`, and the triples of the replaced declarations (to leave out).
    pub(super) fn schema_slots(
        &self,
        graphs: &[NamedNode],
        removed: &HashSet<(usize, super::schema_fold::Triple)>,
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
                // Retracted before this graph's part: not there to clash with.
                if !removed.is_empty()
                    && removed.contains(&(
                        index,
                        (
                            quad.subject.clone(),
                            quad.predicate.clone(),
                            quad.object.clone(),
                        ),
                    ))
                {
                    continue;
                }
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
    pub(super) fn collect_subtree(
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

    /// The shapes of the schemas named in `ids`: their resolved graphs, merged into one graph (built once for each
    /// distinct list). One schema needs no copy.
    pub(super) fn shapes_for(&mut self, ids: &[String]) -> Result<GraphView, DiagnosticDocument> {
        let graphs = self.schema_graphs(ids);
        if let [only] = graphs.as_slice() {
            return Ok(GraphView::single(only.clone()));
        }
        if let Some(graph) = self.shapes.get(ids) {
            return Ok(GraphView::single(graph.clone()));
        }
        let target = NamedNode::new(format!("{SHAPES_GRAPH}/{}", self.shapes.len()))
            .map_err(|e| single(e.to_string()))?;
        for graph in &graphs {
            for quad in self
                .store
                .store
                .quads_for_pattern(None, None, None, Some(graph.into()))
                .filter_map(Result::ok)
                .collect::<Vec<_>>()
            {
                self.store
                    .store
                    .insert(&Quad::new(
                        quad.subject,
                        quad.predicate,
                        quad.object,
                        target.clone(),
                    ))
                    .map_err(|e| single(e.to_string()))?;
            }
        }
        self.shapes.insert(ids.to_vec(), target.clone());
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
