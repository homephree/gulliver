# Gulliver in Jupyter: the plan

**A plan, written 2026-11-08.** Status (2026-11-21): the Python package exists as the separate `gulliver-nb` repository (see its changelog for what is built); the remote deployment section is untested and unbuilt. Written 2026-11-08, after Phase 13 (0.13.0).
It replaces the "Order of work" in `Notebook.md` (which stays as the record of the compile-once idea) and builds on `PHASE-13.md`.

## What is wanted

Architects, working in Jupyter, local or remote, explore models, develop the schema, and make views in several forms easily. An agent
works alongside them in parallel, especially on hard queries, and can see the model through Gulliver and see what the notebook did. The
model has a simple Python face. Gulliver runs as its own process, since instances get big. "Magic" makes it quick to use. A cell holds
**prompt, code and result**; the code is deterministic, so the result is.

## What Phase 13 gives us

State is **files**, replayed in order. That settles most of the hard questions below:

- Several clients (the notebook, an agent, a second notebook) can each talk to a Gulliver and agree, because they all read the same files
  and a standing workspace refreshes when they change. We do not need one shared in-memory session.
- "Make a development to the schema" is *write a schema file and `load` it*. No write API, no session, no pending edit. Undo is deleting the file.
- Rerunning a notebook from the top over the same files gives the same state. Replay is the test.

## Decision 1: Gulliver runs beside the kernel, not inside it

Recommended: **a separate Gulliver process, reached over a socket**. Reasons:

- A big workspace takes time to build; a kernel restart (which happens all the time) must not lose it.
- Remote Jupyter: the files and Gulliver live on the server, next to each other; the browser never sees either.
- The agent and the notebook can use the same instance, or each their own over the same files.
- The kernel stays a thin Python client: no Rust build in the Jupyter environment, no crash taking the kernel down.

Embedding (PyO3) stays a later option for latency; the Python API is written so that nothing depends on the transport.

**Now: a child process.** The kernel starts `gulliver mcp` (stdio), exactly as `gulliver_nb` does and as the Claude plugin does, and Claude
runs as a child too. This is the lightweight model and it is enough while every project rebuilds in under a second (the user's measurement,
2026-11-08): a kernel restart just rebuilds from the files. **`gulliver serve` is planned but not started**; the triggers for building it are
a library whose rebuild is no longer sub-second, a simulation that must outlive the kernel, or the remote deployment below wanting views over
a socket. The Python client takes either a child process or an address, so notebooks do not change when it arrives.

What `serve` will need from Gulliver: **`gulliver serve`**, the command table (`COMMANDS`) as JSON over HTTP, in the style of `live.rs`: loopback
only by default, a token, Host check, standard library only. It holds one `Standing` workspace, exactly as the REPL and `mcp` now do.
Two things to settle there: concurrent requests (today a second command while one runs says "in use"; a server should queue them), and
whether a workspace is per server or per library (per server, one server per project directory).

Transport by situation: local, the kernel starts `gulliver serve` on a loopback port (or reuses a running one); remote, Jupyter and
Gulliver run on the same host and the port is never exposed; a Gulliver on another machine is reached through an SSH tunnel with the token.

## Decision 2: the cell has three parts, and the code is the artifact

A cell is **prompt, code, result**.

```
 prompt   "which services have no owner? show as a table"          what the architect wrote  (the source)
 code     g.query("@acme", "SELECT ?s WHERE { ... } ORDER BY ?s")   what the agent compiled   (the artifact; Run All runs this)
 result   a table                                                  what it produced          (pinned by a hash)
```

Rules that make it deterministic:

1. **Run All executes code only.** The agent runs once, when the prompt is first run or deliberately recompiled. No LLM on a rerun.
2. **Code is restricted** to the `g` API, SPARQL strings and plain Python over results. A lint rejects shell, network and file access
   outside the project. Queries carry `ORDER BY`; ids come from names by a fixed rule.
