# Queries and filters in viewpoints — a design

**Status: built 2026-12-12.** V1 `select:` (0.17.1), V2 `where:` (0.17.2), V3 `around:` (0.17.3). Roadmap item 26.

Adds to `Viewpoints.md`, which stays the record of what a viewpoint is.

## 1 What is asked, and why

A viewpoint today keeps things by their **kind**: `types`, `packages`, and which `relationships` to draw. It cannot say "the
services nobody staffs" or "the risks marked high". `gulliver view` can (`--type`, `--focus`, `--select <sparql>`), but only on
the command line, so the selection is lost when the command is.

Gulliver Bench built the missing half for itself (its `docs/QUERY-VIEWS.md`, Q1 and Q2, bench 0.13.0 and 0.14.0): a filter by
form boxes, by a SPARQL SELECT or by a viewpoint, kept as a `*.view.yaml` that only the bench reads. So a selection a person keeps
in the bench does not work in `gulliver view`, in the MCP server, or in anything else that reads the library. The bench's open
decision 5 asks whether **Keep** should write a Gulliver viewpoint; it can only do that for the three words a viewpoint has.

This design gives a viewpoint the same reach as `view`'s flags, so a kept selection is one file that every reader of the library
understands.

## 2 What must stay true

These are `Viewpoints.md`'s decisions, and each constrains the design.

1. **A viewpoint is not tied to one model.** It is written against schemas and applies to every model that uses them. So it may
   not name an element. A selection that starts from a particular element ("within two steps of the pharmacy") stays a matter
   for the call (`--focus`), or for the bench's own saved view.
2. **It is not a rule.** A filter that finds nothing is an empty view, not a failure.
3. **It is not a layout.** No positions, direction, grouping or styling.
4. **It is never ingested.** It stays configuration for `view`.
5. **An unknown field is an error.** So are an unknown word inside a filter, and a name that the viewpoint's schemas do not
   declare.

## 3 The design

Two new fields, `where:` and `select:`. Both narrow what `types` and `packages` keep.

```yaml
id: unstaffed-services
title: Services nobody staffs
schemas: [default:@clinic]
types: [Service]                 # as today: this class and its descendants
where:                           # every entry must hold
  - lacks: delivers              # no `delivers` relationship arrives at it
    as: target
  - property: status
    is: live
select: |                        # and it must be bound to ?e by this query
  SELECT ?e WHERE { ?e default:openingHours ?h . FILTER(CONTAINS(?h, "evening")) }
relationships: [delivers]        # as today
```

### 3.1 What is kept

An element is kept when **all** of these hold, each one skipped if the viewpoint does not state it:

- its class is one of `types` (or below one), or in one of `packages` (as today: the two together are "any of");
- every entry of `where:` holds for it;
- `select:` binds it to `?e`.

Relationships are drawn as today: both ends kept, and of a type in `relationships` if that is stated. The call's own flags
(`--type`, `--focus`, `--select`) still narrow further, as they do now.

### 3.2 `where:`: the filter

A list. Each entry is one test, and all must hold. An entry has exactly one of these forms:

| entry | holds when |
|---|---|
| `{property: p, is: v}` | the element has property `p` with the value `v` (compared as written text; an enum value by its name) |
| `{property: p, is_not: v}` | it does not have that value (an element with no `p` passes) |
| `{property: p, one_of: [v, w]}` | its value is one of these |
| `{property: p, present: true}` or `false` | it states `p`, or does not |
| `{says: "text"}` | some property's value contains the text, case ignored |
| `{says: "text", in: [p, q]}` | one of those properties does |
| `{has: R}` | it is an end of a relationship of type `R` |
| `{lacks: R}` | it is not |
| `{has: R, as: source}` | `as:` says which end: `source`, `target` or `either` (the default). The same for `lacks` |

- Names are written as everywhere else in a viewpoint: bare for the `default:` schema, or `label:Name`.
- `p` may also be a `references:` property; then `is:` takes no value, and `present:` is the test to use. (A test on *which*
  element it refers to would name an element, which a viewpoint may not.)
- There is no "or" between entries and no numeric comparison. Both are what `select:` is for. The filter is meant to be what a
  form with boxes can show and write.

### 3.3 `select:`: the query

One SPARQL SELECT, as `view --select` takes. The elements bound to `?e` (the first variable, if there is no `?e`) are kept; only
IRIs count; an ASK is refused.

- **The prefixes are the viewpoint's own.** `default:` and each `label:` are the schemas the viewpoint's `schemas:` names, not the
  labels the model happens to use. That is what lets one query run over every model built on those schemas. `gul:`, `rdf:`,
  `rdfs:`, `sh:` and `xsd:` are there as in `query`.
- It is run over the same graph as `gulliver query <target>`.
- `select_file: unstaffed.rq` may be written instead, a path relative to the viewpoint file, so a query kept beside it can also be
  run with `gulliver query --sparql-file`. One or the other, not both.
