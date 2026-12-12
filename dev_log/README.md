# dev_log

Design records and history for Gulliver — decisions and the reasoning behind
them, kept out of the way of the code. Nothing here is shipped or compiled.

`CLAUDE.md` says what is true of the code *now*; these say how it got that way.
If they disagree, `CLAUDE.md` wins. User-facing documentation is in `docs/`
(what `gulliver doc` prints), not here.

**Paths in these documents are relative to the repository root** (`CLAUDE.md`,
`docs/yaml-model.md`, `Design concept.md`, `src/…`) unless they name a sibling
file in this directory (`PHASE-5.md`).

## Process

| file | what | status |
|---|---|---|
| `Roadmap.md` | the ordered delivery items and where each stands | current |
| `Versioning.md` | what `0.Y.Z` means: Y rises with each new feature, Z bumps on each push; which versions are tagged | current |
| `Publishing.md` | resolvable IRIs, and the state of Gulliver's licence, CI and releases | in progress |
| `Sources.md` | a library entry that names a repository: `sources:` in the project file, `gulliver fetch`, a lock file | built, first released in 0.16.3 (`--prune` and source paths in other arguments left out) |
| `Retraction.md` | retraction in library order (retract and replace), retracting a value or a link, `restore`, and `retract:` in schemas | built (0.14.8 to 0.15.2) |

## Phase records

One per roadmap phase that needed a decision record. Numbers are the phase, not
the roadmap item (phases 3, 4, 6 and 7 had no separate record).

| file | what | status |
|---|---|---|
| `PHASE-1.md` | hello-world CLI | done |
| `PHASE-2.md` | reading a schema: Option 1 (native) vs Option 2 (RDF/SHACL) | done, Option 2 chosen |
| `PHASE-5.md` | composing models: `imports:`, `retract:`, labels | done |
| `PHASE-8.md` | views (8b, the session-held view, is superseded) | 8a built |
| `PHASE-9.md` | the library path and id-based imports | built |
| `PHASE-10.md` | analysis tools: `query` built; rules, impact, diff, matrices | `query` built, the rest planned |
| `PHASE-11.md` | `gulliver test` | built (0.11.0) |
| `PHASE-12.md` | a default `package` for a schema file | built (0.12.0) |
| `PHASE-13.md` | the incremental workspace | built (0.13.0) |

Work since 0.13 (link modelling, 0.14.x) is recorded in `Roadmap.md`, item 21.

## Design notes

| file | what | status |
|---|---|---|
| `RDF wrapping design.md` | the architecture of the model as RDF: named graphs, wrappers, relationship nodes | authoritative |
| `Viewpoints.md` | what a viewpoint is and why it is a file | built |
| `ViewpointSelection.md` | queries and filters in a viewpoint: `where:` and `select:` | `select:` (0.17.1) and `where:` (0.17.2) built; `around:` proposed |
| `Incremental.md` | the idea behind Phase 13: changes are files, replayed from a cache | built as Phase 13 |

## Plans for what sits on top

| file | what | status |
|---|---|---|
| `Jupyter.md` | Gulliver in a notebook; remote deployment | `gulliver-nb` exists; deployment unbuilt |
| `Notebook.md` | the earlier outline of the notebook layer | superseded by `Jupyter.md` |
| `Workbench.md` | a web workbench outline, and a spike's lessons | not built; superseded by the notebook route |

## Early notes

Written before Phase 1 and kept for the reasoning; not current.

- `Coding hints and stages.md` — the intended implementation order and dependencies.
- `Example of design.md` — an illustrative ArchiMate/FHIR slice.
- `graph_wrapper_design.md` — hints on using an RDF library as the model abstraction.
- `RDF_and_ARROW.md` — pairing RDF topology with Arrow simulation tables (not adopted).
