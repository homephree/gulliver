# CLAUDE.md — Gulliver

Guidance for Claude Code working in this repository.

## What Gulliver is

Gulliver is a **command-line architecture compiler and runtime** for enterprise
architecture models. It is a largely *headless* processor: it loads schemas
(metamodels) and models expressed in YAML/JSON, checks models against schemas,
runs fitness tests, and (later) resolves scenarios and runs simulations. There
is **no GUI** — views are generated artefacts (text, graphviz), and interaction
happens through commands.

Think of it as a compiler/interpreter for architecture model files with
arbitrarily mapped schemas. See the design docs for the full vision. (Where
the docs live: `Design concept.md` and this file stay at the repo root;
`docs/` holds the user-facing topics `gulliver doc` prints; every other
design/history document is in `dev_log/` — see "Documentation layout" below.)

- `Design concept.md` — vision, conceptual model, entities, stakeholders
- `dev_log/Coding hints and stages.md` — implementation approach, types, CLI shape
- `dev_log/Example of design.md` — a concrete ArchiMate/FHIR vertical slice
- `dev_log/Roadmap.md` — ordered delivery phases
- `dev_log/PHASE-1.md` — retro log of the hello-world scaffold (done)
- `dev_log/PHASE-2.md` — the Option 1 vs. Option 2 decision record for schema
  representation (done; Option 2 — RDF/SHACL — was chosen)
- `dev_log/RDF wrapping design.md` — the resulting cross-phase architecture: named
  graphs, the schema/model-as-RDF mapping, the wrapper types, model
  arithmetic
- `dev_log/PHASE-5.md` — model composition: `imports:`, `retract:`, labels (done)
- `dev_log/PHASE-8.md` — views: scope, selection, formats, `--live`/`--serve`
  (done; its 8b was superseded by dropping the session)
- `dev_log/PHASE-9.md` — library path and id-based imports (done)
- `dev_log/Viewpoints.md` — viewpoints: saved view selections, found by id (done)
- `dev_log/PHASE-10.md` — analysis tools: rule sets, impact, diff, matrices
  (planned, not built)
- `dev_log/PHASE-11.md` — `gulliver test`: test files that name no target, run
  against any model or schema (done)
- `dev_log/PHASE-12.md` — a default `package` for a schema file (done)
- `dev_log/graph_wrapper_design.md`, `dev_log/RDF_and_ARROW.md` — earlier
  design notes on the graph wrapper and a possible Arrow/simulation path

**Read the design docs before making non-trivial changes.** They are
authoritative for intent; this file is authoritative for how we build.

## Core design principles (keep these true in code)

- **Immutability.** Schemas and models are immutable once constructed. Build
  them, then only read/traverse. Model/schema algebra (add, merge, remove)
  produces *new* values rather than mutating.
- **Additive change sets, not forks.** Scenarios are overlays composed from
  additive change sets. Do not model alternatives by cloning or branching the
  underlying model.
- **Models are authoritative; views are derived.** Never let presentation or
  layout carry architectural truth.
- **Format handling stays at the edge.** All YAML/JSON decoding goes through a
  single `load_document` boundary. The rest of the codebase works with Rust
  types only and never touches a parser directly.
- **One validation path, not two.** `turtle.rs`/`model_compile.rs` do the
  least work needed to produce valid RDF — not to judge whether a schema or
  model is *correct*. Type/endpoint resolution that can't succeed falls
  back to a value guaranteed not to match anything real, rather than
  rejecting compilation; `checks::check_schema`/`check_model` are the only
  place conformance is decided, so a compiled YAML document and a
  hand-authored Turtle one are validated identically. Duplicate-id and
  identifier-safety checks are the one exception — kept at compile time
  because RDF is a set and would silently destroy that information, not
  because they're "validation."
