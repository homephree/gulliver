# Writing a model in YAML

A Gulliver model instantiates the vocabulary declared by one or more schemas:
elements of the schemas' classes, relationships of the schemas' relationship
types, connecting elements declared in this same file. You author it in
YAML, and `gulliver model <model>` compiles it to RDF and checks it against
the schemas the model itself names.

**A model names the schema files it's based on, directly, in `schemas:`.**
This replaced an earlier design where a model instead wrote its own
`prefixes`/`default` map by hand and relied on `--schema` to supply the
actual schema files separately — that meant re-deriving, from memory, which
schema files a model needed every time you ran a command. Now the model
says so once, in the file — and picks its **own** label for each one,
rather than borrowing whatever prefix the schema happens to call itself:

```yaml
schemas: [default:archlang-epr.schema.yaml, fhir:fhir-lite.schema.yaml]
```

```
gulliver model epr-fhir-exchange.model.yaml
```

No flags needed at all — `tests/fixtures/epr-fhir-exchange.model.yaml` is a
worked example, an EPR's archlang application layer alongside the FHIR
clinical data behind it, checking cleanly with nothing but its own path on
the command line. Its own header comment notes the one thing this
combination doesn't support directly — a relationship crossing between the
two schemas' vocabularies with neither schema importing the other — for
which see [`profiles.md`](profiles.md): a third schema that imports both
and declares the crossing relationship, rather than two schemas importing
each other.

`--schema` still exists, but only for a hand-authored `.ttl`/`.turtle`
model, which has no `schemas:` field of its own to declare this in — see
[`ttl-model.md`](ttl-model.md). A YAML model never needs it: everything
goes in `schemas:` instead. It accepts a directory in place of a single
file (expanded non-recursively to every `.yaml`/`.yml`/`.ttl`/`.turtle`
file directly inside it).

A *model* importing another model (Phase 5, [`dev_log/PHASE-5.md`](../dev_log/PHASE-5.md))
is a different kind of composition: its elements and relationships join
the importing model's own data before checking, which is what makes model
arithmetic and change sets possible without a separate mechanism. That's
`imports:`, below — a genuinely different field from `schemas:`, doing a
genuinely different job, but named the same way: file paths, resolved
relative to this file's own directory, discovered and checked with no
flag needed for the common case either. Unlike `schemas:`, there is no
`--model` flag at all — a model's own `imports:` is the only mechanism,
full stop.

## Top-level shape

```yaml
id: <string>
namespace: <IRI>
schemas: [<default|label>:<path>, ...]   # schema files this model is based on
imports: [<path> | <label>:<path>, ...]  # optional, defaults to [] — other model files to compose with
elements: [...]        # optional, defaults to []
relationships: [...]   # optional, defaults to []
retract: [<id> | <label>:<id>, ...]   # optional, defaults to [] — Phase 5/6
```

- **`id`** — this model's identifier, and (unlike a schema) all it needs:
  models have no `version` field yet. It names the graph the model's triples
  are stored under internally, so it should be stable and unique among the
  models you load side by side.
- **`namespace`** — the base IRI every element and relationship *id* in this
  file is appended to when compiled to RDF. This is deliberately a
  *separate* concept from `schemas` below: `namespace` is this model's own
  identity space (where the things it describes live), while `schemas`
  names vocabulary (what classes/relationship types those things are
  instances of). Conflating them would make the common case more verbose,
  not less — see "dev_log/RDF wrapping design.md" for the reasoning.
- **`schemas`** — each entry is `"<default|label>:<path>"`: a schema file
  path, resolved relative to *this file's own directory* (so the list is
  portable regardless of what directory you run `gulliver` from), prefixed
  with either the literal keyword `default` or a label — **chosen by this
  model, not borrowed from the schema's own `prefix:` header**. Exactly
  one entry must say `default` (a bare `type: Patient` resolves under it);
  every other entry is reached by the label this model gave it
  (`type: fhir:Patient` reaches whichever entry said `fhir`).

  Because the label is the model's own choice, two independently-authored
  schemas that happen to declare the same `prefix:` header internally can
  still both be named by one model — just give one of them a different
  label here. Two entries in the *same* `schemas:` list choosing the same
  label for two different schemas is still rejected (reported as a
  diagnostic, never silently shadowed); the same schema named twice under
  the same label is harmless.

  These are also exactly what `model check` validates the model against —
  see "What `schemas:` does, precisely" below for the one thing it
  *doesn't* automatically cover.