- **Parts.** A viewpoint's parts union, and `where:` entries from every part all apply. A second `select:` has no such meaning, so
  two parts that both state one is an error naming both files.

### 3.4 On a schema

`view <schema> --viewpoint X` shows the classes and relationship types the viewpoint is written against, so that it can be
explained before a model uses it. `where:` and `select:` test elements, and a schema has none, so on a schema they are **not
applied**, and the output says so in a line (`where: and select: apply to a model`). `--viewpoints` on a schema counts by kind,
as today.

### 3.5 Checking

`gulliver check <viewpoint>` (and `list`, which reads every viewpoint's header) reports, as errors naming the file:

- a property, class or relationship type in `where:` that the viewpoint's schemas do not declare;
- an entry of `where:` with no form, two forms, or an unknown word;
- a `select:` that does not parse, is not a SELECT, or uses a prefix the viewpoint does not have;
- a `select_file:` that is not there.

And as a warning, as `query` already gives: a name in the query that occurs nowhere in the schemas.

`view <model> --viewpoints` gives each viewpoint's node and edge counts with its filter and query applied, so an empty one shows
as zeroes.

### 3.6 The rows of the query

A query has an answer of its own: its rows. `gulliver query <target> --viewpoint <id>` runs the viewpoint's `select:` (with the
viewpoint's prefixes) and gives the rows, as `query` does for any SELECT. So the bench's **Rows** view, and anyone who wants the
table, needs no second copy of the query. It is refused for a viewpoint with no `select:`.

### 3.7 The setting: `around:`

`around: 1` also draws what is that many relationships away from the kept elements, marked as setting, not as selected (dashed in
a picture; a separate list in text). It names no element, so it fits rule 1. It is the bench's "around it". Proposed for the last
step, since it needs a mark in every output format.

## 4 What it means for the bench

The bench's form and Gulliver's filter say the same things in slightly different words. The proposal is that Gulliver's are the
ones written in a viewpoint file, and the bench maps its form onto them.

| bench form (Q1) | viewpoint |
|---|---|
| `classes` | `types` |
| `packages` | `packages` |
| `says` | `where: [{says: …}]` |
| `has` / `lacks`, end `either` / `leaves` / `arrives` | `where: [{has: R, as: either / source / target}]` |
| a query | `select:` |
| a viewpoint | the viewpoint itself |
| `near` and `steps` | **not expressible**: it names an element. Stays in the bench's `*.view.yaml` |
| `around` | `around:` (step V3) |
| `show`, `set`, `prompt`, `of` | **not expressible, on purpose**: presentation and provenance. Stay in the bench's `*.view.yaml` |

So decision 5 of the bench's note gets a fuller answer: **Keep** could write a `*.viewpoint.yaml` for any selection that does not
use `near`, and the bench's saved view then holds only `select: {viewpoint: <id>}` with its `show`, `set` and `prompt`. Whether
to do that is the bench's to decide. Nothing here changes what the bench has: `*.view.yaml` is still passed over by Gulliver.

One difference to settle on the bench's side: a bench saved view is `of:` one model, and its query uses that model's labels. A
viewpoint's query uses the viewpoint's own `schemas:` labels. For a model that labels its schema `default:` the two are the same.

## 5 What it changes in the code

- `model/viewpoint.rs`: the two fields (and `select_file`, `around`), with `deny_unknown_fields` on a filter entry.
- `model/workspace/viewpoint.rs`: after the selection by kind, apply `where:` (a walk over the model's own triples, no SPARQL)
  and `select:` (the code `--select` already uses, given the viewpoint's prefixes in place of the model's).
- `model/workspace/query.rs`: a prefix set built from a viewpoint's `schemas:`; `query --viewpoint`.
- `command.rs`: `--viewpoint` on `query`.
- Checks for §3.5 beside the viewpoint checks that exist.
- `docs/viewpoints.md`, `docs/view.md`, `docs/query.md`.

No change to schemas, models, the graph, or any existing viewpoint: a file without the new fields behaves as it does now.

## 6 Order of building

| step | what | proves |
|---|---|---|
| V1 | **done 2026-12-12 (0.17.1).** `select:` and `select_file:`, the viewpoint's own prefixes, the checks, counts in `--viewpoints`, `query --viewpoint` | a kept query that works on every model of a schema, in every tool |
| V2 | **done 2026-12-12 (0.17.2).** `where:` | the form's boxes as a file, with no SPARQL to read |
| V3 | **done 2026-12-12 (0.17.3).** `around:` | a selection seen in its setting |

V1 is the smaller change, because `--select` already does the work. V2 is the one the bench's form needs.

## 7 Considered and not proposed

- **Naming elements** (`focus: [pharmacy]`): breaks rule 1. A viewpoint for one model is a saved command, and the bench's saved
  view already is that. Raised again and confirmed by the owner on 2026-12-12: a viewpoint lives with a schema, so it stays
  model-agnostic, and `near`/`steps` stay with the call (`--focus`, `--depth`) and with the bench's saved view.
- **Several queries, or "or" between filter entries**: one query can say it.
- **Parameters** (a value given at call time): `--type` and `--select` on the call already narrow a viewpoint.
- **CONSTRUCT, to make the relationships drawn**: a view would then show things the model does not hold.
- **Numeric and date comparison in `where:`**: values are compared as text there; a query compares properly.
- **Presentation** (`show`, direction, grouping): rule 3.

## 8 Open questions

1. **`where:` or `filter:`?** `where:` reads well and matches SPARQL's word; `filter:` matches the bench's button. Proposed:
   `where:`.
2. **`as: source / target` or the bench's `leaves / arrives`?** Gulliver's model files say `source` and `target`. Proposed:
   those.
3. **Should `is:` compare typed values** (so `is: 3` matches an integer 3 and not the text "3")? Proposed: compare the written
   form, and say so; the query is there for the rest.
4. **`says` with no `in:` looks in every property.** On a large model that is every literal of every kept element. Proposed:
   accept it; it runs after the selection by kind.
5. **Is `around:` Gulliver's business**, given that it needs a "setting" mark in text, DOT, Mermaid and HTML? Proposed: yes, but
   last, and only if the bench will use it.
6. **A viewpoint with `select:` on a schema target**: not applied, with a line saying so (§3.4), or refused? Proposed: not
   applied, so `--viewpoints` on a schema still lists it.

## 9 What building V1 found

- **The query is checked with no model** by running it over a graph that is always empty: that it parses with the viewpoint's
  prefixes and is a SELECT of some variable. So a broken query is reported by `check <viewpoint>` and wherever the viewpoint is
  used, naming the file.
- **A name the schemas do not have is a warning twice**: when the viewpoint is checked (the name occurs nowhere in its schemas'
  resolved graphs) and when it is drawn (`query`'s own warning, against the model). Neither stops anything: the view is empty.
- **`:` in a viewpoint's query is the model's own namespace**, as in `query`. Element ids are in it, so `:pharmacy` can be
  written; nothing stops a query naming an element, as nothing stops one with a full IRI. The rule that a viewpoint names no
  element is kept by the fields, not enforced inside SPARQL.
- **A model that gives a schema another label is unaffected**: the test model calls the schema `default:` and the viewpoints call
  it `k:`.
- **`--viewpoints` skips a viewpoint whose query cannot be run**, as it already skips one that does not resolve.
- **`select_file:` is read each time the viewpoint is**; a session that watches files for change does not watch it.
- **`query --viewpoint` on a schema target is allowed**: it runs the query over the schema, with the viewpoint's prefixes.
- **`check`'s summary gains `select: true`** when the viewpoint has a query.

## 10 What building V2 found

- **A relationship type has no kinds below it**: a schema's relationship cannot `extends:`. So `has: R` is that type alone, and
  section 3.2's "or of a type below" was wrong and is taken out.
- **`has` and `lacks` take an element-valued property too**, as a viewpoint's `relationships:` already does: the element that
  states it is the source, the one it points at the target.
- **The tests are a walk over the model's triples**, done in the workspace after the query, and the result goes into the same
  set of kept elements the query fills. Nothing in drawing changed.
- **A property test looks at the property by its IRI**, so a property a class inherits from another schema is written with that
  schema's label. A property is "declared" if some shape in the viewpoint's schemas has it as a path.
- **A value that is an IRI is compared by its last part**, so a property whose value is written as a name still matches.
- **A word outside the table, or an end other than `source`, `target`, `either`, makes the viewpoint file unreadable**, so it is
  reported as any unknown field is: when the library is read, and the id is then not found. The other mistakes (two forms, a
  name not declared) are reported by `check`, naming the file.
- **Open questions 1 to 4 were taken as proposed**: `where:`, `source`/`target`, values compared as written, `says` over every
  property.
- **`check`'s summary gains `where: n`**, the number of tests.

## 11 What building V3 found

- **The mark is a field, not a second list.** A node or an edge that is setting has `setting: true` in text and JSON (absent
  otherwise, so existing output is unchanged); section 3.7 proposed a separate list in text, which would have made two shapes of
  one answer. In DOT it is `style=dashed` and grey; in Mermaid a `setting` class and a dotted link, which the HTML page inherits.
- **An edge is setting if either of its ends is.**
- **Only the links the viewpoint draws are followed**, in either direction: `relationships:` limits the setting as it limits the
  picture.
- **Setting need not pass the viewpoint's own tests, but does pass the call's**: `--type`, `--select` and `--focus` apply to
  everything drawn.
- **`--viewpoints` counts what is selected**, not the setting, so a count still says how much the viewpoint finds.
- **Parts: the largest `around:` stands.** There is no meaning to adding two.
- **On a schema it is not applied**, with `where:` and `select:`, and the one warning names all three. It could be given a
  meaning there (the classes next to those selected); nobody has asked.
- **Open question 5 was taken as yes.** There is no `--around` flag on `view`; it is a viewpoint's field only.
