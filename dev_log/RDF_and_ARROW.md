# RDF and Arrow

*An exploratory note on pairing RDF (topology) with Arrow (simulation numbers). Not adopted: simulation is roadmap item 13, not started.*

## The verdict: how to combine both inside Gulliver

The design concept for Gulliver highlights a critical engineering constraint: it targets schemas like SysML, ArchiMate, and FHIR, and runs Monte Carlo or state machine simulations.Because SysML/ArchiMate are highly relational graphs (Block → Port → Flow), and simulation variables are strictly mathematical numbers, neither RDF alone nor Arrow alone fully satisfies the requirements.

The ideal evolution of Gulliver is to treat RDF as your Topology Compiler and Arrow as your Simulation Engine:

```text
[YAML/JSON Input Source]
           │
           ▼
 ┌────────────────────────────────────────┐
 │       src/loader.rs (Rio/Serde)        │
 └────────────────────────────────────────┘
           │
           ├────────────────────────────────────────┐
           ▼                                        ▼
┌──────────────────────────────────────┐  ┌──────────────────────────────────────┐
│       Topological Operations         │  │       Parametric Operations          │
│         RDF Graph (Oxigraph)         │  │       Columnar Tables (Arrow)        │
├──────────────────────────────────────┤  ├──────────────────────────────────────┤
│ • Validates ArchiMate/SysML via SHACL│  │ • Holds bulk simulation metrics      │
│ • Traces graph dependency chains     │  │ • Fast mathematical calculations     │
└──────────────────────────────────────┘  └──────────────────────────────────────┘
           │                                        │
           └───────────────────┬────────────────────┘
                               ▼
 ┌──────────────────────────────────────────────────┐
 │    Gulliver Simulation Engine (State Machines)   │
 └──────────────────────────────────────────────────┘
```

Keep YAML/JSON as your input format: Engineers prefer writing YAML/JSON over writing raw Turtle code or managing binary Parquet tables.Compile the Topology to RDF Internally: When gulliver schema or gulliver model runs, map your classes and slots into an internal in-memory Oxigraph instance. Run SHACL to execute the fitness assertions and validate architectural constraints natively.Compile the Simulation Parameters to Arrow: When running Monte Carlo or state machine operations, extract the numerical variables from your model and flatten them into an Arrow RecordBatch. This allows your simulation loop to evaluate millions of data points across your configuration matrix under maximum speed and minimal memory tracking.This layout allows you to retain Gulliver's command-line UX while delegating parsing accuracy to the semantic web stack (RDF) and execution performance to the analytical dataframe stack (Arrow).Would you like to explore how to implement a SHACL shape validator inside your current src/schema.rs pipeline, or would you prefer a concrete code example demonstrating how to map an ArchiMate relationship table into an Arrow RecordBatch?AI responses may include mistakes. Learn more
