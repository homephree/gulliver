# The incremental workspace — a cache that replays from files

**A design note, written 2026-11-07 before the code. Built as Phase 13 (0.13.0): see `PHASE-13.md` for what was built and what stayed deferred.** It supersedes the
"stateless readers" decision of roadmap item 7 in one precise way, and it is the foundation for `Notebook.md`.

## The principle

**Every change is a file. The files, in order, are the log. Memory is a cache of the log, and replaying the files from disc must give
exactly the same memory.**

So the state of a Gulliver workspace is a *fold over an ordered list of files*:

```
state(0)   = empty
state(n)   = apply(state(n-1), file n)          # file n is a schema part, a model part, or a change (an amendment, an extension…)
workspace  = state(N)
```

The cache is a way to compute `state(N)` quickly when the last step is new: keep `state(N-1)` in memory and apply only file N. The cache is
never the truth. Deleting it and replaying the files must give an identical result; that is the one rule everything else serves.

**The syntax in this note is illustrative; the exact spellings (`amend`, `merges`, `extend`, the Python names) are to be decided.** What is
fixed is the shape: the Python library is only a thin helper around Gulliver that **creates files and loads them in order**.

## The user's example

"Load X and add property Z to element Y." The LLM, working from the user's words, writes a short Python command set that reads neatly:

```python
g.load("x")
g.merge("y", add={"z": "a value"})        # element y of the loaded model gets property z
```

The Python library does not touch memory directly. It **writes a file**: a small YAML extract, which is a part of model `x`, placed after
the files already applied; Gulliver parses it and applies it to the standing memory. Reloading all the files in order gives the same memory.

```yaml
# changes/0002-3f9a1c2e-amend-y.model.yaml        (written by the library; the name is sequence + content hash + a label)
id: x
amend:
  - element: y
    add: {z: ["a value"]}
```

The schema equivalent, "extend class Y with property Z", is written the same way and applied to the schema:

```yaml
# changes/0003-71be04d9-extend-y.schema.yaml
id: acme
imports: [base:@phase]
extend:
  - class: "base:Y"
    properties: [{name: z, range: string}]
```

Merging two elements is a declaration in a model part (`merges:`), and removing one is a `retract:` (which exists); both are applied the same
way, so **load, amend, extend, merge, retract are all "append a file"**. The same operations are available from the REPL (`merge y add z=…`)
and as MCP tools; each of the three front ends writes the same file, through one function.

## What follows from it

1. **Reproducible from disc.** The project directory (library file, base schemas, `changes/`) is the whole notebook state. A fresh
   machine, `gulliver replay`, the same memory.
2. **Idempotent rewriting.** The file name carries a hash of its content, so rerunning a notebook sees the identical change already present
   and writes nothing. Run on an empty directory, it produces the same files in the same order.
3. **Order is defined.** The files of an id are applied in **library order** (the order listed, or sorted by name within a directory, so the
   sequence number in the change file name is its position). Operations that depend on order (override, merge, retract) take their meaning
   from it; plain additions do not.
4. **Atomic.** A change is validated against a copy of the memory (apply, `check`) before its file is committed; one that fails is reported
   and leaves nothing behind.
5. **A visible history.** `history` lists the applied files; `replay --verify` rebuilds from disc and compares with memory.

## Why this is not the old mess

The earlier session design held mutable state outside the files and sometimes could not undo. Each hazard has a rule here:

| what went wrong | rule |
|---|---|
| RDF is a set: a triple loaded by two parts is stored once, so **removing a part cannot be done** by deleting its triples | one named graph per file; the resolved view is *computed* from the graphs; retract, merge and override are **declarations applied to the view**, never deletions from the store |
| a later load changes the meaning of what is already loaded (prefixes and default schema come from schema headers, a namespace from all parts, a retraction from the import closure) | a **dependency graph** between files and ids; applying a file recomputes exactly the ids that depend on it, and the cache records what each result depended on |
| state held in a session, outside the files (a change set, temporary files) | none: state is `fold(files)` |
| disk edited behind the cache | each command checks the files' modification times and content hashes (cheap) and invalidates from the first changed file |
| two code paths (a cold load and a warm update) disagreeing | one function, `apply(state, file)`; a cold start is the same fold run from empty |
| a file edited, removed or reordered in the middle | **invalidate the suffix** from that file and re-fold; the append-only case is the fast path, everything else is the slow path and is correct by construction |

## What Gulliver needs

