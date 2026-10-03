# Phase 8 — Views

**Roadmap item 8.** 8a is built. 8b below is **superseded** — see the note
at its own heading — by the decision to cut `session::Session` entirely
(REPL/MCP are stateless `check`/`describe`/`view <path>` readers; a
change set is just a model file, authored directly — see `CLAUDE.md`'s
"Since Roadmap item 7" note). Kept for the record of why 8b looked the
way it did.

Item 8 originally read "a. text, b. .dot/graphviz". Working through a
concrete use case (an ArchiMate hospital model, filtered to services/
components/nodes, stereotypes included) expanded that into three
sub-phases below. Only **8a** is being built now; 8b/8c are recorded so the
core data shape doesn't have to be redesigned when they arrive.

## The one thing that has to be decided now

Whatever selects what appears in a view — a type list, a focus id, a depth,
a label property — has to be **one serializable value**, not a bag of call
arguments, because the same selection needs to serve three roles over this
phase's lifetime:

1. **8a**: this one CLI/session call's flags.
2. **8b**: state a session command edits (`view add`, `view remove`)
   incrementally, the same way `Session`'s change set is built up.
3. **8b/later**: a saved *view template* — a named, reusable selection,
   the thing "view templates" meant a few turns back in that conversation.

So `model::view` is built around:

```rust
pub struct ViewSpec {
    pub scope: Scope,                     // see below
    pub types: Vec<String>,               // expanded via class_and_descendants
    pub focus: Vec<String>,               // bare id or label:id
    pub depth: Option<usize>,
    pub label_property: Option<String>,
}

pub enum Scope {
    ChangeSet,                            // session default
    Models(Vec<String>),                  // --model <label>, repeatable, additive to the change set
    All,                                  // --all
    Path(PathBuf, bool /* include closure */), // CLI one-shot form
}
```

`ViewSpec -> ViewGraph` (extraction) and `ViewGraph -> String` (render) never
need to know which of the three roles produced the spec. 8b is then "a
`ViewSpec` living in `Session`, mutated a field at a time" — no new
extraction logic, no new render logic.

## 8a — one-shot query + render (building now)

### Scope

