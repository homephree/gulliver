# Phase 2 — Read a Simple Schema

**Roadmap item 2.** Done. This is the decision record: Option 2 (RDF/SHACL) was chosen and built; `RDF wrapping design.md` is the resulting architecture.

**Decision (2026-08): Option 2 is chosen** — Gulliver wraps an RDF toolset
(oxigraph + SHACL) behind its own wrappers, rather than defining a native Rust
metamodel format. The full cross-phase architecture lives in
[`RDF wrapping design.md`](RDF%20wrapping%20design.md); this doc scopes what
"read a simple schema" concretely means under that decision. Option 1 (native
format) is retained below as a rejected alternative for the record.

A key reframing that follows from the decision: **the schema is an RDF
vocabulary (classes, properties, subclassing) plus SHACL shapes, queried with
SPARQL — not an OMG-style metamodel of bespoke structs.**

---

## Part A — Conceptual model (realization-neutral)

Regardless of backing store, a Gulliver schema means the same thing. This is
the contract; the full vision is in `Design concept.md`.

- **Element types** — the kinds of thing a model may contain. May **extend**
  one other element type (single inheritance), and may be **abstract**.
- **Relationship types** — first-class typed connections, each constrained to
  permitted **source** and **target** element types, and able to carry their
  own properties and stable identity.
- **Properties** — named, typed attributes with **cardinality** (required?,
  multivalued?). Scalar, enumeration, or reference to another element type.
- **Enumerations** — named sets of permissible values.
- **Imports** — a schema may build on others; names resolve across the import
  closure. (Cross-file resolution lands with models in Phase 3.)

Cross-cutting guarantees:

- **Immutability.** A loaded schema/model is a fixed value; "changing" it
  produces a new one.
- **Additive change-set arithmetic (later).** Composed by additive change sets
  keyed by stable identity, never by forking (Roadmap 5, 10, 11).
- **Two-stage validation:** structural (well-formed) then semantic (referential
  integrity — every `extends`, property range and relationship endpoint
  resolves; acyclic inheritance). All problems collected into a
  `DiagnosticDocument`, not just the first.

---

## Part B — Chosen implementation: RDF wrapping

See [`RDF wrapping design.md`](RDF%20wrapping%20design.md) for the authoritative
detail (store layout, schema/model-as-RDF mappings, the `Element` /
`Relationship` / `Schema` / `Model` wrappers, and model arithmetic). The parts
that Phase 2 exercises:

- **Store:** oxigraph, in-memory (disable the `rocksdb` default feature). One
  **named graph per schema**.
- **Schema-as-RDF+SHACL:** element types → `rdfs:Class` + SHACL `NodeShape`;
  relationship types → property + `PropertyShape` (endpoint `sh:class`);
  properties → datatype property + `PropertyShape` (`sh:datatype`,
  `sh:minCount`/`sh:maxCount`); inheritance → `rdfs:subClassOf`; enums →
  `sh:in`.
- **Authoring stays YAML/JSON:** `load_document` decodes it, then a mapping step
  compiles it to triples in the schema's named graph. Turtle may be ingested
  directly for schemas already published as RDF.
- **Wrappers needed now:** `ArchitectureGraph::load_schema` and a read-only
  `Schema` handle exposing `element_types()` / `relationship_types()`. The
  `Element` / `Relationship` / `Model` wrappers are specified in the wrapping
  doc but exercised from Phase 3 onward.

### What "read a simple schema" means in Phase 2

1. Load a schema document (YAML/JSON compiled to triples, or Turtle directly)
   into a named graph.
2. Confirm the SHACL shapes parse and their `sh:targetClass` values reference
   declared classes.
3. Detect inheritance cycles via a `rdfs:subClassOf+` SPARQL query, reporting
   the path.
4. Enumerate the element and relationship types found.
5. `gulliver schema archlang.yaml` stops being a stub: it does the above and
   prints either a success summary or a `DiagnosticDocument` (YAML) with a
   non-zero exit code.

