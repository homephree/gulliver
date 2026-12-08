# Retraction in order, finer retraction, and retraction in schemas

**Status: done.** R0 and R1 released in 0.14.8 (2026-11-29); R2 and R3 in 0.14.10 (built 2026-12-01), written as `unset:`, `unlink:` and
`restore:` (section 9); R4 and R5 in 0.15.2 (2026-12-08), with the changes to section 4 listed in section 10. Versions are the release
tags that first carry each step. It changes one rule of `PHASE-13.md` (§5, "retract wins") and invariant 5.

## 1 What happens today (0.14.7, each case run)

| case | result |
|---|---|
| a change set retracts `base:x` | `x` is gone from the change set's view; relationships still pointing at it are reported as dangling |
| a part of an id retracts `x`, and the same or another part asserts `x` | `x` is gone, whichever file comes first |
| a file retracts its own only declaration of `x` | `x` is gone, silently |
| an importer retracts `base:x` and declares its own `x` | works, but the new `x` has the importer's IRI; nothing that pointed at the old one follows |
| a schema file says `retract:` | parse error (unknown field) |
| a model says `retract: [default:SomeClass]` | error: retract labels come from `imports:`, not `schemas:` |

The rule behind the first four: an id's resolved graph is *merge everything, then remove everything retracted* (`Workspace::materialise_view`,
`change_set::resolve_retractions`). The retract lists of an id's parts are unioned in the header, so the position of a retraction in the
library order is lost before it is applied.

## 2 What cannot be said, and who needs it

