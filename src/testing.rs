//! `gulliver test`: test files run against whatever model or schema the command line names.
//!
//! A test file is independent of the configuration under test — it names no schema, model or
//! library — so one file runs against any number of targets. A test is either a SPARQL query with an
//! expected answer, or a check of the target with an expected verdict; it may be skipped, or
//! expected to fail (and then a pass is reported as a failure of its own kind, since the claim that
//! it fails is out of date). See `docs/test.md` and `dev_log/PHASE-11.md`.
//!
//! This module reads files and judges answers. It runs queries and checks through the same
//! `Workspace` calls `gulliver query` and `gulliver model` use, and decides nothing about
//! conformance itself.

use crate::diagnostic::{Diagnostic, DiagnosticDocument};
use crate::loader::load_document;
use crate::model::files::Kind;
use crate::model::workspace::{Cell, QueryAnswer, QueryOutcome, QueryRequest, Workspace};
use crate::target;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// The file
// ---------------------------------------------------------------------------

/// A `*.test.yaml` file: any number of tests, each with its query embedded.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestFile {
    /// A name for reports; the file's name is used when absent.
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Free text: what these tests were derived from (a problem, a requirement). Not interpreted.
    #[serde(default)]
    pub about: Option<String>,
    pub tests: Vec<TestCase>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestCase {
    pub id: String,
    #[serde(default)]
    pub description: Option<String>,
    /// What this test is evidence for: free-text ids. Not interpreted.
    #[serde(default, deserialize_with = "one_or_many")]
    pub covers: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Why this query, and what it had to stretch. Not interpreted.
    #[serde(default)]
    pub rationale: Option<String>,
    /// A SPARQL SELECT or ASK, run over the target. Exactly one of `query` and `check`.
    #[serde(default)]
    pub query: Option<String>,
    /// Check the target (a model or a schema) instead of querying it.
    #[serde(default)]
    pub check: bool,
    #[serde(default)]
    pub expect: Option<Expect>,
    /// An expected failure, with the reason. A failure or error is then `xfail`; a pass is `xpass`.
    #[serde(default)]
    pub xfail: Option<String>,
    /// Not run, with the reason.
    #[serde(default)]
    pub skip: Option<String>,
}

/// What a test expects: exactly one of `rows`, `count`, `empty`, `ask`, `accepted`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expect {
    #[serde(default)]
    pub rows: Option<Vec<ExpectedRow>>,
    #[serde(default)]
    pub count: Option<usize>,
    #[serde(default)]
    pub empty: Option<bool>,
    #[serde(default)]
    pub ask: Option<bool>,
    #[serde(default)]
    pub accepted: Option<bool>,
    /// With `accepted: false`: a diagnostic must contain this text.
    #[serde(default)]
    pub message: Option<String>,
    /// With `rows`: compare in order. Otherwise rows are a set of rows (duplicates count).
    #[serde(default)]
    pub ordered: bool,
}

/// One expected row: a list (by column position), a map (by variable name; only the named columns
/// are compared) or a bare value (a one-column query).
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum ExpectedRow {
    Map(BTreeMap<String, Scalar>),
    List(Vec<Scalar>),
    One(Scalar),
}

/// A value as written in YAML: text, or a number or boolean that is read as its text.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Scalar {
    Text(String),
    Int(i64),
    Float(f64),
    Bool(bool),
}

impl Scalar {
    fn text(&self) -> String {
        match self {
            Scalar::Text(s) => s.clone(),
            Scalar::Int(i) => i.to_string(),
            Scalar::Float(f) => f.to_string(),
            Scalar::Bool(b) => b.to_string(),
        }
    }
}

/// Accepts `field: x` or `field: [x, y]`.
fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }
    Ok(match OneOrMany::deserialize(d)? {
        OneOrMany::One(one) => vec![one],
        OneOrMany::Many(many) => many,
    })
}

