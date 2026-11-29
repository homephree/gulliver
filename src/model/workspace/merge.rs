//! Merging the graphs behind an id's resolved view (`dev_log/PHASE-13.md`, "Merge").
//!
//! The parts of an id, and what it imports, are merged at the triple level: the result is the union, a
//! superset. The one place order matters is a **slot clash**: two graphs put different values in one
//! single-valued slot (the same element and the same property, where the schema allows one value). The graph
//! that is **later in library order wins**, at that slot only, and `--explain` reports what was replaced.

use super::*;
use crate::model::checks::{self, RDF_TYPE};

/// One slot whose earlier value or values were replaced by a later graph's.
pub(super) struct Overwrite {
    pub subject: NamedOrBlankNode,
    pub predicate: NamedNode,
    /// The graph that won, and the values it holds.
    pub winner: NamedNode,
    pub kept: Vec<Term>,
    /// What was replaced, and which graph held it.
    pub replaced: Vec<(NamedNode, Term)>,
}

impl Workspace {
    /// The overwrites among `graphs`, listed earliest first (so a later graph wins). Empty when no loaded schema
    /// says any slot holds one value.
    pub(super) fn slot_overwrites(
        &self,
        shapes: &GraphView,
        graphs: &[NamedNode],
        bounds: &HashMap<NamedOrBlankNode, usize>,
    ) -> Vec<Overwrite> {
        let store = &self.store.store;
        let single = checks::single_valued_slots(store, shapes);
        if single.is_empty() {
            return Vec::new();
        }
        let single_predicates: HashSet<&String> = single.values().flatten().collect();
        let rdf_type = NamedNode::new_unchecked(RDF_TYPE);

        let mut types: HashMap<NamedOrBlankNode, Vec<String>> = HashMap::new();
        let mut slots: HashMap<(NamedOrBlankNode, NamedNode), Vec<(usize, Term)>> = HashMap::new();
        for (index, graph) in graphs.iter().enumerate() {
            for quad in store
                .quads_for_pattern(None, None, None, Some(graph.into()))
                .filter_map(Result::ok)
            {
                // Retracted before this graph's part: not there to clash with.
                if bounds
                    .get(&quad.subject)
                    .is_some_and(|bound| index < *bound)
                {
                    continue;
                }
                if quad.predicate == rdf_type {
                    if let Term::NamedNode(class) = &quad.object {
                        types
                            .entry(quad.subject.clone())
                            .or_default()
                            .push(class.as_str().to_string());
                    }
                } else if single_predicates.contains(&quad.predicate.as_str().to_string()) {
                    slots
                        .entry((quad.subject, quad.predicate))
                        .or_default()
                        .push((index, quad.object));
                }
            }
        }

        let mut overwrites = Vec::new();
        for ((subject, predicate), values) in slots {
            let holds_one = types.get(&subject).is_some_and(|classes| {
                classes.iter().any(|class| {
                    single
                        .get(class)
                        .is_some_and(|properties| properties.contains(predicate.as_str()))
                })
            });
            let distinct: HashSet<&Term> = values.iter().map(|(_, object)| object).collect();
            if !holds_one || distinct.len() < 2 {
                continue;
            }
            let latest = values.iter().map(|(index, _)| *index).max().unwrap_or(0);
            let mut kept: Vec<Term> = values
                .iter()
                .filter(|(index, _)| *index == latest)
                .map(|(_, object)| object.clone())
                .collect();
            kept.sort_by_key(|term| term.to_string());
            kept.dedup();
            let mut replaced: Vec<(NamedNode, Term)> = values
                .iter()
                .filter(|(index, object)| *index != latest && !kept.contains(object))
                .map(|(index, object)| (graphs[*index].clone(), object.clone()))
                .collect();
            replaced.sort_by_key(|(graph, term)| (graph.as_str().to_string(), term.to_string()));
            replaced.dedup();
            if replaced.is_empty() {
                continue;
            }
            overwrites.push(Overwrite {
                subject,
                predicate,
                winner: graphs[latest].clone(),
                kept,
                replaced,
            });
        }
        overwrites.sort_by_key(|o| (o.subject.to_string(), o.predicate.as_str().to_string()));
        overwrites
    }
}
