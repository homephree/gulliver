# Gulliver in a notebook — an outline design (second version)

**An outline, written 2026-11-07. Superseded by `Jupyter.md`**, which replaces its order of work (this file stays as the record of the compile-once idea); the Python package it describes now exists as `gulliver-nb`. Written 2026-11-07. It replaces the first version, which
wrongly gave Gulliver a shorthand parser and a pending-edit session. The corrections, from the user:

- The shorthand is **for the LLM, not for Gulliver**: English-like skills that the LLM *compiles* into proper Gulliver calls, which may be
  Python and SPARQL.
- **No sessions.** Work is files: a local schema and a local model, in the project directory, referring to an imported base schema.
- A notebook must **rerun to the same result**: the LLM compiles the English once, and the compiled code, not the English, is what reruns.
- The user picks the **agent**. Merging and demerging elements is wanted.
- An architect uses base schema `phase` version x.y, builds a model, decides the schema needs more, and adds a local schema file that
  adds or modifies things. Later it can become a pull request to the base.

## The idea in one picture

```
  project directory (the architect's)                     base (pinned, read-only)
  ├── gulliver.yaml   library: base + "."   ───────────►  phase @ x.y  (a checkout at a tag)
  ├── schema/local.schema.yaml    id: acme  imports phase; adds / overrides / retracts
  ├── model/acme.model.yaml       elements, relationships, merges
  ├── skills.yaml                 the shorthands the LLM knows, each with the call it compiles to
  └── analysis.ipynb
        ├─ NL cell (inert on rerun)      "ward-7 -> heldBy -> carers", "extend Component with owner", "merge a and b"
        └─ compiled cell (Python + SPARQL) ← written by the agent once; reviewed; this is what Run All executes
```

## 1 Determinism: compile once, rerun the compiled code

A natural-language cell is a **source**; the Python cell the agent writes beneath it is the **artifact**. Run All executes artifacts only, so
no LLM is involved on a rerun and the result is the same every time.

- Running an NL cell the first time calls the chosen agent, which returns Python (calls to the `g` API, SPARQL as strings). The cell below
  is created, headed `# compiled from <hash of the English + skills version>`, and is ordinary editable code.
- `%nl status` lists cells whose English, or whose skills file or schema, has changed since compilation (stale). `%nl recompile <cell>` asks
  again and shows a **diff** against the old code, so a changed interpretation is visible, never silent.
- The compiled code is restricted to the `g` API and SPARQL (a lint rejects anything else: no shell, no network, no file access outside the
  project).
- The `g` calls are **idempotent and canonical**: adding what is already there is a no-op; ids come from names by a fixed rule (slug, then a
  numbered suffix on collision); local files are written in a canonical order and format. Rerunning leaves byte-identical files.
- Queries carry `ORDER BY`, so tables are stable too.

## 2 What Gulliver must provide

The `g` API is the surface. It is **thin Python over Gulliver's own operations**; the knowledge (validation, names, files) stays in Rust,
so a Python script, a notebook and any MCP client behave alike.