impl TestCase {
    /// What is wrong with how this test is written, if anything — before anything runs.
    fn problem(&self) -> Option<String> {
        if self.skip.is_some() && self.xfail.is_some() {
            return Some("is both `skip` and `xfail`; give one".into());
        }
        if self.skip.is_some() {
            return None;
        }
        let action = match (&self.query, self.check) {
            (Some(_), false) => Action::Query,
            (None, true) => Action::Check,
            (Some(_), true) => return Some("has both `query` and `check`; give one".into()),
            (None, false) => {
                return Some("has neither `query` nor `check`, and is not skipped".into());
            }
        };
        let Some(expect) = &self.expect else {
            return Some("has no `expect`".into());
        };
        let given = [
            ("rows", expect.rows.is_some()),
            ("count", expect.count.is_some()),
            ("empty", expect.empty.is_some()),
            ("ask", expect.ask.is_some()),
            ("accepted", expect.accepted.is_some()),
        ]
        .iter()
        .filter(|(_, present)| *present)
        .map(|(name, _)| *name)
        .collect::<Vec<_>>();
        if given.len() != 1 {
            return Some(format!(
                "`expect` must say exactly one of rows, count, empty, ask, accepted (it says {})",
                if given.is_empty() {
                    "none".to_string()
                } else {
                    given.join(", ")
                }
            ));
        }
        match (action, given[0]) {
            (Action::Query, "accepted") => {
                Some("is a query, which cannot expect `accepted`".into())
            }
            (Action::Check, "accepted") => {
                if expect.message.is_some() && expect.accepted == Some(true) {
                    Some("`message` only applies to `accepted: false`".into())
                } else {
                    None
                }
            }
            (Action::Check, other) => Some(format!("is a check, which cannot expect `{other}`")),
            (Action::Query, _) => {
                if expect.message.is_some() {
                    Some("`message` only applies to a check".into())
                } else if expect.ordered && expect.rows.is_none() {
                    Some("`ordered` only applies to `rows`".into())
                } else {
                    None
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Query,
    Check,
}

// ---------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Pass,
    Fail,
    Error,
    Skip,
    Xfail,
    Xpass,
}

impl Outcome {
    fn word(self) -> &'static str {
        match self {
            Outcome::Pass => "pass",
            Outcome::Fail => "fail",
            Outcome::Error => "error",
            Outcome::Skip => "skip",
            Outcome::Xfail => "xfail",
            Outcome::Xpass => "xpass",
        }
    }
    /// Does this outcome fail the run?
    fn is_failure(self) -> bool {
        matches!(self, Outcome::Fail | Outcome::Error | Outcome::Xpass)
    }
}

#[derive(Debug, Serialize)]
pub struct CaseResult {
    pub id: String,
    pub outcome: Outcome,
    /// For `skip` and `xfail`/`xpass`: the stated reason.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What went wrong, or what was found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub covers: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct SuiteResult {
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    pub tests: Vec<CaseResult>,
}

#[derive(Debug, Default, Serialize)]
pub struct Summary {
    pub total: usize,
    pub pass: usize,
    pub fail: usize,
    pub error: usize,
    pub skip: usize,
    pub xfail: usize,
    pub xpass: usize,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub target: String,
    /// False if any test failed, errored, or passed when expected to fail.
    pub ok: bool,
    pub summary: Summary,
    pub suites: Vec<SuiteResult>,
}

/// How `test` shows its report.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize, rmcp::schemars::JsonSchema,
)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum TestFormat {
    /// A summary, then every suite and test, as YAML.
    #[default]
    Yaml,
    /// One line per test, for a person.
    Text,
    /// JUnit XML, for CI.
    Junit,
}

impl TestFormat {
    pub const NAMES: &'static [&'static str] = &["yaml", "text", "junit"];
}

