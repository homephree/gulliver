//! Integration tests for `gulliver query` (`docs/query.md`): a SPARQL SELECT or
//! ASK over a model's or schema's resolved view, through the library entry point
//! the CLI, REPL and MCP share.

mod common;
use common::{fx, scratch, write_in};
use gulliver::{QueryFormat, QueryOptions, run_query_command};
use std::path::Path;

fn query(target: &str, sparql: &str, adjust: impl FnOnce(&mut QueryOptions)) -> String {
    let mut options = QueryOptions {
        library: fx(),
        sparql: Some(sparql.to_string()),
        ..QueryOptions::default()
    };
    adjust(&mut options);
    run_query_command(Path::new(target), &options).unwrap_or_else(|d| panic!("{d:?}"))
}

fn fails(target: &str, options: QueryOptions) -> String {
    let error = run_query_command(Path::new(target), &options).expect_err("should fail");
    error
        .diagnostics
        .iter()
        .map(|d| d.message.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

fn with(sparql: &str) -> QueryOptions {
    QueryOptions {
        library: fx(),
        sparql: Some(sparql.to_string()),
        ..QueryOptions::default()
    }
}

#[test]
fn a_select_uses_the_targets_own_labels_as_prefixes() {
    let out = query(
        "@hospital-baseline",
        "SELECT ?e WHERE { ?e a default:Capability }",
        |_| {},
    );
    assert!(out.contains("count: 1"), "{out}");
    assert!(
        out.contains("https://example.org/hospital#cap-integrated-record"),
        "{out}"
    );
}

#[test]
fn the_empty_prefix_is_the_targets_own_namespace_and_ask_answers_true_or_false() {
    let yes = query(
        "@hospital-baseline",
        "ASK { :cap-integrated-record a default:Capability }",
        |_| {},
    );
    let no = query(
        "@hospital-baseline",
        "ASK { :nothing-by-that-name a ?t }",
        |_| {},
    );
    assert!(yes.contains("ask: true"), "{yes}");
    assert!(no.contains("ask: false"), "{no}");
}

#[test]
fn a_schema_can_be_queried_and_is_its_own_default() {
    let out = query(
        "@archlang-lite",
        "SELECT ?c WHERE { ?c rdfs:subClassOf default:Capability }",
        |_| {},
    );
    assert!(out.contains("#ApplicationComponent"), "{out}");
}

#[test]
fn a_query_sees_imports_with_retractions_applied() {
    let ask = |target: &str, sparql: &str| query(target, sparql, |_| {});
    // The change set retracts `ambulance-clinician` and adds `paramedic-clinician`.
    assert!(
        ask(
            "@hospital-minus-clinician",
            "ASK { base:ambulance-clinician a ?t }"
        )
        .contains("false")
    );
    assert!(
        ask(
            "@hospital-minus-clinician",
            "ASK { :paramedic-clinician a ?t }"
        )
        .contains("true")
    );
    // What it retracted from is untouched.
    assert!(ask("@hospital-baseline", "ASK { :ambulance-clinician a ?t }").contains("true"));
}

#[test]
fn own_leaves_out_what_the_target_imports() {
    let out = query(
        "@hospital-minus-clinician",
        "ASK { base:summary-service a ?t }",
        |o| o.own = true,
    );
    assert!(out.contains("false"), "{out}");
    let all = query(
        "@hospital-minus-clinician",
        "ASK { base:summary-service a ?t }",
        |_| {},
    );
    assert!(all.contains("true"), "{all}");
}

#[test]
fn edges_adds_direct_triples_for_relationships_only_when_asked() {
    let sparql = "SELECT ?s ?t WHERE { ?s default:serving ?t }";
    let without = query("@hospital-baseline", sparql, |_| {});
    assert!(without.contains("count: 0"), "{without}");
    let with_edges = query("@hospital-baseline", sparql, |o| o.edges = true);
    assert!(with_edges.contains("count: 1"), "{with_edges}");
    assert!(with_edges.contains("#summary-service"), "{with_edges}");
    // …and the derived graph does not outlive the query.
    let again = query("@hospital-baseline", sparql, |_| {});
    assert!(again.contains("count: 0"), "{again}");
}

#[test]
fn subclasses_are_reached_through_the_schema_in_the_dataset() {
    let dir = scratch();
    write_in(
        &dir,
        "m.model.yaml",
        "id: m\nschemas: [default:@archlang-lite]\nelements:\n  - id: app\n    type: ApplicationComponent\n    properties:\n      name: [\"A\"]\n",
    );
    let out = run_query_command(
        Path::new("@m"),
        &QueryOptions {
            library: vec![dir.to_string_lossy().into_owned(), fx().pop().unwrap()],
            sparql: Some("SELECT ?e WHERE { ?e a/rdfs:subClassOf* default:Capability }".into()),
            ..QueryOptions::default()
        },
    )
    .unwrap();
    assert!(out.contains("#app"), "{out}");
}

#[test]
fn csv_quotes_and_the_table_compacts_iris() {
    let csv = query(
        "@hospital-baseline",
        "SELECT ?e ?name WHERE { ?e default:name ?name }",
        |o| o.format = QueryFormat::Csv,
    );
    assert!(csv.starts_with("e,name\n"), "{csv}");
    assert!(csv.contains("Integrated longitudinal care record"), "{csv}");
    let table = query(
        "@hospital-baseline",
        "SELECT ?e WHERE { ?e a default:Capability }",
        |o| o.format = QueryFormat::Table,
    );
    assert!(table.contains(":cap-integrated-record"), "{table}");
    assert!(!table.contains("https://"), "{table}");
}

#[test]
fn a_query_can_come_from_a_file() {
    let dir = scratch();
    let file = write_in(&dir, "q.rq", "ASK { :cap-integrated-record a ?t }");
    let out = run_query_command(
        Path::new("@hospital-baseline"),
        &QueryOptions {
            library: fx(),
            file: Some(file.to_string_lossy().into_owned()),
            ..QueryOptions::default()
        },
    )
    .unwrap();
    assert!(out.contains("ask: true"), "{out}");
}

#[test]
fn a_bad_query_says_where_and_what_prefixes_there_are() {
    let unknown = fails(
        "@hospital-baseline",
        with("SELECT ?x WHERE { ?x a nosuch:Thing }"),
    );
    assert!(unknown.contains("line 1"), "{unknown}");
    assert!(unknown.contains("unknown prefix"), "{unknown}");
    assert!(unknown.contains("default:"), "{unknown}");
    let syntax = fails("@hospital-baseline", with("SELECT ?x WHERE {"));
    assert!(syntax.contains("does not parse at line 1"), "{syntax}");
}

#[test]
fn only_select_and_ask_over_the_targets_own_view_are_accepted() {
    let construct = fails(
        "@hospital-baseline",
        with("CONSTRUCT { ?s ?p ?o } WHERE { ?s ?p ?o }"),
    );
    assert!(construct.contains("only SELECT and ASK"), "{construct}");
    let from = fails(
        "@hospital-baseline",
        with("SELECT * FROM <urn:x:y> WHERE { ?s ?p ?o }"),
    );
    assert!(from.contains("FROM"), "{from}");
}

#[test]
fn exactly_one_of_sparql_and_file_is_required() {
    let none = fails(
        "@hospital-baseline",
        QueryOptions {
            library: fx(),
            ..QueryOptions::default()
        },
    );
    assert!(none.contains("no query"), "{none}");
    let both = fails(
        "@hospital-baseline",
        QueryOptions {
            library: fx(),
            sparql: Some("ASK {}".into()),
            file: Some("q.rq".into()),
            ..QueryOptions::default()
        },
    );
    assert!(both.contains("not both"), "{both}");
}

#[test]
fn parts_asserting_the_same_triple_do_not_double_count_and_graph_names_the_parts() {
    // `hospital-baseline` exists as YAML and as Turtle, asserting the same triples.
    let out = query(
        "@hospital-baseline",
        "SELECT (COUNT(*) AS ?n) WHERE { :cap-integrated-record a default:Capability }",
        |_| {},
    );
    assert!(out.contains("\"1\""), "{out}");
    let graphs = query(
        "@hospital-baseline",
        "SELECT DISTINCT ?g WHERE { GRAPH ?g { :cap-integrated-record a ?t } }",
        |_| {},
    );
    assert!(graphs.contains("count: 2"), "{graphs}");
    assert!(
        graphs.contains("gulliver:model/hospital-baseline/"),
        "{graphs}"
    );
}

#[test]
fn a_name_that_occurs_nowhere_is_warned_about_with_a_hint() {
    // `:name` is an element called `name` in the target's own namespace — there is
    // none; the property is `default:name`.
    let out = query(
        "@hospital-baseline",
        "SELECT ?e ?n WHERE { ?e :name ?n }",
        |_| {},
    );
    assert!(out.contains("count: 0"), "{out}");
    assert!(out.contains("warnings:"), "{out}");
    assert!(out.contains(":name"), "{out}");
    assert!(out.contains("did you mean default:name"), "{out}");
    // A near miss under the right prefix gets a similar name.
    let near = query(
        "@hospital-baseline",
        "SELECT ?e WHERE { ?e a default:Capabilty }",
        |_| {},
    );
    assert!(near.contains("default:Capabilty"), "{near}");
    assert!(near.contains("did you mean default:Capability"), "{near}");
}

#[test]
fn names_that_exist_and_built_in_ones_are_not_warned_about() {
    let out = query(
        "@hospital-baseline",
        "# default:Nonsense in a comment, and \"default:Nonsense in a string\"\n\
         SELECT ?e WHERE { ?e a default:Capability ; default:name ?n . FILTER(?n != \"x:y\") \
         FILTER(xsd:string(?n) != \"\") }",
        |_| {},
    );
    assert!(!out.contains("warnings"), "{out}");
    assert!(out.contains("count: 1"), "{out}");
}

#[test]
fn a_prefix_the_query_declares_itself_is_checked_too_and_table_prints_warning_lines() {
    let out = query(
        "@hospital-baseline",
        "PREFIX arch: <https://humphries.tech/schema/archlang-lite#>\nSELECT ?e WHERE { ?e a arch:Nothing }",
        |o| o.format = QueryFormat::Table,
    );
    assert!(out.contains("warning: arch:Nothing"), "{out}");
}

#[test]
fn the_edge_graph_and_imports_are_known_names_too() {
    // An imported element, reached by its label, is a known name.
    let out = query(
        "@hospital-minus-clinician",
        "ASK { base:summary-service a ?t }",
        |_| {},
    );
    assert!(!out.contains("warnings"), "{out}");
    let missing = query(
        "@hospital-minus-clinician",
        "ASK { base:no-such-thing a ?t }",
        |_| {},
    );
    assert!(missing.contains("base:no-such-thing"), "{missing}");
}

#[test]
fn view_select_keeps_only_the_elements_a_query_names() {
    use gulliver::{ViewOptions, run_view_command};
    let draw = |select: Option<&str>| {
        run_view_command(
            Path::new("@hospital-baseline"),
            &ViewOptions {
                library: fx(),
                select: select.map(str::to_string),
                ..ViewOptions::default()
            },
        )
        .unwrap()
    };
    let all = draw(None);
    assert!(all.contains("#summary-service") && all.contains("#cap-integrated-record"));
    let some = draw(Some("SELECT ?e WHERE { ?e a default:Capability }"));
    assert!(some.contains("#cap-integrated-record"), "{some}");
    assert!(!some.contains("#summary-service"), "{some}");
    // The first variable is used when there is no `?e`.
    let renamed = draw(Some("SELECT ?thing WHERE { ?thing a default:Capability }"));
    assert!(renamed.contains("#cap-integrated-record"), "{renamed}");
    assert!(!renamed.contains("#summary-service"), "{renamed}");
}

#[test]
fn view_select_must_be_a_select_not_an_ask_and_not_both_text_and_file() {
    use gulliver::{ViewOptions, run_view_command};
    let error = |options: ViewOptions| {
        run_view_command(Path::new("@hospital-baseline"), &options)
            .expect_err("should fail")
            .diagnostics
            .iter()
            .map(|d| d.message.clone())
            .collect::<String>()
    };
    let ask = error(ViewOptions {
        library: fx(),
        select: Some("ASK { ?s ?p ?o }".into()),
        ..ViewOptions::default()
    });
    assert!(ask.contains("needs a SELECT"), "{ask}");
    let both = error(ViewOptions {
        library: fx(),
        select: Some("SELECT ?e WHERE {}".into()),
        select_file: Some("q.rq".into()),
        ..ViewOptions::default()
    });
    assert!(both.contains("not both"), "{both}");
}

#[test]
fn the_library_ids_are_what_tab_completion_offers() {
    let ids = gulliver::library_ids(&fx());
    assert!(ids.contains(&("model".to_string(), "hospital-baseline".to_string())));
    assert!(ids.contains(&("schema".to_string(), "archlang-lite".to_string())));
}

#[test]
fn a_chain_of_the_same_operator_is_evaluated_from_the_left() {
    // spargebra 0.4.7 (oxigraph 0.5.11) parsed `a - b - c` as `a - (b - c)`; fixed upstream in
    // spargebra 0.4.8. A model with sums over years (`?to - ?from + 1`) gave wrong totals.
    let out = query(
        "@hospital-baseline",
        "SELECT ((10 - 3 - 2) AS ?sub) ((20 / 4 / 5) AS ?div) ((2031 - 2027 + 1) AS ?years) WHERE {}",
        |o| o.format = QueryFormat::Csv,
    );
    assert!(out.contains("5,1,5"), "{out}");
}
