//! `--explain`: what the library and the loaded ids actually resolved to
//! (`dev_log/PHASE-9.md`, "Collisions" and "Retraction"). Every part of an id
//! lives in a graph of its own, so every quad names the file that asserted
//! it — this module only reads that provenance back.
//!
//! Three reports: which files make up each id and which library entry
//! selected each; every name declared in more than one place and whether the
//! declarations agree; and, per `retract:` entry, what it matched and which
//! files asserted what it removed.

use super::*;
use crate::model::checks::RDF_TYPE;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Explanation {
    pub ids: Vec<ExplainedId>,
    pub collisions: Vec<Collision>,
    pub retractions: Vec<RetractionReport>,
    /// Single-valued slots where a later part replaced an earlier value (`PHASE-13.md`, "Merge").
    pub overwrites: Vec<OverwriteReport>,
    /// Schema properties whose earlier declaration a later part replaced.
    pub schema_overwrites: Vec<SchemaOverwriteReport>,
}

#[derive(Debug, Serialize)]
pub struct SchemaOverwriteReport {
    pub class: String,
    pub property: String,
    pub kept_from: String,
    pub replaced: Vec<ReplacedValue>,
}

#[derive(Debug, Serialize)]
pub struct OverwriteReport {
    pub model: String,
    pub element: String,
    pub property: String,
    /// The file (or imported view) whose value stands, and that value.
    pub kept_from: String,
    pub kept: Vec<String>,
    /// What it replaced, and where that came from.
    pub replaced: Vec<ReplacedValue>,
}

#[derive(Debug, Serialize)]
pub struct ReplacedValue {
    pub from: String,
    pub value: String,
}

#[derive(Debug, Serialize)]
pub struct ExplainedId {
    pub kind: &'static str,
    pub id: String,
    pub namespace: String,
    pub parts: Vec<ExplainedPart>,
}

#[derive(Debug, Serialize)]
pub struct ExplainedPart {
    pub file: String,
    /// The library entry that selected the file, as written.
    pub selected_by: String,
}

/// One name declared in more than one graph.
#[derive(Debug, Serialize)]
pub struct Collision {
    pub name: String,
    pub files: Vec<String>,
    /// `identical` (they union to what each says) or `conflict` (they say
    /// different things about the name — `check` reports any violation).
    pub outcome: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct RetractionReport {
    /// The model id the entry belongs to; empty for a schema's entry.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// The schema id the entry belongs to (`retract:` and `unset:` in a schema); empty for a model's.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub schema: String,
    /// The entry in short: `x`, `x.tags`, `x.tags = "old"`, `x -serves-> base:y`.
    pub entry: String,
    /// What the entry covers: in a model, `element` (`retract:`), `property` or `value`
    /// (`unset:`), `link` (`unlink:`), or `restore`; in a schema, `class` or `relationship`
    /// (`retract:`), or `property` (`unset:`).
    pub kind: &'static str,
    /// The file that names it.
    pub declared_in: Vec<String>,
    /// The element the entry is about.
    pub resolved_to: String,
    /// Each file that asserted something removed, and how many triples.
    pub removed: Vec<Removed>,
    /// For a `restore:` entry: each import that asserts what was put back, and how many triples.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub restored: Vec<Removed>,
    /// Set when some removed thing came from a part other than the one that
    /// declared the retraction.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Removed {
    pub file: String,
    pub triples: usize,
}

impl Workspace {
    /// `gulliver model <path> --explain`: loads `path`'s model (nothing is
    /// checked) and reports on everything loaded.
    pub fn explain_model_file(
        &mut self,
        path: &Path,
        extra_schemas: &[String],
    ) -> Result<Explanation, DiagnosticDocument> {
        let root = self.id_of(path, Kind::Model)?;
        self.explain_model_id(&root, extra_schemas)
    }

    /// The same, naming the model by id.
    pub fn explain_model_id(
        &mut self,
        root: &str,
        extra_schemas: &[String],
    ) -> Result<Explanation, DiagnosticDocument> {
        self.load_models_from(root, extra_schemas)?;
        let retractions = self.retraction_reports()?;
        let overwrites = self.overwrite_reports()?;
        let scope = self.model_schema_ids(root, extra_schemas);
        let schema_overwrites = self.schema_overwrite_reports(&scope);
        Ok(Explanation {
            ids: self.explained_ids(),
            collisions: self.collisions(),
            retractions,
            overwrites,
            schema_overwrites,
        })
    }

