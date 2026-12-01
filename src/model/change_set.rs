//! Resolves a model's `retract:` entries, the concrete mechanism behind "a
//! model is a change set with nothing retracted" (see `dev_log/PHASE-5.md`).
//! Retraction is applied **in library order** (`dev_log/Retraction.md`): a
//! part's retraction removes what the id's imports and its *earlier* parts
//! assert about an element; what the same part and later parts assert stands.
//! `retract:` names whole elements, `unset:` a property or one value of it,
//! `unlink:` one link, and `restore:` puts back what an earlier part took
//! from an import.
//! Kept out of `checks.rs`: this is view construction, run before
//! `check_model` sees anything, not a constraint the evaluator learns about.

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use crate::model::model_source::ModelSource;
use oxigraph::model::{NamedNode, NamedOrBlankNode, Term};
use oxigraph::store::Store;
use std::collections::{BTreeMap, HashMap};

/// How an id's files resolve what they write: the workspace's `Scope`, borrowed.
pub struct Names<'a> {
    pub namespace: &'a str,
    /// `label -> namespace` for imported models' objects.
    pub import_prefixes: &'a BTreeMap<String, String>,
    /// `label -> namespace` for vocabulary.
    pub prefixes: &'a BTreeMap<String, String>,
    /// The label a bare property name resolves under; empty when the model names no default schema.
    pub default: &'a str,
}

/// One thing a part takes away, as its file wrote it.
#[derive(Debug, Clone)]
pub enum RetractEntry {
    /// `retract:` — everything asserted of an element or relationship.
    Whole(String),
    /// `unset:` — every value of a property, or one.
    Unset {
        id: String,
        property: String,
        value: Option<String>,
    },
    /// `unlink:` — one link.
    Unlink {
        source: String,
        property: String,
        target: String,
    },
}

impl RetractEntry {
    /// Everything `source` takes away: `retract:`, then `unset:`, then `unlink:`.
    pub fn of(source: &ModelSource) -> Vec<RetractEntry> {
        let whole = source.retract.iter().cloned().map(RetractEntry::Whole);
        let unset = source.unset.iter().map(|entry| RetractEntry::Unset {
            id: entry.id.clone(),
            property: entry.property.clone(),
            value: entry.value.clone(),
        });
        let unlink = source.unlink.iter().map(|entry| RetractEntry::Unlink {
            source: entry.source.clone(),
            property: entry.property.clone(),
            target: entry.target.clone(),
        });
        whole.chain(unset).chain(unlink).collect()
    }

    /// The list the entry was written under.
    pub fn list(&self) -> &'static str {
        match self {
            RetractEntry::Whole(_) => "retract",
            RetractEntry::Unset { .. } => "unset",
            RetractEntry::Unlink { .. } => "unlink",
        }
    }

    /// The id of the element or relationship the entry is about, as written.
    fn id(&self) -> &str {
        match self {
            RetractEntry::Whole(id) | RetractEntry::Unset { id, .. } => id,
            RetractEntry::Unlink { source, .. } => source,
        }
    }
}

/// How an entry reads in a report: `x`, `x.tags`, `x.tags = "old"`, `x -serves-> base:y`.
impl std::fmt::Display for RetractEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            RetractEntry::Whole(id) => f.write_str(id),
            RetractEntry::Unset {
                id,
                property,
                value: None,
            } => write!(f, "{id}.{property}"),
            RetractEntry::Unset {
                id,
                property,
                value: Some(value),
            } => write!(f, "{id}.{property} = {value:?}"),
            RetractEntry::Unlink {
                source,
                property,
                target,
            } => write!(f, "{source} -{property}-> {target}"),
        }
    }
}

