# Roadmap

Status as of Phase 9 and viewpoints. `CLAUDE.md` carries the same list in brief.

1. Initial hello-world CLI — done (`PHASE-1.md`)
2. Read a simple schema — done (`PHASE-2.md`)
3. Read a model file mapping to a schema (with import relation) — done
4. Test a model against a schema — done (`checks::check_model`)
5. Compose models — done: a model's `imports:` composes other models' data,
   plus `retract:` (`PHASE-5.md`)
6. Change-set definition — done: "a model is a change set with nothing
   retracted"; self-declared `schemas:`/`imports:` labels
7. Interactive mode — done, then simplified: `repl`/`mcp` are stateless
   `check`/`describe`/`view` readers. A change set is a model file, authored
   directly (by hand or by an agent), not built up through commands.
8. Views — done (`PHASE-8.md`)
   a. query-selected diagrams (type/focus/depth) as YAML, DOT, Mermaid, HTML
   b. `--live` / `--serve`: keep a view current while the model is edited
   c. SPARQL-based selection — not started
   (the incremental, session-held view this item once listed was
   superseded by dropping the session)
9. Library and id-based imports — done (`PHASE-9.md`): a library path (with
   wildcards), imports that name an *id* under a local name, an id as the
   union of its parts, with `--explain` retraction/collision reports
   d. viewpoints — done (`Viewpoints.md`): saved selections, found by id, on
      models and schemas
10. Fitness tests — `gulliver test` is built (`PHASE-11.md`): test files, queries
    with expected rows and checks with expected verdicts, run against any target.
    Rule sets (`*.rules.*`, found by id; `PHASE-10.md`, 10a) are still planned, now
    as sugar that compiles to test cases
11. `merge` — not designed; likely just a model that imports two others
12. `remove` — done, as `retract:` (item 5/6)
13. Start planning the simulation phase
14. Impact analysis — directed, relationship-filtered traversal for `view`,
    and an `impact` report (`PHASE-10.md`, 10b). Gap and coverage analysis are
    rules (item 10), not a separate tool
15. Diff — what differs between two states of a model or schema, reported and
    drawn (`PHASE-10.md`, 10c)
16. Matrix output — `view --format matrix|csv` with rows and columns of chosen
    kinds, and a viewpoint form for it (`PHASE-10.md`, 10d)

17. Qualified property keys — planned, not designed. A `properties:` (and `references:`)
    key may be `label:name`, resolved by the importer's own label like `type:` and
    `links:` already are. Today a bare key takes the namespace of the element's *type*,
    so a property declared in one schema cannot be given a value on an element whose type
    is a profile's stereotype in another namespace (found layering profiles over a shared
    core, `docs/profiles.md`: a stereotype's inherited `name` resolved to the profile's
    namespace and the core's required `name` went unfound). Workaround meanwhile: give the
    profile the core's namespace
18. Several types per element — built (0.14.3): `type: [A, B]`, one `rdf:type` each; an abstract type may sit beside a concrete one; `view` draws `«A, B»`.
    (Original note, kept for the reasoning:) `type:` may be a list. The checker
    already applies every type's shape to a node with several types (checked with a Turtle
    model); what is missing is the YAML spelling, the rule for abstract classes (an abstract
    mixin cannot be an element's type today), and how `view` draws more than one type. May
    unlock stacking independent profiles' stereotypes on one element without declaring a
    combining class for each combination

19. A default `package` for a schema file — done (`PHASE-12.md`, 0.12.0)

20. The incremental workspace — planned (`PHASE-13.md`; design record `Incremental.md`, notebook layer `Notebook.md`,
    outline of a web workbench `Workbench.md`): a change is a file; library order is the history; one resolved graph per id
    (merge = triple union, later wins on a same-named single-valued slot; retract as today); a long-lived workspace with an
    idempotent `load`, early cutoff and a replay guarantee; removes `GraphView`, the per-query copy and the per-command
    `--library`/`--schema` flags. Reverses item 7 in one precise way. Step 0 (canonical dump and replay harness) under way

Next: real resources — the full ArchiMate-like and FHIR
schemas, the profiles that map them, and example hospital models — in a
separate repository (see `PHASE-9.md`, "Related decisions").