impl std::str::FromStr for TestFormat {
    type Err = String;
    fn from_str(name: &str) -> Result<Self, String> {
        match name {
            "yaml" => Ok(TestFormat::Yaml),
            "text" => Ok(TestFormat::Text),
            "junit" => Ok(TestFormat::Junit),
            other => Err(format!(
                "unknown test format {other:?} — expected one of: {}",
                TestFormat::NAMES.join(", ")
            )),
        }
    }
}

/// What `test` is given besides its target.
#[derive(Debug, Clone, Default)]
pub struct TestOptions {
    pub library: Vec<String>,
    pub schemas: Vec<String>,
    /// Test files, directories of them, or globs.
    pub tests: Vec<String>,
    /// Keep only tests with one of these tags (all, when empty).
    pub tags: Vec<String>,
    /// Query only the target's own parts, none of what it imports.
    pub own: bool,
    pub format: TestFormat,
}

// ---------------------------------------------------------------------------
// Running
// ---------------------------------------------------------------------------

/// Runs the test files `options.tests` names against the model or schema `path` names. Returns the
/// rendered report, and whether the run passed (no failure, error or unexpected pass).
pub fn run_test_command(
    path: &Path,
    options: &TestOptions,
) -> Result<(String, bool), DiagnosticDocument> {
    if options.tests.is_empty() {
        return Err(single(
            "no tests: give --tests <file|directory|glob> (see `gulliver doc test`)",
        ));
    }
    let files = load_test_files(&options.tests)?;
    let arg = path.to_string_lossy().into_owned();
    let mut opened = target::open_with(&arg, None, &options.library, target::Policy::Fail)?;
    let [(kind, id)] = opened.subjects.as_slice() else {
        return Err(single(format!(
            "{arg:?} names {} ids — test runs against one at a time",
            opened.subjects.len()
        )));
    };
    let (kind, id) = (*kind, id.clone());

    let mut report = Report {
        target: arg,
        ok: true,
        summary: Summary::default(),
        suites: Vec::new(),
    };
    for (file, source) in files {
        let mut results = Vec::new();
        for case in &source.tests {
            if !options.tags.is_empty() && !case.tags.iter().any(|t| options.tags.contains(t)) {
                continue;
            }
            results.push(run_case(&mut opened.workspace, kind, &id, options, case));
        }
        for r in &results {
            report.summary.total += 1;
            match r.outcome {
                Outcome::Pass => report.summary.pass += 1,
                Outcome::Fail => report.summary.fail += 1,
                Outcome::Error => report.summary.error += 1,
                Outcome::Skip => report.summary.skip += 1,
                Outcome::Xfail => report.summary.xfail += 1,
                Outcome::Xpass => report.summary.xpass += 1,
            }
            report.ok &= !r.outcome.is_failure();
        }
        report.suites.push(SuiteResult {
            file: file.display().to_string(),
            id: source.id.clone(),
            about: source.about.clone(),
            tests: results,
        });
    }
    let ok = report.ok;
    Ok((
        match options.format {
            TestFormat::Yaml => crate::render_yaml(&report),
            TestFormat::Text => render_text(&report),
            TestFormat::Junit => render_junit(&report),
        },
        ok,
    ))
}

/// The raw verdict on one test, before `xfail` is applied.
enum Verdict {
    Pass,
    Fail(String),
    Error(String),
}

