//! `gulliver query`: a SPARQL SELECT or ASK over one id's resolved view.
//!
//! The dataset is exactly what `view` and `check` read — the target's own parts
//! plus everything it imports with retractions applied (or only its own parts
//! with `own`), together with the schemas it uses — so what a query sees is what
//! the target *is*, not the store's housekeeping (other ids, derived graphs). A
//! query is read-only by construction (only SELECT and ASK are accepted) and
//! cannot reach the network (`SERVICE` needs the HTTP client the build leaves out).
//!
//! Prefixes come from the same scope the target's own files write: each `schemas:`
//! label is a prefix for that schema's namespace, each `imports:` label for that
//! model's, and the empty prefix `:` is the target's own namespace. Nothing
//! about a particular schema is built in; `gul:`, `rdf:`, `rdfs:`, `xsd:` and
//! `sh:` are the only fixed ones.
//!
//! The default graph is a merged, de-duplicated copy of that view (built for the
//! query and dropped after), so parts that assert the same triple do not
//! double-count; the part graphs themselves are available as named graphs
//! (`GRAPH ?g { … }`), which is how to ask which file a triple came from.
//!
//! `edges` adds a derived graph of direct triples, one per relationship —
//! `?source <RelationshipType> ?target` — so a relationship can be followed with
//! an ordinary property path, in the same merged graph.

use super::*;
use oxigraph::model::GraphName;
use oxigraph::sparql::{QueryResults, SparqlEvaluator};
use serde::Serialize;

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const GUL_NS: &str = "https://gulliver.dev/ns#";
const GUL_SOURCE: &str = "https://gulliver.dev/ns#source";
const GUL_TARGET: &str = "https://gulliver.dev/ns#target";
const GUL_RELATIONSHIP_TYPE: &str = "https://gulliver.dev/ns#RelationshipType";
const VIEW_GRAPH: &str = "gulliver:query/view";

/// The built-in prefixes; a target's own labels override them.
const BUILTIN_PREFIXES: &[(&str, &str)] = &[
    ("gul", GUL_NS),
    ("rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
    ("rdfs", "http://www.w3.org/2000/01/rdf-schema#"),
    ("xsd", "http://www.w3.org/2001/XMLSchema#"),
    ("sh", "http://www.w3.org/ns/shacl#"),
];

/// What to run and where.
pub struct QueryRequest {
    pub sparql: String,
    /// Only the target's own parts, none of what it imports.
    pub own: bool,
    /// Add the derived relationship-edge graph (see the module docs).
    pub edges: bool,
}

/// One value in a result row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    Iri(String),
    Blank(String),
    Literal(String),
}

impl Cell {
    /// The plain text, IRIs in full.
    pub fn text(&self) -> String {
        match self {
            Cell::Iri(iri) => iri.clone(),
            Cell::Blank(id) => format!("_:{id}"),
            Cell::Literal(value) => value.clone(),
        }
    }
}

/// What a query returned.
#[derive(Debug)]
pub enum QueryOutcome {
    /// A SELECT: the variables, and a row per solution (`None`: unbound).
    Rows {
        variables: Vec<String>,
        rows: Vec<Vec<Option<Cell>>>,
    },
    /// An ASK.
    Boolean(bool),
}

/// An answer, with the prefixes that were in force (for compact display).
pub struct QueryAnswer {
    pub outcome: QueryOutcome,
    /// `prefix -> namespace`, the empty prefix being the target's own.
    pub prefixes: BTreeMap<String, String>,
}

