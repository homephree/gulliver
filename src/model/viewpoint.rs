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
    /// Tests every kept element must pass (`dev_log/ViewpointSelection.md`, 3.2): on a property's value, on text
    /// some property holds, and on a relationship the element has or lacks. Every part's entries apply.
    #[serde(default, rename = "where", skip_serializing_if = "Vec::is_empty")]
    pub where_: Vec<WhereSource>,
    /// Also draw what is this many links away from what is selected, marked as setting and not as selected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub around: Option<usize>,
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

/// One entry of `where:`: exactly one of `property`, `says`, `has` and `lacks`, with the words that go with it.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WhereSource {
    /// A property (bare, or `label:name`), with exactly one of `is`, `is_not`, `one_of` and `present`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub property: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is: Option<Scalar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_not: Option<Scalar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub one_of: Option<Vec<Scalar>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub present: Option<bool>,
    /// Text that some property's value contains, case ignored…
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub says: Option<String>,
    /// …looking only in these properties, if given.
    #[serde(default, rename = "in", skip_serializing_if = "Option::is_none")]
    pub in_: Option<Vec<String>>,
    /// A relationship type (or an element-valued property) the element is an end of…
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has: Option<String>,
    /// …or is not an end of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lacks: Option<String>,
    /// Which end, for `has` and `lacks`: `source`, `target` or `either` (the default).
    #[serde(default, rename = "as", skip_serializing_if = "Option::is_none")]
    pub as_: Option<End>,
}

/// Which end of a relationship an element is at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum End {
    Source,
    Target,
    #[default]
    Either,
}

/// A value as YAML writes it: `live`, `3`, `true`. Compared as text.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Scalar {
    Bool(bool),
    Integer(i64),
    Number(f64),
    Text(String),
}

impl Scalar {
    pub fn text(&self) -> String {
        match self {
            Scalar::Bool(value) => value.to_string(),
            Scalar::Integer(value) => value.to_string(),
            Scalar::Number(value) => value.to_string(),
            Scalar::Text(value) => value.clone(),
        }
    }
}
