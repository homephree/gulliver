# The REPL and MCP server

There is **one command set**. The CLI (`gulliver <command> …`), the REPL prompt
and the MCP server are three front ends for it: a command and its flags are
spelled the same in all three, defined once in `command::COMMANDS`, so they
cannot drift apart. `gulliver --help` lists the commands and `gulliver <command>
--help` (or `help <command>` at the prompt) shows a command's flags, short
forms included.

Nothing here builds or edits anything: **a change set is just a model file**
(its own `imports:` and `retract:` do all the composing — see `gulliver doc
yaml-model`), so you author the YAML directly, by hand or with an agent, and
point these at it.

| command | what it does | over MCP |
|---|---|---|
| `check <target>…` | load and check a schema or model | `check` |
| `schema <target>…` / `model <target>…` | the same, saying which kind (CLI spelling) | — |
| `describe <path>` | show a file's own declared content, unchecked | `describe` |
| `view <target> [flags]` | draw a model or a schema — see `gulliver doc view` | `view` |
| `query <target> --sparql …` | run a SPARQL SELECT or ASK over a model or schema — see `gulliver doc query` | `query` |
| `test <target> --tests …` | run test files (queries with expected answers, checks with expected verdicts) against a model or schema — see `gulliver doc test` | `test` |
| `convert schema\|model <path> [--to ttl\|yaml\|json]` | print the compiled Turtle, or rewrite the document as YAML or JSON | `convert` |
| `list [--ids]` | the library path's entries and every id found (`--ids`: just `kind id` lines) | `list` |
| `doc [topic]` | built-in documentation | `doc` |

A **target** is a file, a glob, or an id: `@id`, or the bare word `id` when no file has that name (see `gulliver doc library`). An id may hold wildcards — `@acme-*`, `model:@case-?` — and then names every id on the library path it matches (`*` any run of characters, `?` one); a command that takes one target says how many matched.
`check` works out whether it is a schema or a model: the filename says it
(`*.schema.*` is a schema, `*.model.*` a model — Turtle too); a file with
neither infix is a schema if its YAML/JSON parses as one, else a model. An id
that is both needs `schema:@id` / `model:@id`. `--library <entry>`
(repeatable) says where ids are found, and `--schema <id>` (repeatable) names
schemas for a hand-authored Turtle model.

Every call is independent — there is no session and nothing carries over
between commands.

## `gulliver repl`

An interactive prompt (or, with piped input, a script runner).

```
$ gulliver repl
gulliver> check hospital.yaml
gulliver> view hospital.yaml --format mermaid --no-type
gulliver> help view
gulliver> quit
```

At a terminal you get history (up arrow) and Tab completion: command names,
file paths, **ids** (`view @ho<TAB>` completes from the library path — `schema:@`,
`model:@` and `viewpoint:@` narrow it, and `--viewpoint`/`--schema` complete bare ids of
their kind; only the library's index is read, never the files' contents beyond their
headers, and `--library` entries typed on the line are honoured), each command's flags (`view hospital.yaml --f<TAB>`), and
`--format`'s choices. `help <command>` lists a command's flags with a line on
each.

Quote a value containing spaces — a SPARQL query, say — with `'…'` or `"…"`; the other
kind of quote inside it is taken literally.

`--live` / `--serve` work here too and keep running until you press Ctrl-C,
which stops the live view and returns you to the prompt.

## A standing workspace

The REPL and the MCP server keep **one workspace for the session**: the library from `gulliver.yaml` (or
`GULLIVER_LIBRARY`), read once and rebuilt only when a file on disc changes, so a command always sees what a
replay of the files would give. A command that names no `--library` uses it. A file or glob a command names
joins the library (after the entries already there).

`load <entry>...` adds files, a directory or a glob to the end of the library, checks what they declare, and
reports what changed (`added`, `modified`, `removed`, the ids touched). It is atomic: if the files introduce a new diagnostic nothing is
added. A diagnostic the ids already had is not new, so a fix can be loaded while something else is still wrong; those that remain are
listed as `still_failing`. Loading the same entry again changes nothing. Where two files declare a slot with exactly the same name,
the later file wins; everything else is the union. `retractions` lists the `retract:`, `unset:`, `unlink:` and `restore:` entries in force (a schema's
`retract:` and `unset:` too) and which file declared each. Write a change as a file, `load` it, and every later command sees it — replaying the files in
order always gives the same state.

There is no `--library` in a session: a command that names one is refused (and the MCP tools do not offer it).
Use `load`. The command line keeps nothing, so it still takes `--library`, and `gulliver load` there only checks
the entries against the project's library.

## `gulliver mcp`

An [MCP](https://modelcontextprotocol.io) server over stdio, exposing the
same commands as tools (`check`, `describe`, `view`, `query`, `test`, `convert`,
`list`, `load`, `retractions`, `fetch`, `doc`). It is part of every build. `check`'s `path` may be a
string or a list; the CLI-only spellings `schema`/`model` and flags that write
files or run until interrupted (`save_to`, `live`, `serve`) are not offered. Register it with a client
by telling it how to start the process, e.g. for Claude Desktop:

```json
{ "mcpServers": { "gulliver": { "command": "/path/to/gulliver", "args": ["mcp"] } } }
```

A command that fails — a model that doesn't check, a bad file — comes back as
a tool error carrying the diagnostics; a call that can't be understood at all
(an unknown tool, malformed arguments) is a protocol error. There is no
authentication: stdio MCP is a child process of its client.

Over MCP, `view` returns the rendering as text and writes nothing — `live`,
`serve` and `save_to` are refused, and not listed in the tool's schema.
