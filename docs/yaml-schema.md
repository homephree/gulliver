# Writing a schema in YAML

A Gulliver schema declares the vocabulary a model is checked against: the
element types it may contain, the relationship types that connect them, the
properties each element type carries, and any enumerations those properties
draw their values from. You author this in YAML (JSON works too — same
shape), and `gulliver schema check <path>` compiles it to RDF+SHACL internally. If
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
namespace: <IRI>            # this schema's own base IRI
prefix: <label>             # the short label this schema calls itself by
references:                 # optional, defaults to {} — see "Referencing another schema" below
  <label>: <IRI>
imports: [<schema-id>]      # optional, defaults to []
classes: [...]         # optional, defaults to []
relationships: [...]   # optional, defaults to []
enums: [...]            # optional, defaults to []
```

- **`id`** — this schema's identifier. Combined with `version`, it forms the
  named graph the schema's triples are stored under internally, so it should
  be stable and unique among the schemas you load side by side.
- **`version`** — a free-form version string (e.g. `"0.1"`). Quote it if it
  could be read as a YAML number.
- **`namespace`** — this schema's own base IRI. Every class, relationship,
  and property name you *declare* in this file (below) is appended to it
  when compiled to RDF (e.g. `MyClass` under
  `namespace: "https://example.org/schema#"` becomes
  `https://example.org/schema#MyClass`). A schema has no separate
  "identity" concept the way a model does — it has no instances of its
  own — so there's exactly one namespace to declare, never several: this
  replaced an earlier design (`prefixes: {label: IRI}` + `default: label`)
  that let a schema declare more than one, for no reason a schema ever
  actually needed to.
- **`prefix`** — the short label this schema calls itself by. Every bare
  name in this file resolves under it; another file quoting this schema's
  vocabulary (a model's `schemas:`, or another schema's `references:` —
  see below) uses this exact label.
- **`references`** — optional, defaults to `{}`. Extra prefix labels for
  *quoting* another schema's vocabulary in a qualified `extends:`/
  `source:`/`target:`/property `range:` (see "Referencing another schema").
  Most schemas declare nothing here — only ones that constrain or extend
  another schema's classes need it.
- **`imports`** — other schemas' `id`s whose vocabulary this schema's own
  declarations may reference. A schema that imports `archimate-epr` may
  give `arch:ApplicationInterface` as a relationship endpoint, or extend
  one of its classes. Imports are **transitive**: importing a schema also
  brings in whatever it imports.

  `references` and `imports` do different jobs and are usually both
  needed: a reference-prefix says how to *write* a name in this file, an
  import says whose vocabulary is in *scope* when checking it (and is what
  the reference is actually validated against). Declaring a reference
  prefix without importing the schema leaves references to it unresolved;
  importing without a prefix leaves you no way to write them.

  Imports are resolved **by `id`, against the schemas loaded alongside this
  one** — they are never fetched, over the network or otherwise, even
  though a namespace IRI often looks like a URL. So supply them:

  ```
  gulliver schema check interface-profile.schema.yaml \
      --schema archimate-epr.schema.yaml --schema fhir-lite.schema.yaml
  ```

  A declared import that wasn't supplied is reported as such, rather than
  showing up as a pile of "undeclared class" errors.

  A schema that declares rules about *other* schemas' vocabularies is a
  profile — see [`profiles.md`](profiles.md) (`gulliver doc profiles`).

## Referencing another schema

A schema that only ever declares its own vocabulary needs nothing beyond
`namespace`/`prefix`. One that constrains or extends *another* schema's
classes — a profile, most often — needs a label for that schema's
vocabulary too, declared in `references`:

```yaml
id: interface-profile
version: "0.1"
namespace: "https://gulliver.dev/schema/interface-profile#"
prefix: prof
references:
  arch: "https://gulliver.dev/schema/archimate-epr#"
imports: [archimate-epr]

relationships:
  - name: usesProtocol
    source: [arch:ApplicationInterface]
    target: [Protocol]
```

**This IRI has to match archimate-epr's own `namespace:` exactly**, and
today that match is only as good as your typing — `references` doesn't
read archimate-epr's file to check, the same way a model's `schemas:`
reads a schema's header automatically (see "yaml-model.md"). Deriving a
schema's reference prefixes from `imports:` the same way is a deliberate,
tracked gap, not an oversight — see `PHASE-5.md` for why it's harder for
schemas than it was for models (a model's `schemas:` names files, readable
independently in any order; a schema's `imports:` names *ids*, resolvable
only once every schema in a batch is known, which today happens only after
Turtle has already been compiled). Until that lands, get the IRI right by
copying it from the referenced schema's own `namespace:` line.

## Qualified references

Anywhere this doc says "names a class" (`extends`, a property `range`, a
relationship `source`/`target` entry), the reference may be written two ways:

- **bare** — `Capability` — resolves under this schema's own `prefix`, i.e.
  a class declared in this same file;
- **qualified** — `otherprefix:Capability` — resolves under whichever
  entry in `references` uses that label instead, for referencing a
  *different* schema's namespace (see "Referencing another schema" above).

Declared names (`name:` on a class/relationship/enum/property) are always
bare — you only ever declare new vocabulary under your own `prefix`.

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
`archimate-epr` is imported and supplied, and is reported as an undeclared
class when it isn't — which is the same diagnostic a typo'd local name
gets, from the same check.

Problems are **collected, not stopped at the first one** — a single run
reports everything wrong with the file at once as one diagnostics document,
so you can fix a schema in one pass rather than one error at a time.

## Worked example

```yaml
id: archimate-lite
version: "0.1"
namespace: "https://gulliver.dev/schema/archimate-lite#"
prefix: arch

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

(This is `tests/fixtures/archimate-lite.schema.yaml` — schema fixtures carry
a `.schema.` infix in their filename precisely so you can tell them apart
from model fixtures at a glance. Its direct Turtle equivalent, demonstrating
the same schema hand-authored instead of compiled, lives alongside it as
`archimate-lite.schema.ttl` and in `ttl-schema.md`'s worked example.)

## Seeing the result

```
gulliver schema check archimate-lite.schema.yaml
```

prints a summary of the element and relationship types found on success, or
the collected diagnostics (and a non-zero exit code) if something's wrong.
Use it to sanity-check a schema as you write it.

To see the actual compiled Turtle+SHACL — e.g. to check how `namespace`/
`prefix` turned out, or to save a `.ttl` copy — use `gulliver schema convert
archimate-lite.schema.yaml` instead. `convert` only runs the up-front checks
above (it never ingests or runs `check_schema`), so it can show you the RDF
even for a file that wouldn't actually validate.