impl Workspace {
    /// Runs `request` over `id` (a model or a schema).
    pub fn query_id(
        &mut self,
        kind: Kind,
        id: &str,
        extra_schemas: &[String],
        request: &QueryRequest,
    ) -> Result<QueryAnswer, DiagnosticDocument> {
        let id = id.to_string();
        let (data, scope) = match kind {
            Kind::Model => {
                self.load_models_from(&id, extra_schemas)?;
                let header = self.loaded(Kind::Model, &id).header.clone();
                let scope = self.scope(&header);
                let data = if request.own {
                    self.part_graphs(Kind::Model, &id)
                } else {
                    self.resolved_graphs(&id)?
                };
                (data, scope)
            }
            Kind::Schema => {
                self.load_schemas_from(std::slice::from_ref(&id), "the command line")?;
                let header = self.loaded(Kind::Schema, &id).header.clone();
                let scope = self.scope(&header);
                let data = if request.own {
                    self.part_graphs(Kind::Schema, &id)
                } else {
                    self.schema_closure(&id)
                        .iter()
                        .flat_map(|closure_id| self.part_graphs(Kind::Schema, closure_id))
                        .collect()
                };
                (data, scope)
            }
            Kind::Viewpoint => {
                return Err(single(
                    "a viewpoint has nothing to query — query a model or a schema",
                ));
            }
        };

        let mut prefixes: BTreeMap<String, String> = BUILTIN_PREFIXES
            .iter()
            .map(|(name, iri)| (name.to_string(), iri.to_string()))
            .collect();
        prefixes.extend(scope.prefixes.clone());
        prefixes.extend(scope.import_prefixes.clone());
        prefixes.insert(String::new(), scope.namespace.clone());
        if kind == Kind::Schema {
            // A schema is its own default schema: bare names are its own classes.
            prefixes.insert(DEFAULT_LABEL.to_string(), scope.namespace.clone());
        }

        // Everything a model's schemas declare is in the dataset as well, so
        // `a/rdfs:subClassOf*` and relationship-type lookups work.
        let vocabulary: Vec<NamedNode> = if kind == Kind::Model {
            self.schemas
                .iter()
                .flat_map(|schema| schema.parts.iter().map(|part| part.graph.clone()))
                .collect()
        } else {
            Vec::new()
        };
        let mut graphs: Vec<NamedNode> = data.clone();
        for graph in vocabulary.iter() {
            if !graphs.contains(graph) {
                graphs.push(graph.clone());
            }
        }

        let store = Arc::clone(&self.store.store);
        // The default graph is a merged, de-duplicated copy of the view: two parts
        // of one id may assert the same triple, and a union of their graphs would
        // answer it twice (and miscount). The part graphs stay available by name,
        // so `GRAPH ?g { … }` still says which part asserted something.
        let merged = NamedNode::new(VIEW_GRAPH).expect("a constant, valid IRI");
        let result = (|| {
            for graph in &graphs {
                for quad in store
                    .quads_for_pattern(None, None, None, Some(graph.into()))
                    .filter_map(Result::ok)
                {
                    store
                        .insert(&Quad::new(
                            quad.subject,
                            quad.predicate,
                            quad.object,
                            merged.clone(),
                        ))
                        .map_err(|e| single(format!("could not assemble the view: {e}")))?;
                }
            }
            if request.edges {
                project_edges(&store, &data, &graphs, &merged)?;
            }
            run(&store, &request.sparql, &prefixes, &merged, &graphs)
        })();
        // The merged copy must never outlive the query, even on failure.
        let _ = store.clear_graph(merged.as_ref());
        Ok(QueryAnswer {
            outcome: result?,
            prefixes,
        })
    }
}

/// Parses and evaluates `sparql` over the union of `graphs`.
fn run(
    store: &oxigraph::store::Store,
    sparql: &str,
    prefixes: &BTreeMap<String, String>,
    default_graph: &NamedNode,
    named_graphs: &[NamedNode],
) -> Result<QueryOutcome, DiagnosticDocument> {
    let mut evaluator = SparqlEvaluator::new();
    for (name, iri) in prefixes {
        // A label that is not a legal SPARQL prefix name, or a namespace that is
        // not an absolute IRI, simply is not offered as one.
        if let Ok(next) = evaluator.clone().with_prefix(name.clone(), iri.clone()) {
            evaluator = next;
        }
    }
    let mut prepared = evaluator
        .parse_query(sparql)
        .map_err(|e| single(parse_error(sparql, &e.to_string(), prefixes)))?;
    if !prepared.dataset().is_default_dataset() {
        return Err(single(
            "FROM and FROM NAMED are not supported: a query runs over its target's view",
        ));
    }
    prepared
        .dataset_mut()
        .set_default_graph(vec![GraphName::NamedNode(default_graph.clone())]);
    prepared.dataset_mut().set_available_named_graphs(
        named_graphs
            .iter()
            .map(|graph| NamedOrBlankNode::NamedNode(graph.clone()))
            .collect(),
    );
    let results = prepared
        .on_store(store)
        .execute()
        .map_err(|e| single(format!("the query failed: {e}")))?;
    match results {
        QueryResults::Solutions(solutions) => {
            let variables: Vec<String> = solutions
                .variables()
                .iter()
                .map(|variable| variable.as_str().to_string())
                .collect();
            let mut rows = Vec::new();
            for solution in solutions {
                let solution = solution.map_err(|e| single(format!("the query failed: {e}")))?;
                rows.push(
                    variables
                        .iter()
                        .map(|name| solution.get(name.as_str()).map(cell))
                        .collect(),
                );
            }
            Ok(QueryOutcome::Rows { variables, rows })
        }
        QueryResults::Boolean(answer) => Ok(QueryOutcome::Boolean(answer)),
        QueryResults::Graph(_) => Err(single(
            "only SELECT and ASK are supported — CONSTRUCT and DESCRIBE build graphs, \
             which nothing here would do with",
        )),
    }
}

