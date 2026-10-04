# Phase 9 — Library and id-based imports

**Roadmap item 9.** Design record — no code yet. Written from a long design
conversation; where it records a decision the user made, it says so, and
where something is still open it is listed under "Open" and nothing below
depends on it silently.

## Why

Today a model reaches a schema or another model **by path**
(`schemas: [default:../archimate/archimate-lite.schema.yaml]`,
`imports: [baseline:hospital-baseline.yaml]`). That is fine for a handful of
fixtures and wrong for real resources:

- A large standard (FHIR R4, ArchiMate) is many files, and a path-spelled
  dependency breaks when a template is copied elsewhere.
- Schema `imports: [archimate-epr, fhir-lite]` are **ids** with nothing to
  resolve them: `schema "std-group" imports "std-part-b", which was not
  supplied — pass it with --schema`. Today the caller does the lookup by hand.
- Scenarios — several architects fiddling with different change paths over
  one hospital — need to say "the hospital" without naming a file, and swap
  which version they get without editing every model that mentions it.

The analogy that organises the whole phase is a language's `import`:
`import abc as xyz`, with a search path. A **library path** says where to
look; an **import** names an **id** and gives it a **local name**.

## The model (decided)

| term | meaning |
|---|---|
| **file** | a schema or model file. A *part* of an id. Never a lookup key. |
| **id** | the stable name of a thing: a schema or a model (separate id spaces, as today). Declared in the file's header. |
| **part** | one file declaring that id. An id is the union of all its parts. |
| **library path** | an expression selecting the candidate files (below). |
| **import** | brings an id into scope under a **local name** (label). |
| **scope** | the set of local names a file may use in `type:`, `source:`, `target:`, `retract:`. |
| **graph** | each *id* is a graph (semantically); storage keeps a graph per *file* for provenance (below). |

Rules:

1. **An id names a thing; the library path decides which parts of it exist.**
   Swap `lib/hospital/cyber-perimeter/*.yaml` for `…/cyber-in-depth/*.yaml` and
   every model importing `@hospital` is untouched. A scenario is a different
   path, not a different id.
2. **Loading is by file; resolving is by id.** Every file the library path
   selects is *read* (its header) to learn its id. Only the ids a model
   actually imports — and, for the data view, their imports in turn — are
   *ingested*. Reading everything is how you learn the ids at all.
3. **Imports name an id and map it to a local name:** `[local:@id]`. The
   label may be omitted, in which case it is the id (`[@fhir-r4]` → `fhir-r4:`).
   An import *is* a local-prefix mapping: a local name for a remote id.
4. **One label maps to exactly one id.** A label shared by several ids would
   turn resolution into a search (and make two ids' same-named objects
   ambiguous). To have one prefix span several files, make them parts of one id.
5. **Scope is explicit and not transitive.** An import brings *that id* into
   scope. Objects of other ids reached only through it are not nameable
   unless you import those ids yourself. (Checks and views still include the
   whole closure — "see" means *refer to*, not *hidden from the drawing*.)
   An aggregate id therefore does not re-export the ids it imports; a
   downstream model that mentions baseline objects imports the baseline id
   too. (Deliberate: sharing is by parts, not by re-export.)
6. **Own objects are bare.** A reference with no label means the file's own
   id (all its parts).
7. **Additive, as always.** Parts union. Composition is `imports:`; removal
   is `retract:`; contradictions surface at the triple level (a cardinality
   violation, as today — see PHASE-5). Reusing an id across files carries no
   merge *policy* beyond union and the header agreement below.
8. **No other references or prefixes.** `prefix:` (schemas) and `references:`
   (schemas) are redundant — importers choose the label; a schema's own
   `imports: [local:@id]` supplies the labels it needs for qualified
   `extends:`/`source:`/`target:`/`range:`. `namespace:` stays but is
   optional (below).

## The library path

An ordered list of entries. Each is a file, a directory (its loadable files,
non-recursive — `expand_paths`'s existing convention), or a glob (`*`, `?`,
`**`). Wildcards are for cherry-picking parts and are matched by a small
hand-written matcher (no new dependency).

Sources, in order:

1. `--library <entry>` (repeatable), accepted by every command that loads files.
2. `GULLIVER_LIBRARY` — a path-list, platform separator (like `PYTHONPATH`).
3. An **implicit last entry**: the directory of the file named on the command
   line (non-recursive), so `gulliver model x.yaml` with sibling files still
   works with no flags.

Because parts **union**, entries do not shadow each other and order carries
no meaning for results — only for the report, where files are listed in a
stable (sorted) order. A project file (`gulliver.yaml` holding the library
path, so a scenario workspace is a directory) is likely but **not decided**.

**The index.** Reading every selected file's header (id, kind, namespace, and
the lists below) is the index; nothing is ingested yet. A selected file that
does not parse is an **error naming it** — you chose it with the expression.
A modification-time cache is deferred until measured; at hospital scale
(thousands of part files) it will probably be wanted.

