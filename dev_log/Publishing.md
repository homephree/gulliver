# Publishing: IRIs that resolve, and making Gulliver and PHASe public

**An outline. Nothing here is built or done, and nothing is decided until the user says so.** Written 2026-11-09. It answers two questions:
what should the root namespace be so that the links in a model resolve to real pages on the web, free and without a paid build; and what
has to happen before the `gulliver` and `phase` repositories can be made public.

## 1 What we want, and what we do not

- A reader who meets `https://humphries.tech/phase#Option` (in a Turtle file, a query result, a view) can paste it in a browser and land on
  a page that says what `Option` is.
- No server to run and no paid build service. Static files, served free by GitHub Pages.
- Identity is separate from location: the IRI never contains a repository name, a branch or a file extension, so moving the hosting does
  not change a single IRI.
- The source repositories can stay private or become public independently of what is published.

Not wanted: IRIs of the form `https://github.com/homephree/<repo>/...`. GitHub serves no data at that path (its real paths are
`.../blob/<branch>/<file>`, which are web pages about a file, not the resource), the repositories are private so nothing resolves for a
stranger, and the IRI would be tied to a repository name that can change.

## 2 What Gulliver does today

- Default root: the constant `DERIVED_NAMESPACE_BASE = "https://humphries.tech"` (`src/model/workspace.rs`). An id that states no
  `namespace:` gets `<base>/<kind>/<id>#`, so `https://humphries.tech/model/<id>#` and `https://humphries.tech/schema/<id>#`.
- Per project: `namespace_base:` in `gulliver.yaml` replaces the base (`docs/library.md`). The bowtie project sets
  `https://humphries.tech/bowtie`.
- PHASe's schemas state `namespace: "https://humphries.tech/phase#"` explicitly.
- The example in `docs/library.md` and a unit test in `src/model/library.rs` use `https://github.com/homephree/laputa` as the base. That
  produces IRIs that do not resolve, so it is a poor example.

The shape is already right: **one document per id, elements as fragments**. A fragment is never sent to a server, so a client fetches the
document at the namespace with the `#` removed. One static file per schema or model is exactly what static hosting does well.

## 3 The recommendation

1. **Keep the root `https://humphries.tech`** (or a subdomain of it, see the open questions). It is a domain you own, so the IRIs are yours
   for good, and the compiled-in default does not need to change.
2. **Serve it from GitHub Pages with a custom domain.** Cost: nothing beyond the domain. DNS: one `CNAME` record pointing the host name at
   `homephree.github.io`; a `CNAME` file in the Pages repository; GitHub issues the HTTPS certificate.
3. **Publish into a small public repository** (working name `homephree/ns`) that holds only generated files. Pages for a private
   repository needs a paid plan, and a separate output repository means the sources can stay private and you choose what is published.
4. **Fallback if the domain cannot be used:** `w3id.org`. A pull request to their repository adds a permanent redirect from
   `https://w3id.org/homephree/...` to the Pages URL, so the hosting can change later without changing any IRI.

An alternative to a separate output repository: each source repository publishes its own Pages site, and with a custom domain on the
organisation's site the project sites appear under `<domain>/<repo>/`. That fits PHASe (`/phase`) but not generated model IRIs
(`/model/<id>`), which have no repository of their own. So: one output repository, one place to look.

## 4 The IRI scheme

```
https://humphries.tech/<kind>/<id>#<name>          derived, where the id states no namespace
https://humphries.tech/phase#<name>                stated, as PHASe does
        └─────────┬──────────┘ └──┬──┘
        the document published    the element, class or property: an anchor on that page
```

**The rule the publish step follows:** for every schema and model in a library, take its namespace, remove the `#`, and publish a page at
that path. Consequences:

- A namespace whose host is not ours (an imported third-party schema) is not published, and is not an error.
- Two different ids with the same namespace, or two namespaces that map to the same path, is an error (it would overwrite).
- Parts of one id share a namespace and are published as one document. That is what an id is.
- A namespace that does not end in `#` (a slash namespace) is allowed by Gulliver today; the first version of the publish step refuses it
  and says so, because the page for `.../x/y` would collide with the page for `.../x`.

