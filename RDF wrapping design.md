# RDF Wrapping Design

Authoritative architecture for Gulliver's model representation. Cross-phase —
`PHASE-2.md` and later phase docs implement slices of this. Design only; no
code yet.

## Decision

**Chosen: Option 2 — wrap an RDF toolset behind Gulliver-owned wrappers**
(2026-08). Rationale: we don't want to build our own query, traversal, view
and transform layer; RDF + SPARQL + SHACL provide them, and align with the
target standards (SysML, ArchiMate, FHIR, UAF, OWL/SKOS vocabularies). The
native Rust format (Option 1) is recorded as a rejected alternative in
`PHASE-2.md`.

A consequence the decision commits us to: **the schema is not an OMG-style
metamodel of bespoke Rust structs. It is an RDF vocabulary (classes,
properties, subclassing) plus SHACL shapes (constraints), queried with
SPARQL.** Gulliver's job is to compile friendly YAML/JSON into that, wrap it so
callers never touch RDF primitives, and orchestrate validation and arithmetic.

## Under the hood: the toolset

| Concern | Choice | Notes |
|---|---|---|
| Triple/quad store + query | **oxigraph** | SPARQL 1.1 Query/Update/Federated; in-memory (disable the `rocksdb` default feature); RDF-star behind the `rdf-12` feature; Turtle/N-Triples/TriG/N-Quads/RDF-XML parsers |
| Constraint validation | **SHACL** | oxigraph has **no** SHACL. Two paths: (a) the `rudof` project's `shacl_validation` crate (real SHACL, incl. SHACL-AF); (b) encode constraints as SPARQL `ASK`/`SELECT` ourselves (zero extra dep). Recommend **(a)** — reinventing SHACL is exactly the wheel Option 2 exists to avoid. |
| Bulk numeric simulation | **Apache Arrow** (later) | Per `RDF_and_ARROW.md`: RDF as topology compiler, Arrow as columnar simulation engine. Not needed until the simulation phase. |

**Dependency impact.** Beyond the current five, this adds `oxigraph` (now),
`shacl_validation`/`rudof` (when model validation lands, Phase 4), and `arrow`
(simulation phase). `CLAUDE.md`'s dependency table must be updated at the point
we actually add each — not now, while this is design-only. The minimal-deps
principle still applies: each earns its place against a phase that needs it.

## Store layout — named graphs

Everything is quads `(subject, predicate, object, graph)`. The **graph**
component is how Gulliver keeps schemas, models, change sets and their
aggregates apart in one store:

- **One named graph per schema** — IRI derived from the schema id + version
  (e.g. `gulliver:schema/archimate-lite/0.1`).
- **One named graph per SHACL shapes set** — usually travels with its schema.
- **One named graph per model** and **one per change set**.
- **Aggregate models are materialised into a fresh named graph** — never by
  mutating an existing one (see Model arithmetic).

Named graphs give us provenance ("which change set asserted this triple?"),
clean union/difference for arithmetic, and let a single `Store` hold a whole
continuum at once.

## The schema, RDF-natively

An architecture metamodel maps onto RDF vocabulary + SHACL like this:

| Gulliver concept (Part A) | RDF / SHACL construct |
|---|---|
| Element type | `rdfs:Class` (a.k.a. `owl:Class`) + a SHACL `NodeShape` with `sh:targetClass` |
| Element type inheritance | `rdfs:subClassOf` |
| Abstract element type | convention flag (e.g. `gul:abstract true`) enforced by a shape |
| Relationship type | a property (`rdf:Property` / `owl:ObjectProperty`), constrained by a SHACL `PropertyShape` |
| Relationship endpoint constraints | `sh:class` on the property shape's `sh:targetClass`/value (permitted source & target types) |
| Property (attribute) | datatype property + `PropertyShape` (`sh:datatype`) |
| Cardinality (required / multivalued) | `sh:minCount` / `sh:maxCount` |
| Enumeration | `sh:in (...)`, or a SKOS `ConceptScheme` for richer vocabularies |

So "read a simple schema" (Phase 2) means: load the vocabulary + shapes into a
schema graph, confirm the shapes are well-formed and target declared classes,
and enumerate the element/relationship types. Running the shapes *against a
model* is Phase 4.

## The model, RDF-natively

