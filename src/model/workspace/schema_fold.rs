//! One resolved graph per schema id (`dev_log/Retraction.md`, steps R4 and R5).
//!
//! A schema id is folded as a model id is: the resolved graphs of what it imports, then its own parts in library
//! order. Two things change what the fold keeps:
//!
//! - **Slot overwrite** (`shapes.rs`): a later declaration of a property of a class replaces an earlier one.
//! - **Retraction**: a part's `retract:` takes a class or relationship type away (its declaration and its shape),
//!   and its `unset:` takes one property of one. Each removes what the imports and the earlier parts declare;
//!   what the same part or a later one declares stands. An entry that matches nothing declared before it is an
//!   error.
//!
//! The fold is materialised twice: `resolved` (the id with everything it imports, what checking a model against
//! it and drawing it read) and `own` (what the id's own parts leave standing, what `check_schema` reports on).
//! Scope is the model rule: a retraction changes the id that declares it and whoever imports that id, never the
//! id it took from.

use super::explain::{Removed, RetractionReport};
use super::shapes::SchemaOverwrite;
use super::*;
use crate::model::checks::{RDF_TYPE, nn};

const SH_TARGET_CLASS: &str = "http://www.w3.org/ns/shacl#targetClass";
const SH_PROPERTY: &str = "http://www.w3.org/ns/shacl#property";
const SH_PATH: &str = "http://www.w3.org/ns/shacl#path";

pub(super) type Triple = (NamedOrBlankNode, NamedNode, Term);

/// A schema id after the fold.
pub(super) struct ResolvedSchema {
    /// The id and everything it imports.
    pub graph: NamedNode,
    /// What the id's own parts leave standing.
    pub own: NamedNode,
    /// Property declarations a later part of this id replaced.
    pub overwrites: Vec<SchemaOverwrite>,
    /// Every class or relationship type retracted here or in what this id imports, with the file that retracts it.
    pub retracted: BTreeMap<String, String>,
    /// Those this id's own parts retract.
    pub own_retracted: BTreeMap<String, String>,
    /// One row per `retract:` and `unset:` entry of this id's parts.
    pub reports: Vec<RetractionReport>,
}

/// What the parts of one schema id take away, before anything is copied.
#[derive(Default)]
struct SchemaFold {
    /// `(index into the id's graphs, triple)` for every triple a retraction removes.
    removed: HashSet<(usize, Triple)>,
    retracted: BTreeMap<String, String>,
    reports: Vec<RetractionReport>,
}

impl Workspace {
    /// Folds every loaded schema id not yet folded.
    pub(super) fn resolve_loaded_schemas(&mut self) -> Result<(), DiagnosticDocument> {
        let ids: Vec<String> = self.schemas.iter().map(|l| l.header.id.clone()).collect();
        for id in ids {
            let mut visiting = HashSet::new();
            self.resolve_schema(&id, &mut visiting)?;
        }
        Ok(())
    }

    /// The resolved graph of schema `id`; inside an import cycle, a member's own parts (as for models).
    fn resolve_schema(
        &mut self,
        id: &str,
        visiting: &mut HashSet<String>,
    ) -> Result<Vec<NamedNode>, DiagnosticDocument> {
        if let Some(done) = self.schema_resolved.get(id) {
            return Ok(vec![done.graph.clone()]);
        }
        if !visiting.insert(id.to_string()) {
            return Ok(self.part_graphs(Kind::Schema, id));
        }
        let header = self.loaded(Kind::Schema, id).header.clone();
        // Library order, earliest first: what the id imports, then its own parts.
        let mut graphs: Vec<NamedNode> = Vec::new();
        let mut retracted = BTreeMap::new();
        for entry in &header.imports {
            if !self.is_loaded(Kind::Schema, &entry.id) {
                continue;
            }
            for graph in self.resolve_schema(&entry.id, visiting)? {
                if !graphs.contains(&graph) {
                    graphs.push(graph);
                }
            }
            if let Some(done) = self.schema_resolved.get(&entry.id) {
                retracted.extend(done.retracted.clone());
            }
        }
        let own = self.part_graphs(Kind::Schema, id);
        for graph in &own {
            if !graphs.contains(graph) {
                graphs.push(graph.clone());
            }
        }
        visiting.remove(id);

        let fold = self.fold_schema(&header, &graphs)?;
        retracted.extend(fold.retracted.clone());
        let (overwrites, dropped) = self.schema_slots(&graphs, &fold.removed);
        let graph = schema_graph_iri(id, "resolved")?;
        let own_graph = schema_graph_iri(id, "own")?;
        for (index, source) in graphs.iter().enumerate() {
            let is_own = own.contains(source);
            for quad in self
                .store
                .store
                .quads_for_pattern(None, None, None, Some(source.into()))
                .filter_map(Result::ok)
                .collect::<Vec<_>>()
            {
                let key = (quad.subject, quad.predicate, quad.object);
                if dropped.contains(&key)
                    || (!fold.removed.is_empty() && fold.removed.contains(&(index, key.clone())))
                {
                    continue;
                }
                let mut into = vec![graph.clone()];
                if is_own {
                    into.push(own_graph.clone());
                }
                for target in into {
                    self.store
                        .store
                        .insert(&Quad::new(
                            key.0.clone(),
                            key.1.clone(),
                            key.2.clone(),
                            target,
                        ))
                        .map_err(|e| single(e.to_string()))?;
                }
            }
        }
        self.schema_resolved.insert(
            id.to_string(),
            ResolvedSchema {
                graph: graph.clone(),
                own: own_graph,
                overwrites,
                retracted,
                own_retracted: fold.retracted,
                reports: fold.reports,
            },
        );
        Ok(vec![graph])
    }

