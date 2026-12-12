# Viewpoints

A **viewpoint** is a saved selection for `gulliver view`: which classes and
relationship types one kind of view shows, and a description of what that view
is for. Architecture frameworks define such views — a viewpoint such as
*Operational* crossed with an aspect such as *Structure* — and a viewpoint file
turns one into something you can reuse on any model written against the same
schema.

```
gulliver view @my-model --viewpoint ops-connectivity --format mermaid
```

keeps only the performers and the exchanges between them, whatever else the
model holds. `--type` and `--focus` still narrow the result further.

## Finding the right one

Not sure which viewpoint fits? Ask the model:

```
gulliver view @my-model --viewpoints
```

lists every viewpoint on the library that applies to it — written against schemas
the model uses — with its `title`, its `description`, and how many nodes and edges
it would draw of *this* model (zeroes are shown, so an empty view is no surprise).
Pick an id and use it: `gulliver view @my-model --viewpoint ops-connectivity`.
`gulliver list` shows every viewpoint's title and the schema it is written
against, and every model's schemas, which is how to see what could apply to what.

A viewpoint also works on a **schema**: `gulliver view @my-schema --viewpoint
ops-connectivity` draws the classes the viewpoint selects (and their `extends`
edges) and the relationship types it lists, and `gulliver view @my-schema
--viewpoints` lists those whose `schemas` are the schema or something it imports.
That is how to show what a viewpoint *means* before any model uses it.

## The file

A viewpoint is a `*.viewpoint.yaml` (or `.yml`/`.json`) file on the library
path. It is not RDF and is never ingested.

```yaml
id: ops-connectivity                # found by id, like a schema or a model
title: "Operational Connectivity"   # optional
description: |-                     # optional; may run to several lines (see below)
  Operational performers and the exchanges between them.
schemas: [default:@my-schema]       # where the names below are declared
types: [Performer]                  # a class stands for itself AND its descendants
packages: ["Operational::Structure"]  # optional: every class with exactly this package
relationships: [Exchange]           # omit: draw every relationship between kept elements
                                    # []: draw none (a structure view)
select: |                           # optional: a query that narrows the elements (see below)
  SELECT ?e WHERE { ?e a default:Performer . FILTER NOT EXISTS { ?x a default:Exchange ; gul:source ?e } }
label_property: name                # optional, as --label-property
```

- **`schemas`** uses the same `default:@id` / `label:@id` entries as a model, so
  names can be bare or `label:Name`.
- **`types`** are classes. As with `--type`, an element is kept if its class is
  one of these *or a descendant* — so a viewpoint written against an abstract
  class selects everything below it.
- **`packages`** select by the `package` a class declares (conventionally
  `Domain::View`). A package is exact: it says where a class is *defined*, not
  what extends it. (A schema file's default `package` counts as the package of
  its classes that state none.) Use `types` for "this and everything below".
- **`relationships`** keep only those relationship types, and only where both ends
  survive. Omitted keeps every relationship between kept elements; an explicit
  `[]` keeps none. (On a schema view, `extends` edges between kept classes are
  always drawn.)
- **`label_property`** names a property whose value labels each node, falling back
  to the element's id. An explicit `--label-property` wins.
- **`title`** and **`description`** are what `--viewpoints` and `gulliver list`
  show. The description is the viewpoint's *documentation*: write it for someone
  new to the framework — what the view is for, who uses it, what it leaves out. A
  block scalar (`|-`) keeps line breaks, so a description can carry labelled lines
  such as `Stakeholders:` and `Concerns:`; tools that render viewpoints may lay
  those out, but nothing parses them.

A viewpoint may be spread over several parts of one id, which union. An unknown
field in a viewpoint is an error, not ignored.

## Narrowing by a query: `select:`

