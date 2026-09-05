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
arbitrarily mapped schemas. See the design docs for the full vision:

- `Design concept.md` — vision, conceptual model, entities, stakeholders
- `Coding hints and stages.md` — implementation approach, types, CLI shape
- `Example of design.md` — a concrete ArchiMate/FHIR vertical slice
- `Roadmap.md` — ordered delivery phases
- `PHASE-1.md` — the current phase's concrete build instructions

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

Gulliver wraps an RDF toolset rather than defining a native metamodel format
— see "RDF wrapping design.md". `oxigraph` has no built-in SHACL; Phase 2's
checks are hand-written against the store (`quads_for_pattern`, no live
SPARQL text yet). A SHACL crate (`rudof`'s `shacl_validation`) or SPARQL, and
later `arrow` for simulation, are added when the phase that needs them
arrives — each still earns its place, per the minimal-dependency rule.

Use Rust's **standard test framework** (`#[test]`, `cargo test`). No graph
library, async runtime, external schema validator, or codegen at this stage.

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
  main.rs      # thin CLI adapter: parse args, dispatch, print, set exit code
  lib.rs       # library root; re-exports the modules below
  loader.rs    # load_document<T>(path) -> Result<T, LoadError>; picks decoder by extension
  schema.rs    # SchemaDocument and schema types
  model.rs     # ModelDocument and model types
  diagnostic.rs# DiagnosticDocument, diagnostics/result objects
```

Keep `main.rs` thin so the library stays unit-testable. Prefer small modules
over one large file.

## Document / output types

Three top-level document types anchor the data model:

- `SchemaDocument`  — a loaded metamodel (schema-of-schemas is fixed in Rust)
- `ModelDocument`   — a loaded model that maps to one or more schemas
- `DiagnosticDocument` — structured check/test results

Command output is **YAML by default** (subject to flags).

## Target CLI shape

The commands the CLI grows toward (not all implemented yet — see the roadmap):

```
gulliver schema archimate.yaml
gulliver model health-care.yaml   --schema archimate.yaml --schema fhir.yaml
gulliver model check health-care.yaml --schema archimate.yaml --schema fhir.yaml
gulliver model test test-fixture.yaml --model health-care.yaml
```

**Open question, found while implementing Phase 2:** the second line above
(bare `model <path> --schema ...`, no `check`/`test` action) isn't
implemented — today `--schema` only exists on `model check`
(`ModelAction::Check` in `main.rs`). Decide in Phase 3 whether bare
`model <path> --schema ...` is real syntax of its own (e.g. "load and
summarize a model against these schemas without running checks") or whether
that example line was shorthand for `model check`, and update this doc once
decided.

## Conventions

- Errors: use `thiserror` for library error enums; return `Result`, don't panic
  on bad input. `main` maps errors to a non-zero exit code and a diagnostic.
- Deserialization: derive `serde::Deserialize` on document types; keep them
  close to the on-disk YAML/JSON shape shown in `Example of design.md`.
- Before finishing any change, run: `cargo fmt`, `cargo clippy`, `cargo test`.
- Commit style: short imperative subject (e.g. `Phase 1: hello world CLI`).

## Git

Remote is `git@github.com:homephree/gulliver.git` (SSH). This repo's git
identity is set locally to `homephree <github@homephree.org>`.

## Delivery roadmap (from `Roadmap.md`)

1. **Hello world CLI**  ← current phase (see `PHASE-1.md`)
2. Read a simple schema
3. Read a model file mapping to a schema (with import relation)
4. Test model against schema
5. Compose schemas with `add`
6. Change set definition
7. Interactive mode
8. Views — text, then `.dot`/graphviz
9. Fitness tests
10. `merge` command
11. `remove` command
12. Begin the simulation phase

Build the schema-driven model compiler and checker first. Leave scenarios and
simulation until the semantic core is trustworthy.