    /// Each part's `retract:` and `unset:`, matched against the graphs before it (`graphs` is the id's library
    /// order). Every problem is reported, not only the first.
    fn fold_schema(
        &self,
        header: &Header,
        graphs: &[NamedNode],
    ) -> Result<SchemaFold, DiagnosticDocument> {
        let scope = self.scope(header);
        let mut fold = SchemaFold::default();
        let mut problems = DiagnosticDocument::default();
        let names = self.graph_names();
        for part in &self.loaded(Kind::Schema, &header.id).parts {
            let file = self.files.cached_schema(&part.path);
            let Some(SchemaFile::Yaml(source)) = file.as_deref() else {
                continue;
            };
            if source.retract.is_empty() && source.unset.is_empty() {
                continue;
            }
            let Some(position) = graphs.iter().position(|graph| *graph == part.graph) else {
                continue;
            };
            let path = part.path.display().to_string();
            let report =
                |entry: String, kind: &'static str, resolved: &NamedNode| RetractionReport {
                    model: String::new(),
                    schema: header.id.clone(),
                    entry,
                    kind,
                    declared_in: vec![path.clone()],
                    resolved_to: resolved.as_str().to_string(),
                    removed: Vec::new(),
                    restored: Vec::new(),
                    note: None,
                };

            for name in &source.retract {
                let class = match type_iri(&scope, name) {
                    Ok(class) => class,
                    Err(problem) => {
                        problems.push(Diagnostic::new(format!(
                            "schema {:?} ({path}): retract entry {name:?} {problem}",
                            header.id
                        )));
                        continue;
                    }
                };
                let mut removed: Vec<(usize, Triple)> = Vec::new();
                for (index, graph) in graphs.iter().enumerate().take(position) {
                    for subject in self.declaration_subjects(graph, &class) {
                        let mut triples = HashSet::new();
                        self.collect_subtree(graph, &subject, &mut triples);
                        removed.extend(triples.into_iter().map(|t| (index, t)));
                    }
                }
                if removed.is_empty() {
                    problems.push(Diagnostic::new(format!(
                        "schema {:?} ({path}): retract entry {name:?} matches nothing declared before it, in \
                         what this schema imports or in an earlier part{}",
                        header.id,
                        self.hint(&scope, header, graphs, position, name)
                    )));
                    continue;
                }
                let relationship = removed.iter().any(|(_, (s, p, o))| {
                    matches!(s, NamedOrBlankNode::NamedNode(n) if *n == class)
                        && p.as_str() == RDF_TYPE
                        && matches!(o, Term::NamedNode(t) if t.as_str() == checks::GUL_RELATIONSHIP_TYPE)
                });
                let mut row = report(
                    name.clone(),
                    if relationship {
                        "relationship"
                    } else {
                        "class"
                    },
                    &class,
                );
                row.removed = self.counts(&removed, graphs, &names);
                if graphs[position..]
                    .iter()
                    .any(|graph| self.declares(graph, &class))
                {
                    row.note = Some(
                        "the same part or a later one declares it again, so it is replaced, not removed"
                            .to_string(),
                    );
                } else {
                    fold.retracted
                        .insert(class.as_str().to_string(), path.clone());
                }
                fold.reports.push(row);
                fold.removed.extend(removed);
            }

            for entry in &source.unset {
                let text = format!("{}.{}", entry.class, entry.property);
                let resolved = type_iri(&scope, &entry.class).and_then(|class| {
                    property_iri(&scope, &class, &entry.property).map(|property| (class, property))
                });
                let (class, property) = match resolved {
                    Ok(found) => found,
                    Err(problem) => {
                        problems.push(Diagnostic::new(format!(
                            "schema {:?} ({path}): unset entry {text:?} {problem}",
                            header.id
                        )));
                        continue;
                    }
                };
                let mut removed: Vec<(usize, Triple)> = Vec::new();
                for (index, graph) in graphs.iter().enumerate().take(position) {
                    for (shape, node) in self.property_declarations(graph, &class, &property) {
                        let mut triples = HashSet::new();
                        self.collect_subtree(graph, &node, &mut triples);
                        triples.insert((
                            shape,
                            nn(SH_PROPERTY),
                            match node {
                                NamedOrBlankNode::BlankNode(b) => Term::BlankNode(b),
                                NamedOrBlankNode::NamedNode(n) => Term::NamedNode(n),
                            },
                        ));
                        removed.extend(triples.into_iter().map(|t| (index, t)));
                    }
                }
                if removed.is_empty() {
                    problems.push(Diagnostic::new(format!(
                        "schema {:?} ({path}): unset entry {text:?} matches nothing declared before it: no \
                         earlier part, and nothing this schema imports, declares property {} on {}",
                        header.id,
                        property.as_str(),
                        class.as_str()
                    )));
                    continue;
                }
                let mut row = report(text, "property", &class);
                row.removed = self.counts(&removed, graphs, &names);
                if graphs[position..].iter().any(|graph| {
                    !self
                        .property_declarations(graph, &class, &property)
                        .is_empty()
                }) {
                    row.note = Some("the same part or a later one declares it again".to_string());
                }
                fold.reports.push(row);
                fold.removed.extend(removed);
            }
        }
        if problems.is_empty() {
            Ok(fold)
        } else {
            Err(problems)
        }
    }

    /// The subjects that declare `class` in `graph`: the class itself and every shape that targets it.
    fn declaration_subjects(&self, graph: &NamedNode, class: &NamedNode) -> Vec<NamedOrBlankNode> {
        let store = &self.store.store;
        let mut subjects = Vec::new();
        if store
            .quads_for_pattern(Some(class.as_ref().into()), None, None, Some(graph.into()))
            .next()
            .is_some()
        {
            subjects.push(NamedOrBlankNode::NamedNode(class.clone()));
        }
        let target = nn(SH_TARGET_CLASS);
        for quad in store
            .quads_for_pattern(
                None,
                Some(target.as_ref()),
                Some(class.as_ref().into()),
                Some(graph.into()),
            )
            .filter_map(Result::ok)
        {
            subjects.push(quad.subject);
        }
        subjects
    }

    /// Whether `graph` declares `class` (gives it a type).
    fn declares(&self, graph: &NamedNode, class: &NamedNode) -> bool {
        let rdf_type = nn(RDF_TYPE);
        self.store
            .store
            .quads_for_pattern(
                Some(class.as_ref().into()),
                Some(rdf_type.as_ref()),
                None,
                Some(graph.into()),
            )
            .next()
            .is_some()
    }

    /// `(shape, property shape)` for every declaration of `property` on a shape targeting `class` in `graph`.
    fn property_declarations(
        &self,
        graph: &NamedNode,
        class: &NamedNode,
        property: &NamedNode,
    ) -> Vec<(NamedOrBlankNode, NamedOrBlankNode)> {
        let store = &self.store.store;
        let (has_property, path) = (nn(SH_PROPERTY), nn(SH_PATH));
        let mut found = Vec::new();
        for shape in self.declaration_subjects(graph, class) {
            for quad in store
                .quads_for_pattern(
                    Some(shape.as_ref()),
                    Some(has_property.as_ref()),
                    None,
                    Some(graph.into()),
                )
                .filter_map(Result::ok)
            {
                let node = match quad.object {
                    Term::BlankNode(b) => NamedOrBlankNode::BlankNode(b),
                    Term::NamedNode(n) => NamedOrBlankNode::NamedNode(n),
                    _ => continue,
                };
                if store
                    .quads_for_pattern(
                        Some(node.as_ref()),
                        Some(path.as_ref()),
                        Some(property.as_ref().into()),
                        Some(graph.into()),
                    )
                    .next()
                    .is_some()
                {
                    found.push((shape.clone(), node));
                }
            }
        }
        found
    }

    /// Why a `retract:` entry may have matched nothing: a bare name that one of the imports declares, or an enum.
    fn hint(
        &self,
        scope: &Scope,
        header: &Header,
        graphs: &[NamedNode],
        position: usize,
        name: &str,
    ) -> String {
        if !name.contains(':') {
            for entry in &header.imports {
                let Some(namespace) = scope.prefixes.get(&entry.label) else {
                    continue;
                };
                let candidate = nn(&format!("{namespace}{name}"));
                if graphs[..position]
                    .iter()
                    .any(|graph| self.declares(graph, &candidate))
                {
                    return format!(
                        " (a bare name is one of this schema's own; for the one @{} declares, write {}:{name})",
                        entry.id, entry.label
                    );
                }
            }
        }
        let local = name.rsplit(':').next().unwrap_or(name);
        let ids = std::iter::once(header.id.clone()).chain(self.schema_closure(&header.id));
        for id in ids {
            for part in &self.loaded(Kind::Schema, &id).parts {
                if let Some(SchemaFile::Yaml(source)) =
                    self.files.cached_schema(&part.path).as_deref()
                    && source.enums.iter().any(|e| e.name == local)
                {
                    return format!(
                        " ({local} is an enum, which has no declaration of its own to retract: its values are \
                         compiled into each property that uses it; unset those properties instead)"
                    );
                }
            }
        }
        String::new()
    }

    /// How many removed triples each file declared. A triple from an import's resolved graph is counted against the
    /// part that declared it.
    fn counts(
        &self,
        removed: &[(usize, Triple)],
        graphs: &[NamedNode],
        names: &HashMap<String, String>,
    ) -> Vec<Removed> {
        let parts: Vec<NamedNode> = self
            .schemas
            .iter()
            .flat_map(|loaded| loaded.parts.iter().map(|part| part.graph.clone()))
            .collect();
        let mut by_file: BTreeMap<String, usize> = BTreeMap::new();
        for (index, (s, p, o)) in removed {
            let mut graph = &graphs[*index];
            if !parts.contains(graph)
                && let Some(part) = parts.iter().find(|part| {
                    self.store
                        .store
                        .contains(&Quad::new(s.clone(), p.clone(), o.clone(), (*part).clone()))
                        .unwrap_or(false)
                })
            {
                graph = part;
            }
            let name = names
                .get(graph.as_str())
                .cloned()
                .unwrap_or_else(|| graph.as_str().to_string());
            *by_file.entry(name).or_default() += 1;
        }
        by_file
            .into_iter()
            .map(|(file, triples)| Removed { file, triples })
            .collect()
    }

    /// Graph IRI -> a readable name: a part's file, or `@id` for a schema's resolved graph.
    pub(super) fn graph_names(&self) -> HashMap<String, String> {
        let mut names = self.graph_files();
        for (id, resolved) in &self.schema_resolved {
            names.insert(resolved.graph.as_str().to_string(), format!("@{id}"));
        }
        names
    }
}