3. **Staleness is visible**: the cell records a hash of the prompt, the agent, the skills version and the digest of the schemas it
   was compiled against. `%stale` lists cells whose inputs changed; `recompile` shows a **diff** against the old code, never silently.
4. **The result is pinned**: the cell records a hash of its result. A rerun that gives a different hash is flagged as *drift* (the files or schema changed, or the code was edited). This is what makes "deterministic outcomes" checkable, not just hoped for.

How it is stored: an ordinary `.ipynb`. The code is the cell source (so any Jupyter, nbconvert and git diff work); the prompt, agent, hashes
and result hash live in `cell.metadata.gulliver`. Two stages:

- **First (J3)**: the cell magic `%%ask` takes the prompt on first run, calls the agent, and replaces the cell with the compiled code, writing the prompt as a header comment and into the metadata. Results are the cell's normal output. No extension needed.
- **Later (J5)**: a small JupyterLab extension draws the three parts as three panes (prompt above, code folded, result below) and adds the Recompile button. The file format does not change.

## Decision 3: the Python face of the model

A thin object API over the server; knowledge stays in Rust. Sketch:

```python
g = gulliver.connect()                    # the project's server, started if needed
m = g.model("acme")                       # a handle: id, schemas, check state
m.elements(type="Service")                # a Table (rows of dicts; DataFrame if pandas is present)
m["svc-1"].links                          # one element: properties, links in and out, its schema class
m.query("SELECT ... ORDER BY ...")        # SPARQL -> Table; named parameters, always ordered
m.view("capability-map", format="svg")    # displays inline; format=svg|mermaid|html|dot|table
m.check();  m.test("acme.test.yaml")      # diagnostics render with file and line
g.schema("acme").classes                  # the schema as data: classes, properties, parents, where each came from
g.load("changes/0004-owner.schema.yaml")  # what changed, from `load`
g.change("schema", "owner", yaml_text)    # writes the next numbered file and loads it (already built: gulliver_nb)
```

Everything returns objects with rich display (`_repr_html_`, `_repr_svg_`), so a bare value at the end of a cell shows well. Views in several
forms is the `view` command's `--format`; the work here is displaying each (SVG inline, Mermaid via a renderer, HTML in an iframe) and a
`m.view(...).save("x.pdf")`.

## Decision 4: magic

Few, memorable, all thin:

| magic | does |
|---|---|
| `%gulliver connect [dir]` | start or attach to the project's server; show library, ids, generation |
| `%%ask [--agent name]` | the three-part cell above |
| `%%sparql [@model]` | a SPARQL cell, results as a table (no agent; completion from the schema) |
| `%view @model viewpoint [--format]` | draw it |
| `%load file...`, `%changes` | add files to the library; list the change files in order |
| `%stale`, `%recompile cell` | the determinism controls |
| `%agent name` | choose the agent for this notebook |

Completion for `@ids`, classes and properties comes from `describe` and the schema, as the REPL already does.

## Decision 5: the agent in parallel

The agent speaks **MCP** to Gulliver (already built, now over the standing workspace with `load`), so any MCP-capable agent works and the choice is
the architect's. For hard queries the agent does what a person does: `describe` the schema, run trial queries, look at rows, refine, and only then
write the final query into the cell as the artifact. Three things make it work:

1. **It sees the model through Gulliver**: the same server or one over the same files (the files are the truth, so both agree).
2. **It sees the notebook**: change files are in `changes/`; the notebook is an `.ipynb` it can read; a Jupyter MCP server gives it cell access when it needs it. The agent's instructions come from `skills.yaml` and a generated `describe --digest`.
3. **It learns the commands from the notebook**: `g.help()` and the command catalogue (`COMMANDS`, as JSON from `serve`) are the same text the REPL's `help` shows, so the notebook's magics, the API and the MCP tools are described once.

The agent's output is always code in a cell or a file in `changes/`: reviewable, diffable, replayable. It never holds hidden state.

