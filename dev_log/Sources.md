# A library entry that names a repository

**Status: built, first released in 0.16.3 (2026-12-11).** Named sources as directories, `name:path` entries, the local file and the
environment (S0, 0.16.1); `github:` and `git:` sources, `gulliver fetch`, the cache, `gulliver.lock`, branches and `--update` (S1,
S2 and the `git:` half of S5, 0.16.2); source names in reports and `"name:"` alone (S3, S4, 0.16.3). **Not built:** `fetch --prune`,
and a source path in other arguments (`gulliver test phase:tests/…`, open question 2). Asked for on 2026-12-10 from Gulliver Bench (its `DESIGN.md` §15, "For Gulliver"),
where it is marked "not to be done yet". This note is the design, so that it is ready when it is wanted. Roadmap item 23.

## 1 What is asked, and why

A project that builds on a published vocabulary reaches it today by a path to a checkout that somebody made by hand. The bench's
test project says:

```yaml
library:
  - "../../../phase/schemas/core/*.schema.yaml"
  - "models/*.model.yaml"
```

That has three faults:

1. **It only works where the checkout is.** A new person has to know to clone PHASe beside the project, at the right depth.
2. **It says no version.** The project is checked against whatever the checkout is on today. Nothing records which PHASe a model was
   written for, and two people can get different answers from the same project.
3. **The path is the layout of one disk**, written into a file the team shares.

What is asked: an entry in the library file gives a GitHub address and a version (a tag, a branch or a commit), like a line in a
manifest. Gulliver fetches it into a local copy and reads from there.

## 2 What it must not break

| rule | where it is stated | what follows |
|---|---|---|
| "Imports resolve by id through the library — never fetched." | `CLAUDE.md` | no command that reads the library may touch the network |
| A command's answer is a pure function of the library order and the files. | `PHASE-13.md`, invariants 1 and 2 | the same project file must select the same files every time, on every machine |
| The dependency set stays as it is (`view --serve` is `std::net`, not a crate). | `CLAUDE.md` | no HTTP, TLS or git crate |
| Library entries are plain strings, and a list of string-or-mapping is a trap. | `Retraction.md`, sections 9 and 10 | the repository is not written as a mapping inside `library:` |
| A library file is never written by a command. | `PHASE-9.md` | what a fetch learns goes in a file of its own |

## 3 The design

### 3.1 Sources are named once; entries refer to them

The project file gains one key. Each source has a name, where it is, and the version wanted. A library entry that starts with a
source's name and a colon is a path inside that source; everything after the colon is an entry as today (a file, a directory or a
glob).

```yaml
# gulliver.yaml
sources:
  phase: {github: homephree/phase, version: v0.11.0}

library:
  - "phase:schemas/core/*.schema.yaml"
  - "models/*.model.yaml"
```

- **`github: owner/repo`** is the only kind of source to begin with. `git: <url>` (any git remote) is the same mechanism and can
  follow; `path: ../phase` (a local directory under a name) would let a person work against their own checkout without editing
  every entry, and is the natural override (3.5).
- **`version`** is a tag, a branch or a full commit id. It is required: there is no default branch, because "whatever is newest" is
  fault 2 again.
- **The name** is a library label, with the same characters as an import label. An entry's prefix is looked up in `sources:`
  first, so `phase:…` is a source only if `phase` is declared; a Windows drive (`C:\…`) is never a declared source name, and a
  source name must be two characters or more to keep the two apart.
- **Order is unchanged.** Entries are still read in the order written, and a source's files sit where its entry sits. Library
  order is the history (`PHASE-13.md`), so a base vocabulary is listed before what builds on it, exactly as a path is today.
- **Flags and the environment** (`--library`, `GULLIVER_LIBRARY`) may use `name:path` too, resolved against the project file's
  `sources:`. A source cannot be declared on the command line; it is a property of the project.

