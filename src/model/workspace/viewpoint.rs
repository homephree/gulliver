//! Viewpoints (`*.viewpoint.yaml`): resolving one against the schemas it names
//! into the filter `view::extract` applies. A viewpoint is read from files and
//! never ingested; the only graphs involved are the schemas', to check that
//! what it names exists and to expand a class to its descendants or a package to
//! its classes.

use super::*;
use crate::model::viewpoint::ViewpointSource;
use serde::Serialize;

/// What `gulliver check <viewpoint>` reports: that it resolves, and to how much.
#[derive(Debug, Serialize)]
pub struct ViewpointSummary {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// How many classes it keeps (`None`: no class filter).
    pub classes: Option<usize>,
    /// How many relationship types it keeps (`None`: every one).
    pub relationships: Option<usize>,
    /// Whether it has a `select:` query, which narrows the elements of a model further.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub select: bool,
}

/// A viewpoint that applies to a model, and what it would draw of it.
#[derive(Debug, Serialize)]
pub struct ApplicableViewpoint {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub nodes: usize,
    pub edges: usize,
}

struct Merged {
    title: Option<String>,
    description: Option<String>,
    schemas: Vec<Entry>,
    types: Vec<String>,
    packages: Vec<String>,
    relationships: Option<Vec<String>>,
    label_property: Option<String>,
    /// The query, and the file that states it.
    select: Option<(String, PathBuf)>,
}

impl Workspace {
    /// The `select:` query of viewpoint `id` and the prefixes it is written with, checked. An error if it has
    /// none: this is what `query --viewpoint` runs.
    pub fn viewpoint_select(
        &mut self,
        id: &str,
    ) -> Result<(String, Vec<(String, String)>), DiagnosticDocument> {
        let (filter, _) = self.viewpoint_filter(id)?;
        filter.select.ok_or_else(|| {
            single(format!(
                "viewpoint {id:?} has no `select:` query to run; it selects by kind only"
            ))
        })
    }

    /// Runs the viewpoint's query, if it has one, over model `root`, and records the elements it kept.
    fn apply_viewpoint_select(
        &mut self,
        id: &str,
        root: &str,
        extra_schemas: &[String],
        own: bool,
        filter: &mut view::ViewpointFilter,
    ) -> Result<(), DiagnosticDocument> {
        let Some((sparql, prefixes)) = filter.select.clone() else {
            return Ok(());
        };
        let answer = self
            .query_id(
                Kind::Model,
                root,
                extra_schemas,
                &QueryRequest {
                    sparql,
                    own,
                    edges: false,
                    prefixes: Some(prefixes),
                },
            )
            .map_err(|mut doc| {
                for diagnostic in &mut doc.diagnostics {
                    diagnostic.message =
                        format!("viewpoint {id:?}, `select:`: {}", diagnostic.message);
                }
                doc
            })?;
        for warning in &answer.warnings {
            crate::diagnostic::warn(format!("viewpoint {id:?}, `select:`: {warning}"));
        }
        let QueryOutcome::Rows { variables, rows } = answer.outcome else {
            unreachable!("checked to be a SELECT when the viewpoint was read");
        };
        let column = variables.iter().position(|v| v == "e").unwrap_or(0);
        filter.only = Some(
            rows.iter()
                .filter_map(|row| match row.get(column) {
                    Some(Some(Cell::Iri(iri))) => Some(iri.clone()),
                    _ => None,
                })
                .collect(),
        );
        Ok(())
    }

    /// Viewpoint `id` as a filter for model `root`: what it keeps by kind, and what its query keeps.
    pub(super) fn viewpoint_filter_for_model(
        &mut self,
        id: &str,
        root: &str,
        extra_schemas: &[String],
        own: bool,
    ) -> Result<view::ViewpointFilter, DiagnosticDocument> {
        let (mut filter, _) = self.viewpoint_filter(id)?;
        self.apply_viewpoint_select(id, root, extra_schemas, own, &mut filter)?;
        Ok(filter)
    }