- **Models and schemas reach each other by id, never by path; an id is the
  union of its parts.** A `schemas:`/`imports:` entry is `"<label>:@<id>"`
  (or `"@<id>"`, quoted because YAML cannot start a value with `@`; the label then being the id), or the whole field a map `{label: id}`
  (`entry::deserialize_entries`; both forms give the same entry strings) — a *local name* for one
  remote id, like `import abc as xyz`. The **library path**
  (`model::library`: `--library` flags, else a `gulliver.yaml` project file,
  else `GULLIVER_LIBRARY`; the named file itself is always on it, its directory
  is not) selects
  candidate files; every selected file's header is *read* (the `Index`) to
  learn which id it declares, and only the ids a command needs are
  *ingested*. Many files may declare one id — they are *parts*, and the id
  is their union (`dev_log/PHASE-9.md`, `docs/library.md`). A file's kind is
  its filename (`*.schema.<ext>`, `*.model.<ext>`, and `*.viewpoint.<ext>`; works
  for Turtle). A *viewpoint* is a saved `view` selection (classes, packages,
  relationship types) found by id like the others but never ingested —
  `model::viewpoint`, `workspace/viewpoint.rs`, `docs/viewpoints.md`.
  Scenarios are a different library path, not a different id.
- **Labels are chosen by the importer, resolved mechanically, scope is
  explicit.** One label maps to exactly one id (checked eagerly, naming
  both files); two labels for one id is fine. Scope is *not* transitive —
  an import brings that id into scope, nothing reached only through it —
  while checks and views still include the whole closure. Own objects are
  bare. `default` is the one reserved label: the single `schemas:` entry
  that bare `type:` references resolve against. Resolution is pure string
  concatenation against the label's *namespace*, never a search: a
  `type:` is never matched by name against loaded `Schema`s. A schema
  declares `id`, optional `namespace`, and `imports:` — there is no
  `prefix:`, `references:` or `version:` (versions live in the id). The
  `namespace` is optional on both kinds: stated, parts must agree; omitted,
  derived as `https://humphries.tech/<kind>/<id>#` (the base is one
  constant, `workspace::DERIVED_NAMESPACE_BASE`) — absolute, ending in
  `#`, resolvable by design. `Workspace::scope` turns an id's merged
  header into the prefixes the compilers need (the `default` schema also
  gets its own id as a prefix so `gulliver convert` stays readable).
- **Checks read a `GraphView`, never a named graph.** `checks::check_schema`
  /`check_model` take views — *sets* of the store's named graphs queried as
  one RDF graph — mirroring SHACL's own `validate(data, shapes)` contract.
  Named graphs remain the *store's* organising structure (provenance; set
  union/difference for model arithmetic), but the checker never learns how
  many schemas contributed or which graph holds what: `ArchitectureStore`
  assembles the views. This is what makes cross-schema references work at
  all — a shape in one schema resolving a class in another is just both
  graphs being in one view.
- **A schema's `imports:` is scope; `check_schema` takes two views.** A
  schema's `imports:` names other schema ids whose vocabulary its own
  declarations may reference (transitively — the closure). `check_schema`
  therefore takes `own` (what it reports, whose shapes it runs) and `vocab`
  (own plus the closure, what references resolve against). Without that
  split, importing a schema would make its classes look like the importer's
  own. Imports resolve by id through the library — never fetched. A schema
  that imports others purely to declare rules about their vocabulary is a
  *profile*; see `docs/profiles.md`.
- **A model's `imports:` composes data; a retraction changes the id that
  declares it.** `imports:` names other *models* by id; their data joins
  this model's view. `retract:` (by id: bare = own, `label:x` = imported)
  takes a whole element away; `unset:` a property's values or one of them;
  `unlink:` one link; `restore:` puts back what an earlier part took from an
  import. All are applied **in library order** (`change_set::fold`,
  `dev_log/Retraction.md`): a part's statements act on what the imports and
  earlier parts assert, and what the same or a later part asserts stands, so
  retract-and-declare replaces. Scope: **they change the declaring id**. Every
  model id gets a materialised *resolved graph* (`Workspace::resolve`). A
  retraction does not reach back into the id it retracts from; it can reach
  across parts of the same id; one matching nothing is an error. **Schemas fold the same way**
  (`workspace/schema_fold.rs`): every schema id gets a resolved graph (its imports' first, then its
  parts in library order, slot overwrites applied) and an `own` graph; `retract:` takes a class or
  relationship type, `unset:` one property. A model's shapes are the resolved graphs of the schemas it
  names, a named schema that another named schema imports being seen through that one
  (`model_schema_roots`). Parts **merge** (union, a superset);
  a clash in a single-valued slot (same element, same property) is won by the later part in
  library order and reported by `--explain` (Phase 13); two values in one part are check violations.
