# Phase 13 — The incremental workspace: changes are files; one resolved graph per id

**A plan, written before the code.** Status: **done, released as 0.13.0 (2026-11-08)**; the incremental rebuild stays deferred until measured; steps 0 to 5 built; step 5 (the Python helper) lives in `../workbench/gulliver_nb`; step 1's remaining part (the query reading the resolved graph without a per-query copy) waits for the long-lived workspace; the rest is not built. It turns the design thinking in `Incremental.md` (the record of how we got here) and
`Notebook.md` (what sits on top) into steps. It reverses roadmap item 7 ("`repl`/`mcp` are stateless readers") in one precise way, set out below.
Version when it lands: **0.13.0**.

## Objectives, in order

1. **A clear logic that other engineers can understand.** One short statement of what the state is, how it is built, and what each verb does,
   with no special cases to remember. Where two designs work, the one that is easier to explain wins.
2. **Works with Jupyter incremental notebooks, deterministically.** A notebook appends change files; rerunning the same files in the same order
   gives exactly the same state, whether built all at once or one file at a time.
3. **Simplifies the code.** Delete more than is added: the multi-graph view logic, the per-query copy, the per-command library flags.

Every decision below is judged against these three, in this order.

## The idea, in four sentences

A **change is a file**. The **library order** (the entries as written, each expanded to its files in sorted path order) is the history. The state is
a **fold over that order**: one **resolved graph per id**, built from the files by two rules (merge, retract), and a long-lived workspace keeps it
so that adding the next file costs only that file. Rebuilding from the files from scratch must always give the identical state.

## Vocabulary

| term | meaning |
|---|---|
| **file** | a schema or model file; one **part** of the id it states |
| **library order** | the files in the order the library lists them: entry order, then sorted path order within an entry; each file once (first wins) |
| **part graph** | the RDF compiled from one file; immutable; keyed by a hash of the file. These are the history |
| **resolved graph** | one per id: what the id *is*, once its parts, its imports and its declarations are applied. Everything (check, query, view, test) reads this and nothing else |
| **slot** | one place a value can sit: in a model, an element's property (`subject`, `predicate`); in a schema, a class's property (`class`, `property name`) |
| **merge** | combining two things at the **triple** level: the result is the union of their triples |
| **retract** | removing an element (every triple whose subject it is) from the resolved graph |

## The logic

### 1 Library order
Entries are taken in the order written. A file, a directory (files directly in it) or a glob expands to its files **sorted by path in byte order**,
hidden files skipped; a file already seen is not repeated. This rule exists today (`Library::files`) and becomes a tested promise, because
order now matters (merge, below). A glob such as `changes/*.yaml` means that **writing a file appends it**; the Python helper names change files
with a zero-padded sequence (`changes/0007-…`) so they sort in the order made. The base is listed before local changes, so local files are later.

### 2 Part graphs
Each file compiles to its own named graph, once. The graph depends only on the file's text, so it is cached by content hash and never edited.
The set of part graphs, in library order, is the history, and it is also on disk.

### 3 Resolving an id (a pure function)
```
resolve(X):
    g := the merge of X's part graphs, in library order
    for each import I of X:   g := g merged with resolve(I)          # importers use the importee's resolved graph
    for each retraction in X's parts, in library order:   remove every triple of the retracted element from g
    return g
```
That is the whole of it. A resolved graph is a function of the library order and the files, and of nothing else.

### 4 Merge: a superset, at the triple level
**Merging two files of one id gives the union of their triples.** Two files that each declare a `Person` class give a `Person` with the superset of
their properties; two parts that each describe element `y` give a `y` with the superset of their properties and links. Nothing is lost by loading
another file, and loading the same triple twice changes nothing (RDF is a set).

The one place order matters is a **slot clash**: two triples that fill the same slot with different values, where the slot holds **one**. A slot
is identified by **exactly the same name** (confirmed by the user, 2026-11-07): the same subject and the same predicate in a model, the same class and the
same property name in a schema. No fuzzy matching, no case folding.
The **later file in library order wins**, at that slot only, and the rest of the element is untouched.

```
file 1   y: name "Ward 7"   size 12   tags [a]
file 2   y:                  size 14   tags [b]
result   y: name "Ward 7"   size 14   tags [a, b]        # size is single-valued, so 14 replaces 12; tags holds many, so both are kept
```

Whether a slot holds one value comes from the schema (`maxCount 1`), which a model's resolution already depends on to be checked. (If that
dependency proves troublesome, the fallback is an explicit marker on the overwriting statement; see the open decisions.) For a schema the slot is
`(class, property name)`: a property redeclared by a later file replaces the earlier declaration of that property (its range, required and
multivalued flags), while a property that only one file declares is kept. A relationship type's source and target classes are merged as a union.
**Every overwrite is reported by `--explain`** (what was replaced, by which file), so nothing disappears silently.

### 5 Retract
> **Superseded in 0.14.8 by `Retraction.md` (R1):** retraction now follows the library order. A part's retraction removes what earlier
> graphs say of the element; what the same or a later part says stands. Invariant 5 becomes "the last statement wins".