fn run_case(
    workspace: &mut Workspace,
    kind: Kind,
    id: &str,
    options: &TestOptions,
    case: &TestCase,
) -> CaseResult {
    let result = |outcome, reason: Option<String>, detail: Option<String>| CaseResult {
        id: case.id.clone(),
        outcome,
        reason,
        detail,
        covers: case.covers.clone(),
        tags: case.tags.clone(),
    };
    if let Some(reason) = &case.skip {
        return result(Outcome::Skip, Some(reason.clone()), None);
    }
    let expect = case
        .expect
        .as_ref()
        .expect("validated when the file was loaded");
    let verdict = if case.check {
        run_check(workspace, kind, id, &options.schemas, expect)
    } else {
        run_query(
            workspace,
            kind,
            id,
            &options.schemas,
            options.own,
            case.query
                .as_deref()
                .expect("validated when the file was loaded"),
            expect,
        )
    };
    match (&case.xfail, verdict) {
        (None, Verdict::Pass) => result(Outcome::Pass, None, None),
        (None, Verdict::Fail(detail)) => result(Outcome::Fail, None, Some(detail)),
        (None, Verdict::Error(detail)) => result(Outcome::Error, None, Some(detail)),
        (Some(reason), Verdict::Pass) => result(
            Outcome::Xpass,
            Some(reason.clone()),
            Some("expected to fail, but passed: the stated reason may be out of date".into()),
        ),
        (Some(reason), Verdict::Fail(detail) | Verdict::Error(detail)) => {
            result(Outcome::Xfail, Some(reason.clone()), Some(detail))
        }
    }
}

fn run_check(
    workspace: &mut Workspace,
    kind: Kind,
    id: &str,
    schemas: &[String],
    expect: &Expect,
) -> Verdict {
    let outcome = match kind {
        Kind::Model => workspace.check_model_id(id, schemas).map(|_| ()),
        Kind::Schema => workspace.check_schema_id(id).map(|_| ()),
        Kind::Viewpoint => {
            return Verdict::Error("a viewpoint cannot be the target of a check test".into());
        }
    };
    let want = expect.accepted.expect("validated when the file was loaded");
    match (outcome, want) {
        (Ok(()), true) => Verdict::Pass,
        (Ok(()), false) => {
            Verdict::Fail("expected the target to be rejected, but it was accepted".into())
        }
        (Err(found), true) => Verdict::Fail(format!(
            "expected the target to be accepted, but it was rejected: {}",
            summarise(&found, 3)
        )),
        (Err(found), false) => match &expect.message {
            Some(text)
                if !found
                    .diagnostics
                    .iter()
                    .any(|d| d.message.contains(text.as_str())) =>
            {
                Verdict::Fail(format!(
                    "rejected, but no diagnostic contains {text:?}: {}",
                    summarise(&found, 3)
                ))
            }
            _ => Verdict::Pass,
        },
    }
}

fn run_query(
    workspace: &mut Workspace,
    kind: Kind,
    id: &str,
    schemas: &[String],
    own: bool,
    sparql: &str,
    expect: &Expect,
) -> Verdict {
    let answer = match workspace.query_id(
        kind,
        id,
        schemas,
        &QueryRequest {
            sparql: sparql.to_string(),
            own,
            edges: false,
            prefixes: None,
        },
    ) {
        Ok(answer) => answer,
        Err(found) => return Verdict::Error(summarise(&found, 3)),
    };
    judge(&answer, expect)
}

/// Compares what a query returned with what the test expects.
fn judge(answer: &QueryAnswer, expect: &Expect) -> Verdict {
    match &answer.outcome {
        QueryOutcome::Boolean(got) => match expect.ask {
            Some(want) if want == *got => Verdict::Pass,
            Some(want) => Verdict::Fail(format!(
                "expected the ASK to answer {want}, it answered {got}"
            )),
            None => Verdict::Fail("the query is an ASK, but the test expects rows".into()),
        },
        QueryOutcome::Rows { variables, rows } => {
            if expect.ask.is_some() {
                return Verdict::Fail("the test expects an ASK, but the query is a SELECT".into());
            }
            if let Some(n) = expect.count {
                return if rows.len() == n {
                    Verdict::Pass
                } else {
                    Verdict::Fail(format!("expected {n} rows, got {}", rows.len()))
                };
            }
            if expect.empty == Some(true) && !rows.is_empty() {
                return Verdict::Fail(format!(
                    "expected no rows, got {}: {}",
                    rows.len(),
                    show_rows(answer, rows.iter().collect::<Vec<_>>().as_slice(), 5)
                ));
            }
            if expect.empty == Some(false) && rows.is_empty() {
                return Verdict::Fail("expected some rows, got none".into());
            }
            let Some(expected) = &expect.rows else {
                return Verdict::Pass;
            };
            let expected = match normalise(expected, variables) {
                Ok(expected) => expected,
                Err(message) => return Verdict::Error(message),
            };
            compare_rows(answer, &expected, rows, expect.ordered)
        }
    }
}