**What the IRI returns.** Static hosting cannot choose a format from the request, so the IRI returns the human page, and the page links to
the data:

```html
<link rel="alternate" type="text/turtle" href="phase.ttl">
<link rel="alternate" type="application/yaml" href="phase.schema.yaml">
```

A tool that wants Turtle follows the link, or asks for the `.ttl` name directly. Content negotiation would need a server or the `w3id.org`
redirect rules; it is not part of the first version. (Check what content type GitHub Pages sends for `.ttl`; some tools care.)

**Stability.** The IRI never changes and always shows the current published version. A pinned snapshot is kept under `v/<tag>/`, and the page
says which version and commit it shows.

## 5 The published tree

```
homephree/ns            (public; Pages from the main branch, root folder; no build)
├── CNAME               the host name, e.g.  ns.humphries.tech
├── .nojekyll           serve files as they are
├── index.html          everything published: kind, id, version, links
├── 404.html            says "nothing is published at this path", links to the index
├── phase/              https://humphries.tech/phase#...
│   ├── index.html      the page (section 6)
│   ├── phase.ttl       Turtle for the whole schema (the parts merged)
│   └── phase.schema.yaml   the merged source, for reading
├── schema/<id>/        derived namespaces, same four files
├── model/<id>/         same, plus the drawing:  view.html
└── v/<tag>/...         snapshots: the same tree under a tag, written once and never changed
```

`index.html` in a folder is what makes `/phase` and `/phase/` resolve; Pages serves it at both.

## 6 One page, for a schema or a model

All pages are generated, plain HTML and a little CSS, no framework, no JavaScript needed to read them. A small script highlights the
fragment target so that `#Option` lands visibly on `Option`.

| part | schema | model |
|---|---|---|
| header | id, kind, namespace IRI, version, commit, description, downloads (`.ttl`, source) | the same, and the schemas it uses |
| contents | classes (each `<section id="Name">`): parent, description, properties with ranges and cardinality; relationship types with source and target; enums | elements (each `<section id="element-id">`): its class (a link to the schema page `#Class`), properties, references as links; relationships |
| imports | links to the pages of the schemas or models it imports | the same |
| drawing | none in the first version | the HTML view Gulliver already makes, as `view.html`, linked and embedded |
| footer | "Published by Gulliver <version> from <repo> at <tag>" | the same |

Links between pages are ordinary relative links, so the published site can be browsed from a local copy and checked by a link checker.

## 7 The publish step

### Order of work

| step | what | needs |
|---|---|---|
| U0 | a script in the output repository (`publish.py`) that runs existing Gulliver commands and a page template. It learns the layout. | nothing in the Gulliver kernel |
| U1 | `gulliver list --namespaces`: ids with kind, namespace and source files, as JSON (the script needs the namespace of each id) | small kernel change |
| U2 | `gulliver publish <target>... --out DIR [--version TAG]`: the same, as a command, once the layout has settled | kernel; roadmap candidate |
| U3 | a GitHub Action in each public source repository: on a release tag, run the publish step and push to the output repository | public source repository, a deploy key |

### What U0 does, one run

1. **Inputs:** a source checkout at a tag (for example PHASe at `v0.6.0`) with its `gulliver.yaml`, and a Gulliver binary of a stated
   version.
2. **List:** `gulliver list --ids` gives kind and id; `gulliver describe @id` gives the merged source and the namespace.
3. **For each id with a namespace we publish:**
   - `gulliver convert <kind> @id --to ttl` gives `<id>.ttl`;
   - the merged source gives `<id>.<kind>.yaml`;
   - for a model, `gulliver view @id --format html` gives `view.html`;
   - the page template turns the description into `index.html` with the anchors of section 6.
