# Writing a model in YAML

A Gulliver model instantiates the vocabulary declared by one or more schemas:
elements of the schemas' classes, relationships of the schemas' relationship
types, connecting elements declared in this same file. You author it in
YAML, and `gulliver model check <model> --schema <schema>...` compiles it to
RDF and checks it against those schemas' SHACL shapes.

Unlike a schema, **a model does not declare which schema it maps to inside
the file.** You give it the schemas on the command line instead:

```
gulliver model check hospital-baseline.yaml --schema archimate-lite.yaml
```

This is the roadmap's "import relation" — a model's `type:` names are
resolved against the combined vocabulary of every `--schema` given, not a
reference baked into the model file. Repeat `--schema` to check against
several at once (e.g. two schemas plus a joining metamodel, once schema
composition lands).

## Top-level shape

```yaml
id: <string>
namespace: <IRI>
elements: [...]        # optional, defaults to []
relationships: [...]   # optional, defaults to []
```

- **`id`** — this model's identifier, and (unlike a schema) all it needs:
  models have no `version` field yet. It names the graph the model's triples
  are stored under internally, so it should be stable and unique among the
  models you load side by side.
- **`namespace`** — the base IRI every element and relationship id in this
  file is appended to when compiled to RDF, exactly like a schema's
  `namespace` — but note that a *property's* predicate ends up in the
  *schema's* namespace instead (see below), not this one.

## Elements

```yaml
elements:
  - id: cap-integrated-record
    type: Capability
    properties:            # optional, defaults to {}
      name: ["Integrated longitudinal care record"]
```

- **`id`** — this element's identifier. More permissive than a schema name:
  letters, digits, `_`, and `-` are all fine after the first character (e.g.
  `cap-integrated-record`) — only a leading `-` is rejected. It must be
  unique across every element *and* relationship id in the file; an element
  and a relationship can't share an id either.
- **`type`** — the local name of a class declared in one of the schemas
  given via `--schema`, resolved by name only. If exactly one given schema
  declares a class with that name, it resolves normally. If none does, or
  more than one does (no syntax exists yet to say which schema was meant),
  compiling still *succeeds* — but `model check` then reports the element's
  type as undeclared (see "What gets checked, and when" below).
- **`properties`** — a map from property name to a list of string values.
  **Every property value is a list, even a single-valued property** —
  `name: ["Some value"]`, not `name: "Some value"`. This keeps the on-disk
  shape uniform regardless of a property's cardinality, and lets the
  schema's own `sh:minCount`/`sh:maxCount` (from that property's declaration
  — see [`yaml-schema.md`](yaml-schema.md)) be the one place cardinality is
  enforced, checked when you run `model check`, not duplicated here.

  **Values are always strings.** A property whose schema `range` is
  `integer` or `boolean` is still written as a string (e.g. `count: ["3"]`)
  — `model check` parses it back and reports a violation if it doesn't
  parse as that type. A property whose schema `range` is another *class*
  (a reference-typed property) isn't populated this way at all in the
  current version — connect two elements with a `relationships:` entry
  instead (see below). Declaring such a property as `required` in the
  schema and never providing it will correctly report a missing-value
  violation; there's no way yet to satisfy it from a model file directly.

## Relationships

```yaml
relationships:
  - id: serving-1
    type: serving
    source: summary-service
    target: ambulance-clinician
```

- **`id`** — same identifier rule and uniqueness scope as an element's `id`.
- **`type`** — the local name of a relationship type declared in one of the
  given schemas, resolved the same way as an element's `type`.
- **`source`** / **`target`** — the `id` of an element declared *in this
  same model file* (not the schema), though this too isn't enforced at
  compile time: an id that doesn't match any element still compiles, and
  `model check` reports it downstream (as an endpoint with no matching
  type — see below), the same way it reports a wrong-*typed* endpoint.

## What gets checked, and when

**Compiling the YAML does the least work necessary to produce valid RDF,
and nothing more — it is a translator, not a validator.** The only things
it rejects are syntax-safety concerns, not business-logic ones: an
identifier that isn't validly formed (it has to be embeddable in an IRI
without corrupting the output), and a duplicate element/relationship id
(RDF is a set, so a second declaration with the same id wouldn't be
*rejected*, it would silently *merge* into the first — the authoring
mistake would vanish rather than being caught). Both are about producing
correct RDF at all, not about whether the model is right.

Everything else — `type:` resolution, relationship endpoints, and the
actual question of whether this model *conforms* to the given schemas — is
answered in one place, once the model's triples are in the store, by
evaluating each schema's SHACL shapes against the matching model instances.
This is deliberate: it's the same single validation path that's the *only*
thing checking a hand-authored Turtle model (which has no compile step at
all to catch anything up front), so there's one place that decides whether
a model is correct, not two:

- **cardinality** — a property with fewer values than `sh:minCount`, or more
  than `sh:maxCount`, is reported;
- **datatype** — a value for an `integer`/`boolean`-range property that
  doesn't parse as one is reported;
- **enumeration** — a value not among an enum's declared values (`sh:in`) is
  reported;
- **relationship endpoints** — a relationship whose `source`/`target`
  element's actual type isn't one of the types the relationship type
  permits is reported. (Under the hood this is the *same* check as an
  element property's `sh:class` constraint — a relationship's
  `gul:source`/`gul:target` are ordinary SHACL property shapes on its own
  type, not a special case.)
- **subclass instances see their parent's shape too** — an instance of a
  class that `extends` another is checked against *both* shapes' property
  constraints, matching SHACL's own `sh:targetClass` semantics (a shape
  targeting a class also targets its subclasses' instances). A subclass
  shape only needs to add what's genuinely new for that subclass.
- **undeclared types** — a model instance whose type isn't declared in *any*
  given schema is reported here — this is the *only* place a mistyped or
  ambiguous `type:` name, or a dangling relationship endpoint, is ever
  caught, for both a compiled YAML model and a hand-authored Turtle one.

As with schema checking, problems are **collected, not stopped at the
first one** — one run of `model check` reports everything wrong at once.

## Worked example

```yaml
id: hospital-baseline
namespace: "https://example.org/hospital#"

elements:
  - id: cap-integrated-record
    type: Capability
    properties:
      name: ["Integrated longitudinal care record"]

  - id: ambulance-clinician
    type: BusinessActor

  - id: summary-service
    type: BusinessService

relationships:
  - id: serving-1
    type: serving
    source: summary-service
    target: ambulance-clinician
```

(This is `tests/fixtures/hospital-baseline.yaml`, checked against
`tests/fixtures/archimate-lite.yaml` from `yaml-schema.md`'s worked example.)

## Seeing the result

```
gulliver model check hospital-baseline.yaml --schema archimate-lite.yaml
```

prints a summary (model id, the schema ids it was checked against, element
and relationship counts) on success, or the collected diagnostics (and a
non-zero exit code) if the model doesn't conform. At least one `--schema` is
required — checking against none is rejected outright, since there would be
no vocabulary to resolve `type:` names against.
