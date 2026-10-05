# Phase 9 — Library and id-based imports

**Roadmap item 9.** Design record, **now built** except where "Status" says
otherwise. Written from a long design conversation; where it records a
decision the user made it says so, and what is still undecided is listed
under "Open" — nothing below depends on it silently.

## Status

Implementation steps 1–4 and the retraction half of 5 are done, with the
tests of step 6 (`tests/library_command.rs`, `tests/labels_command.rs`) and
the docs (`gulliver doc library`; `yaml-schema`/`yaml-model` rewritten).
Differences from the plan as written, and what is still owed:

- **Done after the first cut:** `--explain` (`workspace/explain.rs`: ids and
  the entry that selected each file, collisions as identical/conflict,
  per-entry retraction reports with a cross-part note) and file names in
  cross-part conflict diagnostics. Not covered: a retraction of something an
  imported id had itself retracted reports the id's resolved graph, not a file.
- **Changed:** the plan's `Workspace` keyed by (kind, id); as built it is
  opened over a `Library`, and loading walks only the ids a command needs.
  The materialised resolved graph exists per id *that retracts* (others are
  a list of graphs), and a cycle contributes its members' own parts only.
- **Changed:** a schema's own prefix in compiled Turtle is its id, and a
  model's `default` schema is also reachable under its id (when free) — purely
  for readable `gulliver convert` output.
- **Added:** the project file may set `namespace_base:` (default
  `https://humphries.tech`), so a resource repository's derived IRIs can name
  the repository itself — `laputa` does.
- **Not built:** the project file's `library:` is read, but no command writes
  one; an index cache (as planned: deferred until measured).

## Why

Today a model reaches a schema or another model **by path**
(`schemas: [default:../archlang/archlang-lite.schema.yaml]`,
`imports: [baseline:hospital-baseline.model.yaml]`). That is fine for a handful of
fixtures and wrong for real resources:

- A large standard (FHIR R4, ArchiMate) is many files, and a path-spelled
  dependency breaks when a template is copied elsewhere.
- Schema `imports: [archlang-epr, fhir-lite]` are **ids** with nothing to
  resolve them: `schema "std-group" imports "std-part-b", which was not
  supplied — pass it with --schema`. Today the caller does the lookup by hand.
- Scenarios — several architects fiddling with different change paths over
  one hospital — need to say "the hospital" without naming a file, and swap
  which version they get without editing every model that mentions it.