| # | change | notes |
|---|---|---|
| 1 | **Language additions**: model `amend:` (add or set values and references on an existing element), `merges:` (soft merge: the absorbed element's properties and links are seen as the kept one's; demerge is deleting the declaration), schema `extend:` / `override:` / `retract:` | `retract:` exists for models; these are designed alike |
| 2 | **An ordering rule** for the parts of an id (library order), written down and tested | today only a path order is implied |
| 3 | **The incremental workspace**: a long-lived `Workspace` with `apply(file)`, a per-file compiled graph keyed by content hash, a dependency graph, cached per-id check results, and suffix invalidation | the structural refactor; it replaces "every command opens a fresh Workspace" for the long-lived front ends |
| 4 | **A canonical dump** of the resolved view and the check results (sorted, no ordering noise) | what "identical memory" means, and the basis of the test |
| 5 | **`history`, `replay --verify`, `reload`** | on the command table, so the CLI, REPL and MCP all have them |
| 6 | **Front ends keep a workspace**: the REPL and MCP hold one for their lifetime; the one-shot CLI still builds, uses and drops it | this is the reversal of item 7: the REPL and MCP stop being stateless, and the state is a cache of the fold |
| 7 | **One `write-change` function** that all front ends (and the Python library) call to produce a change file | so the file is the same whoever asked |

The Python library is then thin: it names operations, calls `write-change`, and renders results. The LLM's output is exactly such a
command set, so a compiled notebook cell (see `Notebook.md`) is a script of these calls, and rerunning it is idempotent.

## The acceptance test: the cache never changes the answer

A **differential test** is the specification. For a generated sequence of operations (load a schema, load a model, amend, extend, merge,
retract, edit an earlier file, delete a file, reorder files), after every step:

```
canonical(warm workspace)  ==  canonical(fresh workspace built from the files on disc)
check results (warm)       ==  check results (fresh)
every command's answer      ==  the same command on the fresh workspace
```

Plus fixed cases for each hazard in the table above, and for the user's example (`load x`, `amend y add z`, replay). The test is written
**first**, against a cold path that is the fold run from empty, so the harness exists before any caching does.

## Order of work

| step | what |
|---|---|
| P1 | the canonical dump and the differential harness, against the existing cold path (fresh vs fresh must match; this also finds any nondeterminism now) |
| P2 | the language additions (1) and the ordering rule (2), cold semantics only, with tests |
| P3 | the incremental workspace (3) with the append-only fast path, verified by the harness |
| P4 | suffix invalidation for edits, deletions and reorderings |
| P5 | `history`, `replay --verify` (5), and `write-change` (7) |
| P6 | the REPL and MCP keep a workspace (6) |
| P7 | the Python library and the notebook (`Notebook.md`) on top |

## Open questions

1. **Same id or a new id for a change?** A change that is a part of the same id (`id: x`) keeps one model. A change in a local id that *imports*
   a pinned base leaves the base untouched, which is what the notebook design wants for schemas. Probably both are allowed: model amendments
   as parts of the same id, schema extensions in the local id.
2. **How does a change name what it changes?** By id and element id, resolved through the import labels as `links:` already is. An element that
   does not exist is an error, not a silent no-op.
3. **Soft or hard merge first** (soft: a declaration in the view; hard: the files are rewritten). Soft first is recommended, since demerge is
   deleting a line.
4. **Memory size:** several models in one store, kept apart by graph. Is there a limit worth designing for (Willowbrook is 945 elements and 0.8 s
   to parse; a national model will be much larger)?
5. **Two processes** on the same directory: the content-hashed file names make a duplicate harmless, and a lock on the change directory
   during a write keeps the order well defined.
6. **A failed change** (it breaks `check`): reject it, or write it and report? The note proposes reject, atomically.

## Proposal (2026-11-07): materialise the resolved graph per id

From the user. **Each file is a graph; a retraction is a graph; but every id (model or schema) also gets a *resolved graph*, built once, named
by the id, and everything (check, query, view, test, diff) runs on resolved graphs only.**

```
part graph(file)        immutable compile unit, keyed by content hash                       (on disk: the file)
retraction graph(id)    the triples a `retract:` names, expanded once
resolved(id)            = ⋃ part graphs of id  ∪  ⋃ resolved(imports of id)  −  retractions(id),  then amendments / merges / overrides applied in library order
```

- **Imports consume the importee's resolved graph**, not its parts, which is the existing rule ("a retraction does not reach back into the id it
  retracts from"; "a retraction changes the id that declares it").
