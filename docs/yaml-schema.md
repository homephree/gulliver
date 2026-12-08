# Writing a schema in YAML

A Gulliver schema declares the vocabulary a model is checked against: the
element types it may contain, the relationship types that connect them, the
properties each element type carries, and any enumerations those properties
draw their values from. You author this in YAML (JSON works too — same
shape), and `gulliver schema <path>` compiles it to RDF+SHACL internally. If
it compiles cleanly, it's a valid schema — the checks described below are
exactly what stands between your YAML and a working schema.

This doc covers the on-disk shape. If you'd rather hand-write the RDF/SHACL
directly (or already have Turtle from elsewhere), see
[`ttl-schema.md`](ttl-schema.md) instead — both paths produce the same thing
and are checked the same way once loaded.

## Top-level shape

```yaml
id: <string>
namespace: <IRI>            # optional — derived from the id when left out
imports: [<label>:@<id>]    # optional, defaults to [] — see "Referencing another schema"; or a map  {<label>: <id>}
package: <string>           # optional — the default `package` of this file's classes
classes: [...]         # optional, defaults to []
relationships: [...]   # optional, defaults to []
enums: [...]            # optional, defaults to []
retract: [<name>]       # optional — classes and relationship types this id no longer has
unset: [{class: <name>, property: <name>}]   # optional — properties it no longer has
```

- **`id`** — this schema's identifier, and the name other files use to reach
  it (`@archlang`). The id is the unit you would own, version or swap; a
  big vocabulary (FHIR, say) can be spread over many files that all say the
  same `id` — each file is a *part* of the schema, and the schema is their
  union (see [`library.md`](library.md), `gulliver doc library`). Ids are
  restricted to a prefix-safe charset: a letter or `_`, then letters,
  digits, `_` or `-`.

  Versions live in the id, not in a field: if a version matters, make it part
  of the name — `fhir-r4`, `archlang-4` — so two versions sit side by side
  as two ids and an importer chooses by naming one. Nothing asserts or
  compares versions.
- **`namespace`** — this schema's own base IRI. Every class, relationship,
  and property name you *declare* in this file (below) is appended to it
  when compiled to RDF (e.g. `MyClass` under
  `namespace: "https://example.org/schema#"` becomes
  `https://example.org/schema#MyClass`). Optional: left out, it is derived
  from the kind and id — `https://humphries.tech/schema/<id>#` — which is
  resolvable by design (the domain is one we own, so an IRI can be
  dereferenced to describe the thing it names). **A published vocabulary
  should state its namespace explicitly**, since renaming the id would
  otherwise change every derived IRI. When several files are parts of one
  schema, any that state a namespace must agree (a part that omits it takes
  the one the others state); disagreement is an error naming both files.
- **`package`** — optional default for the `package` of every class in *this
  file* that does not state its own (see `package` under "Element types"), so a
  file that is all one package says so once. A class's own `package` wins. It
  applies to this file's classes only: each part of an id has its own default,
  and a part without one leaves its classes unpackaged. It is applied when the
  schema is compiled; `describe` still prints only what was authored.
- **`imports`** — other schemas, by id, whose vocabulary this schema's own
  declarations may reference. Each entry is `"<label>:@<id>"`, or `"@<id>"`
  in which case the label is the id (quote it: YAML cannot start a value with
  `@`). It may also be written as a map, `imports: {arch: archlang-epr}`, which
  needs no `@`, with the same meaning. The label is *this file's own local
  name* for that schema — see below. Where `<id>` is found is the library
  path's business, not written here; a schema that imports something no file
  on the library declares is reported as such, naming who asked.

  A schema that declares rules about *other* schemas' vocabularies is a
  profile — see [`profiles.md`](profiles.md) (`gulliver doc profiles`).
- **`retract`**, **`unset`** — what this id takes away from what it imports or
  from its own earlier parts. See "Taking things away" below.

## Referencing another schema

A schema that only ever declares its own vocabulary needs nothing beyond
`id`. One that constrains or extends *another* schema's classes — a profile,
most often — imports it under a label of its own choosing:

```yaml
id: interface-profile
imports: [arch:@archlang-epr]

relationships:
  - name: usesProtocol
    source: [arch:ApplicationInterface]
    target: [Protocol]
```

`arch` is a name *this file* picked, mapped to one id (`archlang-epr`) —
the same way `import abc as xyz` works in a programming language, with the
library path as the search path. It is not borrowed from anything
`archlang-epr` says about itself, so two independently-authored schemas that
would like the same name can still be composed. Rules:

- **One label maps to exactly one id.** A label shared by two ids would turn
  resolution into a search. (Two labels for one id is fine.)