`retract: [x]` removes the element `x` from the resolved graph, as today (`change_set::resolve_retractions`), and a retraction that matches nothing is
an error. It is subject-level and unchanged. It is **applied after merging**, so a retracted element stays retracted whatever later files assert about it.
(That is the existing rule: a retraction removes the element wherever it was asserted. To replace an element, use a new name, or merge a new
value into the slot.)

### 6 Two commands, one new
- **`load`** `<file | directory | glob | id>`: bring files into the workspace in library order. It is the only command that changes the workspace,
  and it is idempotent: it re-expands the entries, compares with the order the workspace remembers, keeps the common prefix and rebuilds from the
  first difference. So it is also *refresh* and the thing a file watcher calls.
- **`retractions`**: a read. For each id, the retractions in force, the file declaring each, and how many triples each removed.

Everything else already exists: `list` shows the order and each id's current state; `convert` writes a resolved graph out; `check`, `query`, `view`
and `test` read resolved graphs. There is no `merge` command: merge is what loading a file of an existing id *does*.

### 7 Loading incrementally
```
load(file):
   1  compile the file to a part graph (a parse error stops here; nothing has changed)
   2  place it in the library order (at the end, or where its name sorts)
   3  X := its id; build resolve(X) into a scratch graph
   4  if hash(scratch) == hash(resolved(X)):  stop.               # early cutoff: nothing changed, for X or for anyone
      else for each importer of X, in dependency order: rebuild; stop that branch where the result's hash is unchanged
   5  check each id whose graph changed
   6  if a check fails: discard the scratch graphs, take the file out of the order, report (atomic).  Otherwise swap in the new graphs and drop the old
```
The hash is of the graph's canonical triples (sorted; blank nodes get stable labels because compilation is deterministic). A file **edited on disk,
removed, or reordered** is the same procedure from that position. A cold start is `load` of every file from empty, so there is **one code path**.

## The invariants (each is a test)
1. **Replay.** For any sequence of loads, edits and removals, the workspace equals a fresh workspace built from the files in library order
   (same canonical resolved graphs, same check results, same answer to every command).
2. **Idempotence.** Loading a file already in place changes nothing.
3. **Order.** Reordering two files changes the result only where they clash on a single-valued slot, and `--explain` names those slots.
4. **Merge is a superset.** Every triple of every non-clashing part is in the resolved graph.
5. **Retract wins.** After loading anything, a retracted element is absent.
6. **Atomic.** A load that fails its check leaves the workspace and the library exactly as they were.
7. **Early cutoff.** A change to an element that an importer retracts rebuilds the importer but not the importer's importers.

## Worked example: "load x and add property z to element y"
The notebook's Python helper writes `changes/0002-<hash>.model.yaml` and calls `load`:
```yaml
id: x
schemas: [default:@base]
elements:
  - {id: y, type: Thing, properties: {z: ["a value"]}}      # the same element, one more property: a superset
```
Gulliver compiles the file, merges it into the resolved graph of `x` (now `y` has `z` as well as everything it had), checks it, and swaps the graph.
A fresh `gulliver` over the same files in the same order gives the same graph. The Python helper's `g.merge("y", z="a value")` is only the line that
writes that file.

## What gets simpler (objective 3)
- **`GraphView`** and its retraction-subtraction and de-duplication helpers (26 uses in `checks.rs`, 19 in `view.rs`, 10 in `workspace.rs`, plus
  `change_set.rs`): checks, views and queries read one ordinary graph.
- **The per-query merged copy** in `query`: the resolved graph is already that copy, kept.
- **The `Workspace::resolved` special case**: today only an id that retracts is materialised; now every id is, uniformly.
- **`--library` and `--schema` per command**: the library is fixed for a workspace (a global option; set when the REPL or server starts); the
  target stays an explicit argument, never implicit state, so compiled notebook cells do not change meaning with cell order.
- **Diff, impact and matrix** (roadmap 14 to 16) become set operations and traversals on one graph.

## What is not simpler, and the risks
- **Dependency order and early cutoff** move into one function; the harness (invariant 1) is what makes it safe. Highest risk.
- **Memory**: each resolved graph holds its imports' triples. Fine now; for a national model (many models over one large reference layer) purge old
  graphs, or hold importers as deltas. Measure before choosing.
- **Provenance**: part graphs are kept so a problem in the resolved graph is traced to the file that asserted it (diagnostics keep naming files).
- **A behaviour change for schemas**: today two declarations of one property on a class are *both* enforced; under slot overwrite the later replaces
  the earlier. Existing schemas must be audited for such clashes before the switch (the UAF and PHASe sets are the test).

## Steps (test first)