Every loaded thing is already its own named graph (`LoadedModel.graph` per
file, the session's fixed change-set/retract pair) — scope is just which of
those existing graphs get unioned, nothing more abstract.

**As actually built** (simpler than the table below once `session::Session`
was cut — CLI, REPL and MCP all take the same `view <path>`, no separate
"session" scope at all):

| | `view <path>` (CLI, REPL, MCP alike) |
|---|---|
| default | `<path>` + its full resolved import closure |
| `--own` | `<path>`'s own graph alone |
| `--schema <path>` | carried over from `model`/`convert model` — only matters for a `.ttl` model with no `schemas:` of its own |

(The table immediately below is what was planned *before* the no-session
decision, kept for context on how the scope naming evolved — `--all`
became the default and was renamed away; `--model <label>` dropped
entirely, since there's no "loaded import" to label without a session.)

| | CLI (`gulliver view <path>`) | Session (repl/mcp) |
|---|---|---|
| default | `<path>`'s own graph | the change set's own graph |
| `--model <label>` (repeatable) | n/a | change set **+** that import's graph (additive, not exclusive — distinct from `describe_model`, which shows the import alone) |
| `--all` | `<path>` + its full import closure | change set + every loaded import |
| `--schema <path>` | carried over from `model`/`convert model` — only matters for a `.ttl` model with no `schemas:` of its own | deferred |

### Selection

- `--type <Name>` (repeatable) — kept if the element's type is `Name` **or
  a descendant of it** via `class_and_descendants` (checks.rs:374, made
  `pub(crate)`), so an ArchiMate stereotype (`EPRSystem extends
  ApplicationComponent`) is swept in by naming the base class. Filtering is
  **node-first**: an element that doesn't match disappears entirely,
  and a relationship survives only if *both* its endpoints survived —
  an induced subgraph, never a dangling stub into a filtered-out layer.
- `--focus <id>` (repeatable), `--depth <N>` — BFS out from focus id(s),
  cycle-safe visited-set (same pattern as `closure_order`). Omitted
  entirely = no traversal restriction.
- `--label-property <name>` — fetched only for nodes that survived
  filtering (bounded by result size, not model size). Every node's label
  is always `<name>\n«ShortType»` — the type annotation isn't gated on
  this flag, only which text stands in for `<name>` is (bare id if
  omitted).

### Extraction — cheap by construction

Two or three bounded-predicate scans (`rdf:type`, `gul:source`,
`gul:target`), each proportional to how many triples match that predicate
in the view — same access pattern `checks.rs` already relies on
(`subjects_of_type`, pattern queries per predicate). Property triples are
read only for the already-small, already-filtered node set (the
`--label-property` lookup), never for the whole scoped graph.

### Output

`--format text|dot|mermaid`, default `text` (through `render_yaml`, same as
every other read command — least surprising). `dot` and `mermaid` print raw
text, unwrapped, same convention `convert` already uses for raw Turtle.

Mermaid's input is its own small text DSL (`flowchart TD` + node/edge
lines), not DOT — renders directly in a browser or Markdown viewer
(mermaid.js), no Graphviz install needed. Neither is "the intermediate
form" — `ViewGraph` is; `dot`/`mermaid` are both thin leaf renderers off
it, so adding one doesn't touch the other.

### Command tree (as actually built)

```
CLI, REPL, and MCP all take the same shape — view <path> is a thin
wrapper over run_view_command either way, no session-specific variant:

        view <path> [--own] [--schema <import>...] [--type T]...
             [--focus id]... [--depth N] [--label-property name]
             [--format text|dot|mermaid]
        -> run_view_command -> one-shot Workspace -> ViewGraph -> rendered text
```

`check <path>`/`describe <path>` exist alongside it in REPL/MCP too (see
`command.rs`) — unlike an earlier design note here, `view` isn't special
for having a repl/mcp form; nothing in repl/mcp is session-specific any
more.

## 8b — an incremental, session-held view (superseded)

**This sub-phase assumed `session::Session` would keep existing — it
was cut instead (see this file's top note and `CLAUDE.md`), so 8b as
designed below doesn't apply.** Kept verbatim for the record: the
workflow it was for (build a change set *and* a view side by side,
`view add`/`view remove` one selector at a time, `view save <path>`
persisting the `ViewSpec` as a reusable view template) assumed authoring
a change set through REPL/MCP commands was the real workflow. It wasn't
— an agent (or a human) just writes the YAML model file directly, and
`check`/`view` read it. If an incremental, re-rendering view ever is
wanted again, it would need its own small piece of state (not
`Session`, which no longer exists) — out of scope to design here.

<details>
<summary>Original 8b design (superseded, kept for context)</summary>

The workflow this was for: build a change set *and* a view side by side,
`view add`/`view remove` one selector at a time the same way `add
element`/`delete` built the change set, re-rendering after each edit,
then `view save <path>` persisting the `ViewSpec` itself (not a rendered
image) as a reusable view template.

Shape (no new extraction/render logic — just where the `ViewSpec` lives
and how it's mutated):

- `Session` gains an `Option<ViewSpec>` (or a named map, for more than one
  view at a time — undecided, deferred to when this is actually built).
- New session commands, symmetric with the change-set ones:
  `view add --type X` / `view add --focus id` / `view remove --type X` /
  `view show` (render the accumulated spec) / `view save <path>` (write
  the `ViewSpec` as YAML) / `view clear`.
- `view show`'s output is exactly 8a's render path, called with the
  session's stored spec instead of one-shot flags.

**Browser side-by-side viewing**: stays entirely outside Gulliver's own
scope, consistent with "no GUI, headless" — `view show --format mermaid`
(or a `--format html` that wraps the same Mermaid text in a minimal static
page with a CDN `<script>` tag) writes text; the user opens or refreshes
that file in their own browser. No server, no live-reload obligation falls
on Gulliver — re-running `view show` after each edit and reloading the tab
is the whole loop, the same "generated artefact" model views already are
everywhere else.

</details>

## Live mode, `--serve` and HTML output (built after 8a)

`view <path> --live` re-renders whenever `path` *or any file it loaded*
(imports, schemas — `Workspace::loaded_paths`) changes (`src/live.rs`). It
polls modification times every 500ms (no filesystem-events dependency) and
re-reads after a 150ms settle. A bad edit doesn't stop it: the diagnostics
are reported and the last good output stays. It runs until Ctrl-C, which
ends the live view and *returns* — to the shell, or to the REPL prompt —
rather than killing the process. (Rust's std has no signal handling, so on
unix `live::interrupt` makes a few lines of FFI to `signal(2)` with a handler
that only stores to an atomic, instead of adding a crate; elsewhere Ctrl-C
keeps its default behaviour. Stopping also shuts the server down — accept
loop, port, open event streams — so the REPL can start another.)

Two outputs, deliberately different:

- **`--save-to <file>`** writes a *static* file, atomically (temp file +
  rename). `--format html` makes that file a plain page embedding the
  Mermaid text with mermaid.js from a CDN (the first load needs network).
  It never refreshes itself. Add `--live` to rewrite it on every change.
- **`--serve`** (implies `--live`, always HTML) is the self-updating one: a
  small HTTP server on `127.0.0.1` — standard library only, no new
  dependency — serves the page, and the page opens an `EventSource` to
  `/events` (Server-Sent Events). When a render finishes the server bumps a
  version and announces it; the page reloads only if its baked-in version
  differs. Until mermaid.js (from a CDN) has drawn the diagram the page
  shows "Drawing diagram…" rather than a blank page or raw Mermaid source,
  and reports a failure to draw instead of waiting forever. A failed render keeps the last good diagram and shows the error
  in a banner above it. `--port <n>` picks a port (default: any free one);
  the browser opens automatically unless `--no-open`, the way Jupyter does
  (it launches the platform's own opener: `open`/`xdg-open`/`start`). The
  server binds loopback only and rejects any request whose `Host` isn't
  `127.0.0.1`/`localhost`, so neither another machine nor a hostile web page
  (DNS rebinding) can read the rendering.

Earlier attempts, for the record: an unconditional `<meta refresh>`
reloaded and re-rendered every 2s whether or not anything had changed
(visibly cycling in Safari); a sidecar `<save-to>.version.js` polled by the
page fixed that but needed a second file. Both are gone — a `file://` page
can't `fetch` anything, so a live page needs a server, and `--serve` is it.

`--live`, `--serve`, `--save-to` are CLI/REPL only: over MCP, `view`
returns the text and writes nothing (rejected with an error, hidden from
the tool's schema). This replaces 8b's "re-run `view show` and reload the
tab" loop with something automatic.

## 8c — query-based selection (deferred)

`--type`/`--focus`/`--depth` is v1's *whole* selection surface, deliberately
minimal (CLAUDE.md already argues against a SPARQL engine — but that
argument is scoped to `checks.rs`'s *validation* path specifically, not to
views, which were never part of that path). When richer selection is
wanted: oxigraph already bundles SPARQL query execution (`Store::query`) —
unlike the rejected SHACL crate situation, this needs **no new
dependency** at all. The natural extension is `ViewSpec` gaining a
`query: Option<String>` (raw SPARQL, selecting subjects) that composes with
or replaces `types`/`focus` for choosing which nodes survive — extraction
and rendering downstream are unaffected either way.

## Docs updated alongside 8a landing (and the no-session cut)

- **Done — `Roadmap.md`** item 8 — points at this file.
- **Done — `CLAUDE.md`** — project layout (`model/view.rs`), target CLI
  shape (`gulliver view`), and the "Since Roadmap item 7" section rewritten
  for the no-`Session` architecture.