- **`imports`** — other model *files* this model composes data from (Phase
  5), resolved relative to this file's own directory — the same
  convention as `schemas` above, just naming models instead of schemas.
  That model's elements and relationships — and everything it in turn
  imports — join this model's own view before checking, the same union a
  schema's own import closure performs, just applied to instances instead
  of vocabulary. This is what makes a change set and a plain model the
  same kind of file: a model importing another model with nothing else is
  a change set with nothing added or retracted.

  `gulliver model` discovers and ingests every path named here
  automatically, transitively (a change set on a change set on a baseline
  resolves from one command, no flags at all) — there is no `--model`
  flag at all; edit this list to compose with another model, full stop.
  An `imports:` entry naming a file that doesn't exist is a plain "failed
  to read" diagnostic, not a "wasn't supplied" hedge — there's no flag to
  pass instead, the fix is fixing the path.

  **Reaching back into an imported model's own elements: shared namespace,
  or a label.** A relationship's `source`/`target` (and a `retract` entry)
  resolves as a bare id — concatenated with *this file's own* `namespace`,
  never a search — unless it's qualified as `label:id`. A bare
  `target: cap-integrated-record` only reaches the baseline's element of
  that id if this file's `namespace` is the *same* IRI the baseline used;
  a fresh namespace of the change set's own is right when it introduces new
  elements with their own identity, wrong when it needs to point back at
  ones the baseline already owns — *unless* the `imports:` entry for that
  baseline is given its own label:

  ```yaml
  namespace: "https://example.org/my-change-set#"   # doesn't match the baseline's
  imports: [baseline:hospital-baseline.model.yaml]
  retract: [baseline:ambulance-clinician]

  relationships:
    - id: r1
      type: serving
      source: baseline:summary-service   # reaches into the baseline directly
      target: my-own-element             # bare — resolves against this file's own namespace
  ```

  A label only reaches a *direct* `imports:` entry, not anything only
  reached transitively through it; two entries in one model choosing the
  same label is rejected the same way a duplicate `schemas:` label is. See
  `tests/fixtures/hospital-baseline.model.yaml` and
  `tests/fixtures/hospital-plus-telehealth.model.yaml` for a worked pair sharing
  one namespace (the bare-id case), and
  `tests/fixtures/hospital-qualified-change-set.model.yaml` for the labeled case
  with two distinct namespaces.

  **An unlabeled `imports:` entry whose namespace doesn't match is
  rejected, not just wrong.** Since a bare id is always resolved by pure
  string concatenation against *this* file's own `namespace` — never a
  search — an unlabeled import whose own namespace differs would produce
  a wrong IRI the moment anything referenced it. `derive_import_labels`
  catches this eagerly, at load time (mirroring `schemas:`'s own
  `default`-requirement check): give the import its own label instead —
  see `tests/fixtures/hospital-mismatched-namespace.model.yaml` for the
  rejection and its message.