/// A parse error as one short message: where it is, the line with a caret, and
/// for an unknown prefix which prefixes are in force. (The parser's own message
/// lists every token it would have accepted, which helps nobody.)
fn parse_error(sparql: &str, raw: &str, prefixes: &BTreeMap<String, String>) -> String {
    let position = raw
        .strip_prefix("error at ")
        .and_then(|rest| rest.split_once(':'))
        .and_then(|(line, rest)| {
            let column = rest.split(':').next()?;
            Some((
                line.parse::<usize>().ok()?,
                column.trim().parse::<usize>().ok()?,
            ))
        });
    let Some((line, column)) = position else {
        return format!("the query does not parse: {raw}");
    };
    let text = sparql.lines().nth(line.saturating_sub(1)).unwrap_or("");
    let why = if raw.contains("Prefix not found") {
        let names: Vec<String> = prefixes.keys().map(|name| format!("{name}:")).collect();
        format!("unknown prefix — those available are {}", names.join(" "))
    } else {
        "unexpected input".to_string()
    };
    format!(
        "the query does not parse at line {line}, column {column}: {why}\n  {text}\n  {}^",
        " ".repeat(column.saturating_sub(1))
    )
}

fn cell(term: &Term) -> Cell {
    match term {
        Term::NamedNode(node) => Cell::Iri(node.as_str().to_string()),
        Term::BlankNode(node) => Cell::Blank(node.as_str().to_string()),
        Term::Literal(literal) => Cell::Literal(literal.value().to_string()),
        #[allow(unreachable_patterns)]
        other => Cell::Literal(other.to_string()),
    }
}

/// For each relationship in `data` — a node typed with a relationship type, with
/// a source and a target — asserts `source <RelationshipType> target` in `into`.
fn project_edges(
    store: &oxigraph::store::Store,
    data: &[NamedNode],
    dataset: &[NamedNode],
    into: &NamedNode,
) -> Result<(), DiagnosticDocument> {
    let data_view = GraphView::union(data.iter().cloned());
    // Which types are relationship types is declared with the schemas, which are
    // somewhere in the dataset.
    let vocab = GraphView::union(dataset.iter().cloned());
    let relationship_types: HashSet<String> = vocab
        .pairs_for_predicate(store, RDF_TYPE)
        .into_iter()
        .filter_map(|(subject, object)| match (subject, object) {
            (NamedOrBlankNode::NamedNode(s), Term::NamedNode(o))
                if o.as_str() == GUL_RELATIONSHIP_TYPE =>
            {
                Some(s.as_str().to_string())
            }
            _ => None,
        })
        .collect();
    let named =
        |pairs: Vec<(NamedOrBlankNode, Term)>| -> HashMap<NamedOrBlankNode, Vec<NamedNode>> {
            let mut out: HashMap<NamedOrBlankNode, Vec<NamedNode>> = HashMap::new();
            for (subject, object) in pairs {
                if let Term::NamedNode(node) = object {
                    out.entry(subject).or_default().push(node);
                }
            }
            out
        };
    let sources = named(data_view.pairs_for_predicate(store, GUL_SOURCE));
    let targets = named(data_view.pairs_for_predicate(store, GUL_TARGET));
    let types = named(data_view.pairs_for_predicate(store, RDF_TYPE));
    for (relationship, relationship_types_of) in &types {
        let (Some(from), Some(to)) = (sources.get(relationship), targets.get(relationship)) else {
            continue;
        };
        for relationship_type in relationship_types_of
            .iter()
            .filter(|t| relationship_types.contains(t.as_str()))
        {
            for source in from {
                for target in to {
                    store
                        .insert(&Quad::new(
                            source.clone(),
                            relationship_type.clone(),
                            target.clone(),
                            into.clone(),
                        ))
                        .map_err(|e| single(format!("could not derive the edge graph: {e}")))?;
                }
            }
        }
    }
    Ok(())
}

