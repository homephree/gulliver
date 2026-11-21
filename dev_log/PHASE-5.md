# Phase 5 — Compose Models with `add` (and Retraction)

**Roadmap item 5.** Done. This is the design record, written before the code; `CLAUDE.md` says what is true of the code now.

Phase 3–4 gave a model's `imports:` a narrow job: a **presence check**. It
verifies every declared schema id — and everything it transitively imports —
was supplied via `--schema`, so a forgotten one is a single diagnostic
instead of an avalanche of "undeclared type". It never actually joins any
data into the view being checked.

This phase makes `imports:` do the thing its name already promises for
*models*: pull the imported model's triples into the view. That single
change turns out to be the whole of "compose schemas with `add`" — model
arithmetic isn't a new mechanism bolted on, it's the existing `GraphView`
union, applied to models the same way it already applies to schemas' import
closures. The one genuinely new piece is **retraction**, because union alone
can only ever add, and Roadmap item 6 ("change set definition") needs a way
to remove.

## The reframing

**A model is a change set with nothing retracted.** Not analogous to one —
literally one, once `imports:` composes data and an optional `retract:`
exists. There is no separate `ChangeSet` type, no second file format, no
second resolver. `tests/fixtures/hospital-baseline.model.yaml` — a single graph,
no imports, no retractions — is simply the degenerate case of the same
struct this phase produces, and needs no change to keep validating exactly
as it does today.

That collapses a question that looked open: is validating a change set the
same operation as validating a model? Yes — because a plain model with
`imports:` was always describing an aggregate, we just never made the
loader actually union the graphs it named.

```yaml
id: epic-to-cerner
namespace: "https://example.org/nhs#"
schemas: [archlang-epr.schema.yaml]  # its own schema needs, named directly (later addition — see Status)
imports: [nhs-region.yaml]      # composes data, not just presence — a path, later addition, see Status
elements: [...]
relationships: [...]
retract: [epic-epr, epic-realises-cds, epic-realises-record, epic-hosts-ips]
```

`retract:` defaults to `[]`. Existing model files need no migration.

## What `add` actually is

Set union of named graphs — the same union `GraphView` already performs
across a schema's import closure. Composing two models is: give each an
`imports:` entry naming the other (or a common baseline), resolve, done. No
new store operation, no new query, no in-memory clone of either operand —
each contributing model's element/relationship IRIs are used exactly as
written; nothing is renamed or copied to make the union work, because a
named graph is only the fourth column on a quad, unrelated to the IRIs of
what it contains.

Command-line arithmetic (`model add a.yaml b.yaml`, or a REPL session) is
sugar over this, not separate machinery: it synthesizes an anonymous model
in memory whose `imports:` name the operands, and hands it to the identical
resolver a file on disk would go through. Building the resolver is the
actual work; a CLI or REPL front end for it is cheap either way, and adding
one later costs nothing precisely because it shares this one path. Hand-
editing YAML remains just as available as it is today — the resolver is
what makes either style of authoring produce the same answer.

## What retraction needs, and why it isn't union

RDF has no negation, and a graph is a set, so "removing" something can't be
expressed as another positive assertion in the same set — union of a
retraction with the data it's retracting would just include both. The
retraction has to live in its own graph and be excluded during resolution,
not merged in.

**A retraction graph holds literal triples, not a bespoke vocabulary.**
Earlier drafts of this idea reached for a reified marker (`gul:Retraction`,
`gul:subject`, `gul:predicate`) — rejected, because it's exactly the kind of
code-only concept a standard RDF tool can't read. Instead, a retraction
graph asserts the *same* triple being removed, in the model's own schema
vocabulary:

```turtle
# gulliver:model/nhs-region — baseline, untouched
<...#epic-epr> arch:name "Epic EPR (Trust A)" .

# gulliver:changeset/epic-to-cerner/retract — literal negative image
<...#epic-epr> arch:name "Epic EPR (Trust A)" .
```

Resolving a view is then ordinary graph set difference:
`(∪ data graphs) − (∪ retraction graphs)`, compared triple for triple. At
the moment anything leaves Gulliver — an export, a Turtle dump, a query run
by an external tool — it is just a graph. Nothing downstream needs to know
what a change set is.

