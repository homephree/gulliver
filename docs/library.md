# The library path, ids and parts

A schema or model reaches another **by id**, never by file path. The
analogy is a language's `import`: `import abc as xyz`, with a search path.
The **library path** says where to look; an **import** names an id and gives
it a local name.

```yaml
schemas: [default:@archlang, fhir:@fhir-r4]   # ids; `default` serves bare `type:`
imports: [hosp:@hospital]                       # a model, under the local name `hosp`
```

## Vocabulary

| term | meaning |
|---|---|
| **file** | a schema or model file. A *part* of an id. Never a lookup key. |
| **id** | the stable name of a thing — a schema or a model (separate id spaces). Stated in the file's header. |
| **part** | one file declaring that id. An id is the union of all its parts. |
| **library path** | an ordered list of entries selecting the candidate files. |
| **import** | brings an id into scope under a local name (its *label*). |
| **retraction** | deliberate removal, by id: `retract: [x]`. Finer: `unset:` (a property's values), `unlink:` (a link); `restore:` puts back. A schema may `retract:` a class or relationship type and `unset:` a property. |
| **merge** | combining the parts of an id: the union of what they say, a superset |
| **slot** | one value-holding place: an element's property (the element and the property name) |
| **collision** | one name declared by more than one part. Declarations merge; a clash in a single-valued slot is won by the later part |

## What the library path is

An ordered list of entries. Each is a **file**, a **directory** (the files
directly in it — not recursive) or a **glob** (`*`, `?`, `**`):

```
gulliver model hospital.model.yaml \
    --library schemas \
    --library 'models/hospital/**/*.model.yaml' \
    --library models/hospital/cyber-perimeter
```

Where the entries come from — the first present wins; they replace one
another rather than adding:

1. `--library <entry>` flags (repeatable) on any command that loads files;
2. a project file, `gulliver.yaml`, holding `library: [entries]`, found as
   the nearest ancestor of the working directory that has one (its relative
   entries are relative to it) — a scenario workspace is then a directory;
3. `GULLIVER_LIBRARY`, a path list in the platform's separator (like
   `PYTHONPATH`).

**Nothing else is searched.** The file named on the command line is always on
the library (it is what you asked for), but **its directory is not**: what else
is on the path is exactly what the entries above say. That makes `--library`
the way to cherry-pick — name the files, directories or globs you want — and
it means a file with its schemas beside it needs a flag (or a `gulliver.yaml`):

```
gulliver model hospital.model.yaml --library .          # everything in this directory
gulliver view schemas/uaf/ops.schema.yaml --library schemas/uaf/ops.schema.yaml
                                                         # just that part (given a flag, the
                                                         # project file is not consulted)
```

Remember a file is a part of its **id**: with a project file, `view
ops.schema.yaml` draws the whole schema the file belongs to; a `--library`
naming only some parts draws only those.

A file's **kind is its filename**: `*.schema.yaml` is a schema,
`*.model.yaml` a model, `*.viewpoint.yaml` a viewpoint (see `gulliver doc
viewpoints`) — likewise `.yml`, `.json`, and for schemas and models `.ttl`,
`.turtle`. A
directory entry quietly skips files with neither infix; a file or glob entry
that selects one is an error naming it (you asked for it by name). A
selected file that does not parse is an error naming it. A glob or directory
that selects **nothing** is harmless — list `profiles/**/*.schema.*` before there
are any profiles; `gulliver list` shows the entry with no files — but a path that
does not exist at all is an error (that is a typo).

**Order.** The library order is the entries in the order written; each entry
expands to its files **sorted by path** (component by component, bytes within a
component, so digits sort before capitals before lower case and no locale is
involved); hidden files are skipped; a file already selected is not selected
again. This order matters in one place only: when two parts put different
values in one single-valued slot, **the later part wins** (see "Merging parts"
below). So a glob such as `changes/*.yaml` appends whatever file is written
into it, and zero-padded names (`0007-…`) sort in the order they were made. A
file named on the command line comes last.