**Kind** (schema vs model) decides which id space a file is in. Proposed:
filename first (`*.schema.*` is a schema; everything else a model), with the
structural parse that `run_check_command` uses today as the fallback for
YAML/JSON. Filename is the only signal for `.ttl`. Turtle files have no
header: their id is their file stem, as today.

## Parts and header agreement

All parts of an id must agree on what the header *identifies*; they union on
what it *lists*.

| field | models | schemas |
|---|---|---|
| `id` | the key | the key |
| `namespace` | must agree (or all omitted) | must agree (or all omitted) |
| `version` | — | must agree |
| `schemas`, `imports`, `retract`, `log` | union | — (`imports` union) |
| elements / relationships | union | classes / relationships / enums union |

Disagreement is an error **naming both files**. This also makes a label
unambiguous: label → id → one namespace.

Schemas are additive across parts already (checked: two files in one
namespace both declaring class `Host`, the second adding a required
property, union — the required property applies to every `Host`). Nothing
can delete a declaration; that is intended.

**Namespace may default**: derived from kind and id (shape to be fixed at
implementation, e.g. `urn:gulliver:model:<id>#`). It must be written
explicitly only where an external IRI base matters (FHIR's, ArchiMate's).
Changing an id changes the derived IRIs.

## Storage: a graph per file, an id as a view

"Each id is a graph" is the *semantics*. Storage keeps **one named graph
per file** and presents an id as a `GraphView` over its parts' graphs — the
checker already queries sets of graphs as one RDF graph (CLAUDE.md, "Checks
read a `GraphView`"). Keeping per-file graphs preserves **provenance**:
every quad names its graph, so conflict messages and the erasure report can
name files for free. Collapsing parts into one graph would lose that.

## Erasure (decided in part)

`retract:` entries are written as today (bare = own id; `label:x` = an
imported id), resolved once against the fully loaded set into a negative-image
graph. Decided:

- **A retract may reach across parts of the same id.** Required for scenario
  swaps: the perimeter part removes something the baseline part declared,
  under the same id.
- **It is order-independent.** It is resolved after everything is loaded, as
  today, not in file order. Consequence: if a retraction removes `x` and
  another part of the id re-asserts `x`, the re-assertion is erased too (to
  replace something, give the replacement a new id).
- **An erasure report** lists, for each retract entry: the declaring file; what
  it matched; the triples removed and which file/id asserted each; and flags
  any triple erased that was asserted by a part *other than the one that
  declared the retract*. "Retract matches nothing" stays an error. Provenance
  comes from graph-per-file, so this is cheap.
- True ordering ("later layers win") is **not** adopted — it would need layer
  precedence and is fragile.

**Open (needs a decision before the erasure step):** *scope of erasure.*
Today a model's retractions apply only to its **own** view; an importer does
not see them (non-transitive). With an id spread over parts and swapped by
path, an importer of `@hospital` must see the post-erasure hospital, so
erasures declared by an id's parts have to apply to that id's *resolved*
content as seen by every importer. Recommended semantics, per id:
`view(i) = own(i) ∪ ⋃ view(j) over i's imports − retract(i)`, set-based and
order-independent, computed once per id (cycles: visited set). Because each
id then subtracts different triples, `view(i)` cannot be a single
`GraphView` with one global retraction set; the plan is to **materialise a
resolved graph per id** in dependency order. Costly for big ids; simple and
correct. Not yet agreed.

## Syntax after the change

Model:

```yaml
id: hospital-cyber-alice
namespace: "https://example.org/hospital#"    # optional
schemas: [default:@archlang, fhir:@fhir-r4]    # `default` stays: bare type: resolves here
imports: [hosp:@hospital, base:@hospital-baseline]
retract: [base:old-firewall]                   # imported id, by label
elements:
  - id: firewall-2
    type: arch:Node                            # or bare, via `default`
relationships:
  - id: r1
    type: serving
    source: firewall-2                         # own id: bare
    target: hosp:summary-service               # imported id: by label
```

Schema:

```yaml
id: profile-interface
version: "1"
imports: [arch:@archlang, fhir:@fhir-r4]      # replaces `references:` and id-only imports
classes:
  - name: Protocol
    extends: arch:Node
```

`schemas:` and `imports:` stay two lists: they have different jobs
(vocabulary for resolving `type:` vs data to compose) and a schema id and a
model id may coincide. `default` stays as one reserved local name (at most
one among `schemas:`), keeping bare `type:` ergonomic — the same mechanism,
not a second one. Labels (and ids) are restricted to a Turtle-prefix-safe
charset because compiled Turtle declares them as `@prefix`.

**Removed:** `prefix:`; `references:`; path-spelled `schemas:`/`imports:`
entries; the "unlabeled import must share the namespace" rule and
`derive_import_labels`'s namespace check; the duplicate-id error (replaced
by header agreement); `--schema` as the way to supply extra schemas (replaced
by `--library`).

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
(hence the **resolution report** — `hospital ← 3 files from 2 entries` — and
a `gulliver library list` showing what is indexed); header-scan cost
(index cache, deferred); and alternatives that do not contradict
structurally (perimeter *and* in-depth would union without complaint). The
last is why an optional `excludes:` (declared mutual exclusivity) is worth
having eventually — **deferred, not decided**.

