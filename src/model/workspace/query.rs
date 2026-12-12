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
const GUL_NS: &str = "https://humphries.tech/gulliver#";
const GUL_SOURCE: &str = "https://humphries.tech/gulliver#source";
const GUL_TARGET: &str = "https://humphries.tech/gulliver#target";
const GUL_RELATIONSHIP_TYPE: &str = "https://humphries.tech/gulliver#RelationshipType";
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
    /// The labels the query is written with, as (label, namespace), in place of the target's own `schemas:` and
    /// `imports:` labels: a viewpoint's query uses the viewpoint's. `None`: the target's.
    pub prefixes: Option<Vec<(String, String)>>,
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
    /// Things worth a second look that did not stop the query — chiefly names
    /// that occur nowhere in the data (see `unknown_term_warnings`).
    pub warnings: Vec<String>,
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
        // The files behind the schemas, for `GRAPH ?g { … }`: a resolved graph is not a part anyone wrote.
        let mut schema_parts: Vec<NamedNode> = Vec::new();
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
                let data = vec![self.schema_graph(&id, request.own)];
                schema_parts = if request.own {
                    self.part_graphs(Kind::Schema, &id)
                } else {
                    self.schema_closure(&id)
                        .iter()
                        .flat_map(|member| self.part_graphs(Kind::Schema, member))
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
        match &request.prefixes {
            Some(given) => prefixes.extend(given.iter().cloned()),
            None => {
                prefixes.extend(scope.prefixes.clone());
                prefixes.extend(scope.import_prefixes.clone());
            }
        }
        prefixes.insert(String::new(), scope.namespace.clone());
        if kind == Kind::Schema && request.prefixes.is_none() {
            // A schema is its own default schema: bare names are its own classes.
            prefixes.insert(DEFAULT_LABEL.to_string(), scope.namespace.clone());
        }

        // Everything a model's schemas declare is in the dataset as well, so
        // `a/rdfs:subClassOf*` and relationship-type lookups work.
        let vocabulary: Vec<NamedNode> = if kind == Kind::Model {
            schema_parts = self
                .model_schema_ids(&id, extra_schemas)
                .iter()
                .flat_map(|schema| self.part_graphs(Kind::Schema, schema))
                .collect();
            self.schema_graphs(&self.model_schema_roots(&id, extra_schemas))
        } else {
            Vec::new()
        };
        let mut graphs: Vec<NamedNode> = data.clone();
        for graph in vocabulary.iter() {
            if !graphs.contains(graph) {
                graphs.push(graph.clone());
            }
        }

        // The graphs `GRAPH ?g { … }` can name: the part graphs (the files) behind the view, and the schemas'.
        // The default graph is built from the resolved graph, so it is not one of them.
        let mut named: Vec<NamedNode> = Vec::new();
        if kind == Kind::Model && !request.own {
            for member in self.model_closure(&id) {
                named.extend(self.part_graphs(Kind::Model, &member));
            }
            for graph in &schema_parts {
                if !named.contains(graph) {
                    named.push(graph.clone());
                }
            }
        } else if kind == Kind::Model {
            named = data.clone();
            for graph in &schema_parts {
                if !named.contains(graph) {
                    named.push(graph.clone());
                }
            }
        } else {
            named = schema_parts.clone();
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
            let outcome = run(&store, &request.sparql, &prefixes, &merged, &named)?;
            let known: Vec<(String, String)> = match &request.prefixes {
                Some(given) => given.clone(),
                None => scope
                    .prefixes
                    .iter()
                    .chain(&scope.import_prefixes)
                    .map(|(label, namespace)| (label.clone(), namespace.clone()))
                    .collect(),
            }
            .into_iter()
            .chain([(String::new(), scope.namespace.clone())])
            .collect();
            let warnings =
                unknown_term_warnings(&store, &merged, &request.sparql, &prefixes, &known);
            Ok::<_, DiagnosticDocument>((outcome, warnings))
        })();
        // The merged copy must never outlive the query, even on failure.
        let _ = store.clear_graph(merged.as_ref());
        let (outcome, warnings) = result?;
        Ok(QueryAnswer {
            outcome,
            warnings,
            prefixes,
        })
    }
}

/// A graph nothing is ever put in: what a viewpoint's query is run over to learn that it parses and is a SELECT.
const EMPTY_GRAPH: &str = "gulliver:query/empty";

