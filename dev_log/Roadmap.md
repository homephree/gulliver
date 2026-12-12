# Roadmap

Status as of 0.17.2 (2026-12-12). `CLAUDE.md` carries the same list in brief.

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

20. The incremental workspace — built (0.13.0; `PHASE-13.md`; design record `Incremental.md`, notebook layer `Notebook.md`,
    outline of a web workbench `Workbench.md`): a change is a file; library order is the history; one resolved graph per id
    (merge = triple union, later wins on a same-named single-valued slot; retract as today); a long-lived workspace with an
    idempotent `load`, early cutoff and a replay guarantee; removes `GraphView`, the per-query copy and the per-command
    `--library`/`--schema` flags. Reverses item 7 in one precise way. The incremental rebuild stays deferred until measured

21. Link modelling — 0.14.x (November 2026). Built: relationship properties (0.14.0: a relationship type declares `properties:`, a
    relationship carries `properties:`/`references:`, the type's shape checks them); relationship properties drawn on the view edge
    under `-p` (0.14.1); a relationship type written as a property (`references: {memberOf: [t1]}`) is a link — drawn by `view`, its
    ends checked, an undeclared key a warning (0.14.2); `type`/`properties`/`references` accept one value or a list, and several types
    per element (0.14.3, item 18); `@` ids take wildcards (0.14.4). The decisions behind them: a class property with a class range is
    sugar for a named relationship type; storage stays direct triples for references and relationship types and a node for a
    relationship that needs an identity or properties (`RDF wrapping design.md`). Still open, none urgent:
    - **Shortcut triple.** Every explicit relationship also emits `source type target`, so the direct form is always queryable and
      a query written for one shape stops missing the other. The node stays the source of truth.
    - **Schema `references:`.** Whether a schema should split `properties:` into `properties:` and `references:` to match a model.
      Recommended against (one list, the range says which); the user floated it, undecided.
    - **Undeclared keys as errors.** A warning today; a `--strict`-style switch to make it fail.
    - **Validation on `view`/`query`/`describe`.** They read a model without checking it. Either a warning line when the target fails
      `check`, or an opt-in `--check`.
    - **`view --serve` detail pages.** Click a node or edge for a page of its type, properties, neighbours and (for a relationship)
      its ends. Render the pages with the diagram into the shared state so the server never touches the store; a delegated click
      handler on the SVG (Mermaid's own `click` is off at its default security level); a `/node?id=` route. About 250 lines.
      Linking to the IRI itself waits for a resolver.
    - **`-p` and references.** References are drawn as edges, so `-p` does not list them; one flag could list them too.
    - **`build_view_graph` without intermediate collections.** Iterate and borrow `&str` instead of building maps and `String`s;
      the lookups by id stay (the store is not an index by id for this purpose).
    - **Order-sensitive `%view` flags.** Reported, not reproduced; needs an example that fails.
    - **Bare numbers.** A single unquoted `1.10` reads as `1.1`; only lists and quoted values keep the written form.
    - **`view` of a wildcard.** `@acme-*` names several ids; `view` and `query` take one and say how many matched. Drawing the union
      is the natural reading for `view`.

22. Retraction in order — built (`Retraction.md`): a part's retraction follows the library order, so retract-and-declare replaces
    (0.14.8); `unset:` and `unlink:` take a property's values or one link, and `restore:` puts back (0.14.10); one resolved graph per
    schema id, and `retract:`/`unset:` in schemas (0.15.2). Every change to a model, and every narrowing of a schema, is a later part.

Asked for from Gulliver Bench (its `DESIGN.md` §15, 2026-12-10) and carried here on 2026-12-11. None is started.

23. A library entry that names a repository — built, first released in 0.16.3 (`Sources.md`; `fetch --prune` and source paths in other arguments left out): the project file names a source (a GitHub address and a
    version: a tag, a branch or a commit) and library entries refer to it (`phase:schemas/core/*.schema.yaml`). One explicit
    command, `gulliver fetch`, brings it into a local read-only copy; every other command reads only that copy, and a lock file
    records the commit each version resolved to. So PHASe at a stated version needs no hand-made checkout beside the project. The
    bench marks it "not to be done yet".
24. Replacing a class's description — not designed. A later part's `description:` of a class should take the place of an earlier
    one, and a part should be able to take one away. Today every part's description is kept (each is an `rdfs:comment`, and the
    merge is a union), so a class described twice has two, and a reader shows whichever it meets last. The fix is likely to treat a
    description as a single-valued slot of the class, so that the existing rule applies (the later part wins, `--explain` reports
    it), with `unset:` to take one away; the same question arises for a property's and a relationship type's description.
25. A check that says where — not designed. A diagnostic should name the thing it is about as data (the element, class or shape,
    and the file), not only in its words; today the bench reads the id back out of the message. `Diagnostic` already has an unused
    `path` field kept for this. To decide: what the field holds (an IRI, an id as written, both), whether one diagnostic may name
    several things, and that the message text stays as it is so nothing that reads it breaks.
26. Queries and filters in viewpoints — in progress (`ViewpointSelection.md`; `select:` and `query --viewpoint` built in 0.17.1,
    `where:` in 0.17.2, `around:` not yet): a viewpoint gains `where:` (tests on an element's
    properties and on the relationships it has or lacks) and `select:` (a SPARQL SELECT, with the viewpoint's own prefixes), so
    a selection kept in a file reaches as far as `view`'s flags do and works on every model of its schemas. `query --viewpoint`
    gives the query's rows. Gulliver Bench built this for itself as `*.view.yaml` (its Q1 and Q2), which only the bench reads;
    this lets its **Keep** write a viewpoint instead, for any selection that names no element.

Next: real resources — the full ArchiMate-like and FHIR
schemas, the profiles that map them, and example hospital models — in a
separate repository (see `PHASE-9.md`, "Related decisions").
