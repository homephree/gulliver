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
version: <string>
namespace: <IRI>
classes: [...]         # optional, defaults to []
relationships: [...]   # optional, defaults to []
enums: [...]            # optional, defaults to []
```

- **`id`** — this schema's identifier. Combined with `version`, it forms the
  named graph the schema's triples are stored under internally, so it should
  be stable and unique among the schemas you load side by side.
- **`version`** — a free-form version string (e.g. `"0.1"`). Quote it if it
  could be read as a YAML number.
- **`namespace`** — the base IRI every class, relationship, and property name
  in this file is appended to when compiled to RDF (e.g. `MyClass` under
  `https://example.org/schema#` becomes `https://example.org/schema#MyClass`).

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
- **`extends`** — optional, names one other class declared in this same file.
  Single inheritance only (no list). The named parent must exist; extending
  an undeclared class is rejected, as is any inheritance cycle (direct or
  through a longer chain) — reported with the full path.
- **`properties`** — each entry has:
  - **`name`** — a valid identifier (same rule as above).
  - **`range`** — one of the built-in scalars `"string"`, `"integer"`,
    `"boolean"`; or the name of another class declared in this file (making
    this a reference-typed property); or the name of an enum declared in this
    file (see below). Anything else — a typo, a class from a different
    schema — is rejected as an unresolved range.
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
- **`source`** / **`target`** — each a *list* of element-type names: the
  permitted types at that end of the relationship. Neither list may be
  empty, and every named type must be a class declared in this file. Listing
  more than one type means "any one of these" (compiled to a SHACL `sh:or`
  with one alternative per entry) — it is not a way to require several types
  simultaneously.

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

All of the above is checked *before* any RDF is produced — not after, and
this matters: RDF is a set, so if a genuine duplicate declaration were let
through to become triples, it would silently vanish (two identical triples
are one triple) rather than being caught as the authoring mistake it is.
So the compiler checks, up front:

- every name is a valid identifier;
- no name is reused across classes, relationships, and enums combined;
- every `extends` names a class declared in this file;
- every property `range` resolves to a scalar, a declared class, or a
  declared enum;
- every relationship's `source`/`target` lists are non-empty and every
  type they name is a declared class.

Problems are **collected, not stopped at the first one** — a single run
reports everything wrong with the file at once as one diagnostics document,
so you can fix a schema in one pass rather than one error at a time.

## Worked example

```yaml
id: archimate-lite
version: "0.1"
namespace: "https://gulliver.dev/schema/archimate-lite#"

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

(This is `tests/fixtures/archimate-lite.yaml` — its direct Turtle equivalent,
demonstrating the same schema hand-authored instead of compiled, lives
alongside it as `archimate-lite.ttl` and in `ttl-schema.md`'s worked example.)

## Seeing the result

```
gulliver schema archimate-lite.yaml
```

prints a summary of the element and relationship types found on success, or
the collected diagnostics (and a non-zero exit code) if something's wrong.
Use it to sanity-check a schema as you write it.