The analogy that organises the phase is a language's `import`: `import abc
as xyz`, with a search path. A **library path** says where to look; an
**import** names an **id** and gives it a **local name**.

## Vocabulary

Two words are easy to conflate and must not be:

- **Retraction** — deliberate removal, **by id**: `retract: [x]` says "the
  thing named `x` is not part of this view". Explicit, written down, and
  already built (Phases 5/6).
- **Collision** — the *same name declared twice*: one IRI (namespace + local
  name) given a declaration by more than one part, or by more than one id.
  Nothing is written down; it just happens when files overlap. This is what
  an earlier design conversation called "erasure" ("composite models must
  agree not to erase types"). Gulliver's answer is that a collision never
  erases anything — see "Collisions" below.

| term | meaning |
|---|---|
| **file** | a schema or model file. A *part* of an id. Never a lookup key. |
| **id** | the stable name of a thing: a schema or a model (separate id spaces, as today). Declared in the file's header. |
| **part** | one file declaring that id. An id is the union of all its parts. |
| **library path** | an expression selecting the candidate files (below). |
| **import** | brings an id into scope under a **local name** (label). |
| **scope** | the local names a file may use in `type:`, `source:`, `target:`, `retract:`. |
| **graph** | each *id* is a graph (semantically); storage keeps a graph per *file* for provenance (below). |

## The model (decided)

1. **An id names a thing; the library path decides which parts of it exist.**
   Swap `lib/hospital/cyber-perimeter/*.model.yaml` for
   `…/cyber-in-depth/*.model.yaml` and every model importing `@hospital` is
   untouched. A scenario is a different path, not a different id. (This is
   also what keeps alternatives apart: put one set of parts on the path, not
   both.)
2. **Loading is by file; resolving is by id.** Every file the library path
   selects is *read* (its header) to learn its id. Only the ids a model
   actually imports — and, for the data view, their imports in turn — are
   *ingested*. Reading everything is how you learn the ids at all.
3. **Imports name an id and map it to a local name:** `[local:@id]`. The
   label may be omitted, in which case it is the id (`[@fhir-r4]` →
   `fhir-r4:`). An import *is* a local-prefix mapping: a local name for a
   remote id.
4. **One label maps to exactly one id.** A label shared by several ids would
   turn resolution into a search and make two ids' same-named objects
   ambiguous. To have one prefix span several files, make them parts of one
   id.
5. **Scope is explicit and not transitive.** An import brings *that id* into
   scope. Objects of other ids reached only through it are not nameable
   unless you import those ids yourself. (Checks and views still include the
   whole closure — "see" means *refer to*, not *hidden from the drawing*.)
   An aggregate id therefore does not re-export the ids it imports; a
   downstream model that mentions baseline objects imports the baseline id
   too. Deliberate: sharing is by parts, not by re-export.
6. **Own objects are bare.** A reference with no label means the file's own
   id (all its parts).
7. **Additive, as always.** Parts union. Composition is `imports:`; removal
   is `retract:`; contradictions surface at the triple level (a cardinality
   violation, as today — see PHASE-5).
8. **No other references or prefixes.** `prefix:` (schemas) and `references:`
   (schemas) are redundant — importers choose the label; a schema's own
   `imports: [local:@id]` supplies the labels it needs for qualified
   `extends:`/`source:`/`target:`/`range:`. `namespace:` stays but is
   optional (below).
9. **Versions live in the name only.** There is no `version:` field (today a
   schema must have one): if a version matters, it is part of the id —
   `fhir-r4`, `archlang-4` — so two versions sit side by side as two ids and
   an importer chooses by naming one. Nothing asserts or compares versions.

## The library path

An ordered list of entries. Each is a file, a directory, or a glob (`*`, `?`,
`**`). A directory entry selects the files in it (non-recursive —
`expand_paths`'s existing convention) that carry a kind infix (below).
Wildcards are for cherry-picking parts and are matched by a small
hand-written matcher (no new dependency).

Sources (decided: an optional project file, or `--library` flags):

1. `--library <entry>` (repeatable), accepted by every command that loads files.
2. An optional **project file**, `gulliver.yaml`, holding `library: [entries]`
   — a scenario workspace is then a directory. Found as the nearest ancestor
   of the working directory that has one; its relative entries are relative
   to it. Flags override it.
3. `GULLIVER_LIBRARY` — a path-list in the platform's separator (like
   `PYTHONPATH`); lowest priority of the explicit sources.
4. ~~An **implicit last entry**: the directory of the file named on the command
   line (non-recursive), so `gulliver model x.model.yaml` with sibling files
   works with no flags.~~ **Dropped after the first cut:** it made `--library`
   unable to cherry-pick (the siblings were always there — viewing one UAF part
   drew all twelve). The named file is still always on the library; its
   directory is not. Pass `--library .` for the old behaviour.

Because parts **union**, entries do not shadow one another and their order
carries no meaning for results — only for the report, where files are listed
in a stable (sorted) order.

**The index.** Reading every selected file's header (id, kind, namespace, and
the lists below) is the index; nothing is ingested yet. A selected file that
does not parse is an **error naming it** — you chose it with the expression.
A modification-time cache is deferred until measured; at hospital scale
(thousands of part files) it will probably be wanted.

**Kind** (decided): the filename says it — **`*.schema.yaml`** is a schema,
**`*.model.yaml`** is a model (likewise `.yml`, `.json`, `.ttl`, `.turtle`).
It works the same for Turtle, where nothing in the content could tell.
A file matched by a *directory* entry that carries neither infix is simply
not selected; one matched by an explicit file or glob entry that carries
neither is an **error naming it** (you asked for it). A file *named on the
command line* (`gulliver check x.yaml`) uses the infix if present, else the
structural parse `run_check_command` already does. Turtle files have no
header: their id is their file stem with the infix removed, as today.

## Parts and header agreement

All parts of an id must agree on what the header *identifies*; they union on
what it *lists*.

| field | models | schemas |
|---|---|---|
| `id` | the key | the key |
| `namespace` | must agree (or all omitted) | must agree (or all omitted) |
| `schemas`, `imports`, `retract`, `log` | union | `imports` union |
| content | elements / relationships union | classes / relationships / enums union |

A part that states a `namespace` must agree with every other part that does;
a part that omits it takes the id's (the stated one, else the derived one),
so a part file need not repeat it. Disagreement is an error **naming both
files**. That also makes a label unambiguous: label → id → one namespace.

**Namespace may default.** When omitted it is derived from kind and id
(decided; the user's shape, replacing an earlier `urn:` proposal):

```
https://humphries.tech/<kind>/<id>#
    https://humphries.tech/model/hospital#svc      (an element)
    https://humphries.tech/schema/archlang#Node    (a class)
```

Every concept should resolve to a web entity where it can: the domain is one
we will own, so an IRI can be dereferenced to describe the thing it names
(and a person tapping on `…/model/hospital#abcd` lands somewhere useful).
The base is a **single constant** — `humphries.tech` for now (the prose said
`.io`, the URLs written out said `.tech`; to be confirmed) — and can later
become a project-file setting. It stays an absolute IRI ending in `#`, so
label resolution is still pure concatenation; contains no path, host of ours
or library root, so it is identical for every part of an id on every
machine; and `<kind>` keeps a schema and a model that share an id from
minting colliding IRIs (a schema class `Capability` and a model element
`Capability`). Ids are restricted to a prefix-safe charset, so nothing needs
escaping. It replaces the `https://gulliver.invalid/unset-namespace#`
placeholder an empty namespace gets today. Renaming an id changes every
derived IRI, so **a published vocabulary — FHIR, archlang — should state its
`namespace:` explicitly.**

## Storage: a graph per file, an id as a view

"Each id is a graph" is the *semantics*. Storage keeps **one named graph per
file** and presents an id as a `GraphView` over its parts' graphs — the
checker already queries sets of graphs as one RDF graph (CLAUDE.md, "Checks
read a `GraphView`"). Keeping per-file graphs preserves **provenance**:
every quad names its graph, so conflict messages and both reports below can
name files for free. Collapsing parts into one graph would lose that.

## Retraction (decided)

`retract:` entries are written as today: **by id** — bare means the file's
own id, `label:x` an imported id — and resolved once, against the fully
loaded set, into a negative-image graph.

**Scope (decided): a retraction changes the id that declares it.** The
resulting graph of that id — its resolved content — is what every importer of
that id sees. Retract something from `@hospital` (in one of `hospital`'s
parts) and `@hospital` is different for everyone who references it. In terms
of each id's *resolved view*:

```
view(i) = own(i) ∪ ⋃ view(j) over i's imports − retract(i)
```

Set-based, order-independent, computed once per id (cycles: a visited set).

Consequences:

- **You cannot retract and replace within an id.** The retraction removes the
  named thing wherever it was asserted — including a re-assertion in another
  part of the same id. To replace something, give the replacement a new name.
- **A retraction does not reach back into the id it retracts from.** If model
  `m` says `retract: [hosp:firewall]`, `m`'s resolved view lacks `firewall`
  and so does everything importing `m`; `@hospital` itself is unchanged. A
  model that imports both `m` and `hospital` sees `firewall` again via
  `hospital` unless it retracts it too — explicit, not surprising.
- **A retract may reach across parts of the same id** (needed for scenario
  swaps: the perimeter part removes something the baseline part declared).
- "Retract matches nothing" stays an error.
- **Retraction report** (under `--explain`): for each retract entry, the
  declaring file, what it matched, which file/id asserted each removed
  thing, and a flag where the removed thing came from a part other than the
  one that declared the retract. Provenance is free from graph-per-file.

*Implementation (planned, to be validated by measurement):* because each id
subtracts different things, `view(i)` cannot be one `GraphView` with a single
retraction set; materialise a **resolved graph per id**, in dependency order.
Costly for large ids, simple and correct.

## Collisions

A **collision** is one name declared by more than one part (or id).

- **Gulliver never picks a winner.** Declarations union (RDF is a set). A
  compatible duplicate — the same declaration made twice — merges silently.
  An incompatible one — two values for a single-valued property, or
  contradictory constraints — is a **violation** that `check` reports, as it
  does today (`app has 2 value(s) for name, expected at most 1`). Nothing is
  overwritten, so nothing depends on load order; there is no erasure to be
  order-dependent. (Checked: two schema files in one namespace both declaring
  class `Host`, the second adding a required property, union — the required
  property then applies to every `Host`; nothing can delete a declaration.)
- **Collision report** (`--explain`, on load/check/view): lists, for every name declared in more than one
  place, the files involved and whether they unioned cleanly or conflicted.
  Also lists, per imported id, the files it resolved to and from which
  library entry — which is how a stale file anywhere on the path becomes
  visible. Cheap: a scan of declaring (`rdf:type`) triples by subject across
  an id's per-file graphs.
- Same id in two *namespaces* is no collision (different IRIs); the same
  *model* id in two files is not an error any more — they are parts.

## Syntax after the change

Model:

```yaml
id: hospital-cyber-alice
namespace: "https://example.org/hospital#"    # optional
schemas: [default:@archlang, fhir:@fhir-r4]    # `default` stays: bare type: resolves here
imports: [hosp:@hospital, base:@hospital-baseline]
retract: [base:old-firewall]                   # by id, in an imported id
elements:
  - id: firewall-2
    type: Node                                 # bare, via `default`
  - id: patient-jones
    type: fhir:Patient                         # qualified, via the `fhir` import
relationships:
  - id: r1
    type: serving
    source: firewall-2                         # own id: bare
    target: hosp:summary-service               # imported id: by label
```

Schema:

```yaml
id: profile-interface
imports: [arch:@archlang, fhir:@fhir-r4]      # replaces `references:` and id-only imports
classes:
  - name: Protocol
    extends: arch:Node
```

`schemas:` and `imports:` stay two lists: they have different jobs
(vocabulary for resolving `type:` vs data to compose), and a schema id and a
model id may coincide. `default` stays as one reserved local name (at most
one among `schemas:`), keeping bare `type:` ergonomic — the same mechanism,
not a second one. Labels (and ids) are restricted to a Turtle-prefix-safe
charset because compiled Turtle declares them as `@prefix`.

**Removed:** `prefix:`; `references:`; `version:` (versions are in the id); path-spelled
`schemas:`/`imports:` entries; the "unlabeled import must share the
namespace" rule and `derive_import_labels`'s namespace check; the
duplicate-id error (replaced by header agreement); `--schema` as the way to
supply extra schemas (replaced by `--library`).

**Kept:** the additive principle; cycles allowed (every traversal carries a
visited set); `checks.rs` unchanged (it reads `GraphView`s); the compile
pipeline per file; `check`, `describe`, `view` and their flags.

## Diagnostics owed (found while designing)

Independent of everything else, and worth doing first:

1. A reference that resolves to nothing — an unknown label, or `m:svc` where
   `svc` lives elsewhere — currently reports `source has type(s) [], expected
   one of [BusinessService]`, as if a type were wrong. It should name the
   label and what it resolved to.
2. A conflict between layers (`app has 2 value(s) for name, expected at most
   1`) names the element and property but not the files that disagree.
   With graph-per-file provenance it can.

## Scale guidance

Fixtures have unique ids because each is a one-off. A real hospital would
share ids two ways: **parts for size**, and **scenario swaps by path**. Treat
an **id as the unit you would own, version or swap** — tens of ids
(`hospital-estates`, `hospital-clinical`, `hospital-cyber`), each with many
part files — not one id per concept. Too-fine ids mean every model carries
many labels. Risks: a stale part anywhere on the path is merged silently
(hence the report and a `gulliver library list` showing what is indexed);
header-scan cost (index cache, deferred); and two *alternatives* put on the
same path would union without complaint when they don't contradict
structurally — kept apart by what you put on the library path, not by a
declaration (see "Considered and not adopted").

## Impact on the existing fixtures and tests (as planned; done)

29 fixtures — **6 schema files and 23 model files** — and 9 test files of
~1,200 lines.

- **Kind by filename means renaming the 23 model fixtures** to `*.model.yaml`
  (or `.model.ttl`); the 6 schemas already carry `.schema.`. Mechanical, but
  it touches every path in the tests.
- **Id collisions: two, both benign** — `archlang-lite` and
  `hospital-baseline` each exist as a YAML *and* a Turtle encoding of the
  same thing. Under union-by-id they merge idempotently. Tests comparing the
  two encodings (`yaml_and_turtle_fixtures_agree_…`) need a library entry that
  selects one.
- **Mechanical rewrites:** 5 schemas use `prefix:` and `version:`, 1
  `references:`, 1 imports other schemas by id; 21 models name schemas, 12 use `imports:`
  (mostly unlabeled → labels become mandatory, or default to the id); 5 use
  `retract:`; 13 use bare `type:` (unchanged while `default` is kept). 7 of
  the 9 test files touch rules being rewritten; `schema_prefix_command.rs` is
  almost entirely about rules that change. Entries become `label:@id` and
  tests pass `--library tests/fixtures`.
- **The new core is untested by the existing fixtures** — every other id is
  unique, so nothing exercises parts, scenario swaps, collisions or the
  reports. Those need **new fixtures**; the migration is mostly mechanical,
  the interesting testing is new.

New fixtures/tests: a multi-part id (and a part that disagrees on
namespace); a scenario swap (same id, two part sets, selected by library
entry, downstream model unchanged); two labels for one id (allowed) and one
label for two ids (rejected); a transitive id reachable only if imported;
retract across parts; a re-assertion removed by a later retract (flagged in
the retraction report); a compatible collision and a conflicting one, and
the collision report; an unparseable selected file; a file matched with
neither kind infix; both diagnostics above.

## Implementation order

Each step lands green and committed. (Steps 1–4 and the retraction half of 5
are done; see Status.) No released compatibility is promised
(nobody else uses the format), so any dual old/new support is a development
scaffold removed before the phase closes.

1. The two diagnostics; the `.schema.`/`.model.` kind convention and the
   fixture renames.
2. Library path: expression, glob matcher, `--library`/project file/env/
   implicit root, the index, `gulliver library list`. Additive — nothing
   else changes yet.
3. Id-based loading: parts, header agreement, graph-per-file with the id as
   a `GraphView`; `Workspace` keyed by id → files instead of path.
4. The format change: `[label:@id]` entries in models and schemas, drop
   `prefix`/`references`/required `version`/path entries/unlabeled imports,
   `default`, optional namespace; migrate fixtures, tests and docs.
5. Retraction across parts and the scope decision above; the retraction and
   collision reports.
6. New fixtures and tests; `gulliver doc` topics (a `library` topic;
   `yaml-schema`/`yaml-model` rewritten); `CLAUDE.md` and `README.md`.

Docs follow the project convention: this record first, `CLAUDE.md` and
`docs/` when each step lands.

## Considered and not adopted

- **`excludes:`** (declared mutual exclusivity between ids) — no use found;
  keeping alternatives apart is what the library path is for.
- **A replace/override mode** on an import, and **layer precedence**
  ("later parts win") — both would make results depend on order and break
  the additive principle. Collisions union; removal is an explicit `retract:`.
- **Group schema files** that import their parts — unnecessary once parts
  share one id.
- **Resolving by filename, or by an id spelled in the path** — the file is
  never the key.

## Related decisions (outside this repo's code)

These shaped the phase; recording them so they are not lost.

- **Resources live in a separate repository, `laputa`** — created **private**
  (<https://github.com/homephree/laputa>, cloned beside this one) with only a
  stub README; its own licence is undecided. Named after Gulliver's Travels —
  the island of theorists who model everything.
  Reason: licence contamination. ArchiMate 4 was released in April 2026 under
  Open Group licences (free non-commercial, paid commercial) and
  redistribution of derived machine-readable schemas is **unverified** —
  someone must read the terms before anything ArchiMate-derived is committed
  anywhere public. FHIR R4 is CC0. SysML v2's specs are © their submitting
  organisations, with an LGPL pilot implementation and an example/model
  library repo; DoDAF/FEA material is marked approved for public release (US
  government works are generally not copyrighted) but terms are unconfirmed
  per document. UAF is OMG's. It stays private while the licensing is unsettled.
- **This repo carries only its own neutral vocabulary.** The `archimate-*`
  fixtures, ids and namespace paths are renamed to **`archlang`** (decided and
  done: 49 files) so nothing here claims to embed ArchiMate. Prose that names
  the real standard, in design documents, is left as is.
- **FHIR in two tiers.** Tier 1: a *generated*, coarse schema — the ~150
  resource types as classes and the reference graph (Observation → Patient…)
  as relationships; small, and lossless for what architecture models say.
  Tier 2: element-level detail **carried by reference, not transcribed** — an
  element holds a `spec:` property (canonical URL, version, hash) naming the
  real StructureDefinition, vendored in `laputa`, for simulations and fitness
  tests to hand to a real validator. HL7 also publishes RDF/Turtle
  (`fhir.ttl`) and ShEx for R4; whether our schema checker could ingest
  `fhir.ttl` directly is **uninvestigated**.

## Out of scope

The contents of `laputa`; the archlang rename (a separate step, before or
alongside step 1); the FHIR generator; the
`merge` command; fitness tests; a modification-time index cache until
measured.

## Open

1. The base domain: `humphries.tech` (as written in the URLs) or
   `humphries.io` (as written in the prose).

Settled in discussion: scope of retraction; no `version:` field; `archlang`
(done); `--explain` as the report flag; `laputa` created private; the
derived-namespace shape. A header-less Turtle model names the schemas to check
against with `--schema <id>` (ids, resolved through the library — not paths).
