# Graph wrapper: hints on using an RDF library

*An early note, kept for the reasoning. The decision it fed is `PHASE-2.md`; the architecture is `RDF wrapping design.md`.*

Another #LLM provides these hints to use RDF libraries as an abstraction of model elements. The advantage of doing this is that I don't have to write my own inquiry language and quite a lot of views and transformations will be available by libraries.

This is its advice:

To achieve maximum performance while hiding implementation details, we avoid copying strings during structural graph operations. Instead, we use oxigraph::model::Term structures wrapped inside an internal thread-safe transactional pointer (Arc<Store>).This architecture implements an immutable, zero-cost Element handle. It uses a Metamodel validation pattern via internal queries, and implements a unified Query pipeline that translates SPARQL solution bindings directly into your clean wrapper instances.The Source Architecture Layout (src/model/mod.rs)rustuse std::sync::Arc;
```use oxigraph::store::{Store, StorageError};
use oxigraph::model::{NamedNode, NamedOrBlankNode, Quad, Term};

// A unified custom error tracking type for Gulliver 
#[derive(Debug)]
pub enum ModelError {
    Storage(StorageError),
    InvalidUri(String),
    QueryCompilation(String),
    MetamodelViolation(String),
}

/// An immutable, cheap-to-clone handle representing a SysML architecture object.
#[derive(Clone)]
pub struct Element {
    store: Arc<Store>,
    id: NamedOrBlankNode,
}

impl Element {
    pub(crate) fn new(store: Arc<Store>, id: NamedOrBlankNode) -> Self {
        Self { store, id }
    }

    pub fn id(&self) -> String {
        match &self.id {
            NamedOrBlankNode::NamedNode(n) => n.as_str().to_string(),
            NamedOrBlankNode::BlankNode(b) => b.to_string(),
        }
    }

    /// Read a specific property literal safely out of the graph database cache
    pub fn get_property(&self, predicate_uri: &str) -> Option<String> {
        let predicate = NamedNode::new(predicate_uri).ok()?;
        self.store
            .quads_for_pattern(Some(self.id.as_ref()), Some(predicate.as_ref()), None, None)
            .next()
            .and_then(|res| res.ok())
            .and_then(|quad| match quad.object {
                Term::Literal(lit) => Some(lit.value().to_string()),
                Term::NamedNode(node) => Some(node.as_str().to_string()),
                _ => None,
            })
    }

    /// Fast compliance assertion: Verifies if this element adheres to a specific Metamodel Class
    pub fn complies_with(&self, metamodel_class_uri: &str) -> Result<bool, ModelError> {
        let rdf_type = NamedNode::new("http://w3.org")
            .map_err(|_| ModelError::InvalidUri("rdf:type".to_string()))?;
        let target_class = NamedNode::new(metamodel_class_uri)
            .map_err(|_| ModelError::InvalidUri(metamodel_class_uri.to_string()))?;

        // Fast path query check inside the indexed SPOG memory matrix
        let has_type = self.store
            .quads_for_pattern(
                Some(self.id.as_ref()),
                Some(rdf_type.as_ref()),
                Some(target_class.as_ref()),
                None
            )
            .next()
            .is_some();

        Ok(has_type)
    }
}

/// Opaque executor wrapper managing semantic graph evaluation pipelines
pub struct Query {
    store: Arc<Store>,
    raw_sparql: String,
}

impl Query {
    pub fn new(store: Arc<Store>, sparql: impl Into<String>) -> Self {
        Self { store, raw_sparql: sparql.into() }
    }

    /// Executes a SPARQL SELECT query and maps results directly to internal opaque Elements
    pub fn execute(&self) -> Result<Vec<Element>, ModelError> {
        use oxigraph::sparql::{QueryResults, EvaluationError};

        let results = self.store.query(&self.raw_sparql)
            .map_err(|e| ModelError::QueryCompilation(e.to_string()))?;

        let mut elements = Vec::new();

        if let QueryResults::Solutions(solutions) = results {
            for solution_res in solutions {
                let solution = solution_res.map_err(|e| ModelError::QueryCompilation(e.to_string()))?;
                
                // Inspect variables in the row. If any map to an RDF Entity, capture it as an Element.
                for (_, term) in solution.iter() {
                    match term {
                        Term::NamedNode(node) => {
                            elements.push(Element::new(
                                Arc::clone(&self.store),
                                NamedOrBlankNode::NamedNode(node.clone()),
                            ));
                        }
                        Term::BlankNode(node) => {
                            elements.push(Element::new(
                                Arc::clone(&self.store),
                                NamedOrBlankNode::BlankNode(node.clone()),
                            ));
                        }
                        _ => {} // Skip naked data literals
                    }
                }
            }
        }

        Ok(elements)
    }
}

/// Root runtime instance managing the underlying purely in-memory Oxigraph instance
pub struct ArchitectureGraph {
    store: Arc<Store>,
}

impl ArchitectureGraph {
    pub fn new() -> Result<Self, ModelError> {
        let store = Store::new().map_err(ModelError::Storage)?;
        Ok(Self { store: Arc::new(store) })
    }

    /// Mutator to insert SysML structures into memory (Hidden from general consumer view)
    pub fn insert_statement(&self, s_uri: &str, p_uri: &str, o_uri: &str) -> Result<(), ModelError> {
        let s = NamedNode::new(s_uri).map_err(|_| ModelError::InvalidUri(s_uri.to_string()))?;
        let p = NamedNode::new(p_uri).map_err(|_| ModelError::InvalidUri(p_uri.to_string()))?;
        let o = NamedNode::new(o_uri).map_err(|_| ModelError::InvalidUri(o_uri.to_string()))?;
        
        let quad = Quad::new(s, p, o, NamedOrBlankNode::DefaultGraph);
        self.store.insert(&quad).map_err(ModelError::Storage)?;
        Ok(())
    }

    /// Factory method to allocate a generic operational Query pipeline
    pub fn prepare_query(&self, sparql: impl Into<String>) -> Query {
        Query::new(Arc::clone(&self.store), sparql)
    }
}
```
Use code with caution.Verification and Operational Test Routine (src/main.rs)
This code populates an in-memory graph with SysML/UML elements, verifies metamodel compliance, and executes a complex graph trace query without leaking Oxigraph primitives.rustmod model;