*Since 0.17.1.* `types` and `packages` choose by kind. When that is not enough ("the services nobody
delivers"), a viewpoint may carry one SPARQL SELECT:

```yaml
id: unstaffed-services
title: Services nobody delivers
schemas: [default:@clinic]
types: [Service]
select: |
  SELECT ?e WHERE {
    ?e a default:Service .
    FILTER NOT EXISTS { ?r a default:delivers ; gul:target ?e }
  }
```

- The elements the query binds to **`?e`** (the first variable, if there is no `?e`) are kept, as with
  `view --select`. An element must pass `types`/`packages` **and** the query; `--type`, `--focus` and
  `--select` on the command still narrow further.
- **The prefixes are the viewpoint's own.** `default:` and each `label:` stand for the schemas this
  viewpoint's `schemas:` names, whatever labels a model gives them. That is what lets one query run over
  every model built on those schemas. `gul:`, `rdf:`, `rdfs:`, `xsd:` and `sh:` are there as in `query`,
  and `:` is the model's own namespace. See `gulliver doc query` for how the data is shaped.
- **`select_file: queries/unstaffed.rq`** may be written instead: a path relative to the viewpoint
  file. One or the other, not both.
- A viewpoint's parts union, but two queries have no union: a `select:` in two parts of one id is an
  error naming both files.
- **It still names no element.** A query that would only work for one model defeats the point of a
  viewpoint; keep such a selection as a command (`--focus`, `--select`).
- **On a schema** there are no elements to test, so the query is not applied, and a warning says so; the
  view shows the classes the viewpoint is written against.
- **The rows.** `gulliver query @model --viewpoint unstaffed-services` runs the same query, with the
  same prefixes, and gives its rows.
- `view @model --viewpoints` counts what each viewpoint would draw with its query applied. A query that
  finds nothing is an empty view, not a failure.

## Narrowing by tests: `where:`

*Since 0.17.2.* For the common questions there is no need to write SPARQL. `where:` is a list of tests,
and an element is kept only if **every** one holds:

```yaml
id: live-services-nobody-delivers
schemas: [default:@clinic]
types: [Service]
where:
  - property: status
    is: live
  - lacks: delivers
    as: target
```

| entry | holds when |
|---|---|
| `{property: p, is: v}` | the element has property `p` with the value `v` |
| `{property: p, is_not: v}` | it does not (an element that states no `p` passes) |
| `{property: p, one_of: [v, w]}` | its value is one of these |
| `{property: p, present: true}` (or `false`) | it states `p`, or does not |
| `{says: "text"}` | some property's value contains the text, case ignored |
| `{says: "text", in: [p, q]}` | one of those properties does |
| `{has: R}` | it is an end of a relationship of type `R` |
| `{lacks: R}` | it is not |
| `{has: R, as: source}` | `as:` says which end: `source`, `target` or `either` (the default); the same for `lacks` |

- Names are written as elsewhere in a viewpoint: bare for the `default:` schema, or `label:name`. A
  property or relationship type the viewpoint's schemas do not declare is an error, as is an entry with
  none or two of the forms, or a word that is not in the table.
- **Values are compared as they are written.** `is: 3` matches a value written `3`; there is no
  numeric or date comparison, and no "or" between entries. A query (`select:`) does those.
- **`R` may be an element-valued property** (one whose range is a class): the element that states it is
  the source and the one it points at is the target. `{property: lead, present: true}` asks only
  whether it is stated.
- A property that has several values passes `is` if any of them matches.
- **Parts add up**: every part's entries apply. `where:` and `select:` may be used together, and
  both must hold.
- Like the query, `where:` tests elements, so on a schema it is not applied and a warning says so.

## The setting of a selection: `around:`

*Since 0.17.3.* A narrow selection is easier to read with its neighbours beside it. `around: 1` also
draws every element one link away from what the viewpoint selects, marked as **setting**, not as
selected:

```yaml
types: [Service]
where:
  - lacks: delivers
    as: target
around: 1
```

- The setting is whatever is within that many links of a selected element, of any class: it need not
  pass `types`, `where:` or `select:`. Links are followed in either direction.
- Only links the viewpoint draws are followed: with `relationships: [delivers]`, something reached
  only by another relationship is not setting.
- **How it is marked:** `setting: true` on the node and on any edge with an end that is setting, in
  the text and JSON output; dashed and grey in `dot`, `mermaid` and `html`.
- The call's own flags narrow the setting as well: `--type`, `--select` and `--focus` apply to
  everything drawn.
- `--viewpoints` counts what is selected, not its setting.
- Several parts stating `around:` give the largest. On a schema it is not applied.

## Showing what is in a view

`--format text` prints the nodes and edges as YAML. `--detail-property <name>`
(repeatable; MCP `detail_property`) adds that property's values to each node
that has it — for example a description and a source — and `--properties` adds all
of them. They are listed under the node in `text` and `json` and drawn inside the
box in `dot`, `mermaid` and `html`. They are flags of the command, not fields of
the viewpoint.

## Checking one

`gulliver check @ops-connectivity` resolves it against its schemas and reports how
much it selects — and fails, naming it, if a class, relationship type or package
it names does not exist. A `where:` entry must be one of
its forms and name things the schemas declare. A `select:` must parse, be a SELECT (not an ASK), and use only
the viewpoint's prefixes; a name in it that occurs nowhere in the viewpoint's schemas is
a warning (most likely a misspelling), here and whenever it is drawn. `describe` shows its content; `convert` has nothing to
convert.

## What a viewpoint is not

- **Not a rule.** A viewpoint chooses what to *draw*; it never says that something
  must exist. Whether a model is complete is a question for checks and, in time,
  rule sets (see `dev_log/PHASE-10.md`).
- **Not a layout.** It carries no positions or styling. Models are authoritative;
  views are derived.
- **Not tied to one model.** It names classes and relationship types from a
  schema, so it applies to every model built on that schema — which is also why it
  cannot select particular elements (use `--focus` for that). Its `select:` query is
  written against the schema for the same reason.

## Sets of viewpoints

A library can carry a viewpoint for every cell of a framework's grid, written
against that framework's schema, so any model built on it gets the standard views
without writing selections. A model's own records of which views its architecture
declares (if the schema has such elements) are ordinary elements; the viewpoint
files say what each view *draws*.

A name under `relationships:` may also be an **element-valued property** (a schema
property whose range is a class); its links are drawn like relationships.
