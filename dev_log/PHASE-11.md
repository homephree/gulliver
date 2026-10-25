# Phase 11 — `gulliver test`: test files run against any model

**Built** (0.11.0); written before the code. Replaces the `model --test <fixture>` stub, and takes the `test`
command that `PHASE-10.md` 10a reserved for rule sets. (Rule sets, if they are built, can compile to the
test cases below: a rule is a query that should return no violators.)

## Why

`query` answers a question; nothing records what the answer *should* be. The expected result lives
in whatever script runs the query, so anything that asks "does this model still say what we claim?"
— a fitness check, a regression, a comparison of modelling languages — needs glue code, and the claim
cannot be kept next to the model it is about, reviewed, or traced to where it came from.

## The decision that shapes everything

**A test file is independent of the model and schema it runs against.** It names no schema, no
model, no library. The target is given on the command line, as for every other command, so one test
file runs against any number of model configurations (a baseline, a change set, a scenario, another
language's version of the same world) and the tests are never bound to one of them.

```
gulliver test @riverside-uaf --tests tests/epr-change.test.yaml
gulliver test @riverside-hslite --tests 'tests/**/*.test.yaml' --tag deployment
```

What a test can say therefore stays in terms the target supplies: queries use the target's
`schemas:`/`imports:` labels as prefixes (`default:` is its default schema), exactly as `query` does.
A test written for one family of models will run on another only if that vocabulary is there; if it
is not, the test fails or errors, which is the point.

## The file

`*.test.yaml` (or `.yml`, `.json`), strict like every other file: an unknown field is an error.

```yaml
id: epr-change.uaf                       # optional: a name for reports
description: ...                          # optional
about: "problems/epr-change"              # optional, free text: what these were derived from
tests:
  - id: live-support-gap
    description: ...                      # optional
    covers: [question-live-support-gap]   # optional: what this test is evidence for (free text ids)
    tags: [deployment]
    rationale: "..."                      # optional: why this query, what was stretched
    query: |                              # a SPARQL SELECT or ASK, over the target
      SELECT ?answer WHERE { ... }
    expect:
      rows: [[Information Governance]]    # a set, unless `ordered: true`; see below
  - id: model-is-sound
    check: true                           # check the target (model or schema)
    expect: {accepted: true}
  - id: exchange-without-standard
    query: ...
    expect: {empty: true}
    xfail: "UAF's exchange cannot carry a data category"
  - id: not-yet
    skip: "needs a model with deployments"
```

**An action** is `query:` or `check: true` (exactly one, unless the test is skipped).

**Expectations** (exactly one kind per test):

| `expect:` | for | passes when |
|---|---|---|
| `rows: [...]` (+ `ordered: true`) | a SELECT | the rows match. A row is a list (by column position), a map (`{answer: X}`, by variable; only the named columns are compared) or a scalar (one-column queries). A set by default |
| `count: n` | a SELECT | it returns `n` rows |
| `empty: true` | a SELECT | it returns none |
| `ask: true\|false` | an ASK | it answers so |
| `accepted: true` | `check` | the target passes its check |
| `accepted: false` (+ `message: text`) | `check` | the target fails its check (and a diagnostic contains `text`) |

An IRI cell matches either its full IRI or its `prefix:local` form.

**Outcomes:** `pass`, `fail`, `error` (the query, or the check, could not run), `skip` (stated
`skip:`), `xfail` (an *expected* failure: `xfail:` states why, and a test that fails or errors is
then recorded, not reported), and `xpass` (an `xfail` test that passed: the claim that it fails is
out of date, so it is a failure of the run). Expected failures are first-class because modelling
a language that cannot say something is a finding, not a broken build.

**Exit status:** non-zero if any test is `fail`, `error` or `xpass`. `xfail` and `skip` do not
fail a run.

## The command

`gulliver test <target> --tests <file|dir|glob>... [--tag <t>]... [--format yaml|text|junit]
[--own] [--library <entry>]... [--schema <id>]...`

- One target, as `query`: a model or schema, a file or `@id`.
- `--tests` is required and repeatable; a directory means its `*.test.*` files; paths, not ids,
  because a test file is not part of any model.
- `--tag` keeps the tests with any of the given tags.
- Output: YAML (default; a `summary`, then each suite and test with its outcome, reason and
  detail), `text` for a person, `junit` for CI.

## Deliberately not here

- **Mutation of the target** (leave out a fact, then run the test). Element-level mutation already
  works as a change-set model that imports the baseline and `retract:`s; leaving out one *property*
  needs `retract` at property level, which does not exist. A later phase.
- **Provenance staleness** (a test records the hash of the text it was derived from, and a run
  reports `stale`). The `covers`/`about` fields carry the link now; checking it is later.
- **A results model** (running tests produces a model that can itself be queried), and caching by
  input hash.
- **Running several targets in one call.** Run the command once per target.

## Code

`src/testing.rs`: `TestFile`/`TestCase` (strict, serde), validation, `run_test_command`, the
three renderers. `command.rs`: one `COMMANDS` row. `docs/test.md` → `gulliver doc test`.
Tests: `tests/test_command.rs`, over the existing `hospital-baseline` fixture.