/// An expected row as `(column, text)` pairs to compare.
type Wanted = Vec<(usize, String)>;

fn normalise(rows: &[ExpectedRow], variables: &[String]) -> Result<Vec<Wanted>, String> {
    rows.iter()
        .map(|row| match row {
            ExpectedRow::One(value) => {
                if variables.len() == 1 {
                    Ok(vec![(0, value.text())])
                } else {
                    Err(format!(
                        "an expected row is a bare value, but the query returns {} columns ({}); \
                         write the row as a list or a map",
                        variables.len(),
                        variables.join(", ")
                    ))
                }
            }
            ExpectedRow::List(values) => {
                if values.len() == variables.len() {
                    Ok(values.iter().enumerate().map(|(i, v)| (i, v.text())).collect())
                } else {
                    Err(format!(
                        "an expected row has {} values, but the query returns {} columns ({})",
                        values.len(),
                        variables.len(),
                        variables.join(", ")
                    ))
                }
            }
            ExpectedRow::Map(named) => named
                .iter()
                .map(|(name, value)| {
                    variables
                        .iter()
                        .position(|v| v == name)
                        .map(|i| (i, value.text()))
                        .ok_or_else(|| {
                            format!(
                                "an expected row names ?{name}, which the query does not select ({})",
                                variables.join(", ")
                            )
                        })
                })
                .collect(),
        })
        .collect()
}

fn cell_matches(want: &str, cell: &Option<Cell>, answer: &QueryAnswer) -> bool {
    match cell {
        Some(Cell::Iri(iri)) => want == iri || want == answer.compact(iri),
        Some(other) => want == other.text(),
        None => want.is_empty(),
    }
}

fn row_matches(want: &Wanted, row: &[Option<Cell>], answer: &QueryAnswer) -> bool {
    want.iter().all(|(i, text)| {
        row.get(*i)
            .is_some_and(|cell| cell_matches(text, cell, answer))
    })
}

fn compare_rows(
    answer: &QueryAnswer,
    expected: &[Wanted],
    rows: &[Vec<Option<Cell>>],
    ordered: bool,
) -> Verdict {
    if ordered {
        if expected.len() != rows.len() {
            return Verdict::Fail(format!(
                "expected {} rows, got {}: {}",
                expected.len(),
                rows.len(),
                show_rows(answer, &rows.iter().collect::<Vec<_>>(), 10)
            ));
        }
        for (i, (want, row)) in expected.iter().zip(rows).enumerate() {
            if !row_matches(want, row, answer) {
                return Verdict::Fail(format!(
                    "row {} differs: expected {}, got {}",
                    i + 1,
                    show_wanted(want),
                    show_row(answer, row)
                ));
            }
        }
        return Verdict::Pass;
    }
    let mut unused: Vec<&Vec<Option<Cell>>> = rows.iter().collect();
    let mut missing: Vec<&Wanted> = Vec::new();
    for want in expected {
        match unused.iter().position(|row| row_matches(want, row, answer)) {
            Some(i) => {
                unused.remove(i);
            }
            None => missing.push(want),
        }
    }
    if missing.is_empty() && unused.is_empty() {
        return Verdict::Pass;
    }
    let mut parts = Vec::new();
    if !missing.is_empty() {
        parts.push(format!(
            "missing {}: {}",
            missing.len(),
            clip(missing.iter().map(|w| show_wanted(w)).collect(), 10)
        ));
    }
    if !unused.is_empty() {
        parts.push(format!(
            "unexpected {}: {}",
            unused.len(),
            show_rows(answer, &unused, 10)
        ));
    }
    Verdict::Fail(parts.join("; "))
}

