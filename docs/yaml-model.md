# Writing a model in YAML

A Gulliver model instantiates the vocabulary declared by one or more schemas:
elements of the schemas' classes, relationships of the schemas' relationship
types, connecting elements declared in this same file. You author it in
YAML, and `gulliver model <model>` compiles it to RDF and checks it against
the schemas the model itself names.

**A model names the schemas it's based on, by id, in `schemas:`** — and picks
its **own** local label for each one, rather than borrowing whatever the
schema happens to call itself:

```yaml
schemas: [default:@archlang-epr, fhir:@fhir-lite]
```

```
gulliver model epr-fhir-exchange.model.yaml
```

Where an id is found is the **library path's** business (see
[`library.md`](library.md), `gulliver doc library`), not written in the
model: `--library <file, directory or glob>` (repeatable), a `gulliver.yaml`
or `GULLIVER_LIBRARY` — a file's own directory is *not* searched, so a model
with its schemas beside it needs `--library .`.
`tests/fixtures/epr-fhir-exchange.model.yaml` is a worked example, an EPR's
archlang application layer alongside the FHIR clinical data behind it. Its
own header comment notes the one thing this combination doesn't support
directly — a relationship crossing between the two schemas' vocabularies
with neither schema importing the other — for which see
[`profiles.md`](profiles.md): a third schema that imports both and declares
the crossing relationship.

`--schema <id>` still exists, but only for a hand-authored `.ttl`/`.turtle`
model, which has no `schemas:` field of its own to declare this in — see
[`ttl-model.md`](ttl-model.md). A YAML model never needs it.

A *model* importing another model is a different kind of composition: its
elements and relationships join the importing model's own data before
checking, which is what makes model arithmetic and change sets possible
without a separate mechanism. That's `imports:`, below — a genuinely
different field from `schemas:`, doing a genuinely different job, but
written the same way: `label:@id`, resolved through the same library.

## Ids, parts and the library

A model's `id` names a *thing*; a **file is a part of it**. Every file that
says the same `id` (and is on the library path) is a part of that model, and
the model is their union — so one large model, or one hospital's estate
spread over many files, is simply many files sharing an id, and a
*scenario* is a different set of parts on the library path, not a different
id (`gulliver doc library`). Parts of one id:

- must **agree on `namespace`** if they state one (a part that omits it
  takes the one the others state; disagreement is an error naming both
  files);
- **union** on `schemas:`, `imports:`, `log:` and on the elements and
  relationships they declare (`retract:`, `unset:`, `unlink:` and `restore:`
  apply in the order of the parts — see `retract` below);
- may not use one label for two different ids.

## Top-level shape

Only the fields below exist; an unknown one (`schema:` for `schemas:`, say) is rejected by name
with the fields that do, never silently ignored. A bare `type:` needs a default schema —
`schemas: [default:@<schema-id>]` — and `gulliver` says so if there is none.

```yaml
id: <string>
namespace: <IRI>                          # optional — derived from the id when left out
schemas: [<default|label>:@<id>, ...]     # schemas this model is based on; or a map  {default: <id>, <label>: <id>}
imports: [<label>:@<id> | "@<id>", ...]   # optional, defaults to [] — other models to compose with; or a map  {<label>: <id>}
elements: [...]        # optional, defaults to []
relationships: [...]   # optional, defaults to []
retract: [<id> | <label>:<id>, ...]   # optional, defaults to [] — take whole elements away
unset: [{id, property, value?}, ...]  # optional — take a property's values away, or one of them
unlink: [{source, property, target}, ...]   # optional — take links away
restore: [<label>:<id>, ...]          # optional — put back what an earlier part took from an import
```

- **`id`** — this model's identifier, and the name other models import it
  by. Restricted to a prefix-safe charset (a letter or `_`, then letters,
  digits, `_` or `-`). Versions live in the id if they matter
  (`hospital-2026`); there is no `version:` field.
