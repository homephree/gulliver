//! Integration tests for `gulliver view` (Roadmap item 8; `docs/view.md`):
//! the behaviours that doc promises, exercised through the library entry
//! point the CLI, REPL and MCP all share.

use gulliver::{ViewFormat, ViewOptions, run_view_command};
mod common;
use common::fx;
use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// The ids of the nodes drawn, as YAML-text output lists them.
fn node_ids(path: &str, options: ViewOptions) -> Vec<String> {
    let options = ViewOptions {
        library: fx(),
        ..options
    };
    let text = run_view_command(&fixture(path), &options).expect("should draw");
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("- id: "))
        .map(|id| id.trim_matches('"').rsplit('#').next().unwrap().to_string())
        .collect()
}

fn count_edges(path: &str, options: ViewOptions) -> usize {
    let options = ViewOptions {
        library: fx(),
        ..options
    };
    let text = run_view_command(&fixture(path), &options).expect("should draw");
    text.split("edges:")
        .nth(1)
        .map_or(0, |edges| edges.matches("source:").count())
}

#[test]
fn a_view_includes_everything_the_model_imports_by_default() {
    let ids = node_ids(
        "hospital-plus-telehealth.model.yaml",
        ViewOptions::default(),
    );
    assert!(ids.contains(&"telehealth-portal".to_string()), "its own");
    assert!(
        ids.contains(&"summary-service".to_string()),
        "from its import"
    );
}

#[test]
fn own_draws_only_the_file_itself() {
    let ids = node_ids(
        "hospital-plus-telehealth.model.yaml",
        ViewOptions {
            own: true,
            ..ViewOptions::default()
        },
    );
    assert!(ids.contains(&"telehealth-portal".to_string()));
    assert!(!ids.contains(&"summary-service".to_string()));
}

#[test]
fn a_models_retractions_are_not_drawn() {
    // hospital-minus-clinician.model.yaml retracts `ambulance-clinician` and the
    // `serving-1` relationship that ends at it — `check` validates the
    // view without them, so `view` must draw it without them too.
    let ids = node_ids(
        "hospital-minus-clinician.model.yaml",
        ViewOptions::default(),
    );
    assert!(!ids.contains(&"ambulance-clinician".to_string()), "{ids:?}");
    assert!(
        ids.contains(&"paramedic-clinician".to_string()),
        "its replacement"
    );
    assert!(
        ids.contains(&"summary-service".to_string()),
        "the rest of the baseline"
    );
}

#[test]
fn a_type_filter_keeps_matching_elements_and_only_edges_between_them() {
    let options = |types: &[&str]| ViewOptions {
        types: types.iter().map(|t| t.to_string()).collect(),
        ..ViewOptions::default()
    };
    // `ApplicationComponent` extends `Capability` in archlang-lite, so
    // naming the base type also keeps the stereotype's instances.
    let ids = node_ids(
        "hospital-plus-telehealth.model.yaml",
        options(&["Capability"]),
    );
    assert!(ids.contains(&"cap-integrated-record".to_string()));
    assert!(
        ids.contains(&"telehealth-portal".to_string()),
        "subclass kept"
    );
    assert!(!ids.contains(&"summary-service".to_string()));

    // serving: BusinessService -> BusinessActor. Keep only the actor and
    // the relationship has lost an end, so it goes too.
    assert_eq!(
        count_edges("hospital-baseline.model.yaml", options(&["BusinessActor"])),
        0
    );
    assert_eq!(
        count_edges(
            "hospital-baseline.model.yaml",
            options(&["BusinessActor", "BusinessService"])
        ),
        1
    );
}

#[test]
fn no_type_drops_the_type_line_from_diagrams_but_not_from_text() {
    let render = |format, no_type| {
        run_view_command(
            &fixture("hospital-baseline.model.yaml"),
            &ViewOptions {
                library: fx(),
                format,
                no_type,
                ..ViewOptions::default()
            },
        )
        .unwrap()
    };
    assert!(render(ViewFormat::Mermaid, false).contains("«BusinessService»"));
    assert!(!render(ViewFormat::Mermaid, true).contains('«'));
    assert!(!render(ViewFormat::Dot, true).contains('«'));
    assert!(
        render(ViewFormat::Text, true).contains("type_iri"),
        "text always lists types"
    );
}

#[test]
fn a_missing_file_is_a_diagnostic_not_a_panic() {
    let error =
        run_view_command(&fixture("does-not-exist.yaml"), &ViewOptions::default()).unwrap_err();
    assert!(!error.is_empty());
}

#[test]
fn detail_property_lists_a_nodes_values_in_text_only_where_present() {
    let text = run_view_command(
        &fixture("epr-fhir-exchange.model.yaml"),
        &ViewOptions {
            library: fx(),
            types: vec!["ApplicationComponent".to_string()],
            detail_properties: vec!["name".to_string()],
            ..ViewOptions::default()
        },
    )
    .unwrap();
    assert!(text.contains("details:"), "{text}");
    assert!(text.contains("Electronic Patient Record"), "{text}");
    let plain = run_view_command(
        &fixture("epr-fhir-exchange.model.yaml"),
        &ViewOptions {
            library: fx(),
            ..ViewOptions::default()
        },
    )
    .unwrap();
    assert!(!plain.contains("details:"));
}

#[test]
fn properties_lists_every_literal_and_draws_them_inside_the_node() {
    let options = |format| ViewOptions {
        library: fx(),
        types: vec!["ApplicationComponent".to_string()],
        all_properties: true,
        format,
        ..ViewOptions::default()
    };
    let text = run_view_command(
        &fixture("epr-fhir-exchange.model.yaml"),
        &options(ViewFormat::Text),
    )
    .unwrap();
    assert!(text.contains("Electronic Patient Record"), "{text}");
    for format in [ViewFormat::Mermaid, ViewFormat::Dot] {
        let drawn =
            run_view_command(&fixture("epr-fhir-exchange.model.yaml"), &options(format)).unwrap();
        assert!(drawn.contains("name: Electronic Patient Record"), "{drawn}");
    }
    let plain = run_view_command(
        &fixture("epr-fhir-exchange.model.yaml"),
        &ViewOptions {
            library: fx(),
            format: ViewFormat::Mermaid,
            ..ViewOptions::default()
        },
    )
    .unwrap();
    assert!(!plain.contains("name:"), "{plain}");
}