    /// Resolves viewpoint `id` into a filter, checking everything it names
    /// exists in the schemas it lists. Loads those schemas.
    pub fn viewpoint_filter(
        &mut self,
        id: &str,
    ) -> Result<(view::ViewpointFilter, ViewpointSummary), DiagnosticDocument> {
        self.require_known(Kind::Viewpoint, id, "the command line")?;
        let merged = self.merged_viewpoint(id)?;
        let schema_ids: Vec<String> = merged.schemas.iter().map(|e| e.id.clone()).collect();
        self.load_schemas_from(&schema_ids, &format!("viewpoint {id:?}"))?;

        let vocab = self.vocabulary_for(&schema_ids);
        let vocabulary = view::vocabulary(&self.store.store, &vocab);
        let resolve = |name: &str, what: &str| -> Result<String, DiagnosticDocument> {
            let (label, local) = match name.split_once(':') {
                Some((label, local)) => (label, local),
                None => (DEFAULT_LABEL, name),
            };
            let entry = merged
                .schemas
                .iter()
                .find(|entry| entry.label == label)
                .ok_or_else(|| {
                    single(format!(
                        "viewpoint {id:?}: {what} {name:?} uses the label {label:?}, which its \
                         `schemas:` does not declare{}",
                        if label == DEFAULT_LABEL {
                            " (a bare name needs a `default:@<schema>` entry)"
                        } else {
                            ""
                        }
                    ))
                })?;
            Ok(format!(
                "{}{local}",
                self.namespace_of(Kind::Schema, &entry.id)
            ))
        };

        let mut types: HashSet<String> = HashSet::new();
        for name in &merged.types {
            let iri = resolve(name, "class")?;
            if !vocabulary.classes.contains(&iri) {
                return Err(single(format!(
                    "viewpoint {id:?}: class {name:?} is not declared in its schemas"
                )));
            }
            types.extend(crate::model::checks::class_and_descendants(
                &self.store.store,
                &vocab,
                &iri,
            ));
        }
        for package in &merged.packages {
            let members: Vec<&String> = vocabulary
                .packages
                .iter()
                .filter(|(_, p)| *p == package)
                .map(|(class, _)| class)
                .collect();
            if members.is_empty() {
                return Err(single(format!(
                    "viewpoint {id:?}: no class in its schemas has the package {package:?}"
                )));
            }
            types.extend(members.into_iter().cloned());
        }
        let mut relationships: HashSet<String> = HashSet::new();
        for name in merged.relationships.iter().flatten() {
            let iri = resolve(name, "relationship type")?;
            if !vocabulary.relationships.contains(&iri) && !vocabulary.references.contains(&iri) {
                return Err(single(format!(
                    "viewpoint {id:?}: relationship type {name:?} is not declared in its schemas \
                     (nor is it an element-valued property)"
                )));
            }
            relationships.insert(iri);
        }

        // The query is written with the viewpoint's own labels, whatever a model calls the same schemas.
        let select = match &merged.select {
            None => None,
            Some((sparql, file)) => {
                let prefixes: Vec<(String, String)> = merged
                    .schemas
                    .iter()
                    .map(|entry| {
                        (
                            entry.label.clone(),
                            self.namespace_of(Kind::Schema, &entry.id),
                        )
                    })
                    .collect();
                let unknown = self
                    .check_select(sparql, &prefixes, &self.schema_graphs(&schema_ids))
                    .map_err(|mut doc| {
                        for diagnostic in &mut doc.diagnostics {
                            diagnostic.message = format!(
                                "viewpoint {id:?} ({}), `select:`: {}",
                                file.display(),
                                diagnostic.message
                            );
                        }
                        doc
                    })?;
                for name in unknown {
                    crate::diagnostic::warn(format!(
                        "viewpoint {id:?} ({}): `select:` names {name}, which occurs nowhere in its \
                         schemas, so nothing can match it",
                        file.display()
                    ));
                }
                Some((sparql.clone(), prefixes))
            }
        };

        let types = (!(merged.types.is_empty() && merged.packages.is_empty())).then_some(types);
        let relationships = merged.relationships.as_ref().map(|_| relationships);
        let summary = ViewpointSummary {
            id: id.to_string(),
            title: merged.title.clone(),
            classes: types.as_ref().map(HashSet::len),
            relationships: relationships.as_ref().map(HashSet::len),
            select: select.is_some(),
        };
        Ok((
            view::ViewpointFilter {
                types,
                relationships,
                label_property: merged.label_property,
                select,
                only: None,
            },
            summary,
        ))
    }

