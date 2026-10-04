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
imports: [<label>:@<id>]    # optional, defaults to [] — see "Referencing another schema"
classes: [...]         # optional, defaults to []
relationships: [...]   # optional, defaults to []
enums: [...]            # optional, defaults to []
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
- **`imports`** — other schemas, by id, whose vocabulary this schema's own
  declarations may reference. Each entry is `"<label>:@<id>"`, or `"@<id>"`
  in which case the label is the id. The label is *this file's own local
  name* for that schema — see below. Where `<id>` is found is the library
  path's business, not written here; a schema that imports something no file
  on the library declares is reported as such, naming who asked.

  A schema that declares rules about *other* schemas' vocabularies is a
  profile — see [`profiles.md`](profiles.md) (`gulliver doc profiles`).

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
    extends: Capability      # optional — single inheritance only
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
- **`extends`** — optional, names one other class (single inheritance only —
  no list). A *bare* name must be declared in this same file — extending an
  undeclared local class is rejected, as is any inheritance cycle (direct or
  through a longer chain), reported with the full path. A *qualified* name
  (`other:Name`) is accepted without being checked here at all (see
  "What gets checked" below).
- **`properties`** — each entry has:
  - **`name`** — a valid identifier (same rule as above).
  - **`range`** — one of the built-in scalars `"string"`, `"integer"`,
    `"boolean"`; a bare name of another class or enum declared in this file
    (making this a reference-typed or enum-typed property); or a qualified
    `other:Name`, treated as a reference-typed property (there's no way yet
    to know a foreign name is an enum rather than a class — see below). A
    bare name resolving to neither a class nor an enum in this file is
    rejected as an unresolved range.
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

## Enumerations — `enums`

```yaml
enums:
  - name: Status
    values: [Active, Deprecated]
```

- **`name`** — same identifier and uniqueness rule as classes and
  relationships.
- **`values`** — a plain list of strings, the permitted values. Reference
  this enum from a property by using its name as that property's `range`
  (e.g. `range: Status`). Compiles to a SHACL `sh:in` constraint.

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
- every *bare* reference (`extends`, `range`, a `source`/`target` entry)
  resolves to something declared in this same file.

A *qualified* reference (`other:Name`) is accepted without any existence
check at compile time — there's nothing in this file alone that could
confirm or deny it. It's still validated, just later and elsewhere: once
the triples are in the store, the reference is resolved against this
schema's **import closure**. So `arch:ApplicationInterface` resolves when
`archlang-epr` is imported and found on the library path, and is reported
as an undeclared class when it isn't declared there — which is the same
diagnostic a typo'd local name gets, from the same check.

Problems are **collected, not stopped at the first one** — a single run
reports everything wrong with the file at once as one diagnostics document,
so you can fix a schema in one pass rather than one error at a time.

## Worked example

```yaml
id: archlang-lite
namespace: "https://gulliver.dev/schema/archlang-lite#"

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
project file, or the file's own directory; see `gulliver doc library`)
prints a summary of the element and relationship types found on success, or
the collected diagnostics (and a non-zero exit code) if something's wrong.
Use it to sanity-check a schema as you write it.

To see the actual compiled Turtle+SHACL — e.g. to check how `namespace`
turned out, or to save a `.ttl` copy — use `gulliver convert schema
archlang-lite.schema.yaml` instead. `convert` only runs the up-front checks
above (it never ingests or runs `check_schema`), so it can show you the RDF
even for a file that wouldn't actually validate.