## Impact on the existing fixtures and tests

29 fixtures (11 schemas, 18 models); 9 test files, ~1,200 lines.

- **Id collisions: two, both benign** — `archimate-lite` and
  `hospital-baseline` each exist as a YAML *and* a Turtle encoding of the
  same thing. Under union-by-id they merge idempotently (RDF is a set).
  Tests comparing the two encodings (`yaml_and_turtle_fixtures_agree_…`) need
  a library entry that selects one.
- **Mechanical rewrites:** 5 schemas use `prefix:`, 1 `references:`, 1
  imports other schemas by id; 21 models name schemas, 12 use `imports:`
  (mostly unlabeled → labels become mandatory, or default to the id); 5 use
  `retract:`; 13 use bare `type:` (unchanged while `default` is kept). 7 of
  the 9 test files touch rules being rewritten; `schema_prefix_command.rs`
  is almost entirely about rules that change. Entries become `label:@id`
  and tests pass `--library tests/fixtures`.
- **The new core is untested by the existing fixtures** — every other id is
  unique, so nothing exercises parts, scenario swaps, conflicts or the
  report. Those need **new fixtures** (below); the migration is mostly
  mechanical, the interesting testing is new.

New fixtures/tests: a multi-part id (and a part that disagrees on
namespace); a scenario swap (same id, two part sets, selected by library
entry, downstream model unchanged); two labels for one id (allowed) and one
label for two ids (rejected); a transitive id reachable only if imported;
retract across parts; a re-assertion erased by a later retract (flagged in
the report); the report itself; an unparseable selected file; kind detection
including `.ttl`; both diagnostics above.

## Implementation order

Each step lands green and committed. No released compatibility is promised
(nobody else uses the format), so any dual old/new support is a development
scaffold removed before the phase closes.

1. The two diagnostics; filename-first kind detection.
2. Library path: expression, glob matcher, `--library`/env/implicit root,
   the index, `gulliver library list` and the resolution report. Additive —
   nothing else changes yet.
3. Id-based loading: parts, header agreement, graph-per-file with the id as
   a `GraphView`; `Workspace` keyed by id → files instead of path.
4. The format change: `[label:@id]` entries in models and schemas, drop
   `prefix`/`references`/path entries/unlabeled imports, `default`, optional
   namespace; migrate fixtures, tests and docs.
5. Erasure: cross-part retract, the report, and the scope decision above.
6. New fixtures and tests; `gulliver doc` topics (a `library` topic;
   `yaml-schema`/`yaml-model` rewritten); `CLAUDE.md` and `README.md`.

Docs follow the project convention: this record first, `CLAUDE.md` and
`docs/` when each step lands.

## Related decisions (outside this repo's code)

These shaped the phase; recording them so they are not lost.

- **Resources live in a separate repository** (name open — `lagado` proposed
  after Gulliver's Travels; start private, flip later). Reason: licence
  contamination. ArchiMate 4 was released in April 2026 under Open Group
  licences (free non-commercial, paid commercial) and redistribution of
  derived machine-readable schemas is **unverified** — someone must read the
  terms before anything ArchiMate-derived is committed anywhere public.
  FHIR R4 is CC0. SysML v2's specs are © their submitting organisations
  with an LGPL pilot implementation and an example/model-library repo;
  DoDAF/FEA material is marked approved for public release (US government
  works are generally not copyrighted) but terms are unconfirmed per
  document. UAF is OMG's.
- **This repo carries only its own neutral vocabulary.** Rename the
  `archimate-*` fixtures and references to a neutral name (tentatively
  `archlang`; 54 files, 147 occurrences) so nothing here claims to embed
  ArchiMate. Name not yet confirmed.
- **FHIR in two tiers.** Tier 1: a *generated*, coarse schema — the ~150
  resource types as classes and the reference graph (Observation → Patient…)
  as relationships; small, and lossless for what architecture models say.
  Tier 2: element-level detail **carried by reference, not transcribed** — an
  element holds a `spec:` property (canonical URL, version, hash) naming the
  real StructureDefinition, vendored in the resources repo, for simulations
  and fitness tests to hand to a real validator. HL7 also publishes
  RDF/Turtle (`fhir.ttl`) and ShEx for R4; whether our schema checker could
  ingest `fhir.ttl` directly is **uninvestigated**.
- The library, the filename convention for kind, and parts-as-one-id together
  remove the need for "group schema" files that list their parts.

## Out of scope

The resources repository itself; the archlang rename; the FHIR generator;
`excludes:`; the `merge` command; fitness tests; a modification-time index
cache until measured.

## Open

1. **Scope of erasure** (above) — recommended per-id resolved graphs, not
   yet agreed.
2. A **project file** (`gulliver.yaml`) for the library path.
3. **Kind detection** — filename-first proposed, not confirmed.
4. **`excludes:`** — now or only when scenarios are being built.
5. The **repository name** and its initial visibility; the **neutral name**
   replacing `archimate`.
6. The exact derived-namespace shape.