**A source with no path.** `"phase:"` alone means the source's own library: the `library:` list of the `gulliver.yaml` at its root,
as that repository defines it. A project then need not know another repository's layout. A source's own `sources:` are not followed
(3.6).

### 3.2 Fetching is one explicit command

```
gulliver fetch [<source>...] [--update]
```

- It is the **only** command that uses the network. Every other command reads the local copies and nothing else.
- It runs the user's own `git` (`git clone` / `git fetch` of one commit, shallow). No crate is added, and the user's existing
  credentials (a credential helper, an SSH key) are used as they stand, so a private repository needs nothing new from Gulliver.
  Without `git` on the path the command says so.
- A command that needs a source that has not been fetched **stops** and says which source, at which version, and to run
  `gulliver fetch`. It does not fetch for itself, and it does not go on without the source (a missing base would otherwise show as
  a hundred undeclared types).
- With no arguments it fetches every source that is not already present at its locked commit. `--update` resolves each version
  again (3.3).

### 3.3 What a version resolved to is written down

A tag or a branch is a name for a commit, and a branch moves. `gulliver fetch` writes what each version resolved to in
`gulliver.lock`, beside the project file:

```yaml
# gulliver.lock — written by `gulliver fetch`; commit it with the project
sources:
  phase:
    github: homephree/phase
    version: v0.11.0
    commit: 3f9c2e1a…          # the full id
```

- Reading the library uses the **commit in the lock**, never the name. So the same project and lock select the same files on
  every machine, which is the replay guarantee carried across the network.
- A lock entry whose `github` or `version` no longer matches the project file is stale: commands stop and ask for
  `gulliver fetch`, which resolves the new version and rewrites the entry.
- `gulliver fetch --update` resolves every version again. For a tag or a commit nothing changes; for a branch the commit moves,
  and the command says from what to what. A tag that has moved (somebody re-tagged) is reported and needs `--update` to accept.
- The lock is the one file a command writes beside the project. The project file itself is still never written.

### 3.4 Where the copies are kept

```
<cache>/sources/github.com/<owner>/<repo>/<commit>/     the tree at that commit, read and never written
```

`<cache>` is `$GULLIVER_CACHE` if set, else the platform's cache directory (`~/Library/Caches/gulliver`, `$XDG_CACHE_HOME/gulliver`
or `~/.cache/gulliver`, `%LOCALAPPDATA%\gulliver`). Keyed by commit, so two projects at two versions of one repository do not
disturb each other, and a copy is never updated in place: a new commit is a new directory. Files are made read-only after the
fetch. Nothing is removed automatically; `gulliver fetch --prune` (later) removes commits no lock on this machine names.

The copy is a plain tree, not a git repository: after the fetch the `.git` directory is not kept. Only the files matter, and a
later command cannot be confused by a checkout's state.

### 3.5 Working against a local checkout

A person changing PHASe and a project together needs the project to read their checkout, not the fetched copy. Two ways, both
without editing the shared project file:

- `GULLIVER_SOURCE_<NAME>=<directory>` in the environment (here `GULLIVER_SOURCE_PHASE=../phase`) replaces that source with a
  directory for this process.
- A `gulliver.local.yaml` beside the project file, not committed, with a `sources:` that overrides by name:
  `phase: {path: ../phase}`.

Either way every report says so (3.7), since the answer no longer comes from the stated version.

### 3.6 What is not followed