| # | step | exit |
|---|---|---|
| 0 | **done.** the canonical dump of a resolved graph (`Workspace::canonical_dump`, `gulliver::workspace_snapshot`), and the replay harness against the **existing** cold path (`tests/replay.rs`: fresh vs fresh must agree; this finds nondeterminism now) | harness green; any nondeterminism found is fixed or recorded. Found none: two builds of the fixtures, and of the whole laputa library (UAF, CHFT, Willowbrook, ContSys: schemas and models), give identical snapshots, blank nodes included; today the order files are listed in does not change the result (that test is restated when step 2 makes order matter) |
| 1 | **done (but for the query copy).** one resolved graph per model id, always; `GraphView` no longer subtracts retractions (nothing used it: 82 lines gone); diagnostics and `GRAPH ?g` still name the part graphs. Left: `query` still builds its default graph per query, because that graph also holds the schemas' vocabulary; it becomes a cached per-id graph with the long-lived workspace (step 3). Schemas are not yet materialised | all existing tests pass unchanged (296); the harness stays green; **the 74-entry snapshot of the fixtures and the whole laputa library is byte-identical before and after**; check times unchanged (UAF_Demo 0.16 s, CHFT 0.48 s, Willowbrook 0.85 s, release build) |
| 2 | **done (2026-11-07).** the order promise (byte-order sort, tested) and the slot-overwrite rule with `--explain`; the audit of existing schemas. **Audit done: 42 schema files (UAF, ContSys, nhs-reference, PHASe, the fixtures) declare no property twice with different details (one identical repeat), so the rule changes no existing schema.** Note the rule reverses an existing test and document, which say a conflicting collision is reported and never resolved by picking a winner | invariants 3 and 4; UAF and PHASe pass |
| 3 | **done, in two parts.** (3a) a command now sees only the schemas its model needs, however many are loaded (`check`, `query`, `view`, viewpoints and `--explain` used "every loaded schema" as the shapes and vocabulary in play, true only because the CLI loaded one model's closure per process): `model_schema_ids`, `schema_scope`, shapes merged and cached per scope, and a test that fails if the scope leaks. (3b) `model::standing::Standing` (`tests/standing.rs`): `refresh` re-expands the library and rebuilds when a file was added, removed, changed (content hash) or moved; `load(entries)` adds entries after the rest and is **atomic** (the new workspace is built beside the old and every id the new files touch is checked; on failure nothing changes) and idempotent; `retractions()` lists what is in force. **It rebuilds from the files, whole, when anything changed**: correct by construction, one code path, the differential test (`standing_snapshot` against `workspace_snapshot` after each of nine kinds of change) passes, and a mutation that ignores an edited file is caught. The incremental parts (per-part compile cache keyed by content, early cutoff by resolved-graph hash) are **deferred until measured**: a rebuild is 0.2 to 0.9 s on the laputa models | invariants 1, 2, 5, 6 (7, early cutoff, deferred) |
| 4 | the REPL and MCP hold a workspace (**done**: `install`, `Lease`, `load` and `retractions` commands); the per-command flags go (**done** for sessions: REPL refuses `--library`, MCP schemas omit it; the CLI keeps it) | the three front ends agree |
| 5 | the Python helper (outside Gulliver, `Notebook.md`): writes a change file, calls `load`, renders | a notebook rerun reproduces the same files and results |

Rough size, from reading the code: steps 0 to 2 about 1,100 to 1,700 lines (much of it deleted), step 3 about 600 to 900, step 4 about 400 to 600;
about 2,500 to 3,500 lines touched in all, a third of it removal. Step 1 is worth having on its own; step 3 is only safe after step 0.

## Open decisions

1. **How a slot is known to hold one value.** From the schema's `maxCount 1` (the plan above: matches the user's expectation, and the dependency on
   the schema already exists for checking), or by an explicit marker on the overwriting statement (no lookup, more to write). Recommended: the schema,
   with `--explain`; switch to the marker if the coupling causes trouble.
2. **Schema slot overwrite**: the later declaration replaces the earlier of the same property when the names are exactly the same, as above.
   **Confirmed by the user (2026-11-07)**; the audit of existing schemas for such clashes still precedes the switch.
3. **Relationship types**: source and target classes merged as a union (widening only). Narrowing a relationship would need an explicit form; not planned.
4. **Dropping old graphs**: replace on every load by default; keep the last N as an option for `diff`.
5. **Writing a simplified set of files** from the resolved graphs (compaction, split by `package`): deferred; it is `convert` over a writable id, and
   needs the writable/pinned distinction first.
6. **Arrow**: query results as Arrow tables for the notebook is a later, separate step; an Arrow storage backend is a later experiment once queries
   read only resolved graphs (`spareval`'s `QueryableDataset` makes it possible for SPARQL).

## Not in this phase
Notebook rendering, the LLM and the skills file (`Notebook.md`); merging two elements into one (a Python helper over merge and retract); a
`watch` mode beyond "a watcher calls `load`".

## Addendum (2026-11-08): a file that will not parse

Found in use: one unreadable change file stopped every command and every `load`, so it could not be fixed from the notebook. The workspace
now sets such files aside (`Index::build_tolerant`, `Workspace::skipped`); `check` and `test` still fail on them, other commands warn, and
`--strict` forces failure (docs/library.md). `load` refuses only *new* problems, whether diagnostics or unreadable files. The snapshot
includes `skipped`, so replay still equals a fresh build.