/// The subject an id in a `retract:`, `unset:`, `unlink:` or `restore:` entry names. An id is
/// either bare, resolved by string-concatenating the namespace (the same
/// "pure concatenation, never a search" rule `type:`/`source:`/`target:`
/// follow, see `CLAUDE.md`), or `label:id`, resolved against a labelled
/// `imports:` entry's own namespace. `list` is the list the entry is in, for
/// the message.
pub fn subject(names: &Names, list: &str, id: &str) -> Result<NamedNode, DiagnosticDocument> {
    let subject_iri = match id.split_once(':') {
        Some((label, local)) => {
            let Some(import_namespace) = names.import_prefixes.get(label) else {
                return Err(single(format!(
                    "{list} entry {id:?} references import label {label:?}, which this \
                     model's `imports:` does not declare"
                )));
            };
            format!("{import_namespace}{local}")
        }
        None => format!("{}{id}", names.namespace),
    };
    NamedNode::new(&subject_iri).map_err(|e| {
        single(format!(
            "{list} entry {id:?} resolves to an invalid IRI {subject_iri:?}: {e}"
        ))
    })
}

/// The predicate a `property:` names: bare under the default schema, or
/// `label:name` under the schema this model calls `label`. The rule `links:` follows.
fn property(
    names: &Names,
    entry: &RetractEntry,
    name: &str,
) -> Result<NamedNode, DiagnosticDocument> {
    let (label, local) = match name.split_once(':') {
        Some((label, local)) => (label, local),
        None => (names.default, name),
    };
    let Some(namespace) = names.prefixes.get(label) else {
        return Err(single(if name.contains(':') {
            format!(
                "{} entry {entry}: property {name:?} uses the schema label {label:?}, which \
                 this model's `schemas:` does not declare",
                entry.list()
            )
        } else {
            format!(
                "{} entry {entry}: property {name:?} is a bare name, but this model has no \
                 default schema to resolve it against; write `label:{name}`",
                entry.list()
            )
        }));
    };
    let iri = format!("{namespace}{local}");
    NamedNode::new(&iri).map_err(|e| {
        single(format!(
            "{} entry {entry}: property {name:?} resolves to an invalid IRI {iri:?}: {e}",
            entry.list()
        ))
    })
}

/// How much of a subject one statement covers.
#[derive(Debug, Clone)]
pub enum Extent {
    /// Every triple of the subject.
    Whole,
    /// Every value of one property.
    Property(NamedNode),
    /// One literal value of a property, compared as written.
    Value(NamedNode, String),
    /// One link: a property whose value is this element.
    Link(NamedNode, NamedNode),
}

impl Extent {
    pub fn matches(&self, predicate: &NamedNode, object: &Term) -> bool {
        match self {
            Extent::Whole => true,
            Extent::Property(p) => p == predicate,
            Extent::Value(p, value) => {
                p == predicate && matches!(object, Term::Literal(l) if l.value() == value)
            }
            Extent::Link(p, target) => {
                p == predicate && matches!(object, Term::NamedNode(n) if n == target)
            }
        }
    }

    /// The word a report uses for it.
    pub fn kind(&self) -> &'static str {
        match self {
            Extent::Whole => "element",
            Extent::Property(_) => "property",
            Extent::Value(..) => "value",
            Extent::Link(..) => "link",
        }
    }
}

/// The subject and extent one entry names.
pub fn resolve_entry(
    names: &Names,
    entry: &RetractEntry,
) -> Result<(NamedNode, Extent), DiagnosticDocument> {
    let node = subject(names, entry.list(), entry.id())?;
    let extent = match entry {
        RetractEntry::Whole(_) => Extent::Whole,
        RetractEntry::Unset {
            property: name,
            value,
            ..
        } => {
            let predicate = property(names, entry, name)?;
            match value {
                None => Extent::Property(predicate),
                Some(value) => Extent::Value(predicate, value.clone()),
            }
        }
        RetractEntry::Unlink {
            property: name,
            target,
            ..
        } => Extent::Link(
            property(names, entry, name)?,
            subject(names, entry.list(), target)?,
        ),
    };
    Ok((node, extent))
}

/// What one part takes away and puts back: where its graph sits in the id's
/// library order, and the entries it declares.
pub struct PartStatements {
    /// The index, in the ordered graphs, of this part's own graph.
    pub position: usize,
    pub retract: Vec<RetractEntry>,
    pub restore: Vec<String>,
}

struct Statement {
    position: usize,
    /// `None` for a restore, which covers the whole subject.
    retract: Option<Extent>,
}

/// Every statement of an id's parts, in the order they apply. Within a part:
/// restore, then retract, then the part's own assertions.
pub struct Retractions {
    by_subject: HashMap<NamedOrBlankNode, Vec<Statement>>,
    /// For each graph of the id's library order, whether it comes from an import.
    imported: Vec<bool>,
}

