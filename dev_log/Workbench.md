# The workbench — an outline design

**An early outline (2026-11-05), not built as written.** The notebook route in `Jupyter.md` took its place; the spike's lessons (section "P0") still apply. Written 2026-11-05 after iterating the PHASe
schema (a separate repository) and finding that the bottleneck is the loop, not any one command.

## The problem

The user describes a situation in natural language, and an LLM maps it onto a schema as a model. The mapping is often not
satisfactory. The fix is sometimes to change the model, sometimes to change the *schema*, and a schema change can disturb other
models. Today that loop is a chat window, a text editor and a terminal running `gulliver check`, `test` and `view`: slow, easy to lose
track of, and nothing records why a mapping was accepted or why the schema grew.

A **workbench** is a tight loop with a UI and text: describe → propose a mapping → check and test it → see it → criticise it → revise
the model or the schema → repeat. Gulliver supplies the pipeline of checks; the workbench adds the LLM and the interface.

## Principles

1. **Files are the truth.** Models, schemas, viewpoints, test files and scenarios stay ordinary files on the library path. The
   workbench edits them; it holds no second copy that can drift.
2. **The LLM proposes; the human disposes.** An LLM output is a *proposal* (a patch to files), checked before it is shown, and never
   written unseen.
3. **Tests are the arbiter.** A question about the scenario becomes a `gulliver test` (a query with an expected answer). "The mapping is
   unsatisfactory" becomes a failing or missing test, so it is reified and repeatable, not a feeling. A test names no target, so the
   same tests judge two candidate mappings or two candidate schemas side by side.
4. **Every LLM call is recorded** (what it saw, what it said, what happened to it), so a session can be replayed, audited and
   re-run offline.
5. **Gulliver stays domain-neutral and light.** No hospital, no PHASe, no particular schema in the kernel. The kernel gains a few general
   capabilities; the LLM client, prompts and UI sit outside it (see "Where it lives").
6. **Local first.** The server binds loopback only. The source text can be sensitive, so where it is sent (which provider) is always
   visible and chosen by the user.
7. **No branches, no auto-commit.** The workbench edits the working tree and keeps its own snapshots for undo; committing is the user's act.

## The loop

```
 source text ──► 1 compile ──► 2 validate ──► 3 test ──► 4 review ──► 5 decide ─┬─► accept (files kept)
 (scenario +      LLM maps      gulliver       questions     diff, map      │      ├─► revise the model: feedback → 1
  questions)      text to       check;         as tests      text↔elements, │      └─► revise the schema: → schema loop
                  model files   errors fed     run on the    strain report  │
                  via a digest  back (bounded) proposal                      │
                  of the schema                                              ▼
                                                                      history (turns)
```

### 1 Compile
Input: the scenario text, the schema's **digest** (classes, parents, properties, descriptions, within a size budget), the current
model, examples that were accepted earlier, and the user's feedback. Output: a **proposal**, a set of file edits to the model parts.
Two modes, to be compared: (a) *structured output*: the LLM returns elements as JSON and Gulliver renders the model file, which avoids
syntax errors; (b) *agent mode*: the LLM drives Gulliver's tools itself (check, query, describe, over MCP) and writes files in a scratch
overlay.

### 2 Validate
The proposal is applied to an **overlay** (in-memory file contents; nothing written), then `check` runs. Diagnostics go back to the LLM for
a bounded number of repair attempts (say three). What the human sees is the proposal *after* that, with any unresolved diagnostics.

### 3 Test
The scenario's questions are compiled, by the LLM or by hand, into a test file with expected answers. The **human confirms expected
answers**, because they are the claims. The tests run on the overlay. A failing test shows the rows it got against the rows it expected.

### 4 Review
A diff of the proposal; a view of the resulting graph; and two maps drawn between the text and the model:
- **provenance**: which sentence produced which element (kept in a side file, not in the model language);
- **strain**: where the mapping stretched, such as elements typed as the nearest class, text with no element, elements with no text,
  and properties invented under `properties:` that the schema doesn't declare.
Strain is the signal that the *schema* may be wrong.

### 5 Decide
Accept (write the overlay to files); edit by hand and re-run; give feedback and re-compile; or open the **schema loop**.

## The schema loop

Triggered from a strain item or a failing test.