- **Unknown fields are errors.** Schema, model and viewpoint entries reject a
  field they do not define (`deny_unknown_fields`), naming it. A silently
  dropped field once made every relationship written under `elements:` vanish
  while all checks passed; do not loosen this, and give any new struct the
  same attribute.
- **Cycles are allowed.** Many architecture relationships are legitimately
  cyclic. Every traversal carries a `visited: HashSet<..>` and stops on repeats.
  Only prohibit cycles in passes that genuinely require acyclicity (schema
  inheritance, composition) using three-state DFS, and report the actual cycle
  path in the diagnostic.

## Tech stack and dependencies

Rust (binary crate `gulliver`, with a thin `main` over a testable library).

Minimal dependency set — do **not** add more without reason:

| crate          | purpose                          |
|----------------|----------------------------------|
| `clap`         | CLI (use the `derive` feature)   |
| `serde`        | Rust types ↔ documents (`derive`)|
| `serde_json`   | JSON + generic property values   |
| `serde-saphyr` | YAML deserialization             |
| `thiserror`    | structured internal errors       |
| `oxigraph`     | RDF store + SPARQL (`default-features = false` — in-memory only, no rocksdb) |
| `rustyline`    | REPL (`repl.rs`) line editing — history, tab completion; see below |
| `rmcp`, `tokio` | MCP server (`mcp.rs`); see below |

Gulliver wraps an RDF toolset rather than defining a native metamodel format
— see "dev_log/RDF wrapping design.md". `oxigraph` has no built-in SHACL, and model
checking (Phases 3–4) deliberately does **not** pull in a SHACL engine:
`rudof`'s published crate was spiked and rejected — it's a `cdylib`/PyO3
Python binding, not a usable Rust library dependency, and doesn't even
compile against its own workspace siblings (`shacl_ast`/`shacl_validation`
at 0.1.149 vs. `rudof` itself stuck at 0.1.12); its underlying crates *do*
compile but bring ~300 transitive deps and their own separate RDF store,
requiring a serialize/re-parse round trip against our `oxigraph::Store`. So
`checks::check_schema`/`check_model` hand-evaluate, via `quads_for_pattern`
(no live SPARQL text), exactly the SHACL constructs `turtle.rs`/
`model_compile.rs` actually emit — not general SHACL. (`gulliver query` is the
one place live SPARQL text runs, over a merged copy of a target's resolved view; it
reads and reports, and never decides conformance.) Revisit only if the
Rust SHACL ecosystem matures. `arrow` for simulation is still added only
when that phase arrives.

Use Rust's **standard test framework** (`#[test]`, `cargo test`). No graph
library, external schema validator, or codegen at this stage.

**Two deliberate exceptions to "minimal dependency set":** the MCP server
(`mcp.rs`, Roadmap item 7) needs `rmcp` (the official Rust MCP SDK) and,
transitively, `tokio` — real, accepted dependency weight in exchange for
spec compliance we'd otherwise own by hand. They were once an opt-in `mcp`
Cargo feature; that split is gone — they are ordinary dependencies and
`gulliver mcp` is part of every build. `tokio` is confined to `mcp.rs`;
nothing else is async.

The REPL (`repl.rs`) needs `rustyline` for the same kind of reason: raw
terminal-mode line editing, history navigation, and completion rendering
is a well-known "don't reinvent this" problem, and `rustyline` is small,
mature, and used by exactly this kind of tool. Unlike `rmcp`/`tokio`,
though, it's a regular (non-optional) dependency — the REPL is core,
default-build functionality, not opt-in like MCP. `repl.rs` still picks
between two loops at runtime (`std::io::IsTerminal`): piped/scripted
input goes through a plain `BufRead::lines()` loop, byte-identical to
before `rustyline` was added, so every piped-script test and demo in this
repo keeps working unchanged; only an actual interactive terminal gets
`rustyline`'s history/completion.