4. **Check before anything is written to the output repository:**
   - every published namespace maps to a distinct path;
   - every Turtle file loads (`gulliver schema|model`);
   - every link in every page (relative links and `#anchors`) resolves inside the tree;
   - every `imports:` / schema reference in a published model points at something published or at a third-party host.
5. **Write** to a working copy of the output repository: the unversioned tree, and `v/<tag>/` if it does not exist yet (never overwritten).
6. **Commit and push** by hand in U0; by the Action in U3. A published change is a commit, so the history of what was on the web is the git
   history.

Run it locally first; the Action only automates the same steps. The script stays free of secrets until U3, where one deploy key (write
access to the output repository only) is the only secret.

### Hosting setup, once (not done)

1. Decide the host name (open question 1).
2. Create `homephree/ns` (public). Add `CNAME`, `.nojekyll`, a placeholder `index.html`.
3. Settings, Pages: source = main branch, root folder; custom domain = the host name; enforce HTTPS once the certificate is issued.
4. DNS: a `CNAME` record for the host name pointing at `homephree.github.io`. (An apex domain needs the four `A` records GitHub lists
   instead; a subdomain is simpler.) Wait for the DNS check to pass.
5. Check: `curl -I https://<host>/` returns 200 with a GitHub server header.

## 8 Making `gulliver` and `phase` public

**Nothing below has been done.** The survey was made on 2026-11-09 from the working trees; the history has not been scanned (see item B).

### What I found

| | gulliver | phase |
|---|---|---|
| visibility | private | private |
| licence file | none; `Cargo.toml` has no `license`, `description`, `repository`, `readme` | none |
| history | 132 commits, 10 MB; committer addresses `github@homephree.org` (131) and `git@homephree.org` (1) | 16 commits, 2.8 MB; `git@homephree.org` |
| tags and releases | none (the version is only in `Cargo.toml`) | nine tags: `v0.1.0`, `v0.2.1`, `v0.2.2`, `v0.3.0` to `v0.3.2`, `v0.4.0`, `v0.5.0`, `v0.6.0`; `CHANGELOG.md`, `VERSION` |
| CI | none (`.github/` absent) | none; `tools/check-all.sh` needs a `gulliver` binary on the PATH |
| private or personal references | `CLAUDE.md` (the SSH remote and git identity); `dev_log/` (8 files name the healthcare project, `laputa`, the workbench spike, remote-deployment plans); `Design concept.md` | README links to the private `laputa` repository (UAF and ContSys material) |
| absolute paths such as `/Users/...` in tracked files | none found | none found |
| secrets by pattern (`key`, `token`, `password`, `secret`) in the tracked tree | none found | none found |
| files that should not be tracked | untracked in the working tree: `hospital.*` outputs, `plugin/`, `.claude-plugin/`, `.zed/` | `.obsidian/` (four editor files) is tracked |
| third-party content | the dependency tree is about 160 crates, not yet checked for licences | `examples/sth-t3-epr/` models a real NHS trust board paper (cited, not copied); other examples are scenarios (Riverside NHS Trust) |
| namespace example that does not resolve | `docs/library.md`, `src/model/library.rs` test (`github.com/homephree/laputa`) | none; schemas state `https://humphries.tech/phase#` |

### Decisions you have to make

1. **Licence.** Nothing can be reused until there is one.
   - gulliver (code): a permissive licence. Apache-2.0 (patent grant) is the usual choice for a Rust tool; MIT or MIT/Apache-2.0 dual is the
     common alternative. Check against the dependencies' licences (item C).
   - phase (schemas, scenarios, prose, plus some scripts): a content licence for the schemas and documents, for example CC BY 4.0, and
     Apache-2.0 for the scripts in `tools/`. Or one licence for everything, if you prefer it simple.
2. **What stays out.** `dev_log/` is a design diary. Public is fine and often useful, but eight of the files mention private repositories and
   plans (remote deployment, the healthcare project). Options: publish all; trim the references; move the diary to a private repository and
   keep `docs/` and `README.md`. Same question for PHASe's `NOTES-*.md` and `design/`.