- **Queries are plain SPARQL on one graph.** Today `query` already builds a merged, de-duplicated copy of the view for each query and drops
  it (the standard engine, oxigraph's spargebra/spareval, is unmodified and sees only that copy). This builds it once and keeps it.
  (Whether the engine can take one named graph as the default graph directly, to avoid even a copy, is to be confirmed.)
- **`GraphView` and its subtraction-and-dedup logic go**, replaced by "which graph is current for this id". `--own` is the union of the id's
  part graphs; `--edges` can be a derived graph beside the resolved one.
- **Merge, amend, override are graph-to-graph functions** run during resolution, in order. Because triples about one IRI already union, an
  **amendment is largely just a second part that re-declares the element**: tested today, a second part that adds a tag to `y` unions, and a
  clash on a single-valued property is reported by `check` naming both parts ("asserted by a = 1; b = 2"). What is missing is only a way to say
  "the later one wins" (an explicit `prefer: later`, so no hidden schema lookup) and a spelling that omits `type:`.
- **History stays on disk.** Part graphs are the history; resolved graphs are build artefacts that can be purged and rebuilt, or saved
  (`convert`) keyed by a hash of their closure. `diff` is a set difference between two resolved graphs, built from two file prefixes.
- **Provenance is kept** by keeping the part graphs: a diagnostic on the resolved graph is traced to the part that asserted it.

### What it simplifies
The retraction and dedup logic in every checker helper; the per-query copy; the incremental cache (it becomes a map from id to resolved graph,
invalidated by a hash of the closure); diff, impact and matrix (set operations and traversals on one graph); and merge/override (rewrites of a
graph, not new view logic).

### What it does not remove, and the costs
- **The dependency graph** and invalidation: when a base part changes, every id that imports it is rebuilt. It moves into one function,
  `resolve(id)`, whose result must equal a fresh build (the differential test).
- **Memory is multiplied by import depth**: each resolved graph holds a copy of its imports' triples (CHFT's target holds the core and as-is
  data as well as its own). Fine at today's sizes; for a national model (many models importing one large reference layer) either purge, or share
  the base by keeping the importer as a *delta* over it. Measure before choosing.
- **The conflict rule** for a merge or amendment must be explicit: report a clash on a single-valued property unless the declaration says
  `prefer: later`; do not infer cardinality inside `resolve`.
- **Cycles and order**: resolution order is library order, written down and tested.

### Targets in `repl`, `mcp` and the CLI
Remove `--library` and `--schema` from the per-command flags: the library is fixed for a workspace (a global CLI option; fixed at REPL or
server start). **Do not make the target implicit state** ("current model"): a compiled notebook cell that depends on a hidden `use @m` changes
meaning with cell order, which is the nondeterminism the notebook design avoids. Keep the target an explicit argument (`@id`, or a Python
handle `m = g.model("x")`), and allow a default only as a convenience at the interactive prompt, never in compiled code.

## Revised logic (2026-11-07, later): changes are files appended to the library order

Settled by the user: **each change is a file** (later perhaps an Arrow query set or the like); a file may carry retractions and merges, which are
declarations in the model and schema YAML; Gulliver always works in **library order** (a flag overrides the local library file). A notebook
writes a change file, appends it to the library, and tells the Gulliver back end (MCP or REPL) to take the next file. The notebook only ever
*orders* changes, so the same files reproduce the same state.

### The state
```
library      an ordered list of files (the order is the history)
part graph   one per file, immutable, keyed by a hash of the file                      (kept; this is the history)
resolved(id) one graph per model or schema id, a pure function of the library          (rebuilt or replaced; may be dropped)
```
The code already does half of this: `Workspace::resolved` and `materialise_retraction` build a graph for an id that retracts; an id that retracts
nothing is a list of graphs. The change is to **always** build the one graph, and keep the workspace alive between commands.

### Resolving an id (a pure function)
```
resolve(X) =
    g := union of the part graphs of X, in library order
    for each import I of X:  g := g ∪ resolve(I)                       # importers use the importee's resolved graph
    for each declaration in X's parts, in library order:
        retract  r              remove every triple whose subject is r            (matching nothing is an error)
        set      e {p: v…}      replace e's values of p with v…                    (replace, not union: later wins, no schema lookup)
        merge    {keep K, absorb [A…]}   rewrite A to K as subject and object; K keeps its type (a different type is an error);
                                         values of the same predicate are unioned unless `set` was used on K
    return g
```
Plain assertions union (as today); `set` replaces; `retract` removes; `merge` rewrites. Four verbs, no cardinality lookup inside `resolve`.
"Load a schema or a model and say *merge the below*" is a file whose body is these declarations; an amendment is simply a later part that
re-declares the element. The same verbs apply to schemas (`extend`, `override` = `set` on a class or property, `retract`, `merge` of two classes).