/// `retract:`/`unset:` name -> IRI: bare for this schema's own namespace, `label:Name` through `imports:`.
fn type_iri(scope: &Scope, name: &str) -> Result<NamedNode, String> {
    let (namespace, local) = match name.split_once(':') {
        Some((label, local)) => match scope.prefixes.get(label) {
            Some(namespace) => (namespace.as_str(), local),
            None => {
                return Err(format!(
                    "uses the label {label:?}, which this schema does not import"
                ));
            }
        },
        None => (scope.namespace.as_str(), name),
    };
    if !turtle::is_valid_local_name(local) {
        return Err("is not a valid name".to_string());
    }
    NamedNode::new(format!("{namespace}{local}")).map_err(|e| e.to_string())
}

/// A property name -> its path: bare for one declared in `class`'s own schema, `label:name` otherwise.
fn property_iri(scope: &Scope, class: &NamedNode, name: &str) -> Result<NamedNode, String> {
    if name.contains(':') {
        return type_iri(scope, name);
    }
    if !turtle::is_valid_local_name(name) {
        return Err("names a property that is not a valid name".to_string());
    }
    let iri = class.as_str();
    let namespace = &iri[..iri.rfind(['#', '/']).map_or(0, |at| at + 1)];
    NamedNode::new(format!("{namespace}{name}")).map_err(|e| e.to_string())
}

fn schema_graph_iri(id: &str, what: &str) -> Result<NamedNode, DiagnosticDocument> {
    graph_iri(format!("gulliver:schema/{id}/{what}"), id).map_err(to_doc)
}