3. **The `sth-t3-epr` example.** It records figures from a published NHS board paper. The facts are cited and the document is not copied, but
   check the source's re-use terms (many NHS and public-sector documents use the Open Government Licence) and keep the citation prominent. If
   unsure, drop the example from the first public release.
4. **`laputa`.** PHASe's README points at it. It holds vocabularies derived from standards (UAF, ContSys, which is ISO 13940), which may carry
   copyright. Either keep `laputa` private and remove or reword the link, or review `laputa` as its own decision. Do not make it public as a
   side effect.
5. **Identity in the history.** The committer addresses will be visible in every commit. If you do not want them public, use GitHub's
   `noreply` address from now on. Rewriting history to remove them is possible but changes every commit id (tags, links, clones all break),
   so decide before the flip, not after.
6. **Does `gulliver-nb` go with it?** The notebook package is a separate private repository that depends on the `gulliver` binary. Not needed
   for this step, but the README of a public `gulliver` should not link to a private repository.

### The checklist (in order)

**A. Before touching visibility** (gulliver: A1, A2, A7 done 2026-11-21 on branch `prepare-public`: Apache-2.0, metadata, example namespace; A3 partly: ignores added, `plugin/` undecided)

- [x] A1. Choose licences (decision 1); add `LICENSE` (and `LICENSE-CODE` / `LICENSE-CONTENT` in PHASe if split).
- [x] A2. `Cargo.toml`: `license`, `description`, `repository`, `readme`, `keywords`, `categories`, `rust-version`. Keep `publish = false` unless
      you want it on crates.io.
- [ ] A3. Settle the untracked files: delete or ignore `hospital.*`; decide whether `plugin/` and `.claude-plugin/` (the Claude Code
      plugin and its marketplace file) belong in the repository; add `.zed/` to `.gitignore`.
- [ ] A4. PHASe: `git rm -r --cached .obsidian` and add it to `.gitignore`.
- [ ] A5. Review `CLAUDE.md` in both repositories (it is read by the agent and will be read by everyone): keep the conventions, remove the
      remote and identity lines, remove anything private.
- [ ] A6. Review and trim `dev_log/` and `Design concept.md` (decision 2); the same for PHASe `NOTES-*.md` and `design/`.
- [x] A7. Fix the namespace example in `docs/library.md` and the test in `src/model/library.rs` to a domain-shaped base, for example
      `https://example.org/ns`, so no example teaches IRIs that do not resolve.
- [ ] A8. PHASe: reword or remove the link to `laputa` (decision 4); review `examples/sth-t3-epr` (decision 3).
- [ ] A9. README for each: what it is, install, a five-minute example, status, where to ask. For `gulliver`, how to get a binary (item E).

**B. Scan the history, not only the tree.** *(gulliver done 2026-11-21: gitleaks 8.30.1, 145 commits, no leaks; PHASe not yet.)* Run a secret scanner over every commit (gitleaks or trufflehog) on both repositories, and read the
report. The pattern search made for this outline looked at the current files only. If something is found, rotate it first, then decide whether
to rewrite history. A repository made public keeps its whole history visible.

**C. Dependencies (gulliver).** *(done 2026-11-21: `deny.toml`, all licences permissive; `rmcp` and `tokio` upgraded; two `quick-xml` advisories ignored with a reason, pinned by oxigraph.)* List the licences of the roughly 160 crates in the tree (`cargo deny check licenses` or `cargo about`),
confirm they are compatible with the chosen licence, and commit a `deny.toml`. Do the same for the Python scripts in PHASe `tools/` (they
should need only the standard library).

**D. Continuous integration** (free for public repositories). *(gulliver done 2026-11-21: `.github/workflows/ci.yml` and `audit.yml`; PHASe not yet.)*

- gulliver: a workflow that runs `cargo build`, `cargo test`, `cargo clippy -- -D warnings` and `cargo fmt --check` on push and pull request,
  on macOS and Linux at least.