/// How a result is shown. YAML and CSV carry full IRIs; the table compacts them.
#[derive(Serialize)]
struct RowsYaml {
    variables: Vec<String>,
    count: usize,
    rows: Vec<Row>,
}

/// A row, keeping the query's column order (a map in YAML).
struct Row(Vec<(String, Option<String>)>);

impl Serialize for Row {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (name, value) in &self.0 {
            map.serialize_entry(name, value)?;
        }
        map.end()
    }
}

impl QueryAnswer {
    /// YAML: `variables`, `count` and `rows` (or `ask` for an ASK).
    pub fn to_yaml(&self) -> String {
        match &self.outcome {
            QueryOutcome::Boolean(answer) => {
                crate::render_yaml(&std::collections::BTreeMap::from([("ask", *answer)]))
            }
            QueryOutcome::Rows { variables, rows } => crate::render_yaml(&RowsYaml {
                variables: variables.clone(),
                count: rows.len(),
                rows: rows
                    .iter()
                    .map(|row| {
                        Row(variables
                            .iter()
                            .zip(row)
                            .map(|(name, value)| (name.clone(), value.as_ref().map(Cell::text)))
                            .collect())
                    })
                    .collect(),
            }),
        }
    }

    /// CSV (RFC 4180): a header row, then one row per solution; IRIs in full,
    /// unbound values empty.
    pub fn to_csv(&self) -> String {
        match &self.outcome {
            QueryOutcome::Boolean(answer) => format!("{answer}\n"),
            QueryOutcome::Rows { variables, rows } => {
                let quote = |field: &str| {
                    if field.contains([',', '"', '\n', '\r']) {
                        format!("\"{}\"", field.replace('"', "\"\""))
                    } else {
                        field.to_string()
                    }
                };
                let mut out = variables
                    .iter()
                    .map(|v| quote(v))
                    .collect::<Vec<_>>()
                    .join(",");
                out.push('\n');
                for row in rows {
                    out.push_str(
                        &row.iter()
                            .map(|value| {
                                value.as_ref().map(|c| quote(&c.text())).unwrap_or_default()
                            })
                            .collect::<Vec<_>>()
                            .join(","),
                    );
                    out.push('\n');
                }
                out
            }
        }
    }

    /// An aligned text table, IRIs written with the prefixes in force
    /// (`:element`, `label:Class`).
    pub fn to_table(&self) -> String {
        match &self.outcome {
            QueryOutcome::Boolean(answer) => format!("{answer}\n"),
            QueryOutcome::Rows { variables, rows } => {
                let shown: Vec<Vec<String>> = rows
                    .iter()
                    .map(|row| {
                        row.iter()
                            .map(|value| match value {
                                Some(Cell::Iri(iri)) => self.compact(iri),
                                Some(other) => other.text(),
                                None => String::new(),
                            })
                            .collect()
                    })
                    .collect();
                let widths: Vec<usize> = (0..variables.len())
                    .map(|i| {
                        shown
                            .iter()
                            .map(|row| row[i].chars().count())
                            .chain([variables[i].chars().count() + 1])
                            .max()
                            .unwrap_or(0)
                    })
                    .collect();
                let line = |cells: Vec<String>| {
                    let mut out = cells
                        .iter()
                        .enumerate()
                        .map(|(i, cell)| format!("{cell:<width$}", width = widths[i]))
                        .collect::<Vec<_>>()
                        .join("  ");
                    out.truncate(out.trim_end().len());
                    out.push('\n');
                    out
                };
                let mut out = line(variables.iter().map(|v| format!("?{v}")).collect());
                for row in shown {
                    out.push_str(&line(row));
                }
                out.push_str(&format!("({} rows)\n", rows.len()));
                out
            }
        }
    }

    /// `iri` as `prefix:local` under the longest matching namespace, else `<iri>`.
    fn compact(&self, iri: &str) -> String {
        let best = self
            .prefixes
            .iter()
            .filter(|(_, namespace)| !namespace.is_empty() && iri.starts_with(namespace.as_str()))
            .max_by_key(|(_, namespace)| namespace.len());
        match best {
            Some((prefix, namespace)) if !iri[namespace.len()..].contains(['/', '#', ' ']) => {
                format!("{prefix}:{}", &iri[namespace.len()..])
            }
            _ => format!("<{iri}>"),
        }
    }
}