- **`namespace`** — the base IRI every element and relationship *id* in this
  model is appended to when compiled to RDF. Optional: left out, it is
  derived as `https://humphries.tech/model/<id>#` — absolute, ending in
  `#`, identical for every part of the id on every machine, and (since the
  domain is one we own) resolvable by design, so
  `https://humphries.tech/model/hospital#abcd` can be dereferenced to
  describe the thing it names. State it explicitly when the IRIs matter
  beyond this project: renaming the id changes every derived IRI.

  Deliberately a *separate* concept from `schemas` below: `namespace` is
  this model's own identity space (where the things it describes live),
  while `schemas` names vocabulary (what classes/relationship types those
  things are instances of).
- **`schemas`** — each entry is `"<default|label>:@<id>"`: a schema id,
  prefixed with either the literal keyword `default` or a label **chosen by
  this model**. Exactly one entry must say `default` (a bare `type:
  Patient` resolves under it); every other entry is reached by its label
  (`type: fhir:Patient`). A schema-less model (nothing here at all) is fine
  — a pure composition has no bare `type:` to resolve.

  A label maps to **exactly one id**: `x:@a` and `x:@b` is rejected, never
  silently shadowed — a label is a name, not a search. (Two labels for one
  id is fine, as is the same entry twice.) To span several files under one
  prefix, make them parts of one schema id. These schemas are also what
  `gulliver model` checks the model against.

  **Two ways to write the list.** The entry strings above, or a map from label
  to id, which needs no `@`:

  ```yaml
  schemas: {default: phase, links: phase-links}     # the same as [default:@phase, links:@phase-links]
  imports: {base: hospital-baseline}                # the same as [base:@hospital-baseline]
  ```

  Both mean the same, keep the order written, and `describe`/`convert` write the
  list form. A map has no way to say "the label is the id" (`@x`); write
  `{x: x}`.

  **Quote an entry that starts with `@`.** YAML reserves `@` at the start of a
  value, so `imports: [@hospital]` does not parse. Write `["@hospital"]` (or
  `[hospital:@hospital]`, or the map `{hospital: hospital}`).

- **`imports`** — other *models*, by id, this model composes data from. Each
  entry is `"<label>:@<id>"`, or `"@<id>"` in which case the label is the
  id (`["@hospital"]` is `[hospital:@hospital]`; quoted, because YAML cannot start a value with `@`). That model's elements and
  relationships — and, in turn, what *it* imports — join this model's own
  view before checking: the same union a schema's import closure performs,
  applied to instances instead of vocabulary. This is what makes a change
  set and a plain model the same kind of file: a model importing another
  with nothing else is a change set with nothing added or retracted.

  **Reaching an imported id's objects: by label.** A relationship's
  `source`/`target` (and a `retract` entry) is a bare id — **this model's
  own** (any of its parts) — unless it's qualified `label:id`, which
  reaches the object of that name in the id the label stands for:

  ```yaml
  id: my-change-set
  schemas: [default:@archlang-lite]
  imports: [base:@hospital-baseline]
  retract: [base:ambulance-clinician]

  relationships:
    - id: r1
      type: serving
      source: base:summary-service     # reaches into the import by label
      target: my-own-element           # bare — this model's own
  ```

  **Scope is explicit and not transitive.** An import brings *that id* into
  scope. Objects of an id reached only through it are not nameable unless
  you import that id yourself — so an aggregate id does not re-export what
  it imports, and a model that mentions baseline objects imports the
  baseline too. (Checks and views still include the whole closure; "scope"
  governs what you can *refer to*, not what is hidden from the drawing.)
  See `tests/fixtures/hospital-plus-telehealth-and-monitoring.model.yaml`
  (imports both the change set and the baseline it points into),
  `tests/fixtures/hospital-qualified-change-set.model.yaml` (a label chosen
  for the baseline) and `tests/library_command.rs`.

  A label may not be `default` (reserved for `schemas:`), nor be used by
  both a `schemas:` and an `imports:` entry (they share one Turtle prefix
  space).

