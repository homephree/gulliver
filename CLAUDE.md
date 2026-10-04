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
- `dev_log/PHASE-9.md` — library path and id-based imports (designed, not built)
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
- **Namespaces are authored minimally, resolved mechanically, never as a
  free-form map on either side.** A schema declares exactly one namespace —
  `namespace: <IRI>` + `prefix: <label>` (`SchemaSource`) — since it has no
  instances of its own and so never needed more than one; an optional
  `references: {label: IRI}` names any *other* schema's vocabulary it
  quotes in a qualified `extends:`/`source:`/`target:`/`range:` (a profile,
  mostly — see `docs/profiles.md`). A model declares no prefix map at all
  any more: each `schemas:` entry (`ModelSource`) is `"<default|label>:
  <path>"` — a schema *file*, resolved relative to the model's own
  directory, paired with a label **this model chooses**, not one borrowed
  from the schema's own `prefix:` header; exactly one entry must say the
  keyword `default`. `workspace.rs`'s `derive_prefixes_from_schemas` reads each
  named schema's `namespace` header (and, only for the `default` entry,
  its `prefix`, purely so compiled Turtle stays readable) to derive the
  model's prefixes. Because the label is self-declared per model, two
  independently-authored schemas that happen to share a `prefix:` header
  can still be composed by one model — the old "first schema listed is
  the default, and every model is stuck with each schema's own label"
  design left no escape from that collision. A model additionally keeps a
  separate `namespace:` for its own element/relationship identity (see
  `model_source.rs`'s doc comment for why that's not folded into
  `schemas:` too). Whichever side, a bare name resolves under the
  default; `prefix:Name` resolves under that prefix instead; resolution
  is pure string concatenation, never a search — a model's `type:`
  references are no longer matched by name against loaded `Schema`s at
  all, which is also why compiling a model needs no `--schema` **flag**
  (it does read, never validate, whatever `schemas:` names — a real,
  deliberate narrowing of what "no dependency on a schema" used to mean,
  see `dev_log/PHASE-5.md`). This is also what lets `gulliver convert` emit
  clean, `@prefix`-qualified Turtle using the author's own chosen labels,
  rather than full bracketed IRIs everywhere.
- **Checks read a `GraphView`, never a named graph.** `checks::check_schema`
  /`check_model` take views — *sets* of the store's named graphs queried as
  one RDF graph — mirroring SHACL's own `validate(data, shapes)` contract.
  Named graphs remain the *store's* organising structure (provenance; set
  union/difference for model arithmetic), but the checker never learns how
  many schemas contributed or which graph holds what: `ArchitectureStore`
  assembles the views. This is what makes cross-schema references work at
  all — a shape in one schema resolving a class in another is just both
  graphs being in one view.
- **`imports` is scope; `prefixes` is syntax — for schemas.** A schema's
  `imports:` lists other schema *ids* whose vocabulary its own declarations
  may reference (transitively — the closure). `check_schema` therefore
  takes *two* views: `own` (what it reports, whose shapes it runs) and
  `vocab` (own plus the closure, what references resolve against). Without
  that split, importing a schema would make its classes look like the
  importer's own. Imports resolve by id against schemas loaded alongside —
  never fetched. A schema that imports others purely to declare rules about
  their vocabulary is a *profile*; see `docs/profiles.md`.
