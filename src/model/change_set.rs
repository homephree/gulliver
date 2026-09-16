//! Resolves a model's `retract:` list into a literal-triple retraction
//! graph, once the model's import closure is already loaded — the
//! concrete mechanism behind "a model is a change set with nothing
//! retracted" (see `PHASE-5.md`). Kept out of `checks.rs`: this is
//! Stage-2 *view construction*, run once before `check_model` sees
//! anything, not a constraint the evaluator itself learns about (see
//! `checks::GraphView`'s own doc comment on retraction).

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use crate::model::checks::GraphView;
use oxigraph::model::{NamedNode, NamedOrBlankNode, Quad};
use oxigraph::store::Store;

/// Expands `retract_ids` — bare ids resolved by string-concatenating
/// `namespace`, the same "pure concatenation, never a search" rule
/// `type:`/`source:`/`target:` already follow (see `CLAUDE.md` and
/// `model_source::ModelSource::retract`) — into every triple currently
/// asserted with that subject across `data` (the model's own resolved
/// import closure, *before* this retraction is applied), and inserts them
/// into `retraction_graph` as a literal negative image: the same subject/
/// predicate/object being removed, not a bespoke marker (see
/// `checks::GraphView`'s doc comment for why).
///
/// An id that matches nothing in `data` is reported rather than silently
/// accepted — almost always a typo, or a change set whose own `namespace`
/// doesn't match the baseline it's trying to retract from.
pub fn resolve_retractions(
    store: &Store,
    data: &GraphView,
    retraction_graph: &NamedNode,
    namespace: &str,
    retract_ids: &[String],
) -> Result<(), DiagnosticDocument> {
    for id in retract_ids {
        let subject_iri = format!("{namespace}{id}");
        let subject = NamedNode::new(&subject_iri).map_err(|e| {
            single(format!(
                "retract entry {id:?} resolves to an invalid IRI {subject_iri:?}: {e}"
            ))
        })?;
        let subject_node = NamedOrBlankNode::NamedNode(subject);

        let mut found = false;
        for graph in data.graphs() {
            for quad in store
                .quads_for_pattern(Some(subject_node.as_ref()), None, None, Some(graph.into()))
                .filter_map(Result::ok)
            {
                found = true;
                store
                    .insert(&Quad::new(
                        quad.subject,
                        quad.predicate,
                        quad.object,
                        retraction_graph.clone(),
                    ))
                    .map_err(|e| single(e.to_string()))?;
            }
        }

        if !found {
            return Err(single(format!(
                "retract entry {id:?} (resolved to {subject_iri:?}) matches nothing in this \
                 model's import closure"
            )));
        }
    }
    Ok(())
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}