- **`retract`** — optional, defaults to `[]`. Ids, **in an imported id or in
  an earlier part of this one**, whose triples are removed from the view
  before checking. Each entry is a bare id (this model's own) or `label:id`
  (in the imported id that label stands for). Retracting an id removes every
  triple asserted with that subject — so `retract: [epic-epr]` removes the
  whole element, but any relationship still pointing at it now has a dangling
  endpoint, reported the same way a mistyped `type:` is. List the
  relationship ids alongside it to retract them too. There is deliberately
  no query-style retraction — an id you write down is an id you can read
  back later.

  **Retraction follows the library order.** A part's `retract:` removes what
  the model's imports and its *earlier* parts say about the element. What
  the same part, or a later one, says about it stands. So:

  - **To replace an element, retract it and declare it again**, in the same
    file or a later one. The replacement keeps the name, so relationships
    that point at it still hold; nothing of the old declaration (its type,
    its properties) is left.

    ```yaml
    retract: [epic-epr]
    elements:
      - id: epic-epr
        type: ApplicationComponent
        properties:
          name: ["The new record system"]
    ```

  - A `retract` entry that matches nothing asserted before it is an error.
    That covers a mistyped id, and a file that retracts something only it
    (or a later part) declares. Two parts may retract the same element.
  - `gulliver model <target> --explain` and `gulliver retractions` say, for
    each entry, which file declared it, what it removed, and whether the
    element was declared again (replaced, not removed).

- **`unset`**, **`unlink`**, **`restore`** — optional. They take away less
  than a whole element, and put back. Like `retract`, each changes the id
  that declares it, follows the library order (it acts on what the imports
  and *earlier* parts say; what the same part or a later one says stands),
  and is an error when it matches nothing.

  ```yaml
  id: keep-ward-22
  schemas: [default:@care]
  imports: [base:@northvale]

  unset:
    - {id: "base:ward-22", property: tags, value: escalation}   # one value
    - {id: "base:ward-22", property: notes}                     # every value
  unlink:
    - {source: "base:summary-service", property: serves, target: "base:ward-22"}
  restore: ["base:ward-21"]
  ```

  - **`unset`** takes values of one property from an element that stays:
    the one `value` given, or every value when there is none. `value` is
    read as text, as a property value is. `property` is a property name the
    schema declares: bare (the default schema) or `label:name`, the rule
    `links:` follows. To change a many-valued property, unset the old value
    and set the new one, in the same file if you like.
  - **`unlink`** takes one link away. Write the entry exactly as the
    `links:` entry (or the element's `references:`) that made it:
    `source`, `property`, `target`. Both ends stay.
  - **`restore`** puts back everything the imports say of an element that an
    earlier part of this id took away, whole (`retract`) or in part
    (`unset`, `unlink`). It applies to imported elements only: to bring back
    an element of this model's own, declare it again. What this model's own
    earlier parts added to the element does not come back. A restore with
    nothing to undo is an error.
  - Within one file the order is fixed: `restore`, then `retract`, `unset`
    and `unlink`, then what the file declares. So a file can restore an
    element and take one value from it, or unlink and link to move a link.
  - `--explain` and `gulliver retractions` report each entry with its `kind`
    (`element`, `property`, `value`, `link` or `restore`), what it removed
    or put back, and whether a later part restored it.

  **A retraction changes the id that declares it.** Retract something in
  one of `hospital`'s parts and `hospital` is different for everyone who
  imports it. Consequences worth knowing:

  - A retraction does not reach back into the id it retracts *from*: if `m`
    says `retract: [hosp:firewall]`, then `m` (and whatever imports `m`)
    lacks `firewall`, but `hospital` itself is unchanged — a model that
    imports both `m` and `hospital` sees `firewall` again, unless it
    retracts it too. Explicit, not surprising.
  - A retract may reach across parts of the same id — that is how a scenario
    part removes what the baseline part declared.

## What `schemas:` does, precisely

Naming a schema in `schemas:` gives this model a **label** for that schema's
namespace (which is its stated `namespace:`, else the derived one), and
ensures the schema is loaded and checked — its shapes are what `gulliver
model` validates this model against. For the entry marked `default`, the
schema's own id is *also* used as a prefix in `gulliver convert` output,
purely so the Turtle stays readable (`archlang-lite:Capability`, not
`default:Capability`).

It does **not** walk that schema's own `imports:` to give you labels for
more schemas — those are a *schema-level* concern, resolved by the
schema-level closure check (and loaded, checked and found on the library
automatically). In practice: **name every schema whose vocabulary you
actually write a `type:` under**, directly. `tests/fixtures/hospital-epr.model.yaml`
is a worked example naming all three of the schemas it writes types under
(`archlang-epr` as `default`, `fhir-lite` as `fhir`, `interface-profile`
as `prof`), even though the profile itself already imports two of them at
the schema level.

A Turtle schema has no header to carry its id, so its id is its filename
(`archlang-lite.schema.ttl` is `archlang-lite`) — and it can be named in
`schemas:` like any other.

## Elements

```yaml
elements:
  - id: cap-integrated-record
    type: Capability
    properties:            # optional, defaults to {}
      name: ["Integrated longitudinal care record"]
```

- **Only these fields.** An element has `id`, `type` and `properties`, nothing
  else; an unknown field (a `source:` or `target:` on an element, a misspelt
  `properties`) is rejected with the field named, not ignored. Relationships
  go under `relationships:`, never `elements:`.
- **`id`** — this element's identifier. More permissive than a schema name:
  letters, digits, `_`, and `-` are all fine after the first character (e.g.
  `cap-integrated-record`) — only a leading `-` is rejected. It must be
  unique across every element *and* relationship id in the file; an element
  and a relationship can't share an id either. (The same id in two *parts*
  of one model is not an error: they are the same name declared twice, a
  collision that merges — the parts' triples are unioned, and where two
  parts give different values for a single-valued property of the same element, the
  **later part in library order wins** and `--explain` says so; two values in one part
  are still a `check` cardinality violation. See `gulliver doc library`.)
- **`type`** — a class name, bare (resolves under whichever `schemas:`
  entry said `default`) or qualified (`otherprefix:Name`, resolves under
  whichever `schemas:` entry chose that label instead). Resolution is
  purely mechanical against the labels this model's `schemas:` gave —
  compiling never searches a schema, and always succeeds
  (an unresolved prefix falls back to a placeholder). Whether the
  resulting class is actually declared by some given schema is `model
  check`'s question, not compilation's — see "What gets checked, and when"
  below.

  **One type or several.** `type: Objective` or `type: [Objective, Need]`: the element is an
  instance of each, every type's shape applies to it, and the first names the namespace its
  bare property keys are in. At least one type must be concrete (an abstract class may be
  there beside it, as a mixin). A view draws `«Need, Objective»` (types in name order, so a
  drawing is the same every time) and `--type Need` keeps the element.
- **`properties`** — a map from property name to a value or a list of values:
  `name: Some value` and `name: ["Some value"]` are the same. Either way the schema's own
  `sh:minCount`/`sh:maxCount` (from that property's declaration — see
  [`yaml-schema.md`](yaml-schema.md)) is the one place cardinality is enforced, checked when
  you run `check`, not here. The same holds for `references:` (`manager: bob` or
  `manager: [bob]`). Gulliver writes the list form back out.

  **Values are always strings.** A property whose schema `range` is
  `integer`, `boolean`, `decimal`, `date` or `datetime` is still written as a
  string (e.g. `count: ["3"]`, `opened: ["2019-04"]`; a bare `3` or `true` is read as that text,
  but quote a number that must keep its written form, as `1.10` alone reads as `1.1`) — `model check` parses
  it back and reports a violation if it doesn't parse as that type.

- **Property keys: bare, or `label:name`.** A bare key (`name`) is a property of the element's own
  type's schema, so it lands in that schema's namespace. A class that **extends a class of another
  schema** also has the properties it inherits from that parent, and those belong to the *parent's*
  namespace: the parent's shape looks for them there, so a bare key written under the subclass would
  never satisfy it. Write such a key with the label this model gave the parent's schema in `schemas:`:

  ```yaml
  schemas: [default:@widgets, b:@base]        # Widget (in widgets) extends b:Thing (in base)
  elements:
    - id: w1
      type: Widget
      properties:
        "b:name": ["Sprocket"]                # inherited from base, so it is written with base's label
        colour: ["red"]                       # declared by Widget itself: bare
      references:
        ownedBy: [o1]                         # same rule for a reference key
  ```

  The key is a plain string rule, like `type:` and `links:`: a bare key uses the type's schema, `label:name`
  uses the schema that label names, and Gulliver never searches the schemas to work out which is meant. The
  label must be one of this model's `schemas:` labels (`default` included); another is reported at once,
  naming the labels there are. Gulliver's parser reads `b:name:` unquoted (the colon is not followed by a space), so quoting is optional;
  quote it if the file also goes through another YAML tool. If you forget the label, `check`
  says what it found instead: the element has a value for the same name in the wrong namespace.

- **`references`** — a map from property name to a list of element ids, for a
  property whose schema `range` is a *class* (an element-valued property).
  A bare id is an element of this model; `label:id` is one from an import.

  ```yaml
  - id: ward-7
    type: Unit
    properties:
      name: ["Ward 7"]
      opened: ["2019-04"]
    references:
      location: [calderdale-site]
  ```

  A key may also name a **relationship type** (`references: {memberOf: [t1]}`), a
  shorthand for a relationship that needs no node of its own. It is the same
  direct triple, and `check` holds its ends to the type's `source` and `target`
  (a property of that name on the element's own class wins). It can carry no
  properties; for that, write the relationship under `relationships:`. A key
  that is neither is reported by `check` as a warning (`N elements of type T
  have <key>, which T does not declare`), once per type and key.

  It compiles to a direct triple (`:ward-7 default:location :calderdale-site`),
  so a query follows it with no relationship node, and `view` draws it as an edge
  labelled with the property name. `check` reports a target that doesn't exist,
  or that is not an instance of the property's range; a literal given under
  `properties:` where the schema wants an element is reported too. Connect two
  elements with a `relationships:` entry instead when the link needs an identity
  of its own (it is a relationship type in the schema).

- **`links`** (a top-level list, beside `elements:`) — the same link, for an element
  that is *not* declared in this file: one in another part of the id, or in an import. It
  is how a change set adds a fact about an inherited element.

  ```yaml
  links:
    - {source: "core:ctl-isolation", property: mitigatingActualResource, target: new-building}
  ```

  `source` and `target` are ids (bare or `label:id`), `property` a schema property name
  (bare, or `label:name`). A link has no identity of its own, so it cannot be retracted
  by id: a later part takes it away by writing the same entry under `unlink:` (or by retracting
  its source element, which takes everything).

## Relationships

```yaml
relationships:
  - id: serving-1
    type: serving
    source: summary-service
    target: ambulance-clinician
    properties: {since: ["2019-04"]}      # optional; declared on the relationship type
```

- **Only these fields**: `id`, `type`, `source`, `target`, and optionally `properties` and `references`, written exactly as on an element (see above). They
  must be declared on the relationship type in the schema; the same checks apply (required, range, a bare key or `label:name`).
- **`id`** — same identifier rule and uniqueness scope as an element's `id`.
- **`type`** — a relationship-type name, bare or qualified, resolved exactly
  the same way as an element's `type`.
- **`source`** / **`target`** — the `id` of an element, bare (resolves
  against this model's own namespace — an element declared in any part of
  this model) or qualified (`label:id`, resolves in the imported id that
  label stands for — see `imports:` above). Neither form is enforced at
  compile time: an id that doesn't resolve to any real element still
  compiles, and `model check` reports it downstream (as an endpoint with
  no matching type — see below), the same way it reports a
  wrong-*typed* endpoint.

## What gets checked, and when

**Compiling the YAML does the least work necessary to produce valid RDF,
and nothing more — it is a translator, not a validator.** The only things
it rejects are syntax-safety concerns, not business-logic ones: every identifier (element/relationship id, property name, and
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
schemas: [default:@archlang-lite]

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
— named by id in `schemas:` above and found by `--library tests/fixtures`.)

## Seeing the result

```
gulliver model hospital-baseline.model.yaml
```

prints a summary (model id, the schema ids it was checked against, element
and relationship counts) on success, or the collected diagnostics (and a
non-zero exit code) if the model doesn't conform (`--check` is the same
thing, explicit — it's the default action). `--library <entry>` (repeatable)
adds to where ids are found. At least one schema is still required
overall, from `schemas:` (or, for a `.ttl`/`.turtle` model only, `--schema
<id>`) — checking against none is rejected outright, since there would be
nothing to check conformance against.

To see the actual compiled Turtle instead — e.g. to check how `schemas:`
resolved into prefixes — use `gulliver convert model hospital-baseline.model.yaml`,
a separate subcommand (not a flag, since its output is Turtle text, not a
YAML summary). It needs only the *namespaces* of what the model names —
stated by the id's files or derived — never compiling or checking them.