Gulliver Explorer keeps a line of work as operations and writes them as later parts (its `docs/SERVER.md`, "Lines" and "What building
it found"). Three operations have no part that says them, so a line that does any of them holds that model's file whole and stops
following main for that model:

1. **Take one value away** from a many-valued property of an element that stays.
2. **Take one link away** (`links:` entries have no id, so they cannot be retracted).
3. **Lift a retraction** ("Keep Ward 22 open": Home First retracts the ward, the what-if puts it back).

The same gap is why Explorer's main line rewrites each model's one file instead of appending accepted operations as change parts, which is
what its architecture (§3) planned and what `PHASE-13.md` promises ("a change is a file; writing a file appends it"). The notebook's change
files (`changes/0007-…`) have the same limit.

Two more, not from Explorer:

4. **Replace an element keeping its identity.** Today a replacement needs a new name, and every relationship to the old one has to be
   re-pointed.
5. **A profile that narrows a schema** ("this programme does not use `BusinessActor`"; "this property is not allowed here").

## 3 The change: an id is a fold over its parts, statement by statement

`PHASE-13.md` already says the state is a fold over library order, and already lets a later part win a single-valued slot. Retraction is the
one rule that ignores order. Make it obey it.

```
resolve(X):
    g := the merge of resolve(I) for each import I of X          # unchanged
    for each part P of X, in library order:
        for each restore in P:   put back into g every triple of that subject that resolve(I) holds
        for each retract in P:   remove the matching triples from g          (an entry that matches nothing asserted before P is an error)
        merge P's assertions into g                                          (slot overwrite as today)
    return g
```

Within one part the order is fixed: restore, retract, assert. So a part that retracts `x` and declares `x` **replaces** it.

| case | today | proposed |
|---|---|---|
| part 2 retracts `x` and re-declares it | gone | replaced: only part 2's `x`, same IRI, relationships to it still hold |
| part 1 retracts `x` (declared nowhere before it), part 2 asserts `x` | gone | error: the retraction matches nothing before it |
| part 1 asserts `x`, part 2 retracts it, part 3 asserts it | gone | present (part 3's) |
| a file retracts `x` and is the only one to declare it | gone, silently | error: the retraction matches nothing before it |
| an importer retracts `base:x` | gone from the importer | the same |
| a model imports both the retracting model and the original | sees `x` | the same (a retraction still changes only the id that declares it) |

Invariant 5 becomes **"the last statement wins"**: an element is absent exactly when the last part to mention it retracted it.
Invariant 3 (order) gains a clause: reordering two parts also changes the result where one retracts what the other asserts, and
`--explain` names those elements.

### Finer retraction

**As built this is written differently: `unset:` and `unlink:` lists beside `retract:`, not mappings inside it. See section 9.** The
proposal was:

A `retract:` entry is either an id, as now, or a mapping that names less than the whole element:

```yaml
retract:
  - ward-22                                                  # the whole element (unchanged)
  - {id: ward-22, property: tags}                            # every value of one property
  - {id: ward-22, property: tags, value: escalation}         # one value
  - {id: "base:summary-service", property: serves, target: "base:ward-22"}   # one link
restore:
  - base:ward-22                                             # undo an earlier part's retraction of an imported element
```

- `id` and `target` are ids (bare or `label:id`), `property` a schema property name (bare or `label:name`): the same resolution as
  `links:`. No query-style retraction; every entry names exactly the triples it removes.
- `restore` applies only to something the id imports and an earlier part of the same id retracted (whole or in part). To bring back
  an element of the id's own, declare it again. A restore that undoes nothing is an error, like a retract that matches nothing.
- A retraction of a single-valued property followed by a new value in the same part is just an overwrite; allowed, not needed.

With these, every Explorer operation (add, set, link, unlink, remove, retract, restore) is a part, and so is every notebook change.

### What does not change

- A part graph is still compiled from one file and never edited; the retract and restore lists stay in the part's header.
- A resolved graph is still a pure function of the library order and the files, so replay, idempotence, atomic load and early cutoff
  (invariants 1, 2, 6, 7) hold as stated. Cutoff is still by the hash of the resolved graph.
- Scope: a retraction changes the id that declares it and nothing upstream.
- Dangling references are still reported by the check, not repaired.

### What it costs

- **A behaviour change.** A library that today relies on "retracted whatever later files say" resolves differently. I know of no such
  file: the fixtures, PHASe and Explorer's overlays all retract in the last part that mentions the element. An audit of the libraries
  (as was done for schema slot overwrite) comes first, and `--explain` reports every element whose presence depends on the new rule.
- **Implementation.** `materialise_view` becomes a loop over parts instead of one set difference; `slot_overwrites` already works in
  graph order. The header keeps retractions per part, not unioned. `retractions` (the command) reports, per entry, the part, what it
  removed, and whether a later part put it back.
- **Fold cost.** One pass per part instead of one per id. Compaction (Explorer's K6: folding ordered parts into one) becomes
  straightforward, since the fold's result for a prefix of parts is itself a valid single part.

## 4 Retraction in schemas

**As built (section 10):** `retract:` takes classes and relationship types and `unset:` a property, as separate lists; enum values
cannot be retracted; a model that names a base as well as a profile of it sees the base through the profile; a property taken away
leaves a warning, not an error. The proposal was:

A schema id is built from parts and imports, like a model id, but has no `retract:`. Proposed: the same statement, the same fold,
the same scope rule.

```yaml
id: northvale-profile
imports: [archlang-lite]
retract:
  - BusinessActor                                   # a class
  - serving                                         # a relationship type
  - {class: ApplicationComponent, property: name}   # one property of a class
  - {enum: Priority, value: low}                    # one enum value
classes:
  - name: Clinician                                 # a replacement, if wanted
```

- **Scope.** `northvale-profile` lacks `BusinessActor`; `archlang-lite` is unchanged. A model whose `schemas:` names the profile cannot use the
  class; a model that also names `archlang-lite` directly has it again. This is the model rule, unchanged.
- **Replace in order** works as for models: retract a class and declare it again in the same or a later part, and the new declaration
  stands alone. That is cleaner than today's slot overwrite when the wish is "this class, and only these properties".
- **What is left pointing at it** is reported, not repaired, exactly as a dangling relationship end is in a model:
  a class that `extends` a retracted class; a relationship type whose only source or only target was the retracted class (if others
  remain, the retracted one simply leaves the list); a property whose range was a retracted class or enum.
- **Models** need no new rule. An element of a retracted class fails the check with the existing "type is not declared" message, plus a
  note that the class was retracted and by which file. Retracting a property makes values of it an error under the existing closed-shape rule.
- **A model cannot retract schema things.** `retract: [default:BusinessActor]` stays an error. Narrowing a schema is a schema's job
  (a profile), so there is one place to look.

**The work this needs first.** Models have one resolved graph per id; schemas do not. A command takes the closure of the schema ids
a model names and compiles shapes from their part graphs (`schema_closure`, `shapes_for`). Schema retraction needs a resolved graph
per schema id, built by the same fold, with shapes compiled from that. This is the larger part of the schema work, and it would also
make the existing schema slot overwrite and the model fold one mechanism.

## 5 Weighing it against the plan

- **`PHASE-13.md`.** This completes its idea; it does not replace it. "A change is a file" was true for adding and overwriting and false
  for taking away. One rule (§5) and one invariant (5) are rewritten; the other six invariants and the load procedure stand.
- **Explorer.** Its SERVER.md says: "If Gulliver gained a way to retract a link or a value, every line would be a part; nothing else here
  would change." Finer retraction and `restore` are that. They also let main be base parts plus accepted change parts, as its
  architecture first planned, which removes the whole-file rewrite and the special case of a line that "holds a model whole".
  Schema proposals in Explorer only *extend* the programme's profile, so schema retraction is not needed there yet.
- **Public release.** The repository went public on 2026-11-29. This is a change to what files mean, so it belongs in a minor version
  with a note in the release, and the docs (`yaml-model.md`, `library.md`) currently state the opposite ("you cannot retract and replace
  within an id").
- **Risk.** Order now decides presence, not only values. That is more to reason about; the answer is the same as for slot overwrite:
  `--explain` and `retractions` say which part decided, for every element where order mattered.

## 6 Order of building

| step | what | proves |
|---|---|---|
| R0 | **done 2026-11-29.** audit the libraries for a retraction that a later or same part re-asserts: 190 model files, 133 ids, 22 `retract:` entries across Gulliver's tests and docs, PHASe, laputa, Explorer, healthcare and gulliver-nb; none re-asserts (as an element, a relationship or a `links:` source) what its id retracts. Not covered: parts Explorer writes at run time | the behaviour change touches nothing in use |
| R1 | **done 2026-11-29 (0.14.8).** the ordered fold for whole-element retraction; retract-and-replace; the self-retraction error; `--explain` and `retractions` updated; replay tests | the table in section 3 |
| R2 | **done 2026-12-01 (0.14.10).** property, value and link retraction, as `unset:` and `unlink:` | Explorer's unlink and clear as parts |
| R3 | **done 2026-12-01 (0.14.10).** `restore:` | Explorer's "Keep Ward 22 open" as a part |
| R4 | **done 2026-12-08 (0.15.2).** a resolved graph per schema id | one fold for schemas and models; no behaviour change |
| R5 | **done 2026-12-08 (0.15.2).** `retract:` and `unset:` in schemas | section 4, as changed in section 10 |

R1 to R3 are useful without R4 and R5, and are what Explorer is waiting for.

## 7 Open questions

1. ~~Should retract-and-replace in one file be allowed?~~ **Decided 2026-11-29: allowed.** A part that retracts `x` and declares `x` replaces it.
2. Should restoring something that a *later* part then retracts again be reported? Proposed: no, it is just order.
3. Is `restore` the right word, given Explorer already uses it for the operation? Proposed: yes, for that reason.
4. ~~For a relationship type that loses its last source or target class: an error, or the type is retracted with it?~~ **Built
   as proposed: an error of the schema that retracted the class, naming the file.**
5. Does anyone need a model to narrow a schema for itself alone, without a profile? Proposed: no.
6. Two side findings from testing, separate from this design: one unparseable schema file on the library path fails every `model`
   command (while `query` only warns); and the silent self-retraction, which R1 turns into an error.

## 8 What building R1 found

- **Two parts may retract the same element.** The first rule written ("an entry must match something still standing") made a second
  retraction of the same element an error. Explorer's Northvale workspace does exactly that when its main file is read beside the example
  parts, so the rule is now "must match something asserted before this part, retracted since or not". A typo and a self-retraction are
  still errors.
- **As built**, the fold is not a loop that edits a graph. For each retracted subject it records the position of the last part that
  retracts it (`change_set::retraction_bounds`); a triple survives when the graph that asserts it is at or after that position. The result
  is the same as the fold in section 3, in one pass, and slot overwrite ignores what was retracted before it could clash.
- **Checked against the libraries.** The model summary and every non-blank-node triple of the resolved view were compared between the
  0.14.7 release and this build for 117 model files (PHASe, laputa, Explorer, healthcare): identical for all of them.
- `retractions` and `--explain` report one row per entry per declaring file, count only what stood before that file, and note when the
  element is declared again ("replaced, not removed").

## 9 What building R2 and R3 found

- **The finer entries are lists of their own, not mappings inside `retract:`.** A list that holds either an id or a mapping has to be
  read without telling the YAML reader which to expect, and it then types a plain scalar itself: `retract: [y]` arrives as the boolean
  `true` and the text is gone (the same for `n`, `yes`, `no`, `on`, `off`). Three existing tests retract an element called `y`. Rather
  than make such ids need quotes in `retract:` only, `retract:` stays a list of ids, byte for byte, and the finer forms are:

  ```yaml
  retract: [ward-22]                                             # whole elements (unchanged)
  unset:
    - {id: ward-22, property: tags}                              # every value of one property
    - {id: ward-22, property: tags, value: escalation}           # one value
  unlink:
    - {source: "base:summary-service", property: serves, target: "base:ward-22"}   # one link, written as `links:` writes it
  restore: ["base:ward-22"]
  ```

  Each list is the opposite of one way of asserting: `retract` of declaring an element, `unset` of `properties:`, `unlink` of `links:`
  and `references:`. An `unlink:` entry is the `links:` entry that made the link, unchanged.
- **One mechanism.** Every statement is a subject, an extent (whole, property, value, link) and the position of its part
  (`change_set::fold`). A triple asserted by graph `j` is present when, reading the subject's statements at positions after `j` in order,
  the last one that covers it is not a retraction; a restore covers the triples the imports assert. R1's "bound" is the case where every
  statement is whole.
- **`restore` takes ids only**, and puts back everything the imports say of the element, whatever was taken (whole, a value, a link).
  Putting back one value or one link needs no restore: assert it again. It does not bring back what this id's own earlier parts added.
- **A restore must have something to undo**: an earlier part (not the same one) that retracts, unsets or unlinks the element. As with
  retraction, a repeated restore is allowed; it is not required that the element is still missing.
- **A bare `property` resolves under the default schema**, as in `links:`, not under the element's type as an element's own
  `properties:` key does: the entry does not know the type, and resolution stays string concatenation. Write `label:name` for a property
  of another schema.
- **`value` matches the literal's text**, whatever its datatype. `unset` without a value takes every value of the property, links
  included.
- Open question 2 (report a restore that a later part retracts again?): built as proposed, not reported; `retractions` does say of a
  retraction that a later part restored it.
- **Checked**: `gulliver model` gives the same output as the 0.14.7 release for the 61 tracked model files of PHASe, Explorer,
  healthcare and laputa.

## 10 What building R4 and R5 found

- **R4: one resolved graph per schema id** (`workspace/schema_fold.rs`). When a schema id is loaded it is folded: the resolved graphs
  of what it imports, then its own parts in library order, with slot overwrite and retraction applied. It is materialised twice:
  `gulliver:schema/<id>/resolved` (with its imports; what `view`, `query`, the canonical dump and checking a model read) and
  `gulliver:schema/<id>/own` (what its own parts leave standing; what `schema` reports on). A model's shapes are the resolved graphs of
  the schemas it names, merged. Schema slot overwrite and the model fold are now one mechanism, as section 4 hoped.
- **No behaviour change from R4**, checked: `schema`/`model`, `view`, `model --explain` and a triple count by `query` give the same
  output as the 0.15.1 release for every tracked schema and model file in PHASe, Explorer and laputa (341 comparisons). The order in
  which `schema` lists a schema's types had changed (they came from one graph, not part by part) and was put back.
- **A model that names a base as well as a profile of it sees the base through the profile.** Section 4 said such a model "has it
  again". But a model can only write `arch:Component` if its `schemas:` names `arch`: `schemas:` does not give labels for a named
  schema's imports (`profiles.md`). Under the proposed rule, a profile could never narrow a vocabulary that a model writes names from.
  So a named schema that another named schema imports gives the model a label and nothing else (`model_schema_roots`). Two profiles of
  one base still union as models do: what either leaves is there.
- **Separate lists again.** `retract:` holds names (classes and relationship types), byte for byte as in a model; `unset:` holds
  `{class, property}` mappings (`relationship:` is the same key). The same reason as section 9: a list of name-or-mapping makes the
  YAML reader type plain scalars itself.
- **Names resolve as everywhere in a schema:** bare is this id's own, `label:Name` an import's. Section 4's example retracted a bare
  `BusinessActor` from an import; it is written `arch:BusinessActor`. A bare name that an import declares gets an error saying how to
  write it. A bare `property` in `unset:` is one declared in the class's own schema.
- **Enum values cannot be retracted.** An enum has no declaration of its own in the compiled schema: its values are compiled into
  `sh:in` on each property whose range it is, in the file that declares the enum, and nothing records which enum a list came from.
  Retracting a value would mean rewriting those lists. An entry naming an enum is an error that says so and suggests unsetting the
  properties instead.
- **What is left pointing at a retracted class is reported against the schema that retracted it**, naming the file: a class that
  extends it, a property whose range it was, a relationship type left with no source or target class (open question 4). That holds
  for classes of the import too, which the profile's own check would not otherwise look at. A relationship end that lists other
  classes keeps them, and the retracted one is skipped by the check; the compiled `sh:or` list is not rewritten, which is harmless,
  since no conforming element can have a retracted type. A model element of a retracted type fails with the usual "undeclared type"
  and the file that retracted it.
- **A property taken away is a warning, not an error.** Section 4 said values of it would fail "under the existing closed-shape
  rule"; there is no such rule. Shapes are open, and an undeclared key has been a warning since 0.14.2.
- **Found in passing:** `yaml-schema.md` showed an importer replacing a base's property by declaring `name: base:Option`. A class name
  cannot be qualified (it never compiled), so an importer cannot overwrite an import's property; a part of the same id can. The
  example now shows that, and points at `unset:` for narrowing.
- **Reporting.** `retractions` and `--explain` list a schema's entries beside the models', with `schema:` where a model's have
  `model:`, kind `class`, `relationship` or `property`, and the file that declared each removed triple (through an import's resolved
  graph to the part that declared it).