**Retraction targets a triple, not a slot.** A retraction naming only
`(subject, predicate)` would remove every value in that property across
every contributing graph — so if two sibling change sets each retract a
model's `name` to replace it with their own, one would silently erase the
other's replacement. Naming the full triple `(subject, predicate, object)`
means two siblings retracting the *same* baseline value and each asserting
a different one leaves both new values present; a schema's `sh:maxCount 1`
then reports the resulting cardinality violation on its own; if they
retracted nothing, the same violation shows up over both values. No bespoke
conflict-resolution policy is needed — the existing shape evaluation already
catches the invalid state, honestly, rather than a precedence rule
papering over which one "wins". (`RDF wrapping design.md`'s existing
"resolved by change-set precedence" line is superseded by this — see
"Docs to update" below.)

**Whole-element retraction is sugar over triple retraction.** Authoring
`retract: [epic-epr]` expands, at resolve time, to every triple currently
asserted with that subject, across the resolved import closure *before*
this retraction is applied. That's why resolution has to be staged: you
can't expand "retract epic-epr" into triples until the graph containing
epic-epr has already been loaded and unioned. This is the same two-phase
shape schemas already use for their own import closure (ingest every graph
first, resolve/check second) — reused, not reinvented.

**Retraction cascades are reported, not automatic.** Retracting an element
whose relationships still point at it leaves those relationships dangling.
`check_model`'s existing "relationship endpoint doesn't resolve" diagnostic
already reports exactly this, unchanged — an author who wants the cascade
retracts the relationships explicitly (`retract: [epic-epr,
epic-realises-cds, epic-realises-record, epic-hosts-ips]`), rather than the
system guessing at what else to remove.

## Why this stays out of `checks.rs`

The evaluator was deliberately kept off live SPARQL text (`quads_for_pattern`
only — see `CLAUDE.md`), and that choice is orthogonal to retraction, not a
blocker to it: `FILTER NOT EXISTS`/`MINUS` *could* express this diff
directly and live, with zero copying — SPARQL is the standard idiom for
exactly this operation — but adopting it here would mean rewriting a tested,
working, typed evaluator to buy a property retraction can have for much
less. A `HashSet` of the retraction graphs' quads, checked during iteration,
gives every existing `checks.rs` helper retraction-awareness automatically,
the same way the SPARQL version would, without `checks.rs` learning
anything new about change sets at all. SPARQL's real home in this project
is ad hoc REPL queries ("what points at this element") — a different
problem, not this one.

## Status