fn show_wanted(want: &Wanted) -> String {
    format!(
        "[{}]",
        want.iter()
            .map(|(_, t)| t.as_str())
            .collect::<Vec<_>>()
            .join(" | ")
    )
}

fn show_row(answer: &QueryAnswer, row: &[Option<Cell>]) -> String {
    format!(
        "[{}]",
        row.iter()
            .map(|cell| match cell {
                Some(Cell::Iri(iri)) => answer.compact(iri),
                Some(other) => other.text(),
                None => String::new(),
            })
            .collect::<Vec<_>>()
            .join(" | ")
    )
}

fn show_rows(answer: &QueryAnswer, rows: &[&Vec<Option<Cell>>], limit: usize) -> String {
    clip(rows.iter().map(|r| show_row(answer, r)).collect(), limit)
}

fn clip(mut items: Vec<String>, limit: usize) -> String {
    let more = items.len().saturating_sub(limit);
    items.truncate(limit);
    let mut out = items.join(", ");
    if more > 0 {
        out.push_str(&format!(" … and {more} more"));
    }
    out
}

fn summarise(found: &DiagnosticDocument, limit: usize) -> String {
    clip(
        found
            .diagnostics
            .iter()
            .map(|d| d.message.replace('\n', " ").trim().to_string())
            .collect(),
        limit,
    )
}

// ---------------------------------------------------------------------------
// Finding and loading the files
// ---------------------------------------------------------------------------

fn is_test_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    [".test.yaml", ".test.yml", ".test.json"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

/// The test files `entries` name, in the order given (a directory's or glob's files sorted).
fn find_test_files(entries: &[String]) -> Result<Vec<PathBuf>, DiagnosticDocument> {
    let cwd = std::env::current_dir().map_err(|e| single(format!("no working directory: {e}")))?;
    let mut out: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let path = cwd.join(entry);
        let found: Vec<PathBuf> = if entry.contains(['*', '?']) {
            let mut files: Vec<PathBuf> = crate::model::library::glob(&path)
                .into_iter()
                .filter(|p| is_test_file(p))
                .collect();
            files.sort();
            files
        } else if path.is_dir() {
            let mut files: Vec<PathBuf> = std::fs::read_dir(&path)
                .map_err(|e| single(format!("could not read {entry}: {e}")))?
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_file() && is_test_file(p))
                .collect();
            files.sort();
            files
        } else if path.is_file() {
            vec![path]
        } else {
            return Err(single(format!("no test file or directory {entry:?}")));
        };
        if found.is_empty() {
            return Err(single(format!(
                "{entry:?} matches no test files (named `*.test.yaml`, `.yml` or `.json`)"
            )));
        }
        for file in found {
            if !out.contains(&file) {
                out.push(file);
            }
        }
    }
    Ok(out)
}