`gulliver list [--ids] [--library <entry>]...` prints the entries, what each
selected, and every id found with the files that make it up — which is how a
stale file anywhere on the path becomes visible.

## Sources: a place named once

*First released in 0.16.3.*

A project that builds on files kept somewhere else (a vocabulary in another checkout) names that place
once, in the project file, and its entries refer to it by name:

```yaml
# gulliver.yaml
sources:
  phase: {github: homephree/phase, version: v0.11.0}   # a repository at a version
  notes: {path: ../notes}                              # a directory, relative to this file

library:
  - "phase:schemas/core/*.schema.yaml"    # a path inside the source: a file, a directory or a glob
  - "models/*.model.yaml"
```

- An entry that starts with a declared source's name and a colon is read inside that source. It cannot
  leave it (no `..`, no path that starts at a root). Entries are still read in the order written.
- A source name is two or more characters (a letter or `_`, then letters, digits, `_` or `-`). An entry
  that names a source the project file does not declare is an error listing those it does.
- `--library` and `GULLIVER_LIBRARY` entries may name a source too; the sources themselves are declared
  only in the project file.
- **Reading another copy without editing the shared file.** A `gulliver.local.yaml` beside the project
  file (do not commit it) may give a declared source a directory (`sources: {phase: {path:
  ../my-phase}}`), and `GULLIVER_SOURCE_PHASE=<directory>` in the environment replaces it for one command
  (the name in capitals, `-` written `_`). The environment wins over the local file, which wins over the
  project file.
- `gulliver list` shows each source, where it is read from and who said so, and which entries read from
  it.

### A repository at a version: `gulliver fetch`

A source is a directory (`path:`), a GitHub repository (`github: owner/repo`) or any other git repository
(`git:` and an address `git` understands, or a directory holding one). A repository needs a `version:` — a
tag, a branch or a full commit id; there is no default.

```
gulliver fetch                 # every repository source of the project
gulliver fetch phase           # only that one
gulliver fetch --update        # resolve every version again (a branch may have moved)
```

- **`fetch` is the only command that uses the network.** It runs your own `git` (so it reaches whatever
  you can reach, private repositories included), and never asks for a password: if git would have to ask,
  the fetch fails and says so.
- It keeps a **read-only copy** of the repository's files at that commit, outside every project: under
  `$GULLIVER_CACHE` if set, else the platform's cache directory (`~/Library/Caches/gulliver`,
  `~/.cache/gulliver`, `%LOCALAPPDATA%\gulliver`). A copy is keyed by its commit, so two projects at the
  same version share one, and one is never changed after it is made. Links in the repository are not
  copied.
- It writes **`gulliver.lock`** beside the project file: for each source, the version asked for and the
  commit it resolved to. Commit the lock with the project. Everyone then reads the same commit, even where
  the version is a branch: a branch stays at the locked commit until `fetch --update`, which reports the
  commit it was at (`was:`).
- **Every other command reads the copy the lock names and nothing else.** If the lock has no entry for a
  source, records another version than the project file now states, or names a commit with no copy on
  this machine (a fresh checkout of the project), the command stops and says to run `gulliver fetch`.
- A source replaced by `gulliver.local.yaml` or `GULLIVER_SOURCE_<NAME>` is a directory, read as it is:
  no fetch and no lock are involved. That is how to work on the other repository and this project together.
- **Reports name the source, not the cache.** A file in a fetched copy is written
  `phase@v0.11.0:schemas/core/x.schema.yaml` in what a command prints (`list`, `--explain`, diagnostics),
  so a message reads the same on every machine. `list` gives each source's own directory once, as `root:`.

### The source's own library: `"phase:"`

An entry that is the source's name and a colon, with nothing after it, takes the files that the
`gulliver.yaml` at the source's root lists as its library: you need not know how the other repository is
laid out, and you get what its authors count as its library (which may be more than you want: examples
as well as schemas). Only its `library:` is read. Its `namespace_base` is not taken (yours applies to an
id that states no namespace, so a vocabulary meant to be shared should state its namespace). Its own
`sources:` are not followed, and an entry of its library that reads from one, or that points outside the
source, is an error telling you to name the paths you want instead.

