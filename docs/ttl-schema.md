# Writing a schema in Turtle

Gulliver's schema representation *is* RDF+SHACL — YAML/JSON authoring
(see [`yaml-schema.md`](yaml-schema.md)) is just a convenience layer that
compiles down to it. If you'd rather hand-author Turtle directly, or already
have a schema published as RDF, load it straight with
`gulliver schema check my-schema.ttl` (or `.turtle`) and skip the YAML step
entirely. Nothing distinguishes a hand-written `.ttl` schema from a compiled
one once it's in the store — both are checked the same way.

## Required prefixes

```turtle
@prefix : <https://example.org/your-schema#> .
@prefix rdf:  <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix sh:   <http://www.w3.org/ns/shacl#> .
@prefix xsd:  <http://www.w3.org/2001/XMLSchema#> .
@prefix gul:  <https://gulliver.dev/ns#> .
```

- `:` — your own schema's namespace; every element and relationship type is a
  local name in it.
- `gul:` is Gulliver's own small fixed vocabulary (`gul:RelationshipType`,
  `gul:source`, `gul:target`) — always `https://gulliver.dev/ns#`, not
  something you define yourself.

## `id` and `version` — a gap worth knowing about

Unlike a YAML file, a Turtle file carries no `id`/`version` fields of its
own. When you load one, Gulliver takes the schema's `id` from the file's
name (`archimate-lite.schema.ttl` → id `archimate-lite`) and always sets `version`
to the empty string. If you need several versions of a hand-authored Turtle
schema loaded side by side, name the files to keep them apart — there's no
in-file convention for this yet.

## Element types

```turtle
:Capability a rdfs:Class .
:CapabilityShape a sh:NodeShape ;
    sh:targetClass :Capability .
```

Every element type needs **both** triples: the `rdfs:Class` declaration
itself, and a `sh:NodeShape` whose `sh:targetClass` points at it. A shape
whose `sh:targetClass` names something never declared `a rdfs:Class` is
reported as an error — always declare the class and its shape together.

## Inheritance

```turtle
:ApplicationComponent rdfs:subClassOf :Capability .
```

One `rdfs:subClassOf` triple per child; single inheritance is a convention
here, not something the store enforces, but Gulliver's model treats a class
as extending one parent. The parent must also be a declared `rdfs:Class` —
an undeclared parent, or any inheritance cycle (self-cycle or through a
longer chain), is reported with the full path.

## Properties

Attach a `sh:property` blank node to the class's `NodeShape`:

```turtle
:ApplicationComponentShape a sh:NodeShape ;
    sh:targetClass :ApplicationComponent ;
    sh:property [
        sh:path :name ;
        sh:datatype xsd:string ;
        sh:minCount 1 ;
        sh:maxCount 1 ;
    ] .
```

- `sh:path` — the property's local name.
- The value's range is one of:
  - a scalar: `sh:datatype xsd:string` / `xsd:integer` / `xsd:boolean`;
  - a reference to another element type: `sh:class :OtherClassName` in place
    of `sh:datatype`;
  - an enumeration: `sh:in ( "Active" "Deprecated" )` — a Turtle list of
    string literals — in place of `sh:datatype`.
- `sh:minCount 1` marks it required; omit it to make the property optional.
- `sh:maxCount 1` marks it single-valued; omit it to allow multiple values.

## Relationship types

```turtle
:serving a rdfs:Class, gul:RelationshipType .
:servingShape a sh:NodeShape ;
    sh:targetClass :serving ;
    sh:property [ sh:path gul:source ; sh:or ( [ sh:class :BusinessService ] ) ] ;
    sh:property [ sh:path gul:target ; sh:or ( [ sh:class :BusinessActor ] ) ] .
```

- A relationship type is declared as **both** `rdfs:Class` *and*
  `gul:RelationshipType` — the second is what tells Gulliver's checks to
  report it as a relationship type rather than an element type.
- Endpoints are written as `sh:or` over one `[ sh:class :SomeType ]` per
  permitted type — wrap even a single permitted type in `sh:or ( ... )`, to
  match the shape Gulliver's checks walk when validating endpoint
  references.
- Every named endpoint class must itself be a declared `rdfs:Class`.

## What gets checked

Loading a Turtle schema runs the same store-level checks a compiled YAML
schema goes through, once the file's triples are ingested as-is:

- every class's `rdfs:subClassOf` parent is declared, and there is no
  inheritance cycle (reported with the full path);
- every `sh:targetClass` on a `sh:NodeShape` is a declared class;
- every `sh:class` reference — on a property shape directly, or nested
  inside an `sh:or` list — is a declared class.

Worth being explicit about what's **not** re-checked at this level: the
up-front checks the YAML compiler runs (valid identifiers, no duplicate or
cross-kind name collisions, non-empty source/target lists) aren't separately
enforced against hand-written Turtle. Ingestion simply stores whatever the
file says, so keeping names well-formed and non-colliding is on you.

## Worked example

```turtle
@prefix : <https://gulliver.dev/schema/archimate-lite#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
@prefix gul: <https://gulliver.dev/ns#> .

:Capability a rdfs:Class .
:CapabilityShape a sh:NodeShape ;
    sh:targetClass :Capability .

:BusinessActor a rdfs:Class .
:BusinessActorShape a sh:NodeShape ;
    sh:targetClass :BusinessActor .

:BusinessService a rdfs:Class .
:BusinessServiceShape a sh:NodeShape ;
    sh:targetClass :BusinessService .

:ApplicationComponent a rdfs:Class .
:ApplicationComponent rdfs:subClassOf :Capability .
:ApplicationComponentShape a sh:NodeShape ;
    sh:targetClass :ApplicationComponent ;
    sh:property [ sh:path :name ; sh:datatype xsd:string ; sh:minCount 1 ; sh:maxCount 1 ] .

:serving a rdfs:Class, gul:RelationshipType .
:servingShape a sh:NodeShape ;
    sh:targetClass :serving ;
    sh:property [ sh:path gul:source ; sh:or ( [ sh:class :BusinessService ] ) ] ;
    sh:property [ sh:path gul:target ; sh:or ( [ sh:class :BusinessActor ] ) ] .

:realization a rdfs:Class, gul:RelationshipType .
:realizationShape a sh:NodeShape ;
    sh:targetClass :realization ;
    sh:property [ sh:path gul:source ; sh:or ( [ sh:class :ApplicationComponent ] ) ] ;
    sh:property [ sh:path gul:target ; sh:or ( [ sh:class :Capability ] [ sh:class :BusinessService ] ) ] .
```

(This is `tests/fixtures/archimate-lite.schema.ttl` — the direct
hand-authored Turtle equivalent of `yaml-schema.md`'s worked example. Load
either one and Gulliver reports the same element and relationship types.)

## Seeing the result

```
gulliver schema check my-schema.ttl
```

Same command as YAML, dispatched by file extension (`.ttl`/`.turtle` vs.
`.yaml`/`.yml`).