/// Loads and validates every test file, reporting everything wrong at once.
fn load_test_files(entries: &[String]) -> Result<Vec<(PathBuf, TestFile)>, DiagnosticDocument> {
    let mut problems = DiagnosticDocument::default();
    let mut loaded = Vec::new();
    for path in find_test_files(entries)? {
        match load_document::<TestFile>(&path) {
            Err(e) => problems.push(Diagnostic::new(e.to_string())),
            Ok(file) => {
                let mut seen = BTreeSet::new();
                let mut bad = false;
                for case in &file.tests {
                    if !seen.insert(case.id.clone()) {
                        problems.push(Diagnostic::new(format!(
                            "{}: test id {:?} is used twice",
                            path.display(),
                            case.id
                        )));
                        bad = true;
                    }
                    if let Some(why) = case.problem() {
                        problems.push(Diagnostic::new(format!(
                            "{}: test {:?} {why}",
                            path.display(),
                            case.id
                        )));
                        bad = true;
                    }
                }
                if !bad {
                    loaded.push((path, file));
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(loaded)
    } else {
        Err(problems)
    }
}

fn single(message: impl Into<String>) -> DiagnosticDocument {
    DiagnosticDocument::from_iter([Diagnostic::new(message)])
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

fn render_text(report: &Report) -> String {
    let mut out = format!("target: {}\n", report.target);
    for suite in &report.suites {
        out.push_str(&format!(
            "\n{} ({})\n",
            suite.id.as_deref().unwrap_or(&suite.file),
            suite.file
        ));
        for t in &suite.tests {
            let word = t.outcome.word().to_uppercase();
            out.push_str(&format!("  {word:<6} {}", t.id));
            if let Some(reason) = &t.reason {
                out.push_str(&format!(" — {reason}"));
            }
            out.push('\n');
            if !matches!(t.outcome, Outcome::Pass | Outcome::Skip)
                && let Some(detail) = &t.detail
            {
                for line in detail.lines() {
                    out.push_str(&format!("           {line}\n"));
                }
            }
        }
    }
    let s = &report.summary;
    out.push_str(&format!(
        "\n{}: {} tests — {} passed, {} failed, {} errors, {} expected failures, {} unexpected passes, {} skipped\n",
        if report.ok { "ok" } else { "FAILED" },
        s.total, s.pass, s.fail, s.error, s.xfail, s.xpass, s.skip
    ));
    out
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn render_junit(report: &Report) -> String {
    let s = &report.summary;
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str(&format!(
        "<testsuites name=\"gulliver test {}\" tests=\"{}\" failures=\"{}\" errors=\"{}\" skipped=\"{}\">\n",
        xml(&report.target),
        s.total,
        s.fail + s.xpass,
        s.error,
        s.skip + s.xfail
    ));
    for suite in &report.suites {
        let name = suite.id.as_deref().unwrap_or(&suite.file);
        let count = |f: fn(&CaseResult) -> bool| suite.tests.iter().filter(|t| f(t)).count();
        out.push_str(&format!(
            "  <testsuite name=\"{}\" file=\"{}\" tests=\"{}\" failures=\"{}\" errors=\"{}\" skipped=\"{}\">\n",
            xml(name),
            xml(&suite.file),
            suite.tests.len(),
            count(|t| matches!(t.outcome, Outcome::Fail | Outcome::Xpass)),
            count(|t| t.outcome == Outcome::Error),
            count(|t| matches!(t.outcome, Outcome::Skip | Outcome::Xfail)),
        ));
        for t in &suite.tests {
            out.push_str(&format!(
                "    <testcase classname=\"{}\" name=\"{}\"",
                xml(name),
                xml(&t.id)
            ));
            let detail = xml(t.detail.as_deref().unwrap_or(""));
            let reason = xml(t.reason.as_deref().unwrap_or(""));
            match t.outcome {
                Outcome::Pass => out.push_str("/>\n"),
                Outcome::Fail => out.push_str(&format!(
                    ">\n      <failure message=\"{}\">{detail}</failure>\n    </testcase>\n",
                    xml(first_line(t.detail.as_deref().unwrap_or("failed")))
                )),
                Outcome::Error => out.push_str(&format!(
                    ">\n      <error message=\"{}\">{detail}</error>\n    </testcase>\n",
                    xml(first_line(t.detail.as_deref().unwrap_or("error")))
                )),
                Outcome::Xpass => out.push_str(&format!(
                    ">\n      <failure message=\"unexpected pass: {reason}\">{detail}</failure>\n    </testcase>\n"
                )),
                Outcome::Skip => out.push_str(&format!(
                    ">\n      <skipped message=\"{reason}\"/>\n    </testcase>\n"
                )),
                Outcome::Xfail => out.push_str(&format!(
                    ">\n      <skipped message=\"expected failure: {reason}\"/>\n    </testcase>\n"
                )),
            }
        }
        out.push_str("  </testsuite>\n");
    }
    out.push_str("</testsuites>\n");
    out
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("")
}