The project file accepts `library`, `sources` and `namespace_base`; any other key is an error.

## An id is the union of its parts

Many files may declare one id — that is how a large vocabulary (FHIR) or a
large model (a hospital estate) is spread over files. Parts must **agree on
`namespace`** if they state one, and **union** on everything else
(`schemas`, `imports`, `log`, and the elements, relationships, classes and
enums they declare; what a part retracts applies in library order). A part that omits `namespace` takes the
one the others state; if none does, it is derived — see below.

An id is the unit you would **own, version or swap** — think tens of ids
(`hospital-estates`, `hospital-clinical`, `hospital-cyber`), each with many
parts, not one id per concept.

**Scenarios are different library paths, not different ids.** Put
`…/hospital/cyber-perimeter` on the path and every model importing
`@hospital` sees that part; put `…/cyber-in-depth` there instead and the same
models see that one, without being edited. Put one set on the path, not both
— alternatives that don't contradict structurally would simply union.

## Naming things on the command line

Every command that takes a path also takes an **id** or a **glob**:

```
gulliver schema @uaf-1-3                            # every part of that schema
gulliver model 'models/hospital/*.model.yaml'       # every id those files declare
gulliver view @hospital --format mermaid
gulliver schema @uaf-1-3 @archlang-lite             # several; one result each, separated by ---
```

A file means the id it is a part of. A bare word that could only be an id (letters, digits, `_`, `-`) and names no file here is the id
too: `gulliver view hospital` is `gulliver view @hospital`. `@id` is the explicit form and the way to force an id when a file of that
name exists. (Quote `'@id'` in PowerShell, where a bare `@` starts a splat, and keep `@id` in a code span in GitHub text, where it
is a user mention.) An id needs the library to find it
(`--library`, a `gulliver.yaml`, or `GULLIVER_LIBRARY`); an id that is both a
schema and a model needs `schema:@id` or `model:@id`. Quote globs so the shell
doesn't expand them first (an expanded list of files works too as targets). That
goes for `--library` as well: an unquoted `--library *.yaml` is expanded by the
shell into `--library a.yaml b.yaml …`, and only the first file is the library's —
the rest become extra targets (which is what `gulliver model` complains about when
one is a schema). Write `--library '*.yaml'`.

## `--explain`

`gulliver model <path> --explain` (and `check <path> --explain` in the REPL/
MCP) reports instead of checking: each id's files and the library entry that
selected each; every name declared in more than one place, as `identical`
(they union to what each says) or `conflict`; and, per `retract:`, `unset:`,
`unlink:` and `restore:` entry of a model or of a schema it uses, who
declared it, what it resolved to, which files asserted what it removed, and a
note when some of that came from a part other than the declaring one. A
conflict that `check` reports (two values for a single-valued property) also
names the files and values involved.

## Imports

`label:@id`, or `@id` (the label is then the id). The label is **your own
local name** for that one id:

- **One label, one id.** (Two labels for one id is fine.)
- **Scope is explicit, not transitive.** An import brings that id into
  scope; objects of ids reached only through it are not nameable unless you
  import them too. Checks and views still include the whole closure.
- **Own objects are bare.** A reference with no label is this file's own id
  (all its parts).
- `default` is reserved: the one `schemas:` entry that bare `type:`
  references resolve against.

Only the ids a command needs are *ingested*: from the file you named, the
models it imports (transitively), the schemas those name, and the schemas
those import. Every selected file is *read* (its header) to learn the ids at
all.

## Namespaces

A namespace may be left out. It is then derived from kind and id:

```
https://humphries.tech/<kind>/<id>#
    https://humphries.tech/model/hospital#svc      (an element)
    https://humphries.tech/schema/archlang#Node    (a class)
```

