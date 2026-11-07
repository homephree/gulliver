//! The canonical form of a resolved graph: the text two workspaces must agree on to be called the same.
//!
//! Phase 13 (`dev_log/PHASE-13.md`) rests on one guarantee: building a workspace incrementally gives exactly
//! the state of building it from the files in library order. "Exactly" needs a definition that ignores what is
//! not meaningful, and keeps what is. This is it: every triple of the resolved graph, rendered as text, sorted,
//! each once; and **blank nodes relabelled by their structure**, because the parser gives them arbitrary labels
//! (a schema's SHACL shapes are blank nodes). Two blank nodes with the same outgoing structure get the same label,
//! so a graph and a re-parse of it print identically.

use super::*;
use oxigraph::model::Term as RdfTerm;
use std::collections::BTreeSet;

const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";

impl Workspace {
    /// Every schema and model id the library knows, with its kind, in a stable order.
    pub fn all_ids(&self) -> Vec<(Kind, String)> {
        let mut ids: Vec<(Kind, String)> = self
            .index
            .ids()
            .filter(|(kind, _, _)| *kind != Kind::Viewpoint)
            .map(|(kind, id, _)| (kind, id.to_string()))
            .collect();
        ids.sort_by(|a, b| (a.0.word(), &a.1).cmp(&(b.0.word(), &b.1)));
        ids
    }

    /// The canonical text of `id`'s resolved graph: a model's resolved view (its parts, what it imports, minus
    /// what it retracts), or a schema's parts together with those of everything it imports.
    pub fn canonical_dump(&mut self, kind: Kind, id: &str) -> Result<String, DiagnosticDocument> {
        let graphs = match kind {
            Kind::Model => {
                self.load_models_from(id, &[])?;
                self.resolved_graphs(id)?
            }
            Kind::Schema => {
                self.load_schemas_from(&[id.to_string()], "the canonical dump")?;
                self.schema_closure(id)
                    .iter()
                    .flat_map(|member| self.part_graphs(Kind::Schema, member))
                    .collect()
            }
            Kind::Viewpoint => return Err(single("a viewpoint is not a graph")),
        };
        let mut triples = Vec::new();
        for graph in &graphs {
            for quad in self
                .store
                .store
                .quads_for_pattern(None, None, None, Some(graph.into()))
                .filter_map(Result::ok)
            {
                triples.push((quad.subject, quad.predicate, quad.object));
            }
        }
        Ok(canonical_text(&triples))
    }
}

/// Sorted, de-duplicated N-Triples-like text, with blank nodes labelled by structure.
pub(crate) fn canonical_text(triples: &[(NamedOrBlankNode, NamedNode, RdfTerm)]) -> String {
    let mut outgoing: HashMap<String, Vec<(String, &RdfTerm)>> = HashMap::new();
    for (subject, predicate, object) in triples {
        if let NamedOrBlankNode::BlankNode(node) = subject {
            outgoing
                .entry(node.as_str().to_string())
                .or_default()
                .push((predicate.as_str().to_string(), object));
        }
    }
    let mut labels: HashMap<String, String> = HashMap::new();
    let lines: BTreeSet<String> = triples
        .iter()
        .map(|(subject, predicate, object)| {
            let s = match subject {
                NamedOrBlankNode::NamedNode(node) => format!("<{}>", node.as_str()),
                NamedOrBlankNode::BlankNode(node) => {
                    format!(
                        "_:{}",
                        label(node.as_str(), &outgoing, &mut labels, &mut Vec::new())
                    )
                }
            };
            let o = term(object, &outgoing, &mut labels);
            format!("{s} <{}> {o} .", predicate.as_str())
        })
        .collect();
    lines.into_iter().collect::<Vec<_>>().join("\n") + "\n"
}

fn term(
    term: &RdfTerm,
    outgoing: &HashMap<String, Vec<(String, &RdfTerm)>>,
    labels: &mut HashMap<String, String>,
) -> String {
    match term {
        RdfTerm::NamedNode(node) => format!("<{}>", node.as_str()),
        RdfTerm::BlankNode(node) => {
            format!(
                "_:{}",
                label(node.as_str(), outgoing, labels, &mut Vec::new())
            )
        }
        RdfTerm::Literal(literal) => {
            let mut out = format!("\"{}\"", escape(literal.value()));
            if let Some(language) = literal.language() {
                out.push('@');
                out.push_str(language);
            } else if literal.datatype().as_str() != XSD_STRING {
                out.push_str(&format!("^^<{}>", literal.datatype().as_str()));
            }
            out
        }
    }
}

/// A blank node's label is a hash of what it says: its outgoing triples, with any blank node it points at labelled the
/// same way. (A cycle among blank nodes does not occur in what Gulliver compiles; it would be labelled `cycle`.)
fn label(
    node: &str,
    outgoing: &HashMap<String, Vec<(String, &RdfTerm)>>,
    labels: &mut HashMap<String, String>,
    stack: &mut Vec<String>,
) -> String {
    if let Some(done) = labels.get(node) {
        return done.clone();
    }
    if stack.iter().any(|seen| seen == node) {
        return "cycle".to_string();
    }
    stack.push(node.to_string());
    let mut parts: Vec<String> = outgoing
        .get(node)
        .map(|edges| {
            edges
                .iter()
                .map(|(predicate, object)| {
                    let rendered = match object {
                        RdfTerm::BlankNode(child) => {
                            format!("_:{}", label(child.as_str(), outgoing, labels, stack))
                        }
                        other => term(other, outgoing, labels),
                    };
                    format!("{predicate} {rendered}")
                })
                .collect()
        })
        .unwrap_or_default();
    stack.pop();
    parts.sort();
    let result = format!("b{:016x}", fnv1a(&parts.join("\n")));
    labels.insert(node.to_string(), result.clone());
    result
}

/// FNV-1a, written out so the labels do not depend on any library's hash.
pub(crate) fn fnv1a(text: &str) -> u64 {
    fnv1a_bytes(text.as_bytes())
}

/// The same over bytes (a file's content).
pub(crate) fn fnv1a_bytes(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in bytes.iter().copied() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}