- **Scope is explicit, not transitive.** An import brings *that id* into
  scope. Objects of an id reached only through it are not nameable unless
  you import that id yourself. (Checking still sees the whole closure — "in
  scope" means you can *refer to* it, not that the rest is hidden.)
- A label may not be this schema's own id, and `default` is reserved.


**A subclass in another namespace.** A class that extends a class of an imported schema keeps its own
namespace, and a *model* gives it the properties it inherits by writing those keys with the parent's
label (`"b:name"`), not bare. See "Property keys" in [`yaml-model.md`](yaml-model.md).

## Qualified references

Anywhere this doc says "names a class" (`extends`, a property `range`, a
relationship `source`/`target` entry), the reference may be written two ways:

- **bare** — `Capability` — a class declared in this schema (any of its parts);
- **qualified** — `arch:Capability` — resolves under whichever `imports:`
  entry uses that label, for referencing a *different* schema's vocabulary
  (see "Referencing another schema" above).

Declared names (`name:` on a class/relationship/enum/property) are always
bare — you only ever declare new vocabulary in your own namespace.

## Element types — `classes`

```yaml
classes:
  - name: ApplicationComponent
    extends: Capability      # optional — one parent, or a list: [Capability, Named]
    package: "Domain::View"  # optional — where it sits in its source (see below)
    properties:               # optional, defaults to []
      - name: label
        range: string
        required: true
        multivalued: false
```

- **`name`** must be a valid identifier: an ASCII letter or `_`, followed by
  letters, digits, or `_`. No spaces, hyphens, or punctuation. It must also be
  unique — not just among other classes, but across *all* class,
  relationship, and enum names in the file; reusing a name across kinds is
  rejected the same as reusing it within one kind.
- **`extends`** — optional: one parent class, or a list for multiple
  inheritance (`extends: [ResourcePerformer, Asset]`). An instance of the
  class is also an instance of every ancestor, so it is checked against all of
  their shapes and `view --type` on any ancestor keeps it. A name may be bare
  (a class of this schema — in any of its parts) or qualified
  (`other:Name`, in an imported schema). An undeclared parent and any
  inheritance cycle (direct or through a longer chain, reported with the full
  path) are rejected by the schema check (see "What gets checked" below).
- **`package`** — optional free text, recording where the class sits in the
  organisation of whatever it was modelled from. By convention
  `Domain::View` — UAF's `Operational::Structure`. It is compiled to
  `gul:package` on the class, so tooling (view templates) can select classes
  by package. It has no effect on checking. When the class states none, it
  takes the file's top-level `package`, if there is one.
- **`description`** — optional prose saying what the class is. It is allowed on
  classes, properties, relationships and enums alike, compiles to
  `rdfs:comment` (`sh:description` on a property) and never affects checking.
  `gulliver describe` prints it back.
- **`abstract`** — `bool`, defaults to `false`. An abstract class only groups
  its subclasses (a `Resource` that is always a `System` or a `Person`):
  `check` reports an element typed with it and lists the concrete subclasses to
  use instead. Nothing else changes: its subclasses inherit from it, and a
  viewpoint or `--type` that names it still reaches them. RDF and SHACL have
  no such notion; it compiles to a `gul:abstract true` annotation that
  Gulliver's own check reads.
- **`properties`** — each entry has:
  - **`name`** — a valid identifier (same rule as above).
  - **`range`** — one of the built-in scalars `"string"`, `"integer"`,
    `"boolean"`, `"decimal"`, `"date"` (`YYYY`, `YYYY-MM` or `YYYY-MM-DD`:
    sources often give only a year or a month) or `"datetime"`
    (a date as above, or `YYYY-MM-DDThh:mm[:ss[.fff]]` with an optional `Z` or `±hh:mm`); a bare
    name of another class or enum declared in this file
    (making this a reference-typed or enum-typed property); or a qualified
    `other:Name`, treated as a reference-typed property (there's no way yet
    to know a foreign name is an enum rather than a class — see below). A
    bare name resolving to neither a class nor an enum in this file is
    rejected as an unresolved range. A reference-typed property is filled
    from a model's `references:` (see [`yaml-model.md`](yaml-model.md)): the
    value is another element, a direct link with no relationship node. Use a
    property for a link that is simply a fact *about* its owner (where
    something is, who made it, when it started); keep a relationship type
    for a link that has an identity of its own or joins many kinds.
  - **`required`** — `bool`, defaults to `false`. When `true`, the property
    must be present (compiles to a SHACL `sh:minCount 1`).
  - **`multivalued`** — `bool`, defaults to `false`. When `false` (the
    default), the property may hold at most one value (`sh:maxCount 1`);
    set `true` to allow more than one.

## Relationship types — `relationships`

```yaml
relationships:
  - name: assignedTo
    source: [BusinessActor]
    target: [ApplicationComponent, BusinessService]
```

- **`name`** — same identifier and uniqueness rule as classes (and shares the
  same name space as classes and enums — a relationship can't be named the
  same as a class either).
- **`source`** / **`target`** — each a *list* of element-type names (bare or
  qualified, same rule as `extends`): the permitted types at that end of the
  relationship. Neither list may be empty. Listing more than one type means
  "any one of these" (compiled to a SHACL `sh:or` with one alternative per
  entry) — it is not a way to require several types simultaneously.
- **`properties`** — optional. The properties a relationship of this type may carry, declared exactly as on a
  class (`name`, `range`, `required`, `multivalued`, `description`). A relationship is a node with an
  identity of its own, so this is where a link with attributes lives: when the link has a start date or a
  strength, make it a relationship type with those properties. A link that is only a fact about its owner
  stays a reference property.

  ```yaml
  relationships:
    - name: employedBy
      source: [Person]
      target: [Org]
      properties:
        - {name: since, range: date, required: true}
  ```

## Enumerations — `enums`

```yaml
enums:
  - name: Status
    values: [Active, Deprecated]
    description: "Whether the thing is in use."       # optional prose
    value_descriptions:                                # optional prose per value
      Deprecated: "Still allowed, but scheduled for removal."
```

- **`name`** — same identifier and uniqueness rule as classes and
  relationships.
- **`values`** — a plain list of strings, the permitted values. Reference
  this enum from a property by using its name as that property's `range`
  (e.g. `range: Status`). Compiles to a SHACL `sh:in` constraint.
- **`description`**, **`value_descriptions`** — optional documentation, printed
  back by `gulliver describe` and never checked, except that a
  `value_descriptions` key must be one of the `values`.

## What gets checked, and when

Two different things happen, at two different times, and it's worth being
precise about which is which.

**Compiling the YAML does the least work necessary to produce valid RDF.**
The compiler checks, up front — before any RDF is produced, because RDF is
a set and a genuine duplicate declaration let through would silently vanish
(two identical triples are one triple) rather than being caught as the
authoring mistake it is:

- every declared name (class/relationship/enum/property) is a valid
  identifier, and no name is reused across classes, relationships, and
  enums combined;
- every reference (`extends`, `range`, a `source`/`target` entry) is a
  well-formed name.

Whether a reference names anything that *exists* is not decided at compile
time — there's nothing in this one file that could confirm or deny it, since
a schema may be spread over several files (parts of one id: see
`gulliver doc library`) and a name may be declared in another part, or in an
import. It's validated later, once the triples are in the store: a bare
name against the whole schema (all its parts), a qualified one
(`other:Name`) against this schema's **import closure**. (One limit: a bare
`range:` naming an *enum* compiles to a value list only if the enum is
declared in the same file, so an enum used from several parts is declared
in each of them — identical declarations union.) So `arch:ApplicationInterface` resolves when
`archlang-epr` is imported and found on the library path, and is reported
as an undeclared class when it isn't declared there — which is the same
diagnostic a typo'd local name gets, from the same check.

