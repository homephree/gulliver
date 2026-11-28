# gulliver

A command-line architecture compiler and runtime, for prototyping models of
metadata — specifically for nation-level public service architectures —
with a focus on layering, implementation drill-down, specification
compliance and scenario planning.

You describe an architecture as **schemas** (metamodels: what kinds of
element and relationship may exist) and **models** (the elements and
relationships themselves), in YAML or Turtle. Gulliver loads them, checks
each model against its schemas, and draws it. There is no GUI: the work is
done by commands, and diagrams are generated artefacts.

A *change set* is just a model file — one that `imports:` a baseline and
adds or `retract:`s things — so scenarios are layered on top of what they
change rather than copied from it. Models and schemas reach each other **by
id**, found on a *library path* (like a language's import search path), and
one id may be spread over many files — see `gulliver doc library`.

## Status

Early and changing: version 0.x, one maintainer, and commands or file formats
may change between releases. The test
suite runs on Linux, macOS and Windows. Licensed under
[Apache-2.0](LICENSE).

## Install

Download a binary for macOS (Apple silicon or Intel), Linux or Windows from
the [releases page](https://github.com/homephree/gulliver/releases), check it
against `SHA256SUMS`, unpack it and put `gulliver` on your `PATH`.

Or build from source with a [Rust toolchain](https://rustup.rs) (1.85 or
later): `cargo build --release` leaves the binary at
`target/release/gulliver`.

## Try it

From a clone of this repository:

```
gulliver schema tests/fixtures/archlang-lite.schema.yaml    # load and check a schema
gulliver model  tests/fixtures/hospital-baseline.model.yaml        # check a model against its schemas
gulliver view   tests/fixtures/hospital-baseline.model.yaml --serve   # draw it, live, in your browser
```

| command | |
|---|---|
| `gulliver schema <target>…` | load and check a schema — a file, a glob, or `@id` |
| `gulliver model <target>…` | load and check a model (and everything it imports) |
| `gulliver view <path>` | draw a model or schema as YAML, Graphviz, Mermaid or HTML; `--viewpoint` applies a saved selection (`gulliver doc viewpoints`); `--live`/`--serve` keep it current while you edit |
| `gulliver list` | the library path's entries and every id found, with the files behind each; `--ids` for just `kind id` |
| `gulliver convert schema\|model <path> [--to ttl\|yaml\|json]` | print the compiled Turtle, or rewrite a document as YAML or JSON |
| `gulliver repl` | an interactive prompt: the same commands, typed one at a time |
| `gulliver mcp` | the same commands as an MCP server |
| `gulliver query <target> --sparql …` | run a SPARQL SELECT or ASK over a model or schema, with its own labels as prefixes (`gulliver doc query`) |
| `gulliver test <target> --tests …` | run test files (queries with expected answers, checks with expected verdicts) against a model or schema; a test file names no target, so one file runs against any configuration (`gulliver doc test`) |
| `gulliver doc [topic]` | built-in documentation |

`gulliver doc` is the user manual: how to write a schema or a model in
[YAML](docs/yaml-schema.md) or Turtle, how ids, parts and the library path work ([docs/library.md](docs/library.md)),
how profiles/stereotypes work
([docs/profiles.md](docs/profiles.md)), how to draw a model
([docs/view.md](docs/view.md)), and the REPL/MCP
([docs/interactive.md](docs/interactive.md)).

## For contributors

- [`CLAUDE.md`](CLAUDE.md) — how the code is built and the principles it
  keeps; start here.
- [`Design concept.md`](Design%20concept.md) — the vision and conceptual model.
- [`dev_log/`](dev_log/) — design records and history (`PHASE-N.md`, the
  roadmap, the RDF design notes).

- [`CONTRIBUTING.md`](CONTRIBUTING.md) — how to send a change; report
  security problems as described in [`SECURITY.md`](SECURITY.md).

Before finishing any change: `cargo fmt`, `cargo clippy`, `cargo test`.
