# Phase 2 — Read a Simple Schema

**Roadmap item 2.** Design doc only — no code yet.

Before Gulliver can read a schema it has to decide *how it represents a
metamodel and model internally*. There are two candidate implementations
(Option 1 and Option 2 below), and this document is deliberately split into
two layers so the choice of backing technology does not distort what a
Gulliver schema *means*:

- **Part A — Conceptual model.** Realization-neutral. What a schema *is*, and
  what "read and validate a schema" has to guarantee, regardless of how it's
  stored. This is the contract both options must satisfy. The full vision
  lives in `Design concept.md`; Part A is only the slice Phase 2 realizes.
- **Part B — Implementation options.** The two concrete ways to satisfy Part
  A, with trade-offs and the current leaning.

Keeping these apart matters: an Option-1 detail (e.g. "relationships are a
top-level list of Rust structs") or an Option-2 detail (e.g. "relationships
are RDF triples") is an *implementation* choice, not a fact about the
concept. Don't let either leak upward into Part A.

---

## Part A — Conceptual model (realization-neutral)

A **schema** (metamodel) declares the vocabulary a model may use. Whatever the
backing store, a Gulliver schema means the same thing:

- **Element types** — the kinds of thing a model may contain (e.g. ArchiMate
  `Capability`, `BusinessActor`). An element type may **extend** one other
  element type (single inheritance), and may be **abstract** (not directly
  instantiable).
- **Relationship types** — first-class typed connections between element
  types, each constrained to a set of permitted **source** and **target**
  element types (e.g. `serving`, `realization`, `assignment`).
- **Properties** — named, typed attributes on an element type, each with
  **cardinality** (required?, multivalued?). A property's type is a scalar, an
  enumeration, or a reference to another element type.
- **Enumerations** — named sets of permissible values.
- **Imports** — a schema may build on other schemas; names resolve across the
  import closure. (Cross-*file* resolution is motivated by models in Phase 3;
  the concept exists now, the machinery lands then.)

Cross-cutting guarantees, true under either option:

- **Immutability.** Once loaded, a schema is a fixed value; "changing" a
  schema produces a *new* schema. (`CLAUDE.md`, core principles.)
- **Additive change-set arithmetic (later).** Schemas and models are
  eventually composed by additive change sets — `add` / `merge` / `remove`
  keyed by stable identity, never by forking. Phase 2 doesn't implement this
  (Roadmap 5, 10, 11) but must not choose a representation that makes it hard.
- **Validation is two-stage:**
  1. **Structural** — the document is well-formed (fields present, types
     correct). Cheap; the format layer gives it.
  2. **Semantic** — referential integrity (every `extends`, property range,
     and relationship endpoint resolves to a declared type), and **acyclic
     inheritance** (the `extends` graph has no cycles; cycles elsewhere are
     allowed per `CLAUDE.md`). Failures are reported as a structured
     `DiagnosticDocument`, and **all** problems are collected, not just the
     first.

Everything below this line is *how*, not *what*.

---

## Part B — Implementation options

### Option 1 — Native metamodel/model format

Gulliver defines its own Rust types and YAML shape and validates them
natively. This is the LinkML-influenced approach: borrow the modelling
vocabulary (classes / slots / types / enums, `is_a`, `required` /
`multivalued`) but validate in Rust against fixed schema-of-schema types — no
external validator, no codegen.

**Concrete types (`src/schema.rs`):**

```rust
pub struct SchemaDocument {
    pub id: String,
    pub version: String,
    pub imports: Vec<SchemaReference>,
    pub types: Vec<TypeDefinition>,
    pub enums: Vec<EnumDefinition>,
    pub classes: Vec<ClassDefinition>,
    pub relationships: Vec<RelationshipTypeDefinition>,
}

pub struct ClassDefinition {
    pub name: String,
    pub is_a: Option<String>,
    pub abstract_: bool,
    pub slots: Vec<SlotDefinition>,
}

pub struct SlotDefinition {
    pub name: String,
    pub range: PropertyType,
    pub required: bool,
    pub multivalued: bool,
}

pub enum PropertyType {
    String,
    Integer,
    Boolean,
    Enum(String),  // name of an EnumDefinition in this schema
    Class(String), // name of a ClassDefinition in this schema
}

pub struct EnumDefinition {
    pub name: String,
    pub permissible_values: Vec<String>,
}

pub struct RelationshipTypeDefinition {
    pub name: String,
    pub source_types: Vec<String>,
    pub target_types: Vec<String>,
}

pub struct CompiledSchema {
    document: SchemaDocument,
    class_index: std::collections::HashMap<String, usize>,
    enum_index: std::collections::HashMap<String, usize>,
}
```

**Validation** is a `compile(doc) -> Result<CompiledSchema, Vec<Diagnostic>>`
pass: structural checks come free from `serde`; the compile pass does the
semantic checks from Part A (referential integrity, acyclic `is_a` via
three-state DFS reporting the cycle path).

**Performance.** Cross-references are indices into `Vec`s, not `Rc`/`RefCell`
graphs — `Copy`, cache-friendly, no reference counting. `compile()` builds
`HashMap<name, usize>` indices once so every later lookup (including Phase 4's
per-element model checks, where big models actually bite) is O(1). `Arc` is
reserved for sharing a whole `CompiledSchema` across models/threads, not
sprinkled per field. String interning is deferred until a real schema shows
it's needed; names stay the join key so an interner drops in later.

**LinkML subset.** `mixins`, `slot_usage`, and enum value metadata are real
LinkML features but out of scope until a concrete schema needs them — additive
to add later.

**Pros**
- Full control of the on-disk shape; no impedance mismatch with our concepts.
- Immutability and additive change-set arithmetic are natural in pure Rust
  (values, pure functions returning new values).
- Minimal dependencies (the five already chosen); fast; easy to reason about.
- Diagnostics are exactly ours — precise messages, cycle paths, etc.

**Cons**
- We build *everything* ourselves: traversal, path/reachability queries, view
  and transform machinery, any query language. That is a lot of surface over
  the life of the project (views, fitness tests, simulations all need it).
- Reinventing capabilities that mature graph/RDF ecosystems already provide.

### Option 2 — Abstraction over a model-realisation library (RDF / graph store)

Wrap an existing model-realisation library behind a thin Gulliver facade, so
elements, relationships and properties are stored as the library's primitives
and Gulliver exposes only its own clean handles. The leading candidate is
**oxigraph** (an in-process RDF triple/quad store with SPARQL); Apache
**Arrow** is noted as a columnar alternative for bulk model data (see
`RDF_and_ARROW.md`). The facade sketch is in `graph_wrapper_design.md`.

The shape of the wrapper (from that sketch, cleaned up):

- `ArchitectureGraph` owns an `Arc<Store>` and is the only thing that mutates
  it (hidden ingest of triples).
- `Element` is a cheap, `Clone`-able handle — just `(Arc<Store>, id)` — with
  `get_property()` and `complies_with(metamodel_class_uri)` implemented as
  indexed store lookups. Cloning is O(1); no topology strings are copied.
- `Query` wraps a SPARQL string and maps solution bindings back into
  `Element`s, so callers never see oxigraph primitives.
- **Metamodel validation** becomes a query pattern: an element "complies with"
  a metamodel class when the expected `rdf:type` / constraint triples are
  present. Richer validation can use SHACL/SPARQL rather than bespoke Rust.

In this option a schema and a model are both just sets of triples (the schema
in a metamodel graph, the model in its own graph), and "read a schema" means
"load its triples and confirm the metamodel-level constraints hold."

**Pros**
- We do **not** build an inquiry language: SPARQL gives path/transitive
  queries (`p+`), joins, filters for free — directly useful for views,
  fitness tests, and traces.
- Many views and transformations come from the ecosystem rather than bespoke
  code.
- Standards alignment: RDF/SPARQL interoperates with FHIR-RDF, SysML/OWL
  ontologies, SKOS vocabularies — squarely the target schema list.
- A single uniform representation for element, relationship and property.

**Cons / risks to resolve**
- **Immutability & change sets are the hard part.** RDF stores are mutable by
  nature; the sketch's immutability is only handle-deep (`Arc<Store>`), while
  `insert_statement` mutates the store. Gulliver's core is immutable models
  plus *additive* change sets plus scenario *overlays*. That has to map onto
  something — candidates: one **named graph per change set** with query-time
  union; layered/stacked stores; or copy-on-read overlays. **This is the
  make-or-break design question for Option 2 and must be settled before
  committing to it.**
- Everything becomes stringly-typed URIs; type safety moves from the Rust
  compiler to runtime queries.
- Heavier dependency (`oxigraph` and its transitive deps) versus the current
  minimal set; performance becomes the store's characteristics, not ours.
- Diagnostics are further from the user's YAML unless we map back carefully.

### Trade-off summary

| Concern | Option 1 — native | Option 2 — wrap RDF/graph lib |
|---|---|---|
| Query / traversal / views | build it all ourselves | SPARQL + ecosystem, mostly free |
| Standards interop (FHIR/SysML/OWL) | manual | native to RDF |
| Immutability + additive change sets | natural in pure Rust | **needs a design** (named graphs / overlays) |
| Type safety | compile-time Rust | runtime queries over URIs |
| Dependencies | minimal (current five) | + oxigraph and transitive deps |
| Control over diagnostics / on-disk shape | total | mediated by the library |
| Effort now | more code, well-understood | less bespoke code, one big unknown |

**Current leaning: Option 2**, for the reason the notes give — not having to
write an inquiry language, and getting a large amount of view/transform/query
capability and standards interop from libraries. The one blocker to retire
first is mapping immutability + additive change sets + scenario overlays onto
a mutable triple store; the recommended starting hypothesis is *one named
graph per change set, unioned at query time*.

---

## Implementation design (shared, once an option is chosen)

Some of the build is the same either way:

- `src/loader.rs` — first real `load_document<T>(path) -> Result<T, LoadError>`,
  dispatching on extension (`.yaml`/`.yml` → `serde-saphyr`, `.json` →
  `serde_json`). Under Option 2 this loads the source document that is then
  translated into triples; under Option 1 it deserializes straight into
  `SchemaDocument`.
- `src/diagnostic.rs` — `Diagnostic` (message + optional path) and
  `DiagnosticDocument` (a list), YAML-serializable (YAML is the default
  output).
- CLI: `gulliver schema archimate.yaml` stops being a stub — it loads,
  validates, and prints either a success summary or a `DiagnosticDocument`
  with a non-zero exit code.

What differs is `src/schema.rs` / `src/model/` internals: native Rust types +
`compile()` (Option 1) versus a store-backed facade + query-based checks
(Option 2).

---

## Test plan

Every phase carries a comprehensive test suite, using `cargo test` / `#[test]`
with no new dependencies. Some cases are shared; the semantic-validation cases
are written against whichever option is chosen.

### Shared, either option

- **Loader (`loader.rs`)** — YAML (`.yaml` and `.yml`) and JSON happy paths
  decode into the same value; unknown/missing extension → `LoadError`; missing
  file → `LoadError`; malformed YAML/JSON → `LoadError` with the underlying
  error preserved; a document missing a required field is rejected at load.
- **Fixture** — a trimmed `archimate-lite.yaml`-style fixture under
  `tests/fixtures/` loads and validates cleanly end-to-end, doubling as
  documentation of the accepted shape.
- **Command (`gulliver schema <path>`)** — good fixture → success summary,
  exit 0; fixture with a known semantic error → `DiagnosticDocument` (valid
  YAML) + non-zero exit. Test the library dispatch function and assert on the
  returned `DiagnosticDocument` rather than spawning the binary (a black-box
  `assert_cmd` harness would add a dev-dependency the minimal-deps rule
  discourages).
- **Gate** — `cargo fmt`, `cargo clippy` clean, `cargo test` green.

### Option 1 — semantic (`compile()`)

Each feeds a small `SchemaDocument` to `compile()` and asserts `Ok` or the
specific `Diagnostic`:

| Case | Expectation |
|---|---|
| Well-formed schema | `Ok`; indices contain every declared name |
| `is_a` → undeclared class | `Err` naming the unknown supertype |
| `is_a` cycle (A→B→A, self-cycle A→A) | `Err` with the **actual cycle path** |
| Slot `range: Class(X)`, X undeclared | `Err` naming X and the owning slot |
| Slot `range: Enum(E)`, E undeclared | `Err` naming E |
| Relationship endpoint type undeclared | `Err` naming endpoint + relationship |
| Diamond inheritance (valid DAG) | `Ok` — three-state DFS must not false-positive |
| Duplicate class name | `Err` (names are stable keys) |
| Multiple errors in one schema | all collected into `Vec<Diagnostic>` |

### Option 2 — semantic (store + queries)

Equivalent coverage expressed against the store:

- Ingesting a schema's triples yields the expected element/relationship/enum
  membership (`complies_with` returns true for declared types, false
  otherwise).
- A model triple whose type isn't a declared metamodel class is reported.
- A relationship whose endpoints violate the permitted source/target classes
  is reported (via the validation query/SHACL).
- Inheritance cycle detection over `rdfs:subClassOf` (or our equivalent
  predicate) is reported with the path.
- A transitive/path query (`p+`) over a valid fixture returns the expected
  reachable set — the payoff that motivates Option 2.
- Multiple violations are all collected into one `DiagnosticDocument`.

### Rules this suite settles (both options)

- **Duplicate names are an error**, not last-wins — required for stable join
  keys and clean change-set diffs.
- **Validation accumulates all diagnostics** before returning.

---

## Out of scope for Phase 2

- Model loading or checking (Phases 3–4).
- Schema arithmetic — `add`/`merge`/`remove` (Phases 5, 10, 11) — though the
  chosen representation must not preclude it.
- Cross-file `imports` resolution (Phase 3).
- Option 1: `mixins`, `slot_usage`, enum value metadata; string interning.
- Option 2: the full change-set-overlay mechanism (only the single-graph load
  path is needed now) — but the overlay design question must be answered
  before Option 2 is chosen.