### Appending a change file (what the notebook does)
```
append(file):
   1  compile the file to a part graph (parse errors stop here, nothing changes)
   2  add it to the library order (at the end, or at an index)
   3  X := the file's id; build resolve(X) into a scratch graph
   4  if hash(scratch) == hash(resolved(X)):  stop                                   # early cutoff: nothing changed for anyone
      else for each importer J of X, in dependency order:  rebuild J; stop that branch where its hash is unchanged
   5  check each id whose graph changed
   6  failed and atomic:  discard the scratch graphs, remove the file from the order, report
      otherwise:          swap in the new resolved graphs, drop the old ones (optionally keep N)
```
A **file changed on disk** is "replace the file at its position": rebuild from that position, with the same cutoff. A **file removed or reordered**
is the same. `rebuild` (fold from empty over the library) is the cold path, and the incremental path must always agree with it.

### Write (compaction)
`write` emits a simplified set of files from the resolved graphs (retractions applied, merges executed, overrides baked in) and replaces the
history of the ids it covers. It must not rewrite a module that is shared, such as the PHASe core: it applies only to ids marked writable (the
local ones), and where an id has several modules it **splits by `package`**, writing one file per package, so a base can be regrouped without
changing its shape.

### Interfaces
MCP and REPL hold the workspace for their lifetime and gain `append <file>`, `status` (the order, each id's graph hash, anything stale),
`rebuild`, `write`, and a `watch` that appends or replaces on file change. Per-command `--library` and `--schema` flags go (a global option
fixes the library); the target stays an explicit argument.

### How big, roughly (an estimate from reading the code, not a measurement)

| step | what | rough size | risk |
|---|---|---|---|
| A | one resolved graph per id; remove the multi-graph `GraphView` logic (26 uses in `checks.rs`, 19 in `view.rs`, 10 in `workspace.rs`, `change_set.rs`); the differential harness | 600 to 900 lines, much of it deleted | low: it builds on `materialise_retraction` |
| B | the declarations `set`, `merge` (models) and `extend`/`override`/`retract` (schemas); the library-order rule | 500 to 800 lines plus tests | medium: the merge rule and schema override semantics |
| C | the long-lived workspace: `append`, early cutoff by graph hash, dependency order, atomic commit, `rebuild`, file watching | 600 to 900 lines | **high**: correctness; the harness comes first |
| D | MCP and REPL hold the workspace; `append`/`status`/`rebuild`/`write`; drop the `--library` and `--schema` flags | 400 to 600 lines, plus churn in tests that pass those flags | medium |
| E | the Python helper that writes files and appends them | about 300 lines, outside Gulliver | low |

Together about 2,500 to 3,500 lines touched, roughly a third of it removal. A is worth doing on its own (simpler, faster queries), and C is only
safe after the differential harness exists.

## Simplification (2026-11-07, later still)

### Globs make order a defined thing
Today the order of library entries and files **does not matter** (`library.rs`: "because parts union, entries never shadow one another"): a
retraction is order-free, and the files of an id are listed in path order. A **merge that overwrites** makes order meaningful, so the order must
be defined from the library as written:

- the library order is **entry order, then sorted path order within an entry** (a glob or directory expands to its files sorted by path, each file once,
  hidden files skipped; the first occurrence of a file wins). That rule already exists in `Library::files`; it becomes a promise, with a
  byte-order sort (no locale), and is tested.
- a glob such as `changes/*.yaml` means **writing a file appends it**: the notebook needs no write to the library file, only a name that sorts
  after the others (zero-padded sequence number: `changes/0007-…`). A name that sorts into the middle is a change in the middle: rebuild from that position.
- the base is listed before the local changes (`phase/**` then `changes/**`), so local overrides base because it is later.
- the file set is now **dynamic**: `load` re-expands the entries and compares with the order the workspace remembers; the common prefix is kept
  and the first difference is where the rebuild starts. A file watcher is just something that calls `load`.

### Three things, not seven commands
The only things the kernel needs: **load**, **list the retractions**, and **merge (overwrite)**. The rest of my earlier list disappears:

| thing | what it is |
|---|---|
| **load** `<file \| dir \| glob \| id>` | bring it into the workspace in library order, applying any declarations it contains; idempotent, so it doubles as refresh and as `watch`. The one stateful command |
| **retractions** | a read: the retractions in force, per id, with the file that declares each and what it removed |
| **merge** | not a command but a *declaration in a file*: a section that is merged over the existing element, class or property, **later wins** (`set` in the earlier sketch is this). The notebook writes such a file and `load`s it |

`status` is `list` showing order and each id's current graph; `rebuild` is `load --rebuild` (or restarting); `write` is `convert`; `watch` is a
server option that calls `load`. Retract and merge are verbs in the files, so the verbs of a file are: plain assertion (union), `retract`, `merge`.

Merging **two elements into one** (identity merge) is then not a kernel feature: it is a Python helper that writes a file with `merge` on the
kept element, `retract` on the absorbed one, and `merge` on each relationship whose `source` or `target` named the absorbed element.