| need | how | status |
|---|---|---|
| call Gulliver from Python | a `gulliver_nb` package that talks to `gulliver mcp` (stdio JSON-RPC; laputa's `views_report.py` already does) and to the CLI with `--format json`; **PyO3 bindings later** if latency matters | MCP and read tools exist; JSON output and positions need adding |
| let an agent of the user's choice drive it | the agent speaks **MCP**, so any MCP-capable agent works; the notebook has `%agent <name>` and a small provider interface (Claude, another API, a local model) | MCP exists, read-only |
| **write** to the local files | idempotent operations: add element, add link, set property, add/extend class, add relationship type, merge, split; each writes only the local files, shows a diff, and runs `check` | **new**; reverses roadmap item 7 only narrowly (no session, no pending state: files are the state) |
| the local schema **overriding** the base | schema composition with explicit overrides and retractions (section 3) | **new**; today parts only union |
| **merge and demerge** elements | model composition operations (section 4) | **new**; roadmap item 11 `merge` is about models, not elements |
| pin the base version | the library names a checkout, and `gulliver.lock` records its version and commit; `check` says if they differ | **new**, small |
| see what changed | `schema diff` of the local file against the base, which is also the pull-request patch | roadmap 15 (diff), planned |
| a compact schema description for the LLM | `describe --digest`, complete and label-qualified (the spike's lesson) | **new**, small |

## 3 Local schema over a base

Gulliver today: the files of one id are **unioned**; another id **imports** it. That gives *adding* for free (a new class, a new property
on an existing class if the namespace is shared, a new relationship type), and nothing else: a union cannot loosen a range, make a
required property optional, rename, or remove. "Overrides the existing schema in the appropriate way" therefore needs a small kernel
feature, designed like `retract:` in models:

```yaml
id: acme
imports: [phase:@phase]
classes:                         # adds
  - {name: Hub, extends: "phase:Component"}
extend:                          # adds to an existing class (same effect as a declaration in the shared namespace, said explicitly)
  - {class: "phase:Component", properties: [{name: owner, range: "phase:Owner"}]}
override:                        # replaces one thing about an existing class or property
  - {class: "phase:Option", property: baseline, range: string}
retract:                         # takes something away from the resolved schema
  - "phase:Component.releaseVersion"
```

The resolved schema is *imports + extensions − retractions, with overrides applied*, exactly as a model's resolved view is. Checking and
every command then use the resolved schema, and `--explain` says what was overridden. Because the file states only the **difference**, it is
also the patch: the architect reviews it and can offer the additions to the base repository as a pull request (the overrides and
retractions are the ones that need a maintainer's judgement).

Versioning: the base carries a version in its repository (PHASe: A8); Gulliver ids do not. The pin is a library entry plus a lockfile.

## 4 Merge and demerge of elements

Both are deterministic, reviewable, and **not destructive by default**.

- **Soft merge**: a declaration in the model, `merges: [{keep: ward-7, absorb: [ward-seven]}]`, handled in the resolved view like `retract:`:
  the absorbed element's properties and links are seen as the kept element's, and references to it resolve to it. Conflicting single-valued
  properties are reported (and a `prefer:` rule chooses). Demerge is **deleting the declaration**, so it is exact and cheap.
- **Hard merge** (rewrite the files) as an explicit second step once the soft merge is trusted: one id kept, references re-pointed in every
  part that mentions it, the other removed. Not undoable except by git.
- **Split**: `splits: [{element: ward-7, into: {ward-7a: [links…], ward-7b: [links…]}}]`, the same idea in the other direction, for the case where
  one element turned out to be two. The LLM asks which links go where; the deterministic call records the answer.

The notation is for the LLM's benefit: "merge ward-7 and ward seven" → `g.merge("ward-7", "ward-seven")`.

## 5 Skills: shorthands the LLM compiles

A `skills.yaml` (shipped with the base, extended by the architect) lists each shorthand with the call it compiles to and an example. It is
the language of commands, visible and editable, and it is also the LLM's instruction sheet.

```yaml
- name: link
  shorthand: "a -> relation -> b"
  compiles_to: 'g.link("a", "relation", "b")'      # a and b resolve by id or name; the schema picks the kind (relationship or reference)
- name: extend
  shorthand: "extend <Class> with <prop:range>, …"
  compiles_to: 'g.extend("Class", {"prop": "range"})'
- name: merge
  shorthand: "merge a and b"
  compiles_to: 'g.merge("a", "b")'
- name: query
  shorthand: "find <Class> where <property> is none"      # structured language for queries
  compiles_to: 'g.query("SELECT … ORDER BY …")'
- name: view
  shorthand: "view <viewpoint> of <target>"
  compiles_to: 'g.view("viewpoint", of="target")'
- name: list
  shorthand: "list models | schemas | viewpoints"
  compiles_to: 'g.list("models")'
```

`%skills` lists them; completion comes from them. **Each skill's examples are golden tests of the compiler**: run against a candidate agent,
they say which agents compile the shorthand correctly, which is how the user chooses and compares agents (the spike showed a model's honest
gap notes are useful; the same harness checks them).

## 6 The agent

- An **agent interface** in the notebook package: given the English, the skills, the schema digest, and read-only tools (describe, query,
  list: to find an element's id), return Python. `%agent claude|<other>|<local>` selects it; the choice is recorded in the compiled cell's header.
- Because the agent speaks MCP to Gulliver, no agent loop is written inside Gulliver, and a notebook-attached agent (one that reads and runs
  cells) works the same way: it writes the compiled cells itself.
- Cost and time from the spike: 6 to 10 cents and 20 to 40 seconds a compile with a 17 KB digest; a rerun costs nothing.
- The spike's other lessons stand: the digest must be complete; show the LLM the question and the facts, not the expected answers (it copies
  them); keep its `GAP` notes, which are the prompt to `extend`.

## 7 Visualisation and outputs

`g.view(...)` renders inline (SVG or Mermaid from Gulliver's existing formats), `g.query(...)` returns a table (a DataFrame when pandas is
present), diagnostics and diffs render beside the cell. Outputs carry element ids so a later cell can use them. The notebook shows; the
files are the model.

## Roadmap check

| wanted | status |
|---|---|
| list models, schemas; view a viewpoint; query; check; test | done |
| MCP for an agent | done, read only |
| write operations (add, link, set, extend) to local files | not on the roadmap; narrow reversal of item 7 (no session) |
| schema overrides and retractions | not on the roadmap; items 17 and 18 touch the same ground |
| merge and demerge of elements | not on the roadmap (item 11 is about models) |
| diff | item 15, planned |
| Python / notebook, agent choice, skills | not on the roadmap |

## Order of work

| step | what | needs |
|---|---|---|
| N0 | `gulliver_nb` over the existing tools: `g.list/view/query/check/test`, `%use`, rendering; the compile-once NL cell with a selectable agent, read-only skills | no Gulliver change |
| N1 | `--format json`, `describe --digest`, the command catalogue, positions in diagnostics | small kernel work |
| N2 | idempotent local writes: add element, link, set, add class/relationship; local files in canonical form | kernel |
| N3 | schema `extend` / `override` / `retract`, and the version pin | kernel; the main design work |
| N4 | soft merge and split, then hard merge | kernel |
| N5 | skills golden tests as an agent comparison | N0 |
| later | PyO3 bindings; `schema diff` to a pull-request patch | roadmap 15 |

N0 can start now and already gives the compile-once loop on the read tools.

## Open questions

1. Overrides and retractions in the schema: the explicit form above, or only additions at first (the union already does those)?
2. Soft merge first and hard merge later (recommended), or only hard?
3. How is the base pinned: a library path plus a lockfile, a vendored copy, or a git submodule?
4. Is the `g` API Python-only for now (recommended), with the same operations reachable by MCP for non-Python agents?
5. Where do the compiled cells live: below their English in the same notebook (recommended, visible), or in a sidecar file?
6. Which agents first, and do skills examples serve as the acceptance test for choosing one?
7. Sensitive scenarios: the English, the digest and the query results can leave the machine; the agent and where it runs are shown per cell.
