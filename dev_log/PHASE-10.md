# Phase 10 — Analysis tools: rules, impact, diff, matrices

**Roadmap items 10 (rewritten), 14, 15, 16.** A plan. **`query` (10-0 below) is
built; the rest is not.** Written
after using Gulliver on a large real model held in the separate resource
repository: the tool could *draw* and *check conformance* well, but could not
answer the questions an architect asks next — "is this complete?", "what does
changing this touch?", "how do these two states differ?", "which things map to
which?". This phase adds those, in domain-neutral form. Nothing here names a
particular framework, organisation or sector, and nothing below should: the
examples use the neutral fixture vocabulary (`archlang`).

## 10-0. `gulliver query` — built

SPARQL is the common substrate for this phase: oxigraph already embeds it, the
store is RDF, absence checks ("has no X") are one `FILTER NOT EXISTS`, and agents
write it well. `gulliver query <target> (--sparql <text> | --file <path>)` runs a
SELECT or ASK over a target's resolved view (`docs/query.md` is the user-facing
account; `model/workspace/query.rs` the code). Decisions made while building it:

- **Prefixes are the id mechanism.** Each `schemas:`/`imports:` label of the
  target is a SPARQL prefix for that id's namespace, `:` is the target's own, and
  only `gul:`, `rdf:`, `rdfs:`, `xsd:`, `sh:` are built in. Nothing about a
  particular schema is known to the tool. A schema target is its own `default:`.
- **The dataset is the view, not the store.** Own parts + imports − retractions
  (`--own` for the first only) + the schemas used. The default graph is a **merged,
  de-duplicated copy** built per query and dropped after, because a union of
  part graphs double-counts a triple two parts both assert (compatible collisions
  are legal) — found by a test, not by design. Part graphs stay available as named
  graphs for provenance (`GRAPH ?g`); an id that retracts has one resolved graph.
- **`--edges`** derives direct `?source <RelationshipType> ?target` triples into
  that same merged graph, so a relationship can be followed with a property path.
  Opt-in, so a bare `?s ?p ?o` stays honest. This is most of **10b** (impact):
  directed, relationship-filtered reachability is a path query.
- **Read-only by construction:** SELECT and ASK only; no `FROM`/`FROM NAMED`; no
  `SERVICE` (the HTTP client is compiled out).
- **Parse errors are rewritten** to line, column, the quoted line, and — for an
  unknown prefix — the prefixes available. The parser's own message lists every
  acceptable token.
- **A name that occurs nowhere is warned about**, with a "did you mean" taken from
  another prefix or a close spelling (`unknown_term_warnings`). It checks names
  against the *data* (is it in the merged view?), not the schema's declarations,
  so a declared-but-unused class does not warn. A rule set's `check` (10a) can
  still verify terms against the schemas themselves.

`CONSTRUCT`/`DESCRIBE` are refused until something needs a graph out.

Built alongside, because they follow from it:

- **`view --select <sparql>` / `--select-file`** — a SELECT chooses which elements are drawn
  (binding `?e`, else its first variable), with the other filters still applied. This is the
  useful half of Roadmap 8c (SPARQL-based selection); `RawSelection.only` carries the set.
- **`--file -` / `--select-file -` read the query from standard input** on the command line
  only (`main.rs` rewrites the pair to `--sparql`/`--select`); at the REPL, stdin is the prompt.
