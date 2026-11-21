# Coding hints and stages

*An early note (before Phase 1): the intended implementation order and dependency set. The code and `CLAUDE.md` are current; this is the starting plan.*

Build Gulliver first as a **schema-driven model compiler and checker**, leaving scenarios and simulation until the semantic core is trustworthy.

## Minimal dependencies

```
serde          # Rust types ↔ documents
serde_json     # JSON plus generic property values
serde-saphyr   # YAML
clap           # command-line interface
thiserror      # structured internal errors
```

Use Rust’s standard test framework. No graph library, async runtime, schema validator or code generation initially.

##  Schema document types

Create concrete Rust types describing a metamodel (example code only)

```
struct SchemaDefinition {
    id: String,
    version: String,
    imports: Vec<SchemaReference>,
    element_types: Vec<ElementTypeDefinition>,
    relationship_types: Vec<RelationshipTypeDefinition>,
}

struct ElementTypeDefinition {
    name: String,
    extends: Option<String>,
    properties: Vec<PropertyDefinition>,
}

struct RelationshipTypeDefinition {
    name: String,
    source_types: Vec<String>,
    target_types: Vec<String>,
}

struct PropertyDefinition {
    name: String,
    value_type: PropertyType,
    required: bool,
}
```

Derive `Deserialize` for YAML/JSON loading. These Rust types are effectively Gulliver’s fixed schema-of-schemas.

##  Common document loader

Both formats should produce the same Rust structures:

```
fn load_document<T: DeserializeOwned>(
    path: &Path,
) -> Result<T, LoadError>;
```

Select the decoder using the file extension:

```
.yaml / .yml → serde-saphyr
.json        → serde-json
```

Keep format handling out of the rest of the application.

##  Compile schemas

Convert one or more loaded schema definitions into an immutable lookup structure.

We will create new schema by adding / overloading or subtracting schema definitions.

Implementations will implement schema traits to check models against schema returning result objects.


## Load the raw model

The model structure remains generic. 
Similarly we need structure for atomic models, and model algebra - adding, merging, removing models. Each model maps to a schema. It needs to be loaded, then checked for schema compliance

Each model, like schema, is immutable on construction.

## Handling cycles

Do not prohibit all cycles: many architecture relationships legitimately form cyclic networks.

Instead:

- Every traversal maintains a `visited: HashSet<ElementKey>`.
- Path traversal terminates when an element has already been visited.
- Schema inheritance uses three-state DFS: unvisited, visiting, complete.
- Specific checker passes prohibit cycles only for relationships that must be acyclic, such as inheritance or composition.
- Report the actual cycle path in the diagnostic.

No graph library is required for this.

**Open question, found while implementing Phase 2's schema-inheritance
check:** the three-state DFS above is proven out for `rdfs:subClassOf`
(schema element-type inheritance) — see `check_schema`/`find_subclass_cycle`
in `src/model/checks.rs`. Composition is a relationship between *model*
elements, not schema element types, so it isn't checkable until models load
(Phase 3+). At that point, nothing in the schema format yet lets a schema
author mark *which* relationship type is the acyclic kind — `RelationshipSource`
(`src/model/schema_source.rs`) is generic; a relationship named `composition`
is structurally identical to one named `serving`. Before implementing
model-level cycle checks, decide how a schema declares "this relationship
type must be acyclic" — an explicit annotation, so the same DFS machinery
generalizes to whatever a schema calls its acyclic relationship(s) — rather
than hardcoding the name `composition` into Gulliver's own code, which would
tie the (metamodel-agnostic) tool to one particular metamodel's vocabulary.

## CLI

Start with four commands:

```
gulliver schema archlang.yaml 

gulliver model health-care.yaml \
    --schema archlang.yaml \
    --schema fhir.yaml

gulliver model check health-care.yaml \
	--schema archlang.yaml \
    --schema fhir.yaml

gulliver model test test-fixture.yaml \
	--model health-care.yaml 
```

output would be in yaml format (subject to flags)

## Types

```
SchemaDocument
ModelDocument
DiagnosticDocument
```