- **Element** = an IRI with an `rdf:type` pointing at a schema class, plus
  literal-valued triples for its properties.
- **Relationship** = **a first-class resource (edge node)**: its own IRI, an
  `rdf:type` of the relationship type, `gul:source`/`gul:target` triples to the
  connected elements, and optional property triples of its own.

  ```turtle
  :r1  a arch:serving ;
       gul:source :summary-service ;
       gul:target :ambulance-clinician ;
       gul:note "provisional" .
  ```

  We choose edge-nodes over bare direct predicates (`:a arch:serving :b`)
  because Gulliver treats relationships as first-class with **stable
  identities** that can carry properties — a direct predicate can't be
  identified or annotated. RDF-star (`<< :a arch:serving :b >>`) is a future
  optimisation for edge properties once we depend on the `rdf-12` feature;
  edge-nodes work today without it and keep SPARQL simple.

## Authoring format and ingestion

Engineers keep writing **YAML/JSON**, not raw Turtle — per `RDF_and_ARROW.md`,
we "compile the topology to RDF internally." The pipeline:

```
YAML/JSON (or Turtle) --load_document--> in-memory model --map--> triples in a named graph
```

`load_document` (from `loader.rs`) still owns format decoding. A new mapping
step turns the friendly document into quads. Turtle/N-Triples may also be
ingested directly (oxigraph parses them), for schemas already published as RDF
(FHIR-RDF, OWL ontologies). Prefixes/CURIEs declared in the document expand to
full IRIs during ingestion, so callers can use short names.

## The wrappers (Rust)

Callers only ever see these types; `oxigraph::*` never leaks past this module
(`src/model/mod.rs`). All handles are cheap, `Clone`-able, and **read-only** —
only `ArchitectureGraph` ingests.

```rust
/// Sole owner and mutator of the store; named-graph aware.
pub struct ArchitectureGraph {
    store: Arc<Store>,
}

impl ArchitectureGraph {
    pub fn new_in_memory() -> Result<Self, ModelError>;

    // Ingestion (hidden from consumers of Element/Relationship).
    pub fn load_schema(&self, doc: &Path) -> Result<Schema, ModelError>;
    pub fn load_model(&self, doc: &Path, schema: &Schema) -> Result<Model, ModelError>;

    // SPARQL escape hatch, results mapped back to wrappers.
    pub fn query(&self, sparql: &str) -> Result<Vec<Element>, ModelError>;
}

/// Read-only handle to an element (node). O(1) to clone.
#[derive(Clone)]
pub struct Element { store: Arc<Store>, id: NamedNode }

impl Element {
    pub fn id(&self) -> &str;
    pub fn types(&self) -> Vec<String>;                 // rdf:type IRIs
    pub fn get(&self, property: &str) -> Option<String>; // first value, as string
    pub fn get_all(&self, property: &str) -> Vec<String>;// multivalued
    pub fn relationships(&self) -> Vec<Relationship>;    // where this is source or target
}

/// Read-only handle to a relationship (edge node). O(1) to clone.
#[derive(Clone)]
pub struct Relationship { store: Arc<Store>, id: NamedNode }

impl Relationship {
    pub fn id(&self) -> &str;
    pub fn rel_type(&self) -> Option<String>;
    pub fn source(&self) -> Option<Element>;
    pub fn target(&self) -> Option<Element>;
    pub fn get(&self, property: &str) -> Option<String>; // strings only, for now
}

/// Handle to a loaded schema (a named graph of vocabulary + SHACL shapes).
pub struct Schema { store: Arc<Store>, graph: NamedNode }

impl Schema {
    pub fn element_types(&self) -> Vec<String>;
    pub fn relationship_types(&self) -> Vec<String>;
    pub fn validate(&self, model: &Model) -> DiagnosticDocument; // SHACL (Phase 4)
}

/// Handle to a loaded model (a named graph of instance triples).
pub struct Model { store: Arc<Store>, graph: NamedNode }

impl Model {
    pub fn elements(&self) -> Vec<Element>;
    pub fn relationships(&self) -> Vec<Relationship>;
    pub fn element(&self, id: &str) -> Option<Element>;
    pub fn by_type(&self, type_iri: &str) -> Vec<Element>;
}
```