A fetched repository's own `sources:` are **not** fetched or read. If PHASe one day built on another repository, the project that
uses PHASe states that source itself. Reasons: one place says every version in play (the project's file and its lock); no solver
for two versions of one repository; and an import that no source supplies is already a clear error ("no file on the library path
declares @x"). This is the manifest of a project, not a package manager.

### 3.7 Reports

- `gulliver list` and `--explain` show a source's files as `phase@v0.11.0:schemas/core/class.schema.yaml`, with the commit in the
  listing's header for each source, not the cache path. A source replaced by a local directory (3.5) is shown as
  `phase@(local ../phase)`.
- Diagnostics that name a file use the same form, so a message can be read on another machine.
- `gulliver list` gains a `sources:` block: each name, where it is, the version asked for, the commit locked, and whether the copy
  is present.

## 4 What it changes in the code

| where | what |
|---|---|
| `library.rs`, `ProjectFile` | `sources: BTreeMap<String, Source>`; `expand` resolves a `name:` prefix to the source's directory before globbing; `LibraryEntry` keeps the source it came from, for reports |
| a new `sources.rs` | reading and writing `gulliver.lock`; the cache path; `fetch` (running `git`); the stale and missing checks |
| `command.rs` | the `fetch` command, in the one command table (CLI, REPL, MCP) |
| `explain.rs`, `library::list` | the display form of a source's files |
| `docs/library.md` | a section on sources |

Nothing changes below the library: an index of ids, parts, the fold, the store. A source is only another way of saying which files.

**MCP and the REPL.** `fetch` is a command like any other, so an agent can be allowed or refused it by the host's ordinary
permission for a tool that reaches the network. Nothing else an agent calls can.

## 5 Order of building

| step | what | proves |
|---|---|---|
| S0 | **done 2026-12-11 (0.16.1).** `sources:` with `path:` only, and `name:path` entries | the naming and the override, with no network: `../../../phase/…` becomes `phase:…` |
| S1 | **done 2026-12-11 (0.16.2).** `github:` with a tag or commit; `gulliver fetch`; the cache; `gulliver.lock`; the missing and stale errors | PHASe at a stated version with no hand-made checkout |
| S2 | **done 2026-12-11 (0.16.2).** branches and `--update`; the moved-tag report (`was:`) | a moving version that still replays |
| S3 | **done 2026-12-11 (0.16.3).** reports: `list`, `--explain`, diagnostics | a message that reads the same on another machine |
| S4 | **done 2026-12-11 (0.16.3).** `"name:"` alone (the source's own library) | a project that does not know the other repository's layout |
| S5 | `git:` for other remotes (**done, 0.16.2**: the tests need a remote that is not GitHub); `--prune` | not GitHub-only; the cache does not grow for ever |

S0 is useful by itself and carries no risk. S1 is the feature asked for.

## 6 Open questions

1. **The bench runs no git commands** (its `DESIGN.md` §4.5). If the bench offers "fetch" and calls Gulliver's, it runs `git` at
   one remove. Either the bench only reports a missing source and the person runs `gulliver fetch` in a terminal, or the bench's
   rule is read as "the bench does not version the project with git", which fetching a read-only copy does not touch. Proposed:
   the second, with the fetch always a visible, named action.
2. **Other assets.** Gulliver's library reads schemas, models and viewpoints. `gulliver test` takes its files as arguments, and
   the bench has texts and legends of its own. Should a source's path be usable wherever a path is written (`gulliver test
   phase:tests/*.test.yaml`; the bench's `tests:` and texts)? Proposed: yes for Gulliver's own arguments, by the same
   resolution; the bench decides for its own files, using Gulliver's resolver.
3. **Is `git` the right fetcher?** The alternative is GitHub's archive of a commit over HTTPS, which needs a TLS crate or `curl`,
   and a token for private repositories. `git` is already on every machine that has a checkout and already has the user's access.
   Proposed: `git`.
4. **Should the lock be optional for tags and commits?** They do not move (in principle), so the lock adds nothing until a branch
   is used. Proposed: always written, so there is one rule, and a re-tagged release is noticed.
5. **Licensed sources.** A fetched copy lives outside every repository, so nothing licensed is copied into a project. Is there any
   case where the fetch itself should be refused (a source the project's licence notes forbid)? Proposed: not Gulliver's business.
6. **A subdirectory as the source's root** (`{github: owner/repo, version: v1, root: schemas}`), so entries are shorter. Proposed:
   leave out until asked for.

## 7 What building S0 found

- **The project file now refuses a key it does not know.** It used to ignore one, so a misspelt `sources:` (or `library:`) would
  have been silently dropped. Every project file in use (PHASe, laputa, the bench's Corner Clinic, Explorer) has only `library` and
  `namespace_base`.
- **A source entry cannot leave its source**: no `..` and no absolute path after the colon. Otherwise a source would be a second
  way to write any path, and a fetched copy (S1) could be used to reach outside itself.
- **A prefix that is not a declared source** is an error only when it could be a name (two characters or more, a label, not
  `scheme://`) and no file of that literal name exists. So a Windows drive and a file with a colon in its name still work.
- **The local file may replace a declared source and cannot add one**: an entry in the shared library could not use a source that
  only one person has.
- **A source declared in the environment for a name the project does not declare is ignored**, since the variable may be set for
  another project.

## 8 What building S1 and S2 found

- **Open questions 3 and 4 are settled as proposed**: the fetcher is the user's `git`, run with `GIT_TERMINAL_PROMPT=0` so it
  fails where it would ask; the lock is always written.
- **A copy is made by a shallow fetch of the commit**, then of the version by name, then of everything, whichever first has the
  commit: a server need not serve a commit that no name points at, and a branch that has moved no longer has the locked commit at
  its tip. The `.git` directory is dropped, the files are made read-only, and the copy is moved into place in one rename.
- **Links in a repository are not copied.** A link could point anywhere on the machine, and a source must not be a way out of
  itself.
- **The address and version are handed to git as arguments**, so one that starts with `-`, has white space, or has `::` (git's
  way of naming a transport helper, which runs a program) is refused when the project file is read.
- **The lock is not read by Gulliver's own loader**, which goes by a file's extension. It is YAML all the same.
- **`fetch` leaves the lock alone if nothing changed**, and drops the entry of a source the project no longer declares as a
  repository.
- **A local file or the environment replaces a repository with a directory only.** A different version belongs in the project
  file, where the lock can follow it.
- **A relative `git:` address is relative to the project file**, like `path:`.
- **In a session (`gulliver` with no arguments, or the MCP server) `fetch` does not reload the library.** A session whose library
  could be read had its copies already; one that could not start has to be started again after the fetch.
- **Checked against the real thing**: a scratch copy of the bench's Corner Clinic library, with `phase: {github: homephree/phase,
  version: v0.11.0}` and the entry `phase:schemas/core/*.schema.yaml`, fetched commit `44339e0` and checked clean (25 elements),
  with no sibling checkout involved. The bench's repository was not changed.

## 9 What building S3 and S4 found

- **Source names in reports are put in where a command's output is rendered** (`Output::render` and `text` in `command.rs`, through
  `sources::shown`), not at each of the many places a path is written. The roots of the fetched copies a process has read are
  remembered, and `<root>/` becomes `name@version:`. A directory source is left as its path: it is a place on this machine. The
  copy's own directory, which `list` gives as `root:`, has no separator after it and is left alone. Warnings printed to standard
  error are not rewritten.
- **`"name:"` alone reads only `library:` from the source's `gulliver.yaml`.** Its `namespace_base` is not taken, since a project
  has one base. So an id in the source that states no namespace gets a different namespace here than in its own repository. PHASe's
  core schema states its namespace (`https://humphries.tech/phase#`), so it is unaffected; a vocabulary meant to be shared should.
- **An entry of the source's library that leaves the source or reads a source of its own is an error**, not skipped: half a
  library would be worse than a message saying to name the paths.
- **Checked against PHASe v0.11.0**: `"phase:"` gave PHASe's whole library (its schemas, viewpoints, examples and problem models),
  and Corner Clinic still checked clean. For the bench, the explicit `phase:schemas/core/*.schema.yaml` is the better entry: it
  wants only the core.
- **Windows found one fault in S0**: `base:/etc` has a root and no drive there, so it is not "absolute", and joining it left the
  source. An entry after the colon is now refused if it starts at any root.