Every concept should resolve to a web entity where it can: the domain is one
we own, so an IRI can be dereferenced to describe what it names. The IRI is
absolute and ends in `#`, so label resolution stays pure concatenation. The
base is `https://humphries.tech` unless the project file says otherwise:

```yaml
# gulliver.yaml
library: ["schemas/**/*.schema.*", "models/**/*.model.*"]
namespace_base: "https://example.org/ns"   # → <base>/<kind>/<id>#
```

A published vocabulary should state its `namespace:` explicitly — renaming an
id changes every derived IRI.

## Retraction and collisions

- **Retraction** is by id and changes **the id that declares it**: retract
  something in one of `hospital`'s parts and `hospital` is different for
  everyone who imports it. It follows the library order: a part's
  retraction removes what the id's imports and its earlier parts say of the
  element, and what the same or a later part says stands, so retracting an
  element and declaring it again replaces it. A retraction does not reach
  back into the id it retracts from: a model importing both the retracting
  model and the original sees the thing again. A retract that matches
  nothing asserted before it is an error. `unset:` takes a property's
  values (or one of them) from an element that stays, `unlink:` takes one
  link, and `restore:` puts back what an earlier part took from an import;
  all three follow the same order and scope. So every change to a model can
  be written as a later part. See [`yaml-model.md`](yaml-model.md).
  A schema's `retract:` (a class or relationship type) and `unset:` (one
  property of one) follow the same order and scope: each schema id is folded
  into one resolved graph, its imports' first. See "Taking things away" in
  [`yaml-schema.md`](yaml-schema.md).
- **Merging parts** (`PHASE-13.md`). Loading another part of an id **merges** at the triple
  level: the result is the union of what the parts say, a superset (two parts that each describe
  element `y` give a `y` with all their properties, and nothing is lost by adding another part).
  A **slot clash** is where two parts put *different* values in one single-valued slot: the same
  element and the same property name, where the schema says the property holds one value
  (`maxCount 1`). The **later part in library order wins**, at that slot only; the rest of the
  element is untouched. A property that holds many values keeps every value. Two values in
  *one* part, and a conflict between constraints, are still violations `check` reports. Nothing
  disappears silently: `--explain` lists every `overwrites` entry (the element, the property,
  what was kept and from which file, what it replaced and from where). An id that imports
  another is later than what it imports, so it wins over it.

  Schemas merge the same way. A schema **slot** is a class and a property name: a later part that
  declares the same property of the same class (exactly the same names) **replaces** the earlier
  declaration, its range, `required` and `multivalued` (an identical redeclaration changes nothing).
  A property only one part declares is kept, so two parts that each declare a `Person` class give
  a `Person` with the superset of their properties; a relationship type's source and target
  classes are merged as a union. Imported schemas come before the schema that imports them, so a
  local schema can adjust a base one it imports. `--explain` lists `schema_overwrites`.

## Turtle files

A Turtle file has no header, so its id is its filename without the kind
infix and extension (`archlang-lite.schema.ttl` is `archlang-lite`). A
Turtle model cannot say which schemas it uses, so name them with `--schema
<id>` (resolved through the library, like any id).

## A file that will not parse

A library file that cannot be read (bad YAML, a value of the wrong shape) is **set aside** and the rest of the library is used. Which id it
belongs to cannot be known, since its header is what failed, so what happens next depends on the command:

- `view`, `query`, `describe`, `convert`, `list` **warn** (`warning: skipped <file>: <reason>`, on stderr from the command line, after the
  reply in a REPL, as a second block over MCP) and carry on. The exit status is 0.
- `check` and `test` **fail**, with the file's own diagnostics, so a pass always means the whole library was readable.
- `--strict` on any other command makes it fail the same way.
- In a REPL or MCP session, `load` refuses a file that does not parse (and any new diagnostic) but accepts a file while another is
  already broken; the ones still broken are listed as `still_failing`.

The file you name on the command line is always an error if it does not parse: you chose it.