impl Workspace {
    /// Checks a viewpoint's `select:` without a model: that it parses with `prefixes` (label, namespace) and is
    /// a SELECT of at least one variable. Returns the prefixed names it writes under those labels that occur
    /// nowhere in `vocabulary`, the schemas' graphs: most likely a misspelling.
    pub(super) fn check_select(
        &self,
        sparql: &str,
        given: &[(String, String)],
        vocabulary: &[NamedNode],
    ) -> Result<Vec<String>, DiagnosticDocument> {
        let mut prefixes: BTreeMap<String, String> = BUILTIN_PREFIXES
            .iter()
            .map(|(name, iri)| (name.to_string(), iri.to_string()))
            .collect();
        prefixes.extend(given.iter().cloned());
        // `:` is the model's own namespace, which is not known until there is a model.
        prefixes.insert(String::new(), "gulliver:model/any#".to_string());
        let empty = NamedNode::new(EMPTY_GRAPH).expect("a constant, valid IRI");
        match run(&self.store.store, sparql, &prefixes, &empty, &[])? {
            QueryOutcome::Boolean(_) => {
                return Err(single(
                    "`select:` needs a SELECT that returns elements (an ASK answers yes or no)",
                ));
            }
            QueryOutcome::Rows { variables, .. } if variables.is_empty() => {
                return Err(single("`select:` selects no variables"));
            }
            QueryOutcome::Rows { .. } => {}
        }
        let occurs = |iri: &str| -> bool {
            let Ok(node) = NamedNode::new(iri) else {
                return true;
            };
            vocabulary.iter().any(|graph| {
                let graph = Some(graph.into());
                let store = &self.store.store;
                store
                    .quads_for_pattern(Some((&node).into()), None, None, graph)
                    .next()
                    .is_some()
                    || store
                        .quads_for_pattern(None, Some((&node).into()), None, graph)
                        .next()
                        .is_some()
                    || store
                        .quads_for_pattern(None, None, Some((&node).into()), graph)
                        .next()
                        .is_some()
            })
        };
        let (terms, declared) = scan_terms(sparql);
        let mut unknown = Vec::new();
        for (prefix, local) in terms {
            if declared.contains_key(&prefix) || local.is_empty() {
                continue;
            }
            let Some((_, namespace)) = given.iter().find(|(label, _)| *label == prefix) else {
                continue;
            };
            let name = format!("{prefix}:{local}");
            if !occurs(&format!("{namespace}{local}")) && !unknown.contains(&name) {
                unknown.push(name);
            }
        }
        Ok(unknown)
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

/// Every prefixed name the query writes, and the prefixes it declares itself.
///
/// A deliberately small scanner, not a parser: it skips comments, string literals
/// and `<iri>`s, and reads `prefix:local` words and `PREFIX name: <iri>`
/// declarations. The query has already parsed, so this only has to find names.
fn scan_terms(sparql: &str) -> (Vec<(String, String)>, BTreeMap<String, String>) {
    let chars: Vec<char> = sparql.chars().collect();
    let mut terms = Vec::new();
    let mut declared = BTreeMap::new();
    let mut after_prefix_keyword = false;
    let mut pending_name: Option<String> = None;
    let mut i = 0;
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | '%');
    while i < chars.len() {
        let c = chars[i];
        if c == '#' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '"' || c == '\'' {
            let triple = chars.get(i + 1) == Some(&c) && chars.get(i + 2) == Some(&c);
            i += if triple { 3 } else { 1 };
            while i < chars.len() {
                if chars[i] == '\\' {
                    i += 2;
                    continue;
                }
                if chars[i] == c
                    && (!triple || (chars.get(i + 1) == Some(&c) && chars.get(i + 2) == Some(&c)))
                {
                    i += if triple { 3 } else { 1 };
                    break;
                }
                i += 1;
            }
        } else if c == '<' {
            // An IRI if a `>` follows with no whitespace or `<` between; else an operator.
            let close = chars[i + 1..]
                .iter()
                .position(|&x| x == '>' || x.is_whitespace() || x == '<')
                .filter(|&at| chars[i + 1 + at] == '>');
            match close {
                Some(at) => {
                    if let Some(name) = pending_name.take() {
                        declared.insert(name, chars[i + 1..i + 1 + at].iter().collect());
                    }
                    i += at + 2;
                }
                None => i += 1,
            }
        } else if is_word(c) {
            let start = i;
            while i < chars.len() && is_word(chars[i]) {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            if after_prefix_keyword {
                after_prefix_keyword = false;
                if let Some(name) = word.strip_suffix(':') {
                    pending_name = Some(name.to_string());
                }
            } else if word.eq_ignore_ascii_case("prefix") {
                after_prefix_keyword = true;
            } else if let Some((prefix, local)) = word.split_once(':') {
                let local = local.trim_end_matches('.');
                if prefix != "_" && !local.is_empty() {
                    terms.push((prefix.to_string(), local.to_string()));
                }
            }
        } else {
            i += 1;
        }
    }
    (terms, declared)
}

/// Warns about each distinct prefixed name that stands for something in the
/// target's own vocabulary — its schemas, imports or own namespace — and does not
/// occur anywhere in its data. A query that names something nothing has simply
/// returns no rows, which looks exactly like "none of those", so the usual cause
/// (`:name` for `default:name`, a misspelling) would otherwise be silent. Where
/// the same local name exists under another of the target's prefixes, or a similar
/// one under the same prefix, the warning says so.
fn unknown_term_warnings(
    store: &oxigraph::store::Store,
    data: &NamedNode,
    sparql: &str,
    prefixes: &BTreeMap<String, String>,
    known: &[(String, String)],
) -> Vec<String> {
    let (terms, declared) = scan_terms(sparql);
    let occurs = |iri: &str| -> bool {
        let Ok(node) = NamedNode::new(iri) else {
            return false;
        };
        let graph = Some(data.into());
        store
            .quads_for_pattern(Some(node.as_ref().into()), None, None, graph)
            .next()
            .is_some()
            || store
                .quads_for_pattern(None, Some(node.as_ref()), None, graph)
                .next()
                .is_some()
            || store
                .quads_for_pattern(None, None, Some(node.as_ref().into()), graph)
                .next()
                .is_some()
    };
    let shown = |label: &str, local: &str| format!("{label}:{local}");
    let mut warnings = Vec::new();
    let mut seen = HashSet::new();
    for (prefix, local) in terms {
        let namespace = declared
            .get(&prefix)
            .or_else(|| prefixes.get(&prefix))
            .cloned();
        let Some(namespace) = namespace else { continue };
        // Only names in the target's own vocabulary: the built-in ones (rdf:,
        // xsd:, gul:, …) are not ours to vouch for.
        if !known.iter().any(|(_, ns)| *ns == namespace) {
            continue;
        }
        let iri = format!("{namespace}{local}");
        if !seen.insert(iri.clone()) || occurs(&iri) {
            continue;
        }
        // One label per namespace (several may name it); `default` wins.
        let mut by_namespace: BTreeMap<&str, &str> = BTreeMap::new();
        for (label, ns) in known.iter().filter(|(_, ns)| *ns != namespace) {
            let entry = by_namespace.entry(ns.as_str()).or_insert(label.as_str());
            if label == DEFAULT_LABEL {
                *entry = label.as_str();
            }
        }
        let elsewhere: Vec<String> = by_namespace
            .iter()
            .filter(|(ns, _)| occurs(&format!("{ns}{local}")))
            .map(|(_, label)| shown(label, &local))
            .collect();
        let hint = if !elsewhere.is_empty() {
            format!(" — did you mean {}?", elsewhere.join(" or "))
        } else {
            let similar = similar_names(store, data, &namespace, &local);
            if similar.is_empty() {
                String::new()
            } else {
                let names: Vec<String> = similar.iter().map(|n| shown(&prefix, n)).collect();
                format!(" — did you mean {}?", names.join(" or "))
            }
        };
        warnings.push(format!(
            "{} ({iri}) does not occur in the data{hint}",
            shown(&prefix, &local)
        ));
    }
    warnings
}

/// Up to three names in `namespace` that occur in the data and are close to `local`.
fn similar_names(
    store: &oxigraph::store::Store,
    data: &NamedNode,
    namespace: &str,
    local: &str,
) -> Vec<String> {
    let mut names = BTreeSet::new();
    let mut note = |iri: &str| {
        if let Some(name) = iri.strip_prefix(namespace)
            && !name.is_empty()
        {
            names.insert(name.to_string());
        }
    };
    for quad in store
        .quads_for_pattern(None, None, None, Some(data.into()))
        .filter_map(Result::ok)
    {
        if let oxigraph::model::NamedOrBlankNode::NamedNode(n) = &quad.subject {
            note(n.as_str());
        }
        note(quad.predicate.as_str());
        if let Term::NamedNode(n) = &quad.object {
            note(n.as_str());
        }
    }
    let want = local.to_lowercase();
    let limit = (want.chars().count() / 4).max(2);
    let mut scored: Vec<(usize, String)> = names
        .into_iter()
        .filter_map(|name| {
            let have = name.to_lowercase();
            let distance = edit_distance(&want, &have);
            (distance <= limit || have.contains(&want) || want.contains(&have))
                .then_some((distance, name))
        })
        .collect();
    scored.sort();
    scored.into_iter().take(3).map(|(_, name)| name).collect()
}

/// The Levenshtein distance between two strings.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = row[j + 1];
            row[j + 1] = (previous + usize::from(ca != *cb))
                .min(row[j] + 1)
                .min(next + 1);
            previous = next;
        }
    }
    row[b.len()]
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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<String>,
}

#[derive(Serialize)]
struct AskYaml {
    ask: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<String>,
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
            QueryOutcome::Boolean(answer) => crate::render_yaml(&AskYaml {
                ask: *answer,
                warnings: self.warnings.clone(),
            }),
            QueryOutcome::Rows { variables, rows } => crate::render_yaml(&RowsYaml {
                variables: variables.clone(),
                count: rows.len(),
                warnings: self.warnings.clone(),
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
            QueryOutcome::Boolean(answer) => format!("{answer}\n{}", self.warning_lines()),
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
                out.push_str(&self.warning_lines());
                out
            }
        }
    }

    /// The warnings as `warning: …` lines (empty when there are none).
    pub fn warning_lines(&self) -> String {
        self.warnings
            .iter()
            .map(|warning| format!("warning: {warning}\n"))
            .collect()
    }

    /// `iri` as `prefix:local` under the longest matching namespace, else `<iri>`.
    pub(crate) fn compact(&self, iri: &str) -> String {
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