## Projects and directories

| what | is | holds |
|---|---|---|
| `gulliver` (exists) | the Rust repository | the kernel; `mcp`, later `serve`; the plugin's `.mcp.json` |
| `gulliver-nb` (new repository) | **one Python package**, the only "plugin" | the client (child process or address), `Model`/`Table`/`Schema`, the IPython magics (`%load_ext gulliver_nb`), view display, the code lint, staleness and result pinning, anywidget pieces, `skills.yaml`, and a `gulliver-nb init` that writes a project directory. A JupyterLab extension, if ever built, ships from the same repository as an optional extra. Today's `workbench/gulliver_nb` moves here |
| a **project directory** (one per body of work; not a code project) | an ordinary directory, in the models repository or beside it | `gulliver.yaml`, `changes/`, the notebooks, a `skills.yaml` override, saved views. It is where Jupyter is started; `init` makes one |
| `gulliver-deploy` (later, private) | infrastructure as code | the JupyterHub, Cognito and systemd configuration below |

So: two code repositories (Gulliver and `gulliver-nb`), the working directories as templates, and an infrastructure repository only when the remote
deployment is built. `workbench` stays as the record of the spike (or is retired); nothing new goes in it.

## Remote deployment (JupyterHub on AWS)

For a small team looking at models that are not huge. Written 2026-11-08; the AWS parts are untested.

```
 browser ──► ALB (HTTPS, ACM certificate) ──► JupyterHub (one EC2 instance)
                                               ├─ login: GenericOAuthenticator → Cognito user pool → Entra
                                               ├─ one Jupyter server per user (own directory, own kernels)
                                               │     kernel: gulliver_nb → gulliver mcp (child)  [later: unix socket → gulliver serve]
                                               │     terminal: claude (child process)
                                               └─ /srv/models: a read-only checkout of the models repository
 EBS volume: user directories and their change files; nightly snapshots
```

- **JupyterHub, not a bare Jupyter server**: per-user servers and directories, an idle culler and OAuth login come with it. The Littlest JupyterHub (TLJH) on one instance is the simplest; Zero to JupyterHub on EKS is the step up if many users or autoscaling are ever needed, and is far more to run.
- **Login**: Entra is a federated identity provider on the Cognito user pool (already working); one Cognito app client (authorization-code flow, scopes `openid email profile`); `GenericOAuthenticator` pointed at the pool's authorize, token and userInfo endpoints, `username_claim: email`.
- **Whitelist in two places**: Entra's enterprise application set to *assignment required* with only the wanted people or group assigned (so others get no token), and the Hub's `allowed_users` (an email list; simplest) or `allowed_groups` from a Cognito group claim (verify that `cognito:groups` reaches the Hub, since it is in the ID token and may not be in the userInfo response). `admin_users` short.
- **Hardening**: HTTPS only, Hub in a private subnet behind the ALB, no public SSH (SSM Session Manager), a WAF if the audience widens, an idle culler.
- **Claude**: a child process of the user's terminal or kernel, as now. Claude through Bedrock keeps the traffic in the AWS account when the data is sensitive (the open question below).
- **Readers and authors**: if most people only look, publish rendered views as static pages behind the same Cognito login (S3 and CloudFront, or the ALB) and keep Jupyter for the authors.

| failure | restarted by | lost |
|---|---|---|
| a kernel | Jupyter | the kernel's variables; the files and the Gulliver workspace (rebuilt from files) are unaffected |
| a user's Jupyter server | the Hub | open kernels |
| the Hub | systemd (`Restart=on-failure`) | nothing; sessions reconnect |
| the instance | auto-recovery (an ASG of one, ALB health check), EBS reattached | nothing on disk |
| `gulliver serve`, once it exists | systemd (`Restart=always`); it rebuilds from the files | nothing |