Property accessors are **string-only for now** (`Option<String>` /
`Vec<String>`); typed getters come later. Immutability is by discipline plus
ownership: nothing but `ArchitectureGraph` can insert, and once a schema/model
graph is loaded we treat it as frozen — "changing" it means materialising a new
graph.

**As built:** the owner is `ArchitectureStore`, and loading lives in
`model::workspace::Workspace`, which ingests each schema/model file's graph
exactly once per session and never touches it again. Two deliberate
exceptions, both confined to the workspace: an interactive session's
in-progress change set is recompiled on every `check` into fixed graphs of its
own (`gulliver:session/change-set`, plus its retraction graph), cleared and
re-ingested rather than added to; and `reload` discards the whole store to
pick up files edited on disk. Loaded files' graphs stay frozen.

## Model arithmetic

**Superseded by Phase 5 (`PHASE-5.md`) — kept here for history.** The
"materialise a new aggregate model per combination" approach below was the
pre-Phase-5 plan; it's replaced by resolving a `GraphView` over an import
closure plus retraction, computed fresh whenever a check/diff/export needs
it, never persisted as a new graph in the store. Never mutate in place
still holds; what changed is that "aggregate" no longer means "copy":

- **add / merge** — set **union** of the graphs a model's `imports:`
  (Phase 5) names, transitively — the same union a schema's own import
  closure already performs, applied to model data instead of vocabulary.
  Identical triples collapse automatically; resources with the same IRI in
  two operands merge by IRI with no extra work.
- **subtract / retract** — not change-set precedence over whole graphs, but
  **triple-level** retraction: a retraction graph asserts the literal triple
  being removed (same subject/predicate/object, ordinary vocabulary, no
  bespoke retraction predicate), and view resolution is
  `(∪ data graphs) − (∪ retraction graphs)`. Targeting the full triple
  rather than just a `(subject, predicate)` slot is what makes this
  commutative across sibling change sets: two change sets each retracting
  and replacing the same property leave both replacements present, and an
  actual conflict surfaces as an ordinary `sh:maxCount` violation on
  `check_model` rather than a precedence rule silently picking a winner.
  Whole-element retraction is sugar: it expands, at resolve time, to every
  triple currently asserted with that subject. Cascade (dangling
  relationships after an element is retracted) is **reported, not
  automatic** — `check_model`'s existing endpoint-resolution diagnostic
  already covers it; an author who wants the cascade retracts those
  relationships explicitly.

A change set is itself a graph: an **additions** graph, and optionally a
**deletions** set (triples, or SPARQL `DELETE` patterns). Building an aggregate
is deterministic and rebuildable:

```
aggregate = ∅ (or base graph)
for each change set in scenario order:
    aggregate = (aggregate ∪ additions) \ deletions
materialise aggregate into a fresh named graph, then SHACL-validate it
```

### Worked example (the real target)

1. Load the **SysML** schema graph and the **FHIR** schema graph.
2. Load a **joining metamodel** graph — correspondences binding SysML classes
   to FHIR classes (typed cross-references, not copies).
3. The combined schema = union of the three schema graphs.
4. Load the **base hospital model** (typed against the combined schema).
5. Overlay a **prospective change set** (e.g. a proposed integration).
6. Aggregate model = `union(base, change_set)` materialised into a new graph;
   SHACL-validate against the combined schema; report diagnostics.

## Validation flow

- **Phase 2 (read a schema):** load schema graph + shapes; confirm shapes parse
  and target declared classes; enumerate vocabulary.
- **Phase 4 (check a model):** run the schema's SHACL shapes against the model
  graph → violations → `DiagnosticDocument`.
- **Inheritance cycles:** a SPARQL query over `rdfs:subClassOf+` detecting a
  class reachable from itself; report the path (cycles are only prohibited
  where they must be, per `CLAUDE.md`).
- **Fitness tests (Phase 9):** additional SPARQL/SHACL predicates over an
  aggregate model.

## Alternatives considered

- **Option 1 (native Rust metamodel/model format)** — rejected; would require
  building our own query/view/transform machinery. Kept in `PHASE-2.md`.
- **Direct-predicate relationships** — rejected in favour of edge-nodes, for
  first-class relationship identity and properties.
- **SHACL-as-SPARQL (no extra dep)** vs **`shacl_validation` crate** — leaning
  to the crate; revisit if its maturity or dependency weight disappoints.
