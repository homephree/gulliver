# Writing a model in Turtle

Like schemas, a model's representation *is* RDF — YAML authoring (see
[`yaml-model.md`](yaml-model.md)) is a convenience layer that compiles down
to it. Load a hand-authored Turtle model directly with
`gulliver model my-model.model.ttl --schema my-schema-id` and skip the
YAML step entirely. (The filename's `.model.` infix says what kind of file
it is; `--schema` takes a schema **id**, found on the library path — see
`gulliver doc library`.)

## `id` — a gap worth knowing about

Like a Turtle schema, a Turtle model carries no `id` field of its own —
Gulliver takes it from the filename (`hospital-baseline.model.ttl` → id
`hospital-baseline`).

## Elements

```turtle
@prefix : <https://example.org/hospital#> .
@prefix schema: <https://humphries.tech/schema/archlang-lite#> .

:cap-integrated-record a schema:Capability .
:ambulance-clinician a schema:BusinessActor .
```

An element is just an `rdf:type` triple pointing at a class from one of the
schemas it is checked against (`--schema <id>`) — no separate "shape" declaration needed on the
model side (unlike a schema's classes, which pair each `rdfs:Class` with a
`sh:NodeShape`). Property values go directly on the element:

```turtle
:cap-integrated-record schema:name "Integrated longitudinal care record" .
```

The predicate must be the property's IRI **in the schema's namespace**
(`schema:name`, not `:name`) — that's the exact IRI the schema's
`sh:property`/`sh:path` names, and `model check` finds values by that IRI.

## Relationships

```turtle
@prefix gul: <https://humphries.tech/gulliver#> .

:serving-1 a schema:serving ;
    gul:source :summary-service ;
    gul:target :ambulance-clinician .
```

A relationship instance is its own resource: an `rdf:type` naming the
relationship type, plus `gul:source` and `gul:target` pointing at two
elements — the same edge-node shape a compiled YAML model produces (see
"dev_log/RDF wrapping design.md"). `gul:source`/`gul:target` are Gulliver's own
fixed vocabulary, always `https://humphries.tech/gulliver#`.

## What gets checked

A Turtle model skips the YAML compiler's up-front checks entirely (id
uniqueness, identifier validity) — there's no compile step to run them in;
duplicate or malformed ids are simply a hand-authoring mistake to avoid
yourself, same as a hand-authored Turtle schema. That gap is smaller than
it might sound, though: **`type:` resolution and relationship endpoints
were never compile-time checks for a YAML model either** — the YAML
compiler resolves `type:` names on a best-effort basis and never rejects
an unresolved one (see "yaml-model.md"'s "What gets checked" section). So a
Turtle model and a compiled YAML model are validated by exactly the same
single pass, `check_model`:

- every instance's `rdf:type` must be declared in one of the given schemas;
- every SHACL shape from the given schemas is evaluated against the
  matching instances — cardinality, datatype, enum membership, relationship
  endpoint types, and subclass instances inheriting their parent's shape —
  exactly as described in "yaml-model.md"'s "What gets checked" section.

Keeping element/relationship ids well-formed and non-colliding, and
property predicates in the right namespace, is on you — nothing re-derives
them from a YAML envelope that was never there.

## Worked example

```turtle
@prefix : <https://example.org/hospital#> .
@prefix schema: <https://humphries.tech/schema/archlang-lite#> .
@prefix gul: <https://humphries.tech/gulliver#> .

:cap-integrated-record a schema:Capability ;
    schema:name "Integrated longitudinal care record" .

:ambulance-clinician a schema:BusinessActor .
:summary-service a schema:BusinessService .

:serving-1 a schema:serving ;
    gul:source :summary-service ;
    gul:target :ambulance-clinician .
```

(The direct Turtle equivalent of `yaml-model.md`'s worked example — load
either against the `archlang-lite` schema (YAML or Turtle) and Gulliver
reports the same element and relationship counts.)

## Seeing the result

```
gulliver model my-model.model.ttl --schema my-schema-id [--library <entry>]...
```

Same command as YAML, dispatched by file extension (`.ttl`/`.turtle` vs.
`.yaml`/`.yml`) — and the two can be mixed freely (a Turtle model checked
against a YAML schema, or vice versa). A Turtle model has no `schemas:`
field, so `--schema <id>` (repeatable) is how it says which schemas to be
checked against.