    fn explained_ids(&self) -> Vec<ExplainedId> {
        self.schemas
            .iter()
            .chain(&self.models)
            .map(|loaded| ExplainedId {
                kind: loaded.header.kind.word(),
                id: loaded.header.id.clone(),
                namespace: loaded.header.namespace.clone(),
                parts: loaded
                    .parts
                    .iter()
                    .map(|part| ExplainedPart {
                        file: part.path.display().to_string(),
                        selected_by: self.selected_by(&part.path),
                    })
                    .collect(),
            })
            .collect()
    }

    fn selected_by(&self, path: &Path) -> String {
        let key = crate::model::files::canonical(path);
        self.library
            .entries
            .iter()
            .find(|entry| {
                entry
                    .files
                    .iter()
                    .any(|file| crate::model::files::canonical(file) == key)
            })
            .map_or_else(|| "the command line".to_string(), |e| e.expression.clone())
    }

    /// Every subject with an `rdf:type` in more than one loaded graph —
    /// the same name declared twice, within an id's parts or across ids.
    fn collisions(&self) -> Vec<Collision> {
        let store = &self.store.store;
        let rdf_type = NamedNode::new_unchecked(RDF_TYPE);
        let mut declared: BTreeMap<String, Vec<(NamedNode, PathBuf)>> = BTreeMap::new();
        for loaded in self.schemas.iter().chain(&self.models) {
            for part in &loaded.parts {
                let mut seen = HashSet::new();
                for quad in store
                    .quads_for_pattern(
                        None,
                        Some(rdf_type.as_ref()),
                        None,
                        Some((&part.graph).into()),
                    )
                    .filter_map(Result::ok)
                {
                    if let NamedOrBlankNode::NamedNode(subject) = &quad.subject
                        && seen.insert(subject.clone())
                    {
                        declared
                            .entry(subject.as_str().to_string())
                            .or_default()
                            .push((part.graph.clone(), part.path.clone()));
                    }
                }
            }
        }
        declared
            .into_iter()
            .filter(|(_, graphs)| graphs.len() > 1)
            .map(|(name, graphs)| {
                let subject = NamedNode::new_unchecked(&name);
                let descriptions: Vec<BTreeSet<String>> = graphs
                    .iter()
                    .map(|(graph, _)| {
                        store
                            .quads_for_pattern(
                                Some(subject.as_ref().into()),
                                None,
                                None,
                                Some(graph.into()),
                            )
                            .filter_map(Result::ok)
                            .map(|q| format!("{} {}", q.predicate, q.object))
                            .collect()
                    })
                    .collect();
                let identical = descriptions.windows(2).all(|pair| pair[0] == pair[1]);
                Collision {
                    name,
                    files: graphs
                        .iter()
                        .map(|(_, p)| p.display().to_string())
                        .collect(),
                    outcome: if identical { "identical" } else { "conflict" },
                }
            })
            .collect()
    }

    fn schema_overwrite_reports(&self, schema_ids: &[String]) -> Vec<SchemaOverwriteReport> {
        let files = self.graph_names();
        let name = |graph: &NamedNode| {
            files
                .get(graph.as_str())
                .cloned()
                .unwrap_or_else(|| graph.as_str().to_string())
        };
        let short = |iri: &str| iri.rsplit(['#', '/']).next().unwrap_or(iri).to_string();
        self.schema_overwrites(schema_ids)
            .into_iter()
            .map(|overwrite| SchemaOverwriteReport {
                class: short(overwrite.class_shape.trim_end_matches("Shape")),
                property: short(&overwrite.property),
                kept_from: name(&overwrite.winner),
                replaced: overwrite
                    .replaced
                    .iter()
                    .map(|(graph, text)| ReplacedValue {
                        from: name(graph),
                        value: text.clone(),
                    })
                    .collect(),
            })
            .collect()
    }