- **REPL Tab completion of ids** (`@…`, `kind:@…`, `--viewpoint`, `--schema`) from the library
  *index*, cached for a few seconds. Every command still opens a fresh `Workspace` (reads each
  selected file's header, ingests only the ids it needs): ~30 ms for a library of ~75 files.

## Revisions this makes to 10a/10b

- **10a rules compile to SPARQL.** The fixed forms (`has`, `has_property`,
  `forbid`) become sugar over one evaluation path, and `--explain` can print the
  query a form became. A rule's contract is SHACL-SPARQL-shaped so rules stay
  portable: it binds `?this` (the violating element), with optional `?message` and
  `?value`; `for:` pre-binds `?this` over a class's instances; `where:` is just the
  pattern and the tool wraps the `SELECT`; a full `sparql:` field remains for
  anything else. The earlier "no SPARQL" stance (below) is superseded.
- **Rule ids** are addressed `ruleset-id#rule-id`; reports show that.
- **10b** needs only the report command (`impact`) and a path-reporting helper;
  `view --via/--direction` is probably unnecessary now.

## Principles carried over

- **One validation path.** `checks::check_schema`/`check_model` alone decide
  whether data *conforms to its schema*. Rules (10a) say what an author
  *expects* of the data — completeness, coverage — and are reported separately,
  never as conformance. Do not blur the two.
- **Id-based, found on the library.** New file kinds are found by id like
  schemas, models and viewpoints; a rule set is not path-addressed.
- **Immutable, derived.** Every command here is a pure reader over resolved
  views. Nothing writes a model.
- **One command table.** Each new command is one `command::COMMANDS` row, so
  the CLI, REPL and MCP get it together, with docs and help generated from the
  same row.
- **No decision framework in the tool.** Scoring, weighting and option
  appraisal are *content*, and live in a resource library as a schema plus
  rules. Gulliver supplies the mechanisms (compare, trace, assert), not the
  method.

## 10a. Rule sets (fitness tests) — replaces the `--test` stub

> **Update:** the `--test` stub is gone and a `gulliver test` command exists, built for
> *test files* (`PHASE-11.md`): queries with expected rows and checks with expected verdicts, run
> against whatever target the command line names. Rule sets below are not built. If they are, each
> rule is a query that should return no violators — a test case — so they should compile to that
> format rather than add a second runner; the command line below would change accordingly.

`model --test <fixture>` was a stub. It was to be replaced by a command and a
file kind.

**A rule set** is `*.rules.<ext>`, found by id:

```yaml
id: completeness
title: "Every performer is realised"
schemas: [default:@archlang]           # as a viewpoint's
rules:
  - id: performers-realised
    description: "A performer with nothing to run it is a gap."
    severity: error                     # error (default) | warning
    for: Performer                      # a class, with its descendants
    has: {relationship: realises, direction: in, from: System, min: 1}
  - id: sourced
    for: [Performer, System]
    has_property: {name: source, min: 1}
```

Forms (a deliberately small, fixed set — see "Not yet"):

| form | reads as |
|---|---|
| `has: {relationship, direction: out\|in, to\|from: Class?, min, max}` | each `for` element has between `min` and `max` such relationships (defaults: min 1) |
| `has_property: {name, min, max}` | each has that many values of the property |
| `forbid: <either of the above>` | shorthand for `max: 0` |

**Command:** `gulliver test <target>... [--rules <id>]... [--format yaml|text]`.
Target is a model (file, glob, `@id`); rules are named explicitly, since which
expectations apply is the author's choice. Output: per rule, the number of
elements checked and the list of violators (element id, the part file that
declares it), grouped by severity. Exit status is non-zero if any `error`
rule is violated. A rule that names a class or relationship its schemas lack is
a *rule set* error, as for a viewpoint (`check @<rules-id>` reports it).

**Implementation:** `model::rules` (`RulesSource`, `Kind::Rules` in
`model::files`), `workspace/rules.rs` evaluating against the id's resolved view
with `quads_for_pattern` and `class_and_descendants`, exactly as `check_model`
does — no SPARQL. `run_test_command` in `lib.rs`; `Command::Test`; MCP tool
`test`. `model --test` and its stub plumbing in `command.rs` go.

**Tests:** fixtures over `archlang` in `tests/rules_command.rs` — a rule that
passes, one that fails with named violators, severity and exit status,
descendants, `in` versus `out`, an unknown class reported by `check`,
violations naming the right part file when a model spans several.

**Docs:** new `gulliver doc rules`; `docs/library.md` (file kinds);
`docs/interactive.md` (the command).

**Gap and coverage analysis is this item**, not a separate tool: "everything of
kind X has a relationship to Y" and "everything has a source/owner" are rules,
and a per-class count of passes and failures is the coverage report.

## 10b. Impact analysis

"What does this touch?" is directed, relationship-filtered reachability from one
or more elements. `view --focus/--depth` already walks the graph but ignores
direction and relationship type. Extend it, then add a report command over the
same extraction:

- `view … --focus <id> --via <rel>... --direction out|in|both --depth <n>` —
  `Selection` gains `via` and `direction`; `view::reachable` takes them. Drawn
  like any view, in any format. Default (`both`, no `--via`) is today's behaviour.
- `gulliver impact <target> <id>... [--via <rel>]... [--direction …] [--depth <n>]
  [--type <T>]...` — the same walk, reported as a list by hop and by type with
  the relationship chain to each element, as YAML or text. `--type` filters what
  is *listed*, not what is traversed.

Both are pure functions of the resolved view. Tests: direction, `--via`, depth,
cycles (the `visited` set; a cycle terminates and is not reported twice), and a
change set's retraction removing a path.

## 10c. Diff

`gulliver diff <a> <b>` — what differs between two states.

- **Inputs:** two models, or two schemas (targets as everywhere). Each resolves to
  its view (own parts ∪ imports − retractions); the comparison is the set
  difference of the two views' quads, by element IRI — model arithmetic from
  `RDF wrapping design.md`.
- **Output:** added, removed and changed elements (changed = same IRI, different
  property values, both values shown), added and removed relationships,
  grouped by type, with counts. `--format yaml|text`. `--type` narrows.
- **Meaningful when the IRIs line up:** a base and a change set that imports it,
  or two change sets on one base — which is what `imports:`/`retract:` is for.
  Two unrelated models share no IRIs, so everything differs; say so in the
  output rather than print a wall of noise.
- **10c2, drawing it:** `view <b> --diff <a>` styles nodes and edges as added,
  removed or changed in DOT, Mermaid and HTML (`ViewNode` gains a `status`). The
  text format already carries it as a field.
- Schema diff reports added/removed/changed classes, properties and
  relationship types, flagging what would break existing models (a removed or
  tightened term).

## 10d. Matrix output

Some views are tables, not graphs: rows of one kind, columns of another, a cell
where a relationship connects them (traceability, responsibility, coverage).

- `view … --format matrix --rows <Type> --cols <Type> [--via <rel>]...` — a
  Markdown table; each cell lists the relationship types between that row and
  column element (blank when none). `--format csv` for spreadsheets; HTML renders
  a table. Built from the same `ViewGraph`, so `--own`, `--viewpoint`,
  `--type`, `--focus` all still apply.
- A viewpoint may carry `matrix: {rows: [Class], columns: [Class], via: [Rel]}`
  so a saved view can be a table.
- Orientation: relationships are directed; a cell shows a row→column
  relationship, and `--either` also shows column→row.

## Small items that ride along

- A viewpoint field `detail_properties:` (today only the command's flag), so a
  viewpoint can say which documentation to list with its items.
- `gulliver list` shows rule sets with their titles, as it does viewpoints.
- `--explain` for `test`: which rule set (and file) each rule came from.

## Order and commits

10a → 10b → 10c → 10d. Each is its own commit with its tests and docs, gated by
`cargo fmt --check`, `cargo clippy --all-targets`, `cargo test`, and updates
`CLAUDE.md` when it lands (not before). 10a first: it has the most reuse of
existing check machinery and turns the stub into something real; 10c needs
10b's directed traversal only for its drawing step.

## Not yet (decisions deferred, with the trigger to revisit)

- **General selection (Roadmap 8c, SPARQL).** The fixed rule forms are chosen to
  be checkable without a query language. If real rule sets keep needing "…whose
  related element has property P", revisit 8c rather than growing the forms
  ad hoc.
- **Numeric comparison** between property values or across elements. Needs a
  stated number type in the schema first; today values are strings.
- **Decision support** (criteria, weights, options): content in a resource
  library using rules and diff, not a tool feature.
- **Simulation** (Roadmap 13).

## Open questions

- File kind spelling: `*.rules.*` (preferred: it says what it is) versus
  `*.test.*` (matches the command).
- Should `check` run rule sets named in a model, or only `test`? Preferred: only
  `test`, to keep the conformance path single.
- Do rule sets apply to schemas too ("every class has a description")? Plausible,
  and the same machinery; defer until a model-side use is working.