- **A model's `schemas:` and `imports:` both name files, not ids.**
  `schemas:` (which replaced a model's own hand-authored `prefixes`/
  `default`) lists schema *files*, resolved relative to the model's own
  directory: `workspace.rs`'s `derive_prefixes_from_schemas` reads each one's
  `namespace` header to derive this model's own self-labeled prefixes (see
  above), and those same files are folded into the schema set `model
  check` validates against — so `--schema` is no longer mandatory, only
  additive. This does **not** walk a named schema's own `imports:` for
  you: a model must name every schema whose prefix it actually writes a
  `type:` under, directly (see "yaml-model.md"'s "What `schemas:` does,
  precisely"). `imports:` (Phase 5, `dev_log/PHASE-5.md`) is a separate field
  doing a separate job — it composes *data* from other *models* — but
  resolves the same way: file paths, not ids, discovered by
  `Workspace::load_model_tree` breadth-first (a change set's own
  `imports:` gets ingested, and *its* `imports:` in turn, and so on) so
  `--model` is additive here too, never mandatory. A schema need and a
  model need are different fields entirely, so an `imports:` entry naming
  a nonexistent file is an ordinary "failed to read", not a "wasn't
  supplied" hedge.

  Unlike `schemas:`, an `imports:` entry's label is optional — a bare path
  stays legal, addressable only via the shared-namespace bare-id
  convention `source:`/`target:`/`retract:` always had, but only if that
  import's own namespace actually *is* the model's own: `derive_import_
  labels` reads and rejects an unlabeled entry whose namespace differs
  (a bare id is always resolved by concatenating this model's own
  namespace, never a search, so a mismatch would silently produce a
  wrong IRI — caught eagerly here instead, the same "resolved
  mechanically, checked eagerly" treatment `schemas:`'s own `default`
  requirement already gets). A labeled entry (`"<label>:<path>"`)
  additionally becomes addressable as `label:id` from those same fields,
  reaching directly into that import's own namespace without requiring
  this model to share it — see `model::change_set` and "yaml-model.md"'s
  `imports:` section for the worked example.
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
| `rmcp`, `tokio` | MCP server (`mcp.rs`) — `optional = true`, only pulled in by the `mcp` Cargo feature; see below |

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
`model_compile.rs` actually emit — not general SHACL. Revisit only if the
Rust SHACL ecosystem matures. `arrow` for simulation is still added only
when that phase arrives.

Use Rust's **standard test framework** (`#[test]`, `cargo test`). No graph
library, external schema validator, or codegen at this stage.

**Two deliberate exceptions to "minimal dependency set":** the MCP server
(`mcp.rs`, Roadmap item 7) needs `rmcp` (the official Rust MCP SDK) and,
transitively, `tokio` — real, accepted dependency weight in exchange for
spec compliance we'd otherwise own by hand. Both are `optional = true` in
`Cargo.toml`, enabled only by the `mcp` feature (`cargo build --features
mcp`) — the default `cargo build`/`cargo test` (used for everything else in
this repo) stay exactly as fast and dependency-light as before; `mcp.rs`
and its `pub mod mcp;` line in `lib.rs` are `#[cfg(feature = "mcp")]`.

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
  command.rs              # Command + COMMANDS: check/describe/view described once, and executed
  repl.rs                 # text front end: line → Command (help/completion from COMMANDS); rustyline
  live.rs                 # view --live/--serve: file watching + the localhost SSE server (std only)
  mcp.rs                  # MCP front end: tool list/calls from COMMANDS, #[cfg(feature = "mcp")]
  model/
    mod.rs                 # ArchitectureStore, Schema, Model — oxigraph::* stops in model/
    files.rs               # FileCache: every schema/model file parsed once, by canonical path
    workspace.rs           # Workspace: load (compile + ingest once), resolve closures, check, cache, view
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
gulliver schema archimate.schema.yaml
gulliver schema interface-profile.schema.yaml --schema archimate.schema.yaml --schema fhir.schema.yaml
gulliver model health-care.yaml                 # loads + checks; schemas named in its own `schemas:`
gulliver model health-care.yaml --check         # same thing, explicit — --check is the default action
gulliver model health-care.yaml --test fixture.yaml   # fitness tests (stub) instead of/alongside --check
gulliver model my-model.ttl --schema a.schema.yaml    # --schema: the one thing a .ttl model still needs it for
gulliver convert schema archimate.schema.yaml   # prints compiled Turtle, no ingestion/checks
gulliver convert model health-care.yaml         # same idea, for a model
gulliver view health-care.yaml                  # draws it + its imports (Phase 8) — see `gulliver doc view`
gulliver view health-care.yaml --own --type ApplicationComponent --format mermaid --no-type
gulliver view m.yaml --serve                    # localhost page that refreshes itself whenever m.yaml, its imports or schemas change (opens your browser; Ctrl-C stops it)
gulliver view m.yaml --format html --save-to out.html   # a static page; add --live to rewrite it on every change
gulliver repl                                   # interactive prompt for check/describe/view — see `gulliver doc interactive`
gulliver mcp                                    # MCP stdio server (needs --features mcp)
gulliver doc [topic]                            # yaml-schema, ttl-schema, yaml-model, ttl-model, profiles, view, interactive
```

Neither `schema` nor `model` is subcommand-nested any more: each is
`gulliver <noun> <path>` plus flags (`--check` on both, `--test` only on
`model`) — `--check` is the default action either way, present on
`schema` mainly for symmetry with `model` since there's nothing else
`schema` can currently do. `convert` is the one thing that stays a
top-level command of its own, taking the noun as a subcommand
(`gulliver convert schema <path>` / `gulliver convert model <path>`):
its output (raw Turtle) is a different shape entirely, not a check
outcome, so it doesn't belong behind an output-format flag on `schema`/
`model` — and pulling it out entirely (rather than nesting it under each
noun) is what let `schema`/`model` become flat, flag-only commands with
no clap ambiguity between a bare path and a subcommand keyword.

**Resolved (Phase 3):** there is no bare `model <path> --schema ...`
command *for checking a schema against a model file list* — that's what
`model check` used to mean before the "tidy up" pass below collapsed it
into the bare `model <path>` shape; loading and checking a model happens
in one step either way, mirroring `gulliver schema`'s own load-and-check
shape. `model test` (Roadmap item 10, fitness tests) is still a stub,
folded into `--test <fixture>` on the same command.

**Since Phase 5:** a model names its own schema needs via `schemas:`, and
its own model-composition needs via `imports:` (see `docs/yaml-model.md`),
both resolved and discovered automatically with no flag at all for the
common case.

**Since the "tidy up" pass (post Phase 5/6):** `--model` is gone entirely
— a model's own `imports:` is now the *only* way to compose with another
model, no CLI escape hatch left (there never was a case it could do that
`imports:` couldn't). `--schema` survives, narrowly: a hand-authored
`.ttl`/`.turtle` model has no `schemas:` field of its own to declare
anything in, so it's the only mechanism such a model has; a YAML model
normally needs it for nothing. `--schema` still accepts a directory
(non-recursive, `.yaml`/`.yml`/`.ttl`/`.turtle`) in place of a single
file. `check`/`test` collapsed from subcommands into flags on the bare
`model <path>` command (see "Target CLI shape" above) — the underlying
library functions (`run_model_check_command`) shed the now-dead
`model_import_paths` parameter entirely, not just the CLI flag.
`schema check`/`schema convert` and `model convert` were also
restructured the same pass: `schema` dropped its own `check`/`convert`
subcommand nesting (mirroring `model`'s), and `convert` moved out to a
top-level command of its own, taking the noun as a subcommand
(`gulliver convert schema|model <path>`) — see "Target CLI shape" above.

**Since Phase 5/6:** a model may also declare `retract:` — bare (or
`label:id`-qualified, reaching a labeled `imports:` entry directly) ids
from its own resolved import closure, expanded at resolve time
(`model::change_set::resolve_retractions`) into a literal negative-image
graph excluded from every read of that model's view before `check_model`
runs. "A model is a change set with nothing retracted" — see
`dev_log/PHASE-5.md` and `docs/yaml-model.md`'s `retract:` section.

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
- **`model::workspace::Workspace`** — owns the one oxigraph store; loads
  each schema/model (compile + ingest) exactly once, resolves import
  closures, and caches check results (a schema's for good; a model's
  until more schemas are loaded, since they're all part of its shapes
  view). The `run_*_command` functions in `lib.rs` — called by `main.rs`'s
  CLI commands *and* by `command::Command::execute` — are thin wrappers
  over a fresh, one-shot `Workspace` each time.
- **`command::COMMANDS`** — `check`/`describe`/`view` described once each
  (MCP tool name, REPL words, usage, prose, argument types, each taking a
  `path`); `Command::execute` is the one dispatcher, with no receiver —
  there's no state to hold between calls. The REPL parses a line into a
  `Command`, the MCP server deserializes a tool call into one, and REPL
  `help`, tab completion (command names and paths only now — see
  `repl.rs`) and the MCP tool list are all generated from the same table.
  clap (`main.rs`) stays the model for the CLI's own one-shot commands.

## Conventions

- Errors: use `thiserror` for library error enums; return `Result`, don't panic
  on bad input. `main` maps errors to a non-zero exit code and a diagnostic.
- Deserialization: derive `serde::Deserialize` on document types; keep them
  close to the on-disk YAML/JSON shape shown in `dev_log/Example of design.md`.
- `unsafe` is confined to `live::interrupt` (a few lines of FFI to
  `signal(2)` so Ctrl-C can stop a live view without killing the REPL); keep
  it that way, and keep the dependency set as it is (the `--serve` HTTP
  server is `std::net`, not a crate).
- Before finishing any change, run: `cargo fmt`, `cargo clippy`, `cargo test` — and the same two with `--features mcp`.
- Commit style: short imperative subject (e.g. `Phase 1: hello world CLI`).

## Git

Remote is `git@github.com:homephree/gulliver.git` (SSH). This repo's git
identity is set locally to `homephree <github@homephree.org>`.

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
   mcp` are stateless `check`/`describe`/`view` readers, not a session
   that builds a change set (which is just a model file, authored
   directly — see the "Since Roadmap item 7" note above)
8. Views — done (`gulliver view`, Phase 8; see `dev_log/PHASE-8.md`)
9. Library and id-based imports — **designed, not built**; see
   `dev_log/PHASE-9.md`. Models and schemas will import an *id* under a local
   name (`[label:@id]`) instead of a path; a library path (with wildcards)
   selects the candidate files; an id is the union of its parts; scenarios are
   a different library path, not a different id. Until it lands, everything
   above describes the code as it is: imports are still path-spelled.
10. Fitness tests — a stub (`--test`)
11. `merge` — not designed; likely just a model that imports two others
12. `remove` — done, as `retract:`
13. Begin the simulation phase

**Next:** Phase 9, then real resources — the full ArchiMate-like and FHIR
schemas, the profiles mapping them, and example hospital models — in a separate
repository (licensing; see `dev_log/PHASE-9.md`).

Build the schema-driven model compiler and checker first. Leave scenarios and
simulation until the semantic core is trustworthy.