1. The LLM proposes a **schema delta**: a class, property, relationship, or an abstract flag, as a patch to a schema part. Preferred: the
   *least* that makes the test pass (PHASe's rule), with the test named in the description.
2. **Impact**: apply the delta to an overlay and run `check` and every relevant test file against **every model that uses the schema**
   (a matrix of models × tests, before and after). Show what breaks, and what a changed class, range or required property would force.
3. The human accepts, edits or rejects. Accepting writes the schema part and re-runs step 1 for the models that need remapping.
4. A **candidate comparison** runs the same test file against two schemas (or two mappings) and reports where they differ.

## Architecture

```
 browser (UI) ─── HTTP + SSE ───► workbench server ─── HTTP/MCP ───► gulliver (kernel)
                                      │                                  check, test, query, view,
                                      ├── session store (turns, snapshots)   describe, convert, overlay
                                      ├── pipeline runner (stages, templates)
                                      └── LLM connector (providers) ──► model API / local model
```

- **Session store.** A directory (not a branch): the turns as JSON lines (prompt, context manifest with file hashes, model id and
  parameters, response, proposal, outcome), snapshots of each file before it was changed (undo), the provenance maps.
- **Pipeline runner.** A named list of stages with prompt templates held in files, so the pipeline itself is editable and versioned. Each
  stage declares its inputs and outputs, and whether a human gate follows it.
- **LLM connector.** One interface: messages (and optionally tools and an output schema) in, text or tool calls out. Providers are
  configuration. A **record and replay** mode returns canned responses so the pipeline is tested without a network.
- **Evaluation.** Calls the kernel only: `check`, `test`, `query`, `view`, `describe`. No logic duplicated.

## The interface

Panes, all following the files live:

| pane | holds |
|---|---|
| Source | the scenario text, with spans highlighted by the elements they produced; select text and say "map this" |
| Model | the model as YAML with inline diagnostics; edit by hand and the loop re-runs |
| Graph | `view` output, updating as the overlay changes |
| Schema | a class browser with the digest, usage counts, and the pending delta as a diff |
| Tests | each test's state, the rows it got and expected, and `xfail` reasons; create a test from a question |
| Chat | instructions and feedback to the LLM, with the proposal it produced |
| History | turns, diffs, undo, replay |

Key interactions: "why this type?" on an element; "remap as…" on an element; "this doesn't fit" (opens the schema loop for the element or
sentence); compare two candidates side by side.

## What the Gulliver kernel needs

Small, general, and each worth having without a workbench:

1. **A JSON API over the command table.** Gulliver already drives the CLI, the REPL and MCP from one table (`command::COMMANDS`). HTTP
   is a fourth front end on the same rows, in the style of `live.rs` (standard library, loopback only, Host check, SSE for change
   events), so it adds no dependency.
2. **An overlay.** Library and `Workspace` accept in-memory file contents that shadow the files on disk, so a proposal is checked and
   tested without being written. This is the one structural change.
3. **Machine-readable diagnostics with positions** (file, line, column, element id), so the UI can annotate the editor.
4. **A schema digest**, e.g. `describe --digest`: a compact, size-budgeted summary of classes, parents, properties and descriptions for use
   in prompts.
5. **Structured `test` output**, already available as YAML; confirm the shape the UI needs (rows got and expected).
6. **A multi-target run**: the same test file against several targets in one call (named in Phase 11 as not yet done) for candidate comparison.

Provenance maps (text span ↔ element id) stay in a side file owned by the workbench. They are not part of the model language.

## Where it lives

Recommended: **Gulliver is the kernel and gains the API and the overlay; the workbench is a separate program** (its own repository or
crate) that talks to Gulliver over that API or MCP.

- It keeps the kernel domain-neutral and its dependency list short (CLAUDE.md). An LLM client, async HTTP and a UI build do not belong in
  it.
- The workbench can move faster and be replaced; Gulliver's commands stay stable.
- The alternative is a `gulliver workbench` mode with everything inside. It is simpler to install and heavier to maintain; revisit it if
  the separate program turns out to need most of the kernel's internals.

Front end: begin with plain HTML and JavaScript served by the workbench (no build step), moving to a framework only if it earns it.

## Phasing

| step | what | needs |
|---|---|---|
| P0 | a spike outside Gulliver: a script that runs compile → check → test with an LLM on one real scenario, to learn the prompts and the failure modes | nothing in the kernel |
| P1 | read-only dashboard: check, test, view and the schema browser, live | the JSON API, structured diagnostics |
| P2 | proposals without an LLM: edit in the UI, overlay, diff, apply, undo | the overlay |
| P3 | the LLM connector and the compile stage, with bounded auto-repair and record/replay | the digest |
| P4 | the schema loop, with the impact matrix | multi-target `test` |
| P5 | candidate comparison; provenance and strain maps | |

## Open questions

1. Separate program, or a Gulliver mode? (Recommendation above.)
2. Structured output (JSON to elements) or the LLM writing YAML? Structured avoids syntax errors but loses comments; the first spike
   should try both.
3. How is provenance captured reliably (the LLM cites spans, or the pipeline asks for them as a second pass)?
4. Who else writes the files while the workbench is open (an editor, another agent thread)? The workbench must notice and not overwrite;
   `live.rs` already watches by modification time.
5. What does "satisfactory" mean beyond passing tests? A human rating per turn, recorded, would give a signal for improving the prompts.
6. Which providers, and how is a sensitive scenario kept off a remote model?
7. One user, or several (shared sessions, review)? Assume one for now.
8. The size of the schema digest for a large schema (UAF has 209 classes): a selection by relevance, or by viewpoint (a saved selection
   Gulliver already has)?

## Spike findings (added 2026-11-05)

P0 was run in `../workbench` (README there). Seven things it showed, each of which changes the design above:
the digest is the largest lever and its completeness must be checked mechanically (so `describe --digest` is worth having, and should refuse
to omit a named module); feeding failed tests back **leaks the expected answers** into the model, so elements must be tagged as derived from
feedback and the feedback mode (pass/fail only, or with the query) must be a choice; some tests cannot pass from the source text, so a failing
test needs triage (not derivable / mapping error / schema gap) before any repair; repair rounds stall and need a stop rule; the LLM reports
gaps honestly when asked, and those notes are the raw material of the strain report; and a turn costs 6 to 10 cents and 20 to 40 seconds, so
the loop is affordable. The scenarios that already exist state their worlds as lists and are too easy a test; the schema loop has not been
exercised yet.
