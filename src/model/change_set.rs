//! Resolves a model's `retract:` entries, the concrete mechanism behind "a
//! model is a change set with nothing retracted" (see `dev_log/PHASE-5.md`).
//! Retraction is applied **in library order** (`dev_log/Retraction.md`): a
//! part's retraction removes what the id's imports and its *earlier* parts
//! assert about an element; what the same part and later parts assert stands.
//! Kept out of `checks.rs`: this is view construction, run before
//! `check_model` sees anything, not a constraint the evaluator learns about.

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use oxigraph::model::{NamedNode, NamedOrBlankNode};
use oxigraph::store::Store;
use std::collections::{BTreeMap, HashMap};

/// The subject one `retract:` entry names. An entry is either bare,
/// resolved by string-concatenating `namespace` (the same "pure
/// concatenation, never a search" rule `type:`/`source:`/`target:` follow,
/// see `CLAUDE.md`), or `label:id`, resolved against `import_prefixes` (a
/// labelled `imports:` entry's own namespace); see
/// `model_source::ModelSource::retract`.
pub fn retraction_subject(
    namespace: &str,
    import_prefixes: &BTreeMap<String, String>,
    id: &str,
) -> Result<NamedNode, DiagnosticDocument> {
    let subject_iri = match id.split_once(':') {
        Some((label, local)) => {
            let Some(import_namespace) = import_prefixes.get(label) else {
                return Err(single(format!(
                    "retract entry {id:?} references import label {label:?}, which this \
                     model's `imports:` does not declare"
                )));
            };
            format!("{import_namespace}{local}")
        }
        None => format!("{namespace}{id}"),
    };
    NamedNode::new(&subject_iri).map_err(|e| {
        single(format!(
            "retract entry {id:?} resolves to an invalid IRI {subject_iri:?}: {e}"
        ))
    })
}

/// One part's retractions: where its graph sits in the id's library order,
/// and the entries it declares.
pub struct PartRetractions {
    /// The index, in the ordered graphs, of this part's own graph.
    pub position: usize,
    pub entries: Vec<String>,
}

/// For each retracted subject, the index in `graphs` below which its triples
/// are removed: a triple of that subject in `graphs[j]` survives exactly
/// when `j` is at or after the bound, that is, when the part asserting it is
/// the last retracting part or a later one. `graphs` is the id's library
/// order (what it imports, then its own parts) and `parts` is in the same
/// order.
///
/// An entry that matches nothing asserted before its part is reported rather
/// than silently accepted: almost always a typo, a change set whose own
/// `namespace` doesn't match the baseline it retracts from, or a file
/// retracting what only it declares. Retracting again what an earlier part
/// already retracted is not an error: two parts may say the same thing.
pub fn retraction_bounds(
    store: &Store,
    graphs: &[NamedNode],
    namespace: &str,
    import_prefixes: &BTreeMap<String, String>,
    parts: &[PartRetractions],
) -> Result<HashMap<NamedOrBlankNode, usize>, DiagnosticDocument> {
    let mut bounds: HashMap<NamedOrBlankNode, usize> = HashMap::new();
    for part in parts {
        for id in &part.entries {
            let subject = retraction_subject(namespace, import_prefixes, id)?;
            let node = NamedOrBlankNode::NamedNode(subject.clone());
            let found = graphs.iter().take(part.position).any(|graph| {
                store
                    .quads_for_pattern(Some(node.as_ref()), None, None, Some(graph.into()))
                    .next()
                    .is_some()
            });
            if !found {
                return Err(single(format!(
                    "retract entry {id:?} (resolved to {:?}) matches nothing asserted before it, \
                     in what this model imports or in an earlier part",
                    subject.as_str()
                )));
            }
            bounds.insert(node, part.position);
        }
    }
    Ok(bounds)
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}