- phase: a workflow that downloads a released `gulliver` binary (a pinned version) and runs `tools/check-all.sh`, so every pull request is
  checked by the tests that already exist.

**E. Releases.**

- gulliver has no tags. Tag the current version (`v0.13.3`) and add a release workflow that builds binaries for macOS (arm64 and x86_64),
  Linux and Windows on a tag, and attaches them to a GitHub Release. Then `cargo install --git ... --tag v0.13.3` and a plain download both
  work, and PHASe CI (D) has something to download.
- phase: check that the nine tags are pushed, that `VERSION` and `CHANGELOG.md` agree with the latest (`v0.6.0`), and that the compare
  links in the changelog point at tags that exist (it links to `v0.2.0`, which is not a tag: the tags go `v0.1.0` then `v0.2.1`).

**F. Repository settings, on GitHub** (these are the user's actions or need the user's confirmation).

- [ ] F1. Description, website and topics (for example `architecture`, `rdf`, `sparql`, `rust`); default branch `main`.
- [ ] F2. Enable secret scanning and push protection, Dependabot alerts and security updates (both free on public repositories).
- [ ] F3. Branch protection (a ruleset) on `main`: pull requests optional, status checks (D) required, force-push blocked.
- [x] F4. `SECURITY.md` and `CONTRIBUTING.md` (gulliver, 2026-11-21); code of conduct and issue templates not added. `SECURITY.md` (how to report a problem), and, if wanted, `CONTRIBUTING.md`, a code of conduct, and issue templates.
- [ ] F5. Decide whether issues, discussions and the wiki stay on.

**G. The change of visibility.** `gh repo edit homephree/gulliver --visibility public --accept-visibility-change-consequences`, or
Settings, Danger zone, Change visibility. Do `phase` and `gulliver` one at a time, `gulliver` first (PHASe's CI downloads from it).
The effect is immediate and cannot be fully undone: the repository can be made private again, but anything that was public in the meantime
may have been cloned, forked or cached. Stars and watchers are lost on a private change; existing private forks are detached.

**H. After the flip.**

- [ ] H1. Open the repositories logged out and check what a stranger sees.
- [ ] H2. Publish the first release and check the binaries.
- [ ] H3. Create the output repository and run the publish step for PHASe (sections 3 to 7), then check
      `https://humphries.tech/phase` in a browser.
- [ ] H4. Update the README and `docs/library.md` to name the published namespace.

### How the two pieces connect

Publishing the namespace does not need the sources to be public, only the generated pages to be. So the order can be: (1) set up the output
repository and publish PHASe's pages (the schemas become dereferenceable while the repositories are still private); (2) clear the checklist
and make the repositories public; (3) automate publishing from the public repositories (U3). If you would rather not publish PHASe's
schemas before the repository is public, do (2) first.

## 9 Open questions

1. **The host name.** What serves `humphries.tech` today? The repository `h-tech-www` suggests a site; if the apex domain already hosts it,
   either generated files go into that site, or the IRIs move to a subdomain such as `ns.humphries.tech` (a one-time change to the default
   `DERIVED_NAMESPACE_BASE` and to PHASe's stated namespace, and every existing IRI would change).
2. **Content negotiation.** Is a human page plus linked Turtle enough, or do tools need `Accept: text/turtle` to work on the IRI itself? If
   so, `w3id.org` with its redirect rules, or a small server, becomes necessary.
3. **What is published.** Only PHASe, or every id on a library path? The rule in section 4 publishes anything whose namespace is ours, so a
   library of private models would be published by accident. Probably a `publish:` list in `gulliver.yaml`, with nothing published by default.
4. **Versions in the page.** Show only the version and commit, or keep every version's page reachable from the unversioned one (a version
   list, with diffs)? The snapshots under `v/<tag>/` allow either.
5. **Licence per file.** Should each published page carry its licence, and should the Turtle carry `dct:license`?