Order: (1) TLJH with the Cognito login and the allow-list, running `gulliver_nb` against a child process (no new Gulliver work); (2) the shared
models checkout and snapshots; (3) `serve` on a unix socket and the static view publisher only if a trigger fires. Check first that the Cognito
pool returns `email` (and groups, if wanted) and that Entra assignment-required is set on the enterprise application.

## What Gulliver itself must add

Small, general, each useful without a notebook:

| need | for |
|---|---|
| `gulliver serve` (HTTP JSON over `COMMANDS`, token, loopback or unix socket, request queue): **later, on a trigger** | Decision 1 |
| `--format json` on every command; positions (file, line) in diagnostics | the Python objects, error display |
| `describe --digest` (complete, size-budgeted, label-qualified) | the agent, completion |
| a command catalogue as JSON | `g.help()`, the agent |
| `list --changes`/generation in `load`'s reply is there already; add the library order to `list` | `%changes` |
| incremental rebuild (deferred in Phase 13) | only if a rebuild after `load` is measured slow on a big instance |

Not needed: write operations, sessions, a shorthand parser, a second copy of any logic.

## Order of work

| step | what | needs |
|---|---|---|
| J0 | **done**: `workbench/gulliver_nb`, `change` + `load` + `query` over `gulliver mcp`, with a replay test | nothing |
| J1 | `--format json`, positions, `describe --digest`, command catalogue, MCP `view` with `save_to` under the working directory; **`gulliver serve` (planned, built only when a trigger above fires)**; measure rebuild time on the biggest library | Gulliver, about one phase |
| J2 | `gulliver` Python package: `connect`, `Model`, `Table`, `Schema`, views displayed inline, `check`/`test`; transport-independent | J1 |
| J3 | `%%ask` cell magic, code lint, metadata, staleness, result pin and drift; `skills.yaml`; one agent (Claude) | J2 |
| J4 | the agent in parallel: MCP wiring for the notebook directory, notebook-aware instructions, a hard-query exercise on a real model (PHASe or UAF) | J3 |
| J5 | JupyterLab extension (three panes, Recompile); remote deployment notes; a second agent; skills examples as acceptance tests for agents | J4 |

J1 is the Gulliver phase (a candidate for Phase 14); J2 to J5 live outside the kernel, in their own repository.

## Open decisions for the user

1. ~~`gulliver serve` now?~~ **Decided 2026-11-08: child process now; `serve` is in the plan (J1) but built only on a trigger.**
2. Metadata in a normal `.ipynb` first (recommended), or go straight to the three-pane extension?
3. Where the Python package lives: the `workbench` repository (not yet a git repo), or a new `gulliver-py` repository?
4. First agent: Claude only for J3, with the interface open for others?
5. Pandas as an optional dependency (DataFrame when present) or a plain Table type only?
6. Remote: is "Jupyter and Gulliver on the same host, never exposed" enough, or do you need Gulliver reachable from elsewhere (token, TLS)?
7. Which real model is the J4 exercise: PHASe's business case, or a UAF model from laputa?

## Review after first use (2026-11-08)

Built and in use in `gulliver-nb`: the client over `gulliver mcp`, `%gulliver`, `%view`, `%%sparql`, `%%ask` (prompt compiled once to linted code with a
result pin), `%%draft`, `%%new`, `%%chat`, Tables, saved views, help and completion, `init`, one shared context for the Claude magics. Gulliver
side: `load`/`retractions`, tolerant library, `--strict`, deterministic model views.

What is clumsy: redoing an `%%ask` means editing the cell; outputs mix text, warnings and rich display; a conversation lives in cells; views
are static (html page, mermaid, dot, text). Which of these need a JupyterLab extension, and what to do about views, is the open question
(see the conversation of this date): in short, **anywidget** (buttons and interactive views in an output, no build chain) first, an extension only
for cell chrome and a side panel; and **a `view --format json` (the ViewGraph) with a Cytoscape-style interactive renderer** for views.