### YAML parser note

`serde_yaml` and `serde_yml` are both unmaintained (and `serde_yml` has a
security advisory) — do not use them. We use `serde-saphyr`, which does typed
deserialization with no intermediate `Value` DOM. It is pre-1.0, so **pin the
exact version** in `Cargo.toml`. Because all decoding is behind `load_document`,
swapping the parser later is a one-file change. `noyalib` (with its
`compat-serde-yaml` feature) is the fallback if the pre-1.0 API churns.

## Project layout

```
src/
  main.rs               # thin CLI adapter: parse args, dispatch, print, set exit code
  lib.rs                # library root; the run_*_command functions main.rs calls, render_yaml
  loader.rs             # load_document<T>(path) -> Result<T, LoadError>; picks decoder by extension
  diagnostic.rs          # Diagnostic, DiagnosticDocument — every command's failure shape
  docs.rs                 # gulliver doc topics (Markdown embedded via include_str!, source in docs/)
  command.rs              # COMMANDS: every command described once (CLI, REPL and MCP all read it); parse_line; execute
  target.rs               # a command's argument: file, glob or @id → an opened Workspace + its ids
  testing.rs              # `test`: test files (queries + expected rows, checks + expected verdicts), run against a target; reports as yaml/text/junit
  repl.rs                 # text front end: line → Command (help/completion from COMMANDS); rustyline
  live.rs                 # view --live/--serve: file watching + the localhost SSE server (std only)
  mcp.rs                  # MCP front end: tool list/calls from COMMANDS
  model/
    mod.rs                 # ArchitectureStore, Schema, Model — oxigraph::* stops in model/
    files.rs               # FileCache (each file parsed once, by canonical path), Kind, kind-by-filename
    library.rs             # library path (entries, globs), Index of ids → parts, `list`
    sources.rs             # named sources (`sources:`), `gulliver fetch`, cache, gulliver.lock
    entry.rs               # parse `label:@id` / `@id` entries; read the list or the map form
    viewpoint.rs           # ViewpointSource: a saved `view` selection (*.viewpoint.yaml)
    workspace.rs           # Workspace: open library, load ids (graph per part), resolved views, check, view
    standing.rs            # Standing: a workspace that follows the files (refresh, atomic load); `install` makes the REPL/MCP one ambient; `Lease` lends it to a command
    workspace/query.rs     # `query`: SPARQL SELECT/ASK over an id's resolved view (prefixes from its labels)
    view.rs                # ViewGraph: query-selected diagram extraction (Phase 8, dev_log/PHASE-8.md)
    schema_source.rs        # SchemaSource: YAML-facing schema shape
    turtle.rs                # SchemaSource -> Turtle+SHACL, with pre-ingest checks
    model_source.rs          # ModelSource: YAML-facing model shape
    model_compile.rs          # ModelSource -> Turtle; best-effort type resolution, never rejects
    checks.rs                 # GraphView + RDF-level checks: check_schema, check_model (hand-rolled SHACL)
```

Keep `main.rs` thin so the library stays unit-testable. Prefer small modules
over one large file.

## Documentation layout

- **`README.md`** — the repo's front page.
- **`CLAUDE.md`** (this file) and **`Design concept.md`** — the only other
  Markdown at the root: how we build, and the vision.