Problems are **collected, not stopped at the first one** — a single run
reports everything wrong with the file at once as one diagnostics document,
so you can fix a schema in one pass rather than one error at a time.

## Worked example

```yaml
id: archlang-lite
namespace: "https://humphries.tech/schema/archlang-lite#"

classes:
  - name: Capability

  - name: BusinessActor

  - name: BusinessService

  - name: ApplicationComponent
    extends: Capability
    properties:
      - name: name
        range: string
        required: true

relationships:
  - name: serving
    source: [BusinessService]
    target: [BusinessActor]

  - name: realization
    source: [ApplicationComponent]
    target: [Capability, BusinessService]
```

(This is `tests/fixtures/archlang-lite.schema.yaml` — schema fixtures carry
a `.schema.` infix in their filename precisely so you can tell them apart
from model fixtures at a glance. Its direct Turtle equivalent, demonstrating
the same schema hand-authored instead of compiled, lives alongside it as
`archlang-lite.schema.ttl` and in `ttl-schema.md`'s worked example.)

## Seeing the result

```
gulliver schema archlang-lite.schema.yaml [--library <entry>]...
```

(the schemas it imports are found on the library path — `--library`, a
project file or `GULLIVER_LIBRARY`; see `gulliver doc library`)
prints a summary of the element and relationship types found on success, or
the collected diagnostics (and a non-zero exit code) if something's wrong.
Use it to sanity-check a schema as you write it.

To see the actual compiled Turtle+SHACL — e.g. to check how `namespace`
turned out, or to save a `.ttl` copy — use `gulliver convert schema
archlang-lite.schema.yaml` instead. `convert` only runs the up-front checks
above (it never ingests or runs `check_schema`), so it can show you the RDF
even for a file that wouldn't actually validate.

## What each condition compiles to

Every condition a schema can state is standard SHACL, so any SHACL engine reads the compiled
shapes the same way (`gulliver convert schema`). Each has a case in `tests/conformance/`, run
both through Gulliver's `check` and, by `tests/conformance/run_shacl.py`, through
[pySHACL](https://pypi.org/project/pyshacl/).

| In the schema | In SHACL |
|---|---|
| `required: true` | `sh:minCount 1` |
| not `multivalued` | `sh:maxCount 1` |
| `range: string` | `sh:datatype xsd:string` |
| `range: integer`, `boolean`, `decimal`, `date`, `datetime` | `sh:datatype xsd:string` and an `sh:pattern` for the form (values are text) |
| `range:` an enum | `sh:in` |
| `range:` a class | `sh:class` |
| `extends` | `rdfs:subClassOf`, and the parent's shapes reach the subclass through `sh:targetClass` |
| relationship `source` / `target` | `sh:class` under `sh:or` on `gul:source` / `gul:target` |
| `abstract: true` | `sh:not [ sh:hasValue <Class> ]` on `rdf:type` |
| a type no schema declares | `gul:DeclaredTypeShape`: `rdf:type` must be an `rdfs:Class` |

Not constraints, so not in SHACL: `package`, `description`, `value_descriptions` (annotations),
and `imports` (which schemas are loaded together). A day that does not exist in its month
(`2019-02-30`) is not caught: a pattern cannot count days.

## Parts of a schema merge; a later declaration of a property replaces the earlier

The files of one schema id are **merged**: the union of what they declare, a superset. Two files that
each declare a class `Person` give one `Person` with all the properties either states. Where two parts
declare the **same property of the same class** (exactly the same names), the one that is later in
library order (`gulliver doc library`) **replaces** the earlier one: its range, `required` and
`multivalued` stand. An identical redeclaration changes nothing. A relationship type's source and
target classes are merged as a union (they only widen). A file on your own library that says the same
`id` as a base schema is a part of it, so listing it after the base adjusts a property without editing
the base:

```yaml
id: phase                                      # a part of the base schema, listed after it
classes:
  - name: Option
    properties:
      - {name: baseline, range: string}        # replaces the base's `baseline: boolean`
```

A schema that imports another cannot do this: a class name is not qualified, so what an importer
declares is always in its own namespace. To narrow what it imports, an importer retracts (below).

`gulliver model <id> --explain` lists each replaced declaration under `schema_overwrites`.

## Taking things away: `retract:` and `unset:`

A schema can take away what it imports, or what its own earlier parts declare:

```yaml
id: northvale-profile
imports: [arch:@archlang-lite]
retract:
  - arch:BusinessActor                         # a class
  - arch:serving                               # a relationship type
unset:
  - {class: arch:ApplicationComponent, property: name}   # one property of a class
```

- **Names.** As everywhere in a schema, a bare name is one of this id's own and `label:Name` one of
  an import's. `class:` may name a relationship type (`relationship:` is the same key). A bare
  `property` is one declared in the class's own schema.
- **Order.** Each part acts on what the imports and the earlier parts of the id declare; what the same
  part or a later one declares stands. So a part that retracts one of its id's own classes and declares
  it again **replaces** it: only the new declaration and its properties stand. A later part that
  declares a retracted class again brings it back.
- **Scope.** A retraction changes the id that declares it and whoever names that id, never the schema
  it takes from: `northvale-profile` lacks `BusinessActor`, and `archlang-lite` still has it. A model
  whose `schemas:` names the profile cannot use the class, even if it also names `archlang-lite` to
  have a label for its names: a named schema that another named schema imports is seen through that
  one. A model that names two profiles of the same base sees what either leaves.
- **What is left pointing at a retracted class is reported, not repaired.** A class that `extends` it,
  a property whose `range` it was, or a relationship type left with no `source` or no `target` class is
  an error of the schema that retracted it, naming the file. A relationship end that lists other
  classes as well simply loses it. An element typed with it fails its model's check with the usual
  "undeclared type", plus which file retracted it.
- **A property taken away** leaves values of it as any undeclared key is: a warning, not an error
  (shapes are open).
- **Errors.** An entry that matches nothing declared before it (a typo, or a file retracting its own
  only declaration) is an error. An enum cannot be retracted: it has no declaration of its own, since
  its values are compiled into each property that uses it; unset those properties instead. A model
  cannot retract schema things: narrowing a schema is a schema's job, so there is one place to look.

`gulliver retractions` and `gulliver model <id> --explain` list each schema entry (with `schema:`
where a model's has `model:`), what it removed and from which files.
