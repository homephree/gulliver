# Viewpoints

A **viewpoint** is a saved selection for `gulliver view`: which classes and
relationship types a view of one kind shows. It is what UAF calls a *view
specification* — a viewpoint such as *Operational* crossed with an aspect such
as *Structure* — turned into a file you can reuse on any model.

```
gulliver view @chft-target --viewpoint uaf-op-cn --format mermaid
```

keeps only the operational performers and the exchanges between them, whatever
else the model holds. `--type` and `--focus` still narrow the result further.

## Finding the right one

Not sure which viewpoint fits? Ask the model:

```
gulliver view @chft-target --viewpoints
```

lists every viewpoint on the library that applies to it — written against schemas the
model uses — with its `title`, `description`, and how many nodes and edges it would draw
of *this* model (zeroes are shown, so an empty view is no surprise). Pick an id and
use it: `gulliver view @chft-target --viewpoint uaf-op-cn`. `gulliver list`
shows every viewpoint's title and the schema it is written against, and every model's
schemas, which is how to see what could apply to what.

A viewpoint also works on a **schema**: `gulliver view @uaf-1-3 --viewpoint uaf-op-cn`
draws the classes the viewpoint selects (and their `extends` edges) and the relationship
types it lists, and `gulliver view @uaf-1-3 --viewpoints` lists those whose `schemas` are
the schema or something it imports. That is how to show what a viewpoint *means* before
any model uses it.

## The file

A viewpoint is a `*.viewpoint.yaml` (or `.yml`/`.json`) file on the library
path. It is not RDF and is never ingested.

```yaml
id: uaf-op-cn                       # found by id, like a schema or a model
title: "Operational Connectivity"   # optional
description: "Operational performers and the exchanges between them."
schemas: [default:@uaf-1-3]         # where the names below are declared
types: [OperationalPerformer]       # a class stands for itself AND its descendants
packages: ["Operational::Structure"]  # optional: every class with exactly this package
relationships: [OperationalExchange]  # omit: draw every relationship between kept elements
                                      # []: draw none (a structure view)
label_property: name                # optional, as --label-property
```

- **`schemas`** uses the same `default:@id` / `label:@id` entries as a model, so
  names can be bare or `label:Name`.
- **`types`** are classes. As with `--type`, an element is kept if its class is
  one of these *or a descendant* — so a viewpoint written against an abstract
  class selects everything below it.
- **`packages`** select by the `package` a class declares (UAF's
  `Domain::View`). A package is exact: it says where a class is *defined*, not
  what extends it. Use `types` for "this and everything below".
- **`relationships`** keep only those relationship types, and only where both ends
  survive. Omitted keeps every relationship between kept elements; an explicit
  `[]` keeps none.

A viewpoint may be spread over several parts of one id, which union.

## Checking one

`gulliver check @uaf-op-cn` resolves it against its schemas and reports how much
it selects — and fails, naming it, if a class, relationship type or package it
names does not exist. `describe` shows its content; `convert` has nothing to
convert.

## With UAF

The `laputa` repository carries the standard grid as twenty viewpoints
(`viewpoints/uaf/uaf-op-sr`, `uaf-op-cn`, `uaf-op-pr`, `uaf-st-mv`, …) written
against `uaf-1-3`, so any UAF model gets the standard views for free. A model's
own `Viewpoint` and `View` elements (UAF's Summary & Overview) say which views the
architecture description declares; the viewpoint files say what each one *draws*.