```
use model::ArchitectureGraph;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Initialise our high-performance transient in-memory architecture graph
    let graph = ArchitectureGraph::new()?;

    // Vocabulary shortcuts
    let rdf_type = "http://w3.org";
    let sysml_block = "http://omg.org";
    let uml_classifier = "http://omg.org";
    let sysml_name = "http://omg.org";
    let sysml_part = "http://omg.org";

    // 2. Load architectural relationships (Subject -> Predicate -> Object)
    // Instantiating elements
    graph.insert_statement("ex:PowerUnit", rdf_type, sysml_block)?;
    graph.insert_statement("ex:PowerUnit", sysml_name, "Primary Power Module")?;
    
    graph.insert_statement("ex:BatteryCell", rdf_type, sysml_block)?;
    graph.insert_statement("ex:BatteryCell", sysml_name, "Lithium Storage Core")?;
    
    // Structuring topology connections (PowerUnit owns BatteryCell)
    graph.insert_statement("ex:PowerUnit", sysml_part, "ex:BatteryCell")?;

    // Also assert that a SysML Block structurally derives from a UML Classifier metamodel element
    graph.insert_statement("ex:PowerUnit", rdf_type, uml_classifier)?;

    // 3. Prepare and run structural validation and graph queries
    println!("--- Testing Metamodel Compliance Assertions ---");
    let query_all = graph.prepare_query("SELECT ?element WHERE { ?element <http://w3.org> <http://omg.org> }");
    let discovered_elements = query_all.execute()?;

    for element in discovered_elements {
        println!("Inspecting Element ID: {}", element.id());
        
        // Asserting compliance against another structural meta-model node definition
        let complies_with_uml = element.complies_with(uml_classifier)?;
        println!("  > Complies with UML Metamodel Base (Classifier)? {}", complies_with_uml);
        
        if let Some(name) = element.get_property(sysml_name) {
            println!("  > Extracted Local Variable Name: {}", name);
        }
    }

    println!("\n--- Running Trace Routing Query Pipeline ---");
    // This semantic trace recursively hunts for nested subcomponents through any depth path
    let trace_query = graph.prepare_query(
        "SELECT ?subcomponent WHERE { <ex:PowerUnit> <http://omg.org>+ ?subcomponent }"
    );
    
    let path_results = trace_query.execute()?;
    for child in path_results {
        println!("Detected downstream transitive dependency element: {}", child.id());
    }

    Ok(())
}
```
Use code with caution.Highlights of This ArchitectureZero Leakage: Users only interact with ArchitectureGraph, Query, and Element. The underlying oxigraph::store::Store is hidden.Highly Optimised Memory Access: By storing and passing Arc<Store>, calling .clone() on an Element creates an immediate O(1) tracking handle without copying the graphic topology strings or integer arrays.Polymorphic Model Extensions: The .complies_with check operates via instant index matching, allowing you to pass an arbitrary object identifier to check structural composition rules on demand
