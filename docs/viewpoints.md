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
it names does not exist. `describe` shows its content; `convert` has nothing to
convert.

## What a viewpoint is not

- **Not a rule.** A viewpoint chooses what to *draw*; it never says that something
  must exist. Whether a model is complete is a question for checks and, in time,
  rule sets (see `dev_log/PHASE-10.md`).
- **Not a layout.** It carries no positions or styling. Models are authoritative;
  views are derived.
- **Not tied to one model.** It names classes and relationship types from a
  schema, so it applies to every model built on that schema — which is also why it
  cannot select particular elements (use `--focus` for that).

## Sets of viewpoints

A library can carry a viewpoint for every cell of a framework's grid, written
against that framework's schema, so any model built on it gets the standard views
without writing selections. A model's own records of which views its architecture
declares (if the schema has such elements) are ordinary elements; the viewpoint
files say what each view *draws*.

A name under `relationships:` may also be an **element-valued property** (a schema
property whose range is a class); its links are drawn like relationships.
