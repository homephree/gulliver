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

## Try it

```
cargo build --release          # add --features mcp for the MCP server

gulliver schema tests/fixtures/archlang-lite.schema.yaml    # load and check a schema
gulliver model  tests/fixtures/hospital-baseline.model.yaml        # check a model against its schemas
gulliver view   tests/fixtures/hospital-baseline.model.yaml --serve   # draw it, live, in your browser
```

| command | |
|---|---|
| `gulliver schema <path>` | load and check a schema |
| `gulliver model <path>` | load and check a model (and everything it imports) |
| `gulliver view <path>` | draw a model as YAML, Graphviz, Mermaid or HTML; `--live`/`--serve` keep it current while you edit |
| `gulliver library list` | the library path's entries and every id found, with the files behind each |
| `gulliver convert schema\|model <path>` | print the compiled Turtle |
| `gulliver repl` | an interactive prompt for `check`, `describe` and `view` |
| `gulliver mcp` | the same three as an MCP server (`--features mcp`) |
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

Before finishing any change: `cargo fmt`, `cargo clippy`, `cargo test`, and
the same with `--features mcp`.
