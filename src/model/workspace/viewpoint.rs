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
}

impl Workspace {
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

        let vocab = GraphView::union(
            self.schemas
                .iter()
                .flat_map(|schema| schema.parts.iter().map(|part| part.graph.clone())),
        );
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

        let types = (!(merged.types.is_empty() && merged.packages.is_empty())).then_some(types);
        let relationships = merged.relationships.as_ref().map(|_| relationships);
        let summary = ViewpointSummary {
            id: id.to_string(),
            title: merged.title.clone(),
            classes: types.as_ref().map(HashSet::len),
            relationships: relationships.as_ref().map(HashSet::len),
        };
        Ok((
            view::ViewpointFilter {
                types,
                relationships,
                label_property: merged.label_property,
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
            let Ok((filter, _)) = self.viewpoint_filter(&id) else {
                continue;
            };
            let drawn = self.extract_view(
                GraphView::union(graphs.clone()),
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
        };
        for path in &paths {
            let source: Arc<ViewpointSource> = self.files.viewpoint(path)?;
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