    /// One report per single-valued slot whose earlier value a later part (or the importing id) replaced.
    fn overwrite_reports(&mut self) -> Result<Vec<OverwriteReport>, DiagnosticDocument> {
        let files = self.graph_files();
        let name = |graph: &NamedNode| {
            files
                .get(graph.as_str())
                .cloned()
                .unwrap_or_else(|| graph.as_str().to_string())
        };
        let value = |term: &Term| match term {
            Term::Literal(literal) => literal.value().to_string(),
            other => other.to_string(),
        };
        let mut reports = Vec::new();
        let ids: Vec<String> = self.models.iter().map(|m| m.header.id.clone()).collect();
        for id in ids {
            let header = self.loaded(Kind::Model, &id).header.clone();
            let schema_ids = self.model_schema_roots(&id, &[]);
            let shapes = self.shapes_for(&schema_ids)?;
            let mut graphs: Vec<NamedNode> = Vec::new();
            for entry in &header.imports {
                for graph in self.resolved_graphs(&entry.id)? {
                    if !graphs.contains(&graph) {
                        graphs.push(graph);
                    }
                }
            }
            for graph in self.part_graphs(Kind::Model, &id) {
                if !graphs.contains(&graph) {
                    graphs.push(graph);
                }
            }
            let retractions = self.fold_retractions(&header, &graphs)?;
            for overwrite in self.slot_overwrites(&shapes, &graphs, &retractions) {
                reports.push(OverwriteReport {
                    model: id.clone(),
                    element: overwrite
                        .subject
                        .to_string()
                        .trim_matches(['<', '>'])
                        .to_string(),
                    property: overwrite.predicate.as_str().to_string(),
                    kept_from: name(&overwrite.winner),
                    kept: overwrite.kept.iter().map(value).collect(),
                    replaced: overwrite
                        .replaced
                        .iter()
                        .map(|(graph, term)| ReplacedValue {
                            from: name(graph),
                            value: value(term),
                        })
                        .collect(),
                });
            }
        }
        Ok(reports)
    }