**CLI tidy-up, ahead of the REPL/MCP design pass: done.** `gulliver model
check`/`model test` collapsed into one command, `gulliver model <path>
[--check] [--test <fixture>]` — no subcommand keyword needed for the
primary action, matching how little a YAML model needs declared on the
command line already. `--model` is gone entirely (a model's own
`imports:` was always the real mechanism; the flag never did anything
`imports:` couldn't). `--schema` survives, narrowly: a hand-authored
`.ttl`/`.turtle` model has no `schemas:` field of its own to declare
anything in, so it's the only mechanism such a model has —
`tests/fixtures/hospital-baseline.model.ttl` is the fixture proving it still
works. `gulliver model convert` stays a separate subcommand (its output,
raw Turtle, is a different shape entirely, not a check outcome).
`run_model_check_command`/`ArchitectureStore::load_models` shed the
`model_import_paths` parameter entirely, not just the CLI flag. Test
fixtures/cases that existed purely to exercise `--model`, or that
redundantly re-supplied via `--schema` what a model's own `schemas:`
already declared, were deleted rather than rewritten — see the "tidy up"
commit for the exact list.

**Self-declared prefixes, and qualified cross-model references: done.**
Two follow-on gaps found while designing the upcoming REPL, both closed
in one pass:

- A model's `schemas:` entries now each carry their own model-chosen
  label (`"<default|label> <path>"`, exactly one `default`) instead of
  inheriting the schema's own self-declared `prefix:` header. This closes
  a real collision case the old design had no escape from: two
  independently-authored schemas that happen to declare the same
  `prefix:` could never before be composed by one model at all. There's
  precedent for the fix already in this codebase — a schema's own
  `references:` map already lets it invent its own label for *another*
  schema's vocabulary, rather than borrowing that schema's self-declared
  one (`schema_source.rs`); this brings `ModelSource.schemas` in line
  with the same pattern. `model::derive_prefixes_from_schemas` and the
  new `model::insert_unique_label`/`model::check_label_spaces_disjoint`
  helpers carry the collision checks.
- `imports:` entries may now optionally carry a label too
  (`"<label> <path>"`, still backward-compatible with a bare path) —
  this removes the "a change set can only reference an imported model's
  elements if it shares that model's `namespace`" constraint:
  `source:`/`target:`/`retract:` may now be qualified `label:id`,
  resolved against the labeled import's own namespace via the new
  `model::derive_import_labels` and `model_compile::resolved_endpoint`.
  A label only reaches a *direct* `imports:` entry (one hop) — see
  "yaml-model.md"'s `imports:` section for the worked example
  (`tests/fixtures/hospital-qualified-change-set.model.yaml`).

Every existing fixture's `schemas:` list was migrated to the new grammar
(mechanical — add `default`/keep each entry's existing label); no
observable behavior changed for the unqualified/bare-form case.

**Retraction: done.** Model-imports-model composition, the provenance log,
and `retract:` are all implemented — a model really is "a change set with
nothing retracted" now, not just conceptually. `retract:` resolves
(`model::change_set::resolve_retractions`) once a model's import closure is
loaded, into a literal negative-image graph attached to that model's own
data view (`checks::GraphView::with_retracted`) before `check_model` ever
runs; no cascade is automatic (a dangling relationship endpoint is reported
by the ordinary shape evaluator, unchanged). `gulliver model check` accepts
repeated `--model <path>`, mirroring `--schema`, both also accepting a
directory (non-recursive, `.yaml`/`.yml`/`.ttl`/`.turtle`) in place of a
single file. `--schema` itself is no longer mandatory: a model names its
own schema needs directly, in `schemas:` (see next paragraph), so
`--schema` is now purely additive. (An earlier draft of this phase also
added a `--noimport <id>` escape hatch for overriding one file out of such
a directory; removed again before release — a genuine id collision is
always a rename/remove, never a flag.)

**A later addition, in the same phase: `schemas:` replaced a model's
hand-authored `prefixes:`/`default:` entirely.** Instead of writing its
own prefix map and separately being handed `--schema` files that happen to
match it, a model now names the schema *files* it's based on directly —
`model::derive_prefixes_from_schemas` reads each one's header
(`id`/`namespace`/`prefix`, not a full compile or check) to derive the
model's prefixes, and those same files join the set `model check` validates
against. This is a real, deliberate walk-back of a principle stated
elsewhere in this repo (`CLAUDE.md`, `docs/yaml-model.md`): compiling a
model no longer has *zero* dependency on schema files — it needs to read
(never validate) whichever ones `schemas:` names. `model convert` still
needs no `--schema` **flag**, which is the narrower claim that survives.

**Still later in the same phase: the same simplification landed on the
schema side too.** `SchemaSource` no longer authors a `prefixes: {label:
IRI}` map either — `namespace: <IRI>` + `prefix: <label>` replaced it,
since a schema (having no instances of its own) only ever needed exactly
one namespace, never several. A schema that *quotes* another schema's
vocabulary (a profile, via a qualified `extends:`/`source:`/`target:`)
still needs a label for it, declared in an optional `references:` map —
kept deliberately separate from `namespace`/`prefix`, which are a schema's
own identity, not a place to name someone else's. Unlike the model side,
this can't yet be derived automatically from `imports:`: a model's
`schemas:` names *files*, readable independently in any order, while a
schema's `imports:` names *ids*, resolvable only once every schema in a
batch is known — which today only happens after Turtle has already been
compiled (`ArchitectureGraph::load_schemas`'s two-phase shape). Automatic
derivation would need ingestion restructured into parse-then-derive-then-
compile, a bigger change deliberately deferred; `references:` is the
interim, hand-typed form, and `interface-profile.schema.yaml` is the
worked example (see `docs/yaml-schema.md`'s "Referencing another schema").
Schema fixtures were also renamed with a `.schema.yaml`/`.schema.ttl`
suffix (models keep their plain names) so the two are distinguishable at a
glance in `tests/fixtures/`.

This also simplified `model_closure`: since a schema need and a model need
are now separate fields (`schemas:` vs `imports:`), an `imports:` id that
doesn't resolve is unambiguously a missing `--model` — the old "was not
supplied as either a --schema or a --model" hedge is gone, along with
`check_declared_imports_are_present` (the function that hedge came from),
which had no remaining caller once `imports:` stopped doing schema
presence-checking at all.

One consequence worth stating plainly: **a model must name every schema
whose prefix it writes a `type:` under, directly** — `schemas:` reads only
the header of what it's given, it does not walk a named schema's own
`imports:` to discover further schemas for you. A model that names only a
profile can still rely on the profile's own schema-level closure for
*checking* purposes, but gets no prefix from anything the profile merely
imports; the moment the model itself writes a type under that prefix, it
has to name that schema too. `tests/fixtures/hospital-epr.model.yaml` is the
worked example — see `docs/yaml-model.md`'s "What `schemas:` does,
precisely".

**Later still in the same phase: `imports:` (model-to-model composition)
got the identical treatment.** It named other model *ids*, resolved
against whatever `--model` supplied — the exact shape `schemas:` replaced
on the schema-need side. It now names model *files*, resolved relative to
the importing model's own directory, and `ArchitectureGraph::load_models`
discovers the whole chain breadth-first: a change set's own `imports:`
gets ingested, and *that* file's own `imports:` in turn, and so on, so
`gulliver model check <path>` alone resolves a change set built on a
change set built on a baseline, with no `--model` flag anywhere. Unlike
the schema side, this needed no residual hand-typed escape hatch and no
deferred sequencing problem: model ingestion was already effectively
two-phase (ingest, then check), so folding "discover more work as you go"
into that loop was a natural, unforced fit — `model_closure` (the
data-view closure walk) now matches by canonical *path* instead of id,
and its old "missing import" diagnostic is gone entirely: a broken
`imports:` entry now just fails to read, the same way a broken `--model`
path always has, since there's no longer a flag to suggest passing
instead. `--model` remains, purely additive, for composing at the command
line without editing a file — an unreferenced one stays simply unused,
same as an unreferenced `--schema`.

**A constraint the implementation surfaced, not one anticipated above:** a
relationship's `source`/`target` (and, later, a `retract` entry) resolves
by string-concatenating *this file's own* `namespace` with the bare id
written — never by searching an imported model's declarations. So a change
set that references a baseline element must share the baseline's
`namespace`; giving it a fresh one of its own only works for elements the
change set introduces itself. This isn't a bug to fix — it's the same
"resolution is pure string concatenation, never a search" principle
`CLAUDE.md` already states for `type:` references, just now visible for
`source`/`target` too. Documented in `docs/yaml-model.md`, and demonstrated
in `tests/fixtures/hospital-plus-telehealth.model.yaml`, which deliberately
shares `hospital-baseline.model.yaml`'s namespace.

**Follow-up, later this same session:** the resolution rule above is
still exactly right and unchanged — what was missing was catching the
*mistake* of relying on it by accident. An unlabeled `imports:` entry
whose own namespace silently differed from the importing model's used to
be accepted outright, only surfacing (if at all) as a generic dangling-
endpoint or "matches nothing in this model's import closure" diagnostic
the moment something actually referenced it by bare id — a confusing way
to discover "you forgot to label this import." `derive_import_labels`
now reads every unlabeled entry's own `namespace` too and rejects a
mismatch eagerly, at load time, mirroring `schemas:`'s own `default`
requirement — see `docs/yaml-model.md`'s `imports:` section and
`tests/fixtures/hospital-mismatched-namespace.model.yaml`.

**Second follow-up, same session:** the `"<label> <path>"`/`"<default|
label> <path>"` grammar above (space-separated) turned out to have a
real, silent failure mode — a bare, unlabeled path containing a space of
its own would be misparsed, since the split just looks for the *first*
space in the whole entry regardless of intent. Changed the separator to
a colon throughout — `"<label>:<path>"` — which also reads more like the
`prefix:LocalName` CURIE syntax already used everywhere else in this
system (`type:`/`source:`/`target:`/`retract:`), rather than introducing
a second, inconsistent convention. Every fixture and doc example was
migrated mechanically (space to colon, no behavior change beyond fixing
the space-in-a-path case).

`ModelSource` also gained `log: Vec<String>`, `#[serde(default)]` — ahead
of the rest of this phase, at explicit request: free-text provenance notes
carried straight through to `Model::log` and printed in
`ModelCheckSummary`. Not interpreted or replayed by anything yet; it exists
so a hand-authored change set (or, later, a REPL's export) can record *how*
it came to be, alongside `imports`/`retract` saying *what* it is.

## Design changes, concretely

- **`ModelSource`** (`src/model/model_source.rs`) gains `retract:
  Vec<String>`, `#[serde(default)]`. Values are bare element/relationship
  ids from this model's own resolved import closure — no qualified-name
  syntax needed here, since a retraction targets an *instance*, not a
  vocabulary reference.
- **`imports:`** on a model source stops being presence-only. **Done:**
  model loading (`ArchitectureGraph::load_models`) gained the same
  two-phase shape `load_schemas` already has for schemas — ingest every
  named model's triples first (no checking), then resolve each model's own
  transitive closure and check it. `model_closure` walks `imports:` edges
  the same way `import_closure` walks a schema's — every id is expected to
  resolve to a supplied model now that `schemas:` (below) carries schema
  needs instead, so a leftover id is unambiguously a missing `--model`, not
  a maybe-schema hedge. (Superseded again, later in this same phase: see
  "Status" above — `imports:` resolves by *path* now, not id, so this
  particular diagnostic no longer exists at all.)
- **`schemas:`** (`src/model/model_source.rs`) replaced a model's own
  hand-authored `prefixes:`/`default:` entirely — **done**, later in this
  phase than originally planned. `ArchitectureGraph::
  derive_prefixes_from_schemas` reads each named schema's header
  (`id`/`prefixes`/`default`) to derive the model's own prefix map, and the
  same resolved paths join the set `load_models` hands to `load_schemas` —
  so `--schema` on `model check` is now additive, not mandatory. This is a
  real, stated walk-back of "compiling a model needs no schema" (`CLAUDE.md`,
  `docs/yaml-model.md`) — narrowed to "no `--schema` **flag**", since
  compiling now reads (never validates) whatever `schemas:` names.
- **`--schema`/`--model` accept a directory**, and gained `--noimport`
  (`src/model/mod.rs`'s `expand_paths`/`dedupe_by_path`/
  `report_duplicate_ids`) — done alongside the above, since a model that no
  longer needs `--schema` typed out by hand still benefits from pointing
  one flag at a directory of schemas instead of enumerating files.
- **`GraphView`** (`src/model/checks.rs`) gains a second, optional set of
  graphs: the ones to subtract. Every existing pattern-query helper
  (`subjects_of_type`, `objects_for`, `subjects_for_object`,
  `subjects_with_predicate`) gets one membership check against a `HashSet`
  built once per view, alongside the dedup logic they already do.
  `check_schema`/`check_model`'s own signatures don't change — they already
  take `&GraphView`.
- **Resolving a model's retract list to triples** needs the model's own
  closure already ingested (see the staging note above) — this is new
  logic in `mod.rs`, not in `checks.rs`.
- **No change to `check_schema`/`check_model`'s constraint logic itself.**
  Every existing test and fixture keeps validating unchanged, because a
  model with `imports: []` (or none) and `retract: []` (the default) is
  exactly what's ingested and checked today — confirmed by the full
  pre-existing test suite passing untouched.
- **Done:** `gulliver model check` gained a repeatable `--model <path>`
  flag (`src/main.rs`), passed through `run_model_check_command`'s new
  third parameter to `load_models` — the model-side mirror of `--schema`.
  Only the subject model's summary is reported, same convention as
  `run_schema_command` already uses for a profile's imports.

## What this phase deliberately doesn't do

- **No CLI/REPL arithmetic yet.** Roadmap items 7 (interactive mode) and 10
  (`merge`)/11 (`remove`) build *on* this resolver; they aren't part of
  making the resolver correct, and building them before the resolver is
  proven would be exactly the "plumbing before the primitive is solid"
  mistake worth avoiding.
- **No SPARQL in the check path.** Addressed above — stays out on purpose.
- **No automatic retraction cascade.** Dangling relationships are reported,
  not silently swept up.
- **No change to `checks.rs`'s constraint evaluation.** Retraction is a view
  concern, resolved before a check ever runs, not a new constraint kind.

## Docs updated alongside this phase

- **Done — `Roadmap.md`** — item 5 retitled to name retraction explicitly.
- **Done — `CLAUDE.md`** — the "`imports` is scope; `prefixes` is syntax"
  principle now says that's specifically true for *schemas*; a model's
  `schemas:` (files, not ids) supplies both its prefix and its check
  target, and `imports:` composes *data* from other models.
- **Done — `docs/yaml-model.md`** — rewritten around `schemas:` replacing
  `prefixes:`/`default:`, with a "What `schemas:` does, precisely" section
  covering the "name every schema whose prefix you use" rule and the
  YAML-only limitation (a `.ttl` schema has no header to read).
- **Done — `docs/profiles.md`** — the layering section rewritten: an
  implementation model now names every schema it writes a prefix from
  directly, not just the profile; `imports:` (model composition) is called
  out as the separate, unaffected field.
- **Still pending — `RDF wrapping design.md`** — the "Model arithmetic"
  section's conflict policy ("resolved by change-set precedence") is
  superseded by: retraction targets full triples, so a genuine conflict
  between two change sets surfaces as an ordinary cardinality violation,
  not something precedence silently resolves. Deferred until retraction
  itself is implemented, since that's when the claim becomes checkable.