impl Retractions {
    /// Whether a triple asserted by `graphs[index]` is in the id's resolved
    /// graph. A retraction removes what graphs before its part assert; what
    /// its own part or a later one asserts stands. A restore brings back what
    /// the imports assert, and a later retraction may remove it again.
    pub fn survives(
        &self,
        index: usize,
        subject: &NamedOrBlankNode,
        predicate: &NamedNode,
        object: &Term,
    ) -> bool {
        let Some(statements) = self.by_subject.get(subject) else {
            return true;
        };
        let mut present = true;
        for statement in statements.iter().filter(|s| s.position > index) {
            match &statement.retract {
                Some(extent) => {
                    if extent.matches(predicate, object) {
                        present = false;
                    }
                }
                None => {
                    if self.imported[index] {
                        present = true;
                    }
                }
            }
        }
        present
    }
}

/// Resolves and checks every statement of an id's parts. `graphs` is the
/// id's library order (what it imports, then its own parts), `imported` says
/// which of them come from imports, and `parts` is in the same order.
///
/// A `retract:`, `unset:` or `unlink:` entry that matches nothing asserted before its part is
/// reported rather than silently accepted: almost always a typo, a change
/// set whose own `namespace` doesn't match the baseline it retracts from, or
/// a file retracting what only it declares. Retracting again what an earlier
/// part already retracted is not an error: two parts may say the same thing.
///
/// A `restore:` entry must name something the imports assert that an earlier
/// part of this id retracted, whole or in part. Like a repeated retraction, a
/// repeated restore is allowed.
pub fn fold(
    store: &Store,
    graphs: &[NamedNode],
    imported: Vec<bool>,
    names: &Names,
    parts: &[PartStatements],
) -> Result<Retractions, DiagnosticDocument> {
    let mut by_subject: HashMap<NamedOrBlankNode, Vec<Statement>> = HashMap::new();
    let mut ordered: Vec<&PartStatements> = parts.iter().collect();
    ordered.sort_by_key(|part| part.position);
    for part in ordered {
        for id in &part.restore {
            let named = subject(names, "restore", id)?;
            let node = NamedOrBlankNode::NamedNode(named.clone());
            let in_an_import = graphs.iter().zip(&imported).any(|(graph, imported)| {
                *imported
                    && store
                        .quads_for_pattern(Some(node.as_ref()), None, None, Some(graph.into()))
                        .next()
                        .is_some()
            });
            if !in_an_import {
                return Err(single(format!(
                    "restore entry {id:?} (resolved to {:?}) names nothing this model imports; \
                     to bring back an element of this model's own, declare it again",
                    named.as_str()
                )));
            }
            let retracted_before = by_subject.get(&node).is_some_and(|statements| {
                statements
                    .iter()
                    .any(|s| s.retract.is_some() && s.position < part.position)
            });
            if !retracted_before {
                return Err(single(format!(
                    "restore entry {id:?} (resolved to {:?}) undoes nothing: no earlier part of \
                     this model retracts it",
                    named.as_str()
                )));
            }
            by_subject.entry(node).or_default().push(Statement {
                position: part.position,
                retract: None,
            });
        }
        for entry in &part.retract {
            let (named, extent) = resolve_entry(names, entry)?;
            let node = NamedOrBlankNode::NamedNode(named.clone());
            let found = graphs.iter().take(part.position).any(|graph| {
                store
                    .quads_for_pattern(Some(node.as_ref()), None, None, Some(graph.into()))
                    .filter_map(Result::ok)
                    .any(|quad| extent.matches(&quad.predicate, &quad.object))
            });
            if !found {
                return Err(single(format!(
                    "{} entry {:?} (resolved to {:?}) matches nothing asserted before it, \
                     in what this model imports or in an earlier part",
                    entry.list(),
                    entry.to_string(),
                    named.as_str()
                )));
            }
            by_subject.entry(node).or_default().push(Statement {
                position: part.position,
                retract: Some(extent),
            });
        }
    }
    Ok(Retractions {
        by_subject,
        imported,
    })
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}