- **`docs/`** — *product* documentation, one file per `gulliver doc <topic>`,
  compiled into the binary with `include_str!` (`src/docs.rs`'s `TOPICS`).
  Written for someone using Gulliver. Add a file and a `TOPICS` entry to
  add a topic; keep each topic true to what the binary does *now*.
- **`dev_log/`** — design records and history: the `PHASE-N.md` decision
  records, `Roadmap.md`, the RDF/graph design notes. Not shipped. Paths
  these docs cite are relative to the repo root unless they name a sibling.
  Write a `PHASE-N.md` *before* a non-trivial phase; update `CLAUDE.md` and
  `docs/` *when it lands*, not before.

## Document / output types

- `model::Schema` / `model::Model` — the domain handles for a loaded,
  checked schema/model (fields are plain data today; expected to grow into
  store-backed handles, per their doc comments in `model/mod.rs`).
- `SchemaSummary` / `ModelCheckSummary` (`lib.rs`) — the `Serialize` *views*
  each command actually prints, kept deliberately separate from
  `Schema`/`Model` themselves (CLAUDE.md: "models are authoritative, views
  are derived").
- `Diagnostic` / `DiagnosticDocument` — structured check/test results; every
  command's failure path is one of these.

Command output is **YAML by default** (subject to flags).

## Target CLI shape

```
gulliver schema archlang.schema.yaml
gulliver schema interface-profile.schema.yaml --library schemas   # where its imported ids are found
gulliver model health-care.model.yaml           # loads + checks; schemas named (by id) in its own `schemas:`
gulliver model health-care.model.yaml --library 'lib/**/*.model.yaml' --library lib/cyber-perimeter
gulliver model health-care.model.yaml --check   # same thing, explicit — --check is the default action
gulliver model my-model.model.ttl --schema archlang   # --schema <id>: the one thing a .ttl model still needs it for
gulliver list [--ids] [--library <entry>]...    # entries, and every id found with the files behind it
gulliver convert schema archlang.schema.yaml   # prints compiled Turtle, no ingestion/checks
gulliver convert model health-care.yaml         # same idea, for a model
gulliver schema @uaf-1-3                        # any command takes a file, a glob, or @id (found on the library path)
gulliver view @uaf-1-3 -t OperationalPerformer  # schemas can be viewed too (example schema); short flags: -o -t -f -d -l
gulliver view health-care.yaml                  # draws it + its imports (Phase 8) — see `gulliver doc view`
gulliver view health-care.yaml --own --type ApplicationComponent --format mermaid --no-type
gulliver view @m --viewpoints                   # the viewpoints that apply to a model (or a schema), with what each would draw
gulliver view @m --viewpoint ops-structure      # keep only what a saved viewpoint selects — see `gulliver doc viewpoints`
gulliver view @m --select 'SELECT ?e WHERE { ?e a default:Risk }'   # a SPARQL SELECT chooses what is drawn (--select-file, `-` = stdin)
gulliver view @m --format text --detail-property description   # list that property's values under each node
gulliver query @m --sparql 'SELECT ?e WHERE { ?e a default:Capability }'   # SPARQL over the resolved view; --file, --own, --edges, --format yaml|csv|table — see `gulliver doc query`
gulliver test @m --tests tests/x.test.yaml      # run test files against @m: queries with expected rows, checks with expected verdicts; the file names no target — `gulliver doc test`
gulliver view m.yaml --serve                    # localhost page that refreshes itself whenever m.yaml, its imports or schemas change (opens your browser; Ctrl-C stops it)
gulliver view m.yaml --format html --save-to out.html   # a static page; add --live to rewrite it on every change
gulliver repl                                   # interactive prompt: the same commands as the CLI — see `gulliver doc interactive`
gulliver mcp                                    # MCP stdio server
gulliver doc [topic]                            # yaml-schema, ttl-schema, yaml-model, ttl-model, library, viewpoints, query, test, profiles, view, interactive
```

Neither `schema` nor `model` is subcommand-nested any more: each is
`gulliver <noun> <path>` plus flags (`--check` on both) — `--check` is the default action either way, present on
`schema` mainly for symmetry with `model` since there's nothing else
`schema` can currently do. `convert` is the one thing that stays a
top-level command of its own, taking the noun as a subcommand
(`gulliver convert schema <path>` / `gulliver convert model <path>`):
its output (raw Turtle) is a different shape entirely, not a check
outcome, so it doesn't belong behind an output-format flag on `schema`/
`model` — and pulling it out entirely (rather than nesting it under each
noun) is what let `schema`/`model` become flat, flag-only commands with
no clap ambiguity between a bare path and a subcommand keyword.

`convert --to yaml|json` is the exception to "output is Turtle": it rewrites the same
schema/model/viewpoint document in the other syntax (comments are lost; a Turtle source has
no such form), so either syntax can be read *and* written.

**Typed values (this phase):** schema property ranges also include `date` (reduced precision
allowed), `datetime` and `decimal`; a model gives an element-valued property under
`references:` (a direct triple, drawn by `view` as an edge, nameable in a viewpoint's
`relationships:`); a class may be `abstract: true` (`gul:abstract`), and `check` rejects an
element typed with one. Values stay plain strings in RDF; a typed scalar is checked with
`sh:pattern` over `xsd:string`, so the compiled shapes are standard SHACL. Every condition has a
case in `tests/conformance/` (checked by `cargo test --test conformance` and, through a real SHACL
engine, by `tests/conformance/run_shacl.py`): a new kind of condition needs a case there.

**Resolved (Phase 3):** there is no bare `model <path> --schema ...`
command *for checking a schema against a model file list* — that's what
`model check` used to mean before the "tidy up" pass below collapsed it
into the bare `model <path>` shape; loading and checking a model happens
in one step either way, mirroring `gulliver schema`'s own load-and-check
shape. Fitness tests are the separate `gulliver test` command (below).

**Since Phase 9:** a model names the schemas and models it needs **by id**
(`schemas:`/`imports:`, `label:@id`), found on the library path — see the
principles above and `docs/library.md`. `--library <entry>` (repeatable: a
file, a directory, or a glob) replaces the old path-valued `--schema`;
`--schema <id>` survives narrowly for a hand-authored `.ttl`/`.turtle`
model, which has no `schemas:` field of its own to declare anything in. The
`run_*_command` functions take `library: &[String]` (and `run_model_check_
command` also `schema_ids`). `--model` is long gone: a model's own `imports:`
is the only way to compose with another model. `check`/`test` are flags on
the bare `model <path>` command; `convert` is a top-level command taking
the noun as a subcommand (`gulliver convert schema|model <path>`), since its
output (raw Turtle) is a different shape from a check outcome.

**Since Phase 5/6:** a model may also declare `retract:` — see the
principles above, `dev_log/PHASE-5.md`, `dev_log/PHASE-9.md` and
`docs/yaml-model.md`'s `retract:` section. "A model is a change set with
nothing retracted."

**Since Roadmap item 7 ("interactive mode"), simplified:** `gulliver
repl`/`gulliver mcp` are **stateless, one-shot readers** — `check <path>`,
`describe <path>`, `view <path>`, each a thin wrapper over the same
`run_*_command` functions `main.rs`'s one-shot CLI commands already call.
There is no session, no in-progress change set, and nothing in this
project writes a file on an agent's/user's behalf: **a change set is
already just a model file** — its own `imports:`/`retract:` (Phase 5/6)
do everything composition needs — authored directly, by hand or by an
agent that's good at writing structured text, not built up one REPL
command at a time. An earlier version of this layer (`session::Session`,
a mutable in-progress `ModelSource` built via `load`/`add`/`retract`/
`save` commands) was cut entirely once that assumption became clear in
practice: it was real weight (a `Workspace` wrapped in `Arc<Mutex<_>>`
for MCP, id/label/type tab-completion keyed off live session state, 11
of 18 commands) in service of a workflow nobody actually used.

- **`model::files::FileCache`** — each schema/model file parsed once,
  keyed by canonical path. Nothing else reads a model or schema file.
- **`model::library`** — resolves the library path and builds the `Index`
  (every selected file's header: its kind, id, and stated namespace).
- **`model::workspace::Workspace`** — opened over a library (`Workspace::
  open`); loads the ids a command needs (compile + ingest each *part* into
  a graph of its own, so every quad names its file), presents an id as a
  `GraphView` over its parts, resolves each model id's view (applying
  retractions), and runs the checks. The `run_*_command` functions in
  `lib.rs` — called by `main.rs`'s CLI commands *and* by
  `command::Command::execute` — are thin wrappers over a fresh, one-shot
  `Workspace` each time.
- **`target`** — what a command's argument names (`Target`: file, glob, or
  `@id`/`schema:@id`/`model:@id`) and `open`, which opens a `Workspace` over it
  and says which ids it resolved to.
- **`command::COMMANDS`** — see "One command set, three front ends" above;
  `Command::execute` is the one dispatcher, with no receiver — there's no state
  to hold between calls.

## Conventions

- Errors: use `thiserror` for library error enums; return `Result`, don't panic
  on bad input. `main` maps errors to a non-zero exit code and a diagnostic.
- Deserialization: derive `serde::Deserialize` on document types; keep them
  close to the on-disk YAML/JSON shape shown in `dev_log/Example of design.md`.
- `unsafe` is confined to `live::interrupt` (a few lines of FFI to
  `signal(2)` so Ctrl-C can stop a live view without killing the REPL); keep
  it that way, and keep the dependency set as it is (the `--serve` HTTP
  server is `std::net`, not a crate).
- Before finishing any change, run: `cargo fmt`, `cargo clippy`, `cargo test`.
- Commit style: short imperative subject (e.g. `Phase 1: hello world CLI`).

## Delivery roadmap (from `dev_log/Roadmap.md`)

1. Hello world CLI — done (`dev_log/PHASE-1.md`)
2. Read a simple schema — done (`dev_log/PHASE-2.md`, dev_log/RDF wrapping design.md)
3. Read a model file mapping to a schema (with import relation) — done
4. Test model against schema — done (hand-rolled shape evaluation,
   `checks::check_model`)
5. Compose models — done (`imports:` is the real mechanism, plus `retract:`;
   see `dev_log/PHASE-5.md`)
6. Change set definition — done ("a model is a change set with nothing
   retracted", `retract:`, self-declared `schemas:`/`imports:` labels)
7. Interactive mode — done, then simplified: `gulliver repl`/`gulliver
   mcp` are the same stateless commands as the CLI (one table), not a
   session that builds a change set (which is just a model file, authored
   directly — see "One command set, three front ends" above)
8. Views — done (`gulliver view`, Phase 8; see `dev_log/PHASE-8.md`)
9. Library and id-based imports — done (`dev_log/PHASE-9.md`): models and
   schemas import an *id* under a local name (`[label:@id]`); a library path
   (with wildcards) selects the candidate files; an id is the union of its
   parts; scenarios are a different library path, not a different id.
   `--explain` reports the library's resolution (ids, collisions,
   retractions); cross-part conflict diagnostics name the files.
10. Fitness tests — a stub (`--test`); planned as rule sets and a `test`
    command (`dev_log/PHASE-10.md`)
11. `merge` — not designed; likely just a model that imports two others
12. `remove` — done, as `retract:`
13. Begin the simulation phase
14. Impact analysis (`view --via/--direction`, `impact`) — planned, `PHASE-10.md`
15. Diff between two states of a model or schema — planned, `PHASE-10.md`
16. Matrix output (`view --format matrix|csv`) — planned, `PHASE-10.md`
17. Retraction in order — done (`dev_log/Retraction.md`): ordered `retract:`
    (0.14.8), `unset:`/`unlink:`/`restore:` (0.14.10), schema `retract:`/
    `unset:` on one resolved graph per schema id (0.15.2)
18. A library entry that names a repository — done, first released in 0.16.3
    (`dev_log/Sources.md`): `sources:` in the project file and `name:path`
    entries, repositories at a version, `gulliver fetch`, the commit-keyed
    cache and `gulliver.lock`, `name@version:path` in reports, and `"name:"`
    alone for the source's own library, all in `model/sources.rs`. `fetch` is the only
    code that uses the network (it runs `git`); nothing else may
19. Replacing a class's description; 20. a check that says where (the thing a
    diagnostic is about, as data) — asked for by Gulliver Bench, not designed
21. Queries and filters in viewpoints — done
    (`dev_log/ViewpointSelection.md`): `select:` (a SPARQL SELECT with the
    viewpoint's own prefixes) and `query --viewpoint` built in 0.17.1,
    `where:` (tests on properties and links, no SPARQL) in 0.17.2,
    `around:` (neighbours drawn as setting) in 0.17.3

**Next:** real resources — the full ArchiMate-like and FHIR
schemas, the profiles mapping them, and example hospital models — in a separate
repository (licensing; see `dev_log/PHASE-9.md`).

Build the schema-driven model compiler and checker first. Leave scenarios and
simulation until the semantic core is trustworthy.
