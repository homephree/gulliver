# Drawing a model

`gulliver view <path>` draws a model file as a diagram. It reads what the
model *contains* — the elements and the relationships between them — and
renders it as YAML, Graphviz DOT, Mermaid, or an HTML page. It never checks
or changes anything; for that see `gulliver doc yaml-model` and `gulliver
model`.

```
gulliver view health-care.yaml                       # nodes and edges, as YAML
gulliver view health-care.yaml --format mermaid      # a Mermaid flowchart
gulliver view health-care.yaml --format dot | dot -Tsvg > view.svg
gulliver view health-care.yaml --serve               # a live, self-refreshing page
```

## Drawing a schema

`gulliver view` also draws a **schema** — a file named `*.schema.*`, or
`@id` for every part of it:

```
gulliver view @uaf-1-3 --type OperationalPerformer --format mermaid
gulliver view schemas/archlang-lite.schema.yaml --format dot
```

Each class is a node (its `package`, if it has one, stands where the type line
normally is), each `extends` is an edge from a class to its parent, and each
relationship type is an edge from every class it permits as a source to every
class it permits as a target. A schema spread over many parts is drawn as one.
`--type` keeps a class **and its descendants**; `--focus`/`--depth` walk
outwards; `--own` leaves out the schemas it imports. (`--label-property` and
`--schema` don't apply.) A large schema is large: filter it.

## Viewpoints

`--viewpoints` lists the viewpoints that apply to a model (or a schema), with what each
would draw.
`--viewpoint <id>` keeps only what a saved viewpoint selects — UAF's Operational
Connectivity, say — so a standard view is one flag, not a list of `--type`s. See
`gulliver doc viewpoints`.

## What gets drawn

By default a view is the model **unioned with everything it imports**
(`imports:`, transitively) — "what does this actually contain". `--own`
narrows it to the file's own elements and relationships.

Retractions (`retract:`) are honoured: a retracted element isn't drawn.

## Choosing what's shown

| flag | effect |
|---|---|
| `--type <T>` (repeatable) | keep only elements of type `T` **or a stereotype/subclass of it** (`ApplicationComponent` also keeps an `EPRSystem` that extends it) |
| `--focus <id>` (repeatable) | start from these elements and walk outwards |
| `--depth <n>` | with `--focus`, stop after `n` hops (cycles are fine) |
| `--select <sparql>` / `--select-file <path>` | a SPARQL SELECT chooses which elements are drawn — see "Choosing elements with a query" below; `-` as the file reads standard input |
| `--detail-property <name>` | (repeatable) show this property's values with each node: listed under it in `--format text` and `json`, and drawn inside the box in `dot`, `mermaid` and `html`, e.g. `description`, `source` |
| `-p`, `--properties` | show **every** literal property of each element the same way (`name: value` lines in the box, a long line cut with an ellipsis). A relationship's own literal properties are drawn on its edge, under the type name. A box with many properties is big: combine with `--type` or `--focus`. Short flags bundle: `-op` is `-o -p` (only the last may take a value, as in `-pt Person`) |
| `--label-property <name>` | label each node with this property's value (e.g. `name`) instead of its id |
| `--no-type` | leave off the `«Type»` line above each node's name |

`--type` is *node-first*: an element that doesn't match disappears, and takes
its relationships with it — a relationship is drawn only if both ends
survive. `--type` and `--focus` take a bare name (resolved against the
model's default schema) or `prefix:Name` / `label:id`.

## Formats

`--format` is one of:

- **text** (default) — nodes and edges as YAML, like every other read command.
  Always lists each element's type.
- **json** — the same nodes and edges as `text`, as JSON, for a program that draws them (`gulliver-nb`'s interactive graph
  reads this). Each node has `id` (a full IRI), `type_iri`, `label` and any `--detail-property` or `--properties` values; each edge has `id`, its `details` (a relationship's own properties, under `--properties`),
  `type_iri`, `source` and `target`.
- **dot** — Graphviz. Pipe to `dot -Tsvg`.
- **mermaid** — a `flowchart TD`; renders in GitHub/GitLab Markdown fences,
  VS Code with a Mermaid extension, or <https://mermaid.live>.
- **html** — a plain page embedding the Mermaid diagram, drawn by mermaid.js
  loaded from a CDN (so it needs network access when opened). Static: it
  doesn't refresh itself.

`--save-to <file>` writes the result there (atomically) instead of printing it.

## Staying current while you edit

`--live` re-renders whenever the file **or anything it loaded** (an import, a
schema) changes — to stdout, or to `--save-to`. A bad edit doesn't stop it:
the problem is reported and the last good output stays. Ctrl-C stops it.

`--serve` implies `--live` and is the one that updates a browser for you: it
serves the diagram on `localhost` (loopback only), opens it in your browser,
and the page reloads itself whenever the model changes. A render error shows
as a banner over the last good diagram. `--port <n>` picks a port (default:
any free one); `--no-open` just prints the URL.

```
gulliver view hospital.yaml --serve                    # open, edit, watch it follow
gulliver view hospital.yaml --format html --save-to out.html --live   # a static file, rewritten on change
```

Live and serve are for the command line and the REPL; over MCP, `view`
returns the rendering as text and writes nothing (see `gulliver doc
interactive`).

## Hand-authored Turtle

A `.ttl` model has no `schemas:` to resolve `--type`/`--focus` against, so
those flags need a YAML model. `--schema <id>` (repeatable) names
schemas for one, and `--library <entry>` says where ids are found, as with
`gulliver model`.

## Choosing elements with a query

`--type` and `--focus` pick elements by kind and by neighbourhood; when neither says what you
mean, a SPARQL query can:

```
gulliver view @my-model --select 'SELECT ?e WHERE { ?e a default:Risk }'
gulliver view @my-model --select-file uncontrolled.rq --format mermaid
echo 'SELECT ?e WHERE { ?r gul:source ?e ; a default:Exhibits }' | gulliver view @m --select-file -
```

The query is run over the same view (and with the same `--own`) as `gulliver query` — see
`gulliver doc query` for prefixes and data shapes — and the elements it binds to **`?e`** (the
first variable, if there is no `?e`) are the ones drawn, with the relationships between them.
Everything else still applies on top: `--viewpoint`, `--type`, `--focus`, the format and label
flags. Only IRIs count; a SELECT that returns nothing draws nothing, and an ASK is refused. On a
schema the elements are classes. A saved query file works too, so the queries in a library can
double as view selections. To keep a query with a name, put it in a viewpoint (`select:`, see
`gulliver doc viewpoints`). A viewpoint can also test properties and links without SPARQL (`where:`)
and draw the neighbours of what it selects as setting (`around:`): such a node or edge has
`setting: true` in the text output and is dashed in a picture.

## Element-valued properties

A property whose schema range is a class (`references:` in a model, see
[`yaml-model.md`](yaml-model.md)) links two elements, so a view draws it as an edge
between them, labelled with the property name, when both ends are drawn. A viewpoint
can keep or drop such an edge by listing the property under `relationships:`.
A relationship type written as a property (`references: {heldBy: [x]}`) is drawn the same way.
