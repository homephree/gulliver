//! A **viewpoint**: a saved, reusable selection for `gulliver view` — which
//! classes and relationship types a view of one kind shows. UAF defines a grid
//! of them (a viewpoint such as *Operational* crossed with an aspect such as
//! *Structure*); each cell is one `*.viewpoint.yaml` file here.
//!
//! A viewpoint file is not RDF and is never ingested. It names classes (and, as a
//! shorthand, whole `package`s of them) and relationship types from the schemas
//! it lists, with the same `default:@id` / `label:@id` entries a model uses, and
//! `gulliver view <model> --viewpoint <id>` keeps only what it selects. Like any
//! id, a viewpoint may be spread over several parts, which union.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ViewpointSource {
    pub id: String,
    /// A short human name — the UAF view's own, say ("Operational Structure").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// What the view is for — documentation for someone new to the framework.
    /// May run to several lines; nothing parses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The schemas whose classes the names below refer to: `default:@id`
    /// (bare names) and/or `label:@id`.
    #[serde(default)]
    pub schemas: Vec<String>,
    /// Classes to keep (bare, or `label:Name`). A class stands for itself and
    /// its descendants, as `--type` does.
    #[serde(default)]
    pub types: Vec<String>,
    /// Packages to keep: every class whose `package` is exactly one of these
    /// (not its descendants — a package says where a class is defined).
    #[serde(default)]
    pub packages: Vec<String>,
    /// Relationship types to keep (bare, or `label:Name`). Omitted, every
    /// relationship between kept elements is drawn; `[]` draws none (a structure
    /// view of the elements alone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relationships: Option<Vec<String>>,
    /// A SPARQL SELECT that narrows the elements kept to those it binds to `?e` (the first variable, if there
    /// is no `?e`), as `view --select` does. Its prefixes are this viewpoint's own `schemas:` labels, not the
    /// model's, so it runs over every model built on those schemas (`dev_log/ViewpointSelection.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub select: Option<String>,
    /// The same, kept in a file: a path relative to this one. One of the two, not both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub select_file: Option<String>,
    /// A property whose value labels each node (as `--label-property`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_property: Option<String>,
}