    /// The viewpoints on the library that apply to model `root` — every schema
    /// one is written against is one the model uses — with what each would draw
    /// of it. Sorted by id; ones that would draw nothing are still listed, with
    /// zeroes, so an empty view is no surprise.
    pub fn applicable_viewpoints(
        &mut self,
        root: &str,
        extra_schemas: &[String],
    ) -> Result<Vec<ApplicableViewpoint>, DiagnosticDocument> {
        self.load_models_from(root, extra_schemas)?;
        let used: HashSet<String> = self
            .schemas
            .iter()
            .map(|schema| schema.header.id.clone())
            .collect();
        let candidates: Vec<String> = self
            .index
            .ids()
            .filter(|(kind, _, _)| *kind == Kind::Viewpoint)
            .map(|(_, id, _)| id.to_string())
            .collect();
        let graphs = self.resolved_graphs(root)?;
        let mut out = Vec::new();
        for id in candidates {
            let Ok(merged) = self.merged_viewpoint(&id) else {
                continue;
            };
            if merged.schemas.is_empty() || !merged.schemas.iter().all(|e| used.contains(&e.id)) {
                continue;
            }
            let Ok(filter) = self.viewpoint_filter_for_model(&id, root, extra_schemas, false)
            else {
                continue;
            };
            let schema_ids = self.model_schema_roots(root, &[]);
            let drawn = self.extract_view(
                GraphView::union(graphs.clone()),
                &schema_ids,
                &view::Selection {
                    viewpoint: Some(filter),
                    ..view::Selection::default()
                },
            );
            out.push(ApplicableViewpoint {
                id,
                title: merged.title,
                description: merged.description,
                nodes: drawn.nodes.len(),
                edges: drawn.edges.len(),
            });
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }

    /// The viewpoints that apply to **schema** `root`: every schema they name is
    /// `root` or in its import closure. Counts are classes and the edges between
    /// them (`extends` and relationship types), as `view` of the schema draws.
    pub fn applicable_viewpoints_of_schema(
        &mut self,
        root: &str,
    ) -> Result<Vec<ApplicableViewpoint>, DiagnosticDocument> {
        self.load_schemas_from(&[root.to_string()], "the command line")?;
        let used: HashSet<String> = self.schema_closure(root).into_iter().collect();
        let candidates: Vec<String> = self
            .index
            .ids()
            .filter(|(kind, _, _)| *kind == Kind::Viewpoint)
            .map(|(_, id, _)| id.to_string())
            .collect();
        let mut out = Vec::new();
        for id in candidates {
            let Ok(merged) = self.merged_viewpoint(&id) else {
                continue;
            };
            if merged.schemas.is_empty() || !merged.schemas.iter().all(|e| used.contains(&e.id)) {
                continue;
            }
            let drawn =
                self.view_schema_id(root, false, view::RawSelection::default(), Some(&id))?;
            out.push(ApplicableViewpoint {
                id,
                title: merged.title,
                description: merged.description,
                nodes: drawn.nodes.len(),
                edges: drawn.edges.len(),
            });
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }

    /// `gulliver check <viewpoint>`.
    pub fn check_viewpoint_id(&mut self, id: &str) -> Result<ViewpointSummary, DiagnosticDocument> {
        self.viewpoint_filter(id).map(|(_, summary)| summary)
    }

    /// The union of every part of viewpoint `id`.
    fn merged_viewpoint(&mut self, id: &str) -> Result<Merged, DiagnosticDocument> {
        let paths = self.part_paths(Kind::Viewpoint, id);
        let mut schemas: Vec<(PathBuf, Entry)> = Vec::new();
        let mut merged = Merged {
            title: None,
            description: None,
            schemas: Vec::new(),
            types: Vec::new(),
            packages: Vec::new(),
            relationships: None,
            label_property: None,
            select: None,
        };
        for path in &paths {
            let source: Arc<ViewpointSource> = self.files.viewpoint(path)?;
            let stated = match (&source.select, &source.select_file) {
                (Some(_), Some(_)) => {
                    return Err(single(format!(
                        "viewpoint {id:?} ({}): give the query as `select:` or `select_file:`, not both",
                        path.display()
                    )));
                }
                (Some(text), None) => Some(text.clone()),
                (None, Some(file)) => {
                    let at = path.parent().unwrap_or(Path::new("")).join(file);
                    Some(std::fs::read_to_string(&at).map_err(|e| {
                        single(format!(
                            "viewpoint {id:?} ({}): could not read `select_file:` {}: {e}",
                            path.display(),
                            at.display()
                        ))
                    })?)
                }
                (None, None) => None,
            };
            if let Some(text) = stated {
                if let Some((_, first)) = &merged.select {
                    return Err(single(format!(
                        "viewpoint {id:?} has a `select:` in two of its parts ({} and {}): parts union, \
                         and two queries have no union; keep one",
                        first.display(),
                        path.display()
                    )));
                }
                merged.select = Some((text, path.clone()));
            }
            merged.title = merged.title.take().or_else(|| source.title.clone());
            merged.description = merged
                .description
                .take()
                .or_else(|| source.description.clone());
            merged.label_property = merged
                .label_property
                .take()
                .or_else(|| source.label_property.clone());
            for text in &source.schemas {
                let entry = parse_entry(text)
                    .map_err(|e| single(format!("viewpoint {id:?} ({}): {e}", path.display())))?;
                schemas.push((path.clone(), entry));
            }
            if let Some(listed) = &source.relationships {
                let into = merged.relationships.get_or_insert_with(Vec::new);
                for item in listed {
                    if !into.contains(item) {
                        into.push(item.clone());
                    }
                }
            }
            for (from, into) in [
                (&source.types, &mut merged.types),
                (&source.packages, &mut merged.packages),
            ] {
                for item in from {
                    if !into.contains(item) {
                        into.push(item.clone());
                    }
                }
            }
        }
        merged.schemas = merge_entries(Kind::Viewpoint, id, "schemas", schemas)?;
        Ok(merged)
    }
}