Running shapes *against a model* is Phase 4; change-set arithmetic is Phases 5/10/11.

### Module layout

- `src/loader.rs` — real `load_document<T>(path) -> Result<T, LoadError>`,
  dispatch on extension (`.yaml`/`.yml` → `serde-saphyr`, `.json` →
  `serde_json`). Feeds the YAML→triples mapping.
- `src/model/mod.rs` — the wrappers; `oxigraph::*` never leaks past here.
- `src/diagnostic.rs` — `Diagnostic` + `DiagnosticDocument`, YAML-serializable.
- `src/main.rs` — `schema` command wired to the real pipeline.

---

## Test plan

Comprehensive suite via `cargo test` / `#[test]`.

### Loader (`loader.rs`)

- YAML (`.yaml`, `.yml`) and JSON happy paths decode into the same value.
- Unknown/missing extension → `LoadError`; missing file → `LoadError`.
- Malformed YAML/JSON → `LoadError` with the underlying error preserved.
- A document missing a required field is rejected at load.

### Schema ingest + validation (RDF)

- Ingesting a schema yields the expected element/relationship/enum membership
  (`Schema::element_types()` / `relationship_types()` return the declared set).
- A SHACL shape whose `sh:targetClass` names an undeclared class → reported.
- A relationship property shape whose endpoint `sh:class` is undeclared →
  reported.
- Inheritance cycle over `rdfs:subClassOf` (A→B→A, and self-cycle A→A) →
  reported **with the path**; a valid diamond DAG → clean (no false positive).
- Duplicate element-type declaration → reported (names are stable keys).
- Multiple violations in one schema → all collected into one
  `DiagnosticDocument`.
- A transitive `subClassOf+` (or endpoint) query over a valid fixture returns
  the expected set — the payoff that motivates the RDF approach.

### Fixture

- A trimmed `archlang-lite`-style schema under `tests/fixtures/` (YAML **and**
  an equivalent Turtle form) both ingest and validate cleanly — documenting the
  accepted shapes and proving the YAML→triples and direct-Turtle paths agree.

### Command (`gulliver schema <path>`)

- Good fixture → success summary, exit 0.
- Fixture with a known error → `DiagnosticDocument` (valid YAML) + non-zero
  exit. Test the library dispatch function's returned `DiagnosticDocument`
  rather than spawning the binary (a black-box `assert_cmd` harness would add a
  dev-dependency).

### Gate

`cargo fmt`, `cargo clippy` clean, `cargo test` green.

### Rules this suite settles

- **Duplicate names are an error**, not last-wins — stable join keys, clean
  change-set diffs.
- **Validation accumulates all diagnostics** before returning.

---

## Out of scope for Phase 2

- Model loading or checking (Phases 3–4) — only schema ingest now.
- Change-set arithmetic (Phases 5, 10, 11) — though the named-graph layout is
  chosen with it in mind (see the wrapping doc).
- Cross-file `imports` resolution (Phase 3).
- Apache Arrow / simulation (simulation phase).
- Typed property getters (string-only accessors for now).

---

## Alternatives considered

### Option 1 — Native metamodel/model format (rejected)

Gulliver defines its own Rust types (`SchemaDocument`, `ClassDefinition`,
`SlotDefinition`, `RelationshipTypeDefinition`, `EnumDefinition`) and a
`compile()` pass building `HashMap<name, usize>` indices over `Vec`s, with
native referential-integrity and acyclic-inheritance checks. LinkML-influenced
vocabulary, minimal dependencies, immutability and arithmetic natural in pure
Rust.

**Rejected because** it means building our own query, traversal, view and
transform machinery — the capability the RDF/SPARQL/SHACL ecosystem already
provides and that Gulliver leans on heavily for views, fitness tests and
simulations. The trade-off table and full detail are preserved in git history
(commit `406e0fa`).