    /// One report per `retract:`, `unset:`, `unlink:` and `restore:` entry of every loaded model id, then one per
    /// `retract:` and `unset:` entry of every loaded schema id.
    pub(super) fn retraction_reports(
        &mut self,
    ) -> Result<Vec<RetractionReport>, DiagnosticDocument> {
        use crate::model::change_set::{self, Extent};
        /// One entry of one part, as written.
        enum Written {
            Retract(change_set::RetractEntry),
            Restore(String),
        }
        let mut reports = Vec::new();
        let ids: Vec<String> = self.models.iter().map(|m| m.header.id.clone()).collect();
        for id in ids {
            let header = self.loaded(Kind::Model, &id).header.clone();
            // The id's library order: what it imports, then its own parts.
            let mut graphs: Vec<NamedNode> = Vec::new();
            for entry in &header.imports {
                for graph in self.resolved_graphs(&entry.id)? {
                    if !graphs.contains(&graph) {
                        graphs.push(graph);
                    }
                }
            }
            let own = self.part_graphs(Kind::Model, &id);
            for graph in &own {
                if !graphs.contains(graph) {
                    graphs.push(graph.clone());
                }
            }
            let scope = self.scope(&header);
            let names = scope.names();
            let files = self.graph_files();
            let name = |graph: &NamedNode| {
                files
                    .get(graph.as_str())
                    .cloned()
                    .unwrap_or_else(|| graph.as_str().to_string())
            };
            // Every statement of every part, in the order it applies: restore before retract.
            let mut written: Vec<(PathBuf, usize, Written)> = Vec::new();
            for part in &self.loaded(Kind::Model, &id).parts {
                let file = self.files.cached_model(&part.path);
                let Some(ModelFile::Yaml(source)) = file.as_deref() else {
                    continue;
                };
                let Some(position) = graphs.iter().position(|graph| *graph == part.graph) else {
                    continue;
                };
                for entry in &source.restore {
                    written.push((part.path.clone(), position, Written::Restore(entry.clone())));
                }
                for entry in change_set::RetractEntry::of(source) {
                    written.push((part.path.clone(), position, Written::Retract(entry)));
                }
            }
            // Where each subject is restored, to say of a retraction that a later part undid it.
            let restores: Vec<(NamedNode, usize, &PathBuf)> = written
                .iter()
                .filter_map(|(path, position, entry)| match entry {
                    Written::Restore(entry) => change_set::subject(&names, "restore", entry)
                        .ok()
                        .map(|subject| (subject, *position, path)),
                    Written::Retract(_) => None,
                })
                .collect();
            for (path, position, entry) in &written {
                let declared_in = vec![path.display().to_string()];
                let (text, kind, resolved) = match entry {
                    Written::Retract(entry) => {
                        let resolved = change_set::resolve_entry(&names, entry);
                        let kind = match (&resolved, entry) {
                            (Ok((_, extent)), _) => extent.kind(),
                            (Err(_), change_set::RetractEntry::Whole(_)) => "element",
                            (Err(_), change_set::RetractEntry::Unset { value: None, .. }) => {
                                "property"
                            }
                            (Err(_), change_set::RetractEntry::Unset { .. }) => "value",
                            (Err(_), change_set::RetractEntry::Unlink { .. }) => "link",
                        };
                        (entry.to_string(), kind, resolved.map(|(s, e)| (s, Some(e))))
                    }
                    Written::Restore(entry) => (
                        entry.clone(),
                        "restore",
                        change_set::subject(&names, "restore", entry).map(|s| (s, None)),
                    ),
                };
                let (subject, extent) = match resolved {
                    Ok(found) => found,
                    Err(problem) => {
                        reports.push(RetractionReport {
                            model: id.clone(),
                            schema: String::new(),
                            entry: text,
                            kind,
                            declared_in,
                            resolved_to: "(does not resolve)".to_string(),
                            removed: Vec::new(),
                            restored: Vec::new(),
                            note: problem.diagnostics.first().map(|d| d.message.clone()),
                        });
                        continue;
                    }
                };
                // The subject's triples the entry covers, graph by graph.
                let covered = |graph: &NamedNode| {
                    self.store
                        .store
                        .quads_for_pattern(
                            Some(subject.as_ref().into()),
                            None,
                            None,
                            Some(graph.into()),
                        )
                        .filter_map(Result::ok)
                        .filter(|quad| {
                            extent
                                .as_ref()
                                .is_none_or(|e| e.matches(&quad.predicate, &quad.object))
                        })
                        .count()
                };
                let mut counts: BTreeMap<String, usize> = BTreeMap::new();
                let mut restated = false;
                for (index, graph) in graphs.iter().enumerate() {
                    let n = covered(graph);
                    if n == 0 {
                        continue;
                    }
                    match &extent {
                        // A retraction removes what stood before its part.
                        Some(_) if index >= *position => restated = true,
                        // A restore puts back what the imports assert.
                        None if own.contains(graph) => {}
                        _ => *counts.entry(name(graph)).or_default() += n,
                    }
                }
                let counts: Vec<Removed> = counts
                    .into_iter()
                    .map(|(file, triples)| Removed { file, triples })
                    .collect();
                let Some(extent) = extent else {
                    reports.push(RetractionReport {
                        model: id.clone(),
                        schema: String::new(),
                        entry: text,
                        kind,
                        declared_in,
                        resolved_to: subject.as_str().to_string(),
                        removed: Vec::new(),
                        restored: counts,
                        note: None,
                    });
                    continue;
                };
                let mut notes: Vec<String> = Vec::new();
                let elsewhere: Vec<&str> = counts
                    .iter()
                    .map(|removed| removed.file.as_str())
                    .filter(|file| !declared_in.iter().any(|d| d == file))
                    .collect();
                if !elsewhere.is_empty() {
                    notes.push(format!(
                        "removed content came from a part other than the one that declared the \
                         retraction: {}",
                        elsewhere.join(", ")
                    ));
                }
                if restated {
                    notes.push(
                        match extent {
                            Extent::Whole => {
                                "the same part or a later one declares it again, so it is \
                                 replaced, not removed"
                            }
                            _ => "the same part or a later one asserts it again",
                        }
                        .to_string(),
                    );
                }
                let restored_by: Vec<String> = restores
                    .iter()
                    .filter(|(restored, at, _)| *restored == subject && at > position)
                    .map(|(_, _, path)| path.display().to_string())
                    .collect();
                if !restored_by.is_empty() {
                    notes.push(format!(
                        "a later part restores what the imports say of it: {}",
                        restored_by.join(", ")
                    ));
                }
                reports.push(RetractionReport {
                    model: id.clone(),
                    schema: String::new(),
                    entry: text,
                    kind,
                    declared_in,
                    resolved_to: subject.as_str().to_string(),
                    removed: counts,
                    restored: Vec::new(),
                    note: (!notes.is_empty()).then(|| notes.join("; ")),
                });
            }
        }
        for loaded in &self.schemas {
            if let Some(resolved) = self.schema_resolved.get(&loaded.header.id) {
                reports.extend(resolved.reports.iter().cloned());
            }
        }
        Ok(reports)
    }
}
