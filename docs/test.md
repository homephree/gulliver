# Testing a model: `gulliver test`

`gulliver test` runs **test files** against a model or a schema and says which tests pass. A test is a
SPARQL query with the answer you expect, or a check of the target with the verdict you expect. It
is how you write down what a model is supposed to say, keep that next to the model, and find out when
it stops being true.

```
gulliver test @riverside --tests tests/epr-change.test.yaml
gulliver test @riverside --tests tests/ --tag deployment --format text
gulliver test model.yaml --tests 'tests/**/*.test.yaml' --format junit > results.xml
```

## A test file names no target

This is the one idea to hold on to. A test file says nothing about which model, schema or library
it runs against. The target is given on the command line, as for `query` and `check`, so **the same
test file runs against any number of model configurations**: a baseline, a change set that retracts
something, a scenario, another language's version of the same world. Tests are never bound to one
of them.

What a test can say is therefore in the terms the target supplies. A query uses the target's
`schemas:` and `imports:` labels as prefixes (`default:` is its default schema; `:` its own
namespace), exactly as `gulliver query` does (`gulliver doc query`). Run against a model whose
vocabulary lacks the terms, a test fails or errors, which is usually what you wanted to know.

## The file

`*.test.yaml` (or `.yml`, `.json`). Unknown fields are an error.

```yaml
id: epr-change                          # optional: a name for reports
description: ...                         # optional
about: "problems/epr-change"             # optional free text: what these tests came from
tests:
  - id: live-support-gap
    description: ...                     # optional
    covers: [question-live-support-gap]  # optional free-text ids: what this is evidence for
    tags: [deployment]
    rationale: "why this query, and what it had to stretch"   # optional
    query: |                             # a SPARQL SELECT or ASK, over the target
      SELECT ?answer WHERE { ... }
    expect:
      rows: [[Information Governance]]
  - id: model-is-sound
    check: true                          # check the target, as `gulliver check` does
    expect: {accepted: true}
  - id: exchange-without-standard
    query: ...
    expect: {empty: true}
    xfail: "this language's exchange cannot carry a standard"
  - id: needs-deployments
    skip: "waiting for a model that has them"
```

A file can hold any number of tests, and each carries its query, so there are no separate query
files. `id`s are unique within a file. `covers`, `about` and `rationale` are carried into the report
and otherwise not interpreted: they are how a test is traced to what it is evidence for.

### Actions

Exactly one of:

- `query:` — a SPARQL SELECT or ASK.
- `check: true` — check the target (a model, or a schema), as `gulliver check` does.

### Expectations

`expect:` says exactly one of these:

| | for | passes when |
|---|---|---|
| `rows: [...]` | a SELECT | the rows match |
| `count: n` | a SELECT | it returns `n` rows |
| `empty: true` / `false` | a SELECT | it returns none / some |
| `ask: true` / `false` | an ASK | it answers so |
| `accepted: true` | `check` | the target passes its check |
| `accepted: false` | `check` | the target fails its check |

**Rows.** Each expected row is a **list** (values by column position, all columns), a **map**
(`{answer: Record Management}`, values by variable; only the named columns are compared) or a **bare
value** (for a query with one column). Rows are compared as a **set**, in any order, with duplicates
counted, unless you add `ordered: true`. A cell that is an IRI matches either its full IRI or its
`prefix:local` form. Numbers and booleans are compared as their text.

**Rejection.** `accepted: false` may add `message: text`: some diagnostic must contain it.

### Skipped and expected failures

- `skip: reason` — not run. It does not fail the run.
- `xfail: reason` — an **expected failure**. If the test fails or errors it is recorded as `xfail`,
  with the reason, and does not fail the run. If it **passes**, it is reported as `xpass` and
  **does fail the run**: the claim that it fails is out of date. This is how "this language cannot say X"
  is written down as a finding rather than a broken build.

## Outcomes

| outcome | meaning | fails the run? |
|---|---|---|
| `pass` | the expectation held | no |
| `fail` | the query ran and the expectation did not hold | **yes** |
| `error` | the query did not parse, or the check could not run, or the expectation does not fit the query's columns | **yes** |
| `skip` | stated `skip:` | no |
| `xfail` | expected failure, and it failed | no |
| `xpass` | expected failure, and it passed | **yes** |

Exit status is non-zero if any test is `fail`, `error` or `xpass`. A test file that is badly written
(no action, two expectations, a duplicate id, an unknown field) is refused before anything runs, with
every problem listed.

## The command

```
gulliver test <target> --tests <file|dir|glob>... [--tag <tag>]... [--format yaml|text|junit]
              [--own] [--library <entry>]... [--schema <id>]...
```

- `<target>` is a model or a schema, a file or `@id` — one, as for `query`. Run the command once per
  configuration to test several.
- `--tests` is required and repeatable. A directory means the `*.test.*` files in it; a glob
  (`*`, `?`, `**`) means the matching `*.test.*` files. Files run in the order given; a directory's
  or glob's files, sorted. Test files are found by path, not by id, because a test file is not part
  of any model.
- `--tag` runs only tests with one of the given tags.
- `--own` queries only the target's own parts, none of what it imports.
- `--format`: `yaml` (default) a summary, then each suite and test with its outcome, reason and
  detail; `text` one line per test; `junit` XML for CI.

## What is not here

- Running a test against a **changed** target as an option of `test`. A change set that imports the
  baseline already does it as a model: `retract:` leaves out an element, `unset:` a property or one
  value, `unlink:` one link (`gulliver doc yaml-model`).
- Checking that a test is **stale** against the text it was derived from.
- Running against several targets in one call, caching results, or producing a results model.