- **`retract`** — optional, defaults to `[]`. A list of element or
  relationship ids from this model's resolved import closure whose triples
  should be excluded from the view before checking. Each entry is a bare
  id (resolved against this model's own `namespace`) or `label:id`
  (resolved against a labeled `imports:` entry's own namespace — see
  above). Retracting an id expands, at resolve time, to every triple
  currently asserted with that subject across the imports it names — so
  `retract: [epic-epr]` removes the whole element, but any relationship
  still pointing at it will now have a dangling endpoint, reported the
  same way a mistyped `type:` is (see "What gets checked, and when"
  below). List the relationship ids alongside it to retract them too.
  There is deliberately no query-style retraction (e.g. "retract
  everything of type X") — an id you write down is an id you can read
  back later. See [`dev_log/PHASE-5.md`](../dev_log/PHASE-5.md) for why this needs no new
  constraint kind: it's resolved before `check_model` ever runs.

## What `schemas:` does, precisely

Naming a schema in `schemas:` reads only its **header** — `id`,
`namespace` (and, for the entry marked `default`, also its own `prefix:`,
purely so `gulliver convert` still emits a readable CURIE for it rather
than the bare keyword — see `workspace.rs`'s `derive_prefixes_from_schemas`) —
to derive this model's own prefix for it, and separately ensures that
schema is loaded and checked (its shapes are what `model check` validates
this model against). It does **not** walk that schema's own `imports:` to
discover further schemas for you — those are a *schema-level* concern,
resolved by the schema-level closure check, exactly as it always was.

In practice this means: **name every schema whose prefix you actually
write a `type:` under**, directly. A model that names only a profile
(`schemas: [default:interface-profile.schema.yaml]`) and writes no
bare/qualified reference into the base vocabularies it constrains can rely
on the profile's *own* `imports:` to require those at the schema-checking
level — but the moment the model itself writes `type: fhir:Bundle`, it
must name `fhir-lite.schema.yaml` directly (with its own chosen label,
here `fhir`), because that label has to come from *somewhere*, and only a
schema named in *this* model's own `schemas:` is ever consulted for one.
`tests/fixtures/hospital-epr.model.yaml` is a worked example naming all three of
the schemas it actually writes types under (`archlang-epr.schema.yaml`
as `default`, `fhir-lite.schema.yaml` as `fhir`,
`interface-profile.schema.yaml` as `prof`), even though the profile itself
already imports two of them at the schema level.

Only a YAML-authored schema has a header to read this way — a `schemas:`
entry can't point at a `.ttl` file (see [`ttl-schema.md`](ttl-schema.md)
for hand-authored Turtle schemas, which have no `prefixes`/`default`
metadata in this sense at all). If you need to check a model against a
Turtle schema, supply it the old way, via `--schema`.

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
- **`type`** — a class name, bare (resolves under whichever `schemas:`
  entry said `default`) or qualified (`otherprefix:Name`, resolves under
  whichever `schemas:` entry chose that label instead). Resolution is
  purely mechanical against the prefixes derived from this file's own
  `schemas:` — compiling never looks at `--schema`, and always succeeds
  (an unresolved prefix falls back to a placeholder). Whether the
  resulting class is actually declared by some given schema is `model
  check`'s question, not compilation's — see "What gets checked, and when"
  below.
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
- **`type`** — a relationship-type name, bare or qualified, resolved exactly
  the same way as an element's `type`.
- **`source`** / **`target`** — the `id` of an element, bare (resolves
  against this file's own `namespace` — an element declared in this same
  model file, or one from a same-namespace import) or qualified
  (`label:id`, resolves against a labeled `imports:` entry's own
  namespace instead — see `imports:` above). Neither form is enforced at
  compile time: an id that doesn't resolve to any real element still
  compiles, and `model check` reports it downstream (as an endpoint with
  no matching type — see below), the same way it reports a
  wrong-*typed* endpoint.

## What gets checked, and when

**Compiling the YAML does the least work necessary to produce valid RDF,
and nothing more — it is a translator, not a validator.** The only things
it rejects are syntax-safety concerns, not business-logic ones: a non-empty
default prefix (derived from `schemas:`) must actually be declared (a
whole-file problem — every bare reference in the file would otherwise be
meaningless), every identifier (element/relationship id, property name, and
each half of a `type:` reference) must be validly formed — embeddable in an
IRI without corrupting the output — and a duplicate element/relationship id
is rejected (RDF is a set, so a second declaration with the same id
wouldn't be *rejected* by RDF itself, it would silently *merge* into the
first — the authoring mistake would vanish rather than being caught). All
of these are about producing correct RDF at all, not about whether the
model is right. A model with an empty `schemas:` list and no elements is
allowed to compile trivially — there's nothing to resolve yet — but
`model check` will still reject it for having nothing to check against
(see "Seeing the result" below).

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
schemas: [default:archlang-lite.schema.yaml]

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

(This is `tests/fixtures/hospital-baseline.model.yaml`, checked against
`tests/fixtures/archlang-lite.schema.yaml` from `yaml-schema.md`'s worked example
— named directly in `schemas:` above, needing no `--schema` at all.)

## Seeing the result

```
gulliver model hospital-baseline.model.yaml
```

prints a summary (model id, the schema ids it was checked against, element
and relationship counts) on success, or the collected diagnostics (and a
non-zero exit code) if the model doesn't conform (`--check` is the same
thing, explicit — it's the default action). At least one schema is still
required overall, from `schemas:` (or, for a `.ttl`/`.turtle` model only,
`--schema`) — checking against none is rejected outright, since there
would be nothing to check conformance against.

To see the actual compiled Turtle instead — e.g. to check how `schemas:`
resolved into prefixes — use `gulliver convert model hospital-baseline.model.yaml`,
a separate subcommand (not a flag, since its output is Turtle text, not a
YAML summary). It needs no `--schema` **flag** either: it does still read
(never compile or check) each schema `schemas:` names, since that's where
its prefixes come from — see "What `schemas:` does, precisely" above.

