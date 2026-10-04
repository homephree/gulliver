# The REPL and MCP server

`gulliver repl` and `gulliver mcp` are two front ends for the same three
read-only commands. Neither builds or edits anything: **a change set is just
a model file** (its own `imports:` and `retract:` do all the composing — see
`gulliver doc yaml-model`), so you author the YAML directly, by hand or with
an agent, and point these at it.

| command | what it does |
|---|---|
| `check <path>` | load and check a schema or model file |
| `describe <path>` | show a file's own declared content, unchecked |
| `view <path> [flags]` | draw a model — see `gulliver doc view` |

`check` and `describe` work out whether `<path>` is a schema or a model
themselves: the filename says it (`*.schema.*` is a schema, `*.model.*` a
model — Turtle too); a file with neither infix is a schema if its YAML/JSON
parses as one, else a model. `--library <entry>` (repeatable) says where the
ids it names are found (`gulliver doc library`), and `--schema <id>`
(repeatable) names schemas for a hand-authored Turtle model, as with
`gulliver model`.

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
file paths, each command's flags (`view hospital.yaml --f<TAB>`), and
`--format`'s choices. `help <command>` lists a command's flags with a line on
each.

`--live` / `--serve` work here too and keep running until you press Ctrl-C,
which stops the live view and returns you to the prompt.

## `gulliver mcp`

An [MCP](https://modelcontextprotocol.io) server over stdio, exposing the
same three commands as tools (`check`, `describe`, `view`). It needs the
`mcp` Cargo feature: `cargo build --features mcp`. Register it with a client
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
