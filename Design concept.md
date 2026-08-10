

# Gulliver Architecture Continuum

## Vision and Requirements Baseline

**Status:** Draft v0.1  
**Purpose:** Establish the product vision, conceptual model, stakeholders, viewpoints and initial requirements for an executable enterprise architecture continuum tool - Gulliver

---

## 1. Vision

Gulliver will support a semantic, version-controlled architecture environment in which an enterprise can describe its strategy, programmes, operating model, information, applications, integrations, technology and runtime realisations as one connected continuum.

It is a tool that will allow architecture to evolve incrementally without requiring each future state or programme scenario to become an independent copy or fork of the enterprise model. It brings the discipline of software design - including incremental change control, A/B testing, test driven development, and code modularity - to architecture.

Gulliver is a command line tool and environment support which when used in conjunction with `git` management and other supporting assets, provides a way to transform and interrogate software model views, architectures and run simulations. 

Gulliver instances run in a concert, for example in k8s networks, could be configured to mainatin a highly scaled set of enterprise architecture modelling capabilities.

Gulliver will be largely ‘headless’ processor, with view tools and integration added on - so no attempt to handler user interface for example. Views will be created. interactive views could be handled with change commands.

Architecture Spaces, decisions, scenarios, change sets, requirements, standards, tests and realisations will be first-class model elements with stable identities and explicit relationships. It will model 'spaces' of evidence and supporting documentation, and how that evidence results in a proposed change set to layer on top of an underlying model.

In essence, Gulliver is an architecture compiler and runtime. 

The platform will enable users to:

- move from enterprise intent down to implementation and runtime evidence;
    
- move from implementation evidence back to the decisions and outcomes it supports;
    
- explore alternative scenarios without duplicating the underlying architecture;
    
- protect committed architectural decisions through executable fitness functions;
    
- retain provisional decisions and unresolved options without prematurely fixing the design;
    
- determine whether a proposed change set remains compatible with previous requirements, assumptions and decisions;
    
- represent multiple realisations of a reference architecture;
    
- validate implementation artefacts against standards such as FHIR;
    
- generate stakeholder-specific architecture views from the same semantic model;
    
- simulate potential future architecture states and operating conditions;
    
- use AI to propose evidence-backed changes while retaining human and policy control over acceptance.
    
The architecture description will be treated as an executable knowledge base, not as a collection of diagrams.

Gulliver distinguishes between a meta-model (or schema), a model change set, and a simulation as three distinct levels or execution. 

The  design choices to effectively model the schema, for example Archimate, the model, for example a hospital,  all in YAML or some other data language. Models and possibly schema will be modelled as additive change sets. Similarly we will specify fitness and other test predicates. Therefore a set of base predicates can be tested against various combinations of change set to test the fitness of scenarios. We then have a Gulliver runtime mode, which can create simulations of different model change sets, running tests and simulations appropriately.  Specifically because we use Change sets to check scenarios, and those scenarios are composite and additive, we do not have to use version forking to determine different scenarios.  

Targeted schema will include: SysML, Archimate, FHIR standards, UAF viewpoint definitions, raw operational statistical models and so on. It will use test driven architecture to prove Scenarios are supported by a change set even as other change sets are layerd on top (or otherwise prove the impact of those change sets). It will provide view transforms from models, it will validate models against schema, it will run simulations on models using state machine realisations and monte carlo, random forest and callouts to agents. It will respond to agents as required.

---

## 2. Entities of interest

Gulliver distinguishes two classes of entity of interest.

### 2.1 Product entity of interest

The **Gulliver platform** is the product being specified by this requirements baseline.

It includes:

- example (test) semantic meta-models  
    
- example (test) model repositories and versioning;
    
- scenario resolution, including linking scenarios to ‘plateaus’ and equivalent entities
    
- decision and requirement management;
    
- validation and fitness execution, similar to BDD;
    
- document interpretation - creating literate views of the contents
    
- view generation;
    
- standards integration; linking architectural and standards models together by extension
    
- simulation;
    
- user interfaces and APIs.

- command line interface
    

### 2.2 Managed entities of interest

A Gulliver workspace may describe one or more managed entities, including:

- an enterprise;
    
- an integrated care system or provider organisation;
    
- a programme or portfolio;
    
- a service line;
    
- a healthcare ecosystem;
    
- an information domain;
    
- a product or platform;
    
- a system of systems;
    
- a reference architecture;
    
- a deployed IT estate.
    

A managed entity may contain or interact with other managed entities. Boundaries and environments must therefore be explicit rather than assumed.

These entities are managed in a different git repository, or other source, to Gulliver itself. for example a repository may have a representation of a particular version of Archimate, and mapping to NHIR standards. This is distinct to the Gulliver repo which maintains the tool, plus code tests and simplified schema and test models.

---

## 3. Guiding principles

### 3.1 One continuum, many configurations

There shall be one network of canonical architectural identities. Scenarios will select, modify or qualify that network rather than clone or branch it.

### 3.2 Models are authoritative; views are derived

Diagrams, catalogues, matrices and reports will be generated view components. Presentation layout will not constitute architectural truth.

### 3.3 Model Spaces support evolving architecture concerns

A model space identifies an architectural stratum or aspect.

In more detail, the purpose of a model space is to differentiate the input materials and evidences from different concerns.  For example, we would use a programme model space to represent evidence and data supporting programme plan. This will be used by an agent network to generate the concomitant Spaces content in the appropriate schema, probably a transformation viewpoint. By having separate Spaces, we can make sure we don't contaminate the core architectural model with potential Change sets that support one or more Spaces. 

#### 3.3.1 Example: Programme Impact Reference Implementation

Gulliver is a general-purpose framework for combining multiple independently defined models into a **Model Stack**. It does not prescribe programme, solution, product or enterprise spaces. Each model in a stack may use a different metamodel, source, level of detail and validation policy, while correspondences bind elements across the stack.

One reference implementation uses four models:

1. A **Programme Model**, derived from a programme plan and business case. It describes outputs, milestones and benefits well, but may describe capabilities and architectural components imprecisely.
    
2. A **System Architecture Model**, giving a detailed account of the affected system’s capabilities, components, interfaces, information and environments.
    
3. A **Technology Catalogue Model**, describing products, platforms, standards and available implementation technologies.
    
4. An **Enterprise Architecture Model**, containing the overarching capabilities, principles, protected decisions, baseline architecture and conformance tests.
    

The first model begins as a pool of programme documents. AI interprets these sources and proposes structured programme elements. The system, technology and enterprise models are already supplied as Gulliver models or compatible model views.

The AI then proposes a **Programme Impact Model** that binds the programme elements to elements in the other three models. For example:

- A programme output realizes an enterprise capability.
    
- A system component implements a programme output.
    
- A technology product supports or constrains a system component.
    
- A milestone gates entry into a proposed plateau.
    
- A benefit is linked to the capabilities and outcomes expected to produce it.
    

These bindings refer to existing elements using stable identities; they do not copy or fork the underlying models. Proposed architectural changes are represented explicitly as additions, modifications and correspondences.

Gulliver evaluates the resulting model stack using the baseline tests supplied by the Enterprise Architecture Model. Test failures expose missing mappings, incompatible decisions, unsupported benefit claims or incomplete Realisation paths. The Programme Impact Model and its proposed changes are iterated until the applicable tests pass.

This is one use of Gulliver’s more general mechanism: stack independently governed models, bind their elements through typed correspondences, and validate the combined interpretation using executable tests.

### 3.4 Decisions are progressive

The model must represent decisions that are:

- open;
    
- under investigation;
    
- provisional;
    
- conditionally approved;
    
- committed;
    
- superseded;
    
- rejected;
    
- waived for a defined scope.
    

The platform must not force every architecture element to appear more certain than the available evidence supports. We use properly managed change sets to accomplish this.

### 3.5 Requirements lead to evidence

Requirements, principles and decisions must be capable of producing executable checks. A check result must trace back to the concern and decision that caused the check to exist.

Evidence will be met by a special schema that maps across the relevant Spaces. So there would be an EA Evidence schema, mapping evidence to Archimate elements. 

### 3.6 Reference and realisation are distinct

A reference architecture describes reusable intent and constraints. A realisation describes one implementation of that reference in a specific organisational, technical and temporal context.

Several realisations may conform to the same reference architecture.

### 3.7 AI proposes; governance disposes

AI-generated interpretations and model changes are proposals. They must retain provenance, confidence and source references and pass the same review and validation process as human-authored changes.

Gulliver has a recommended usage model which supports evolution of architecture domains, with reference examples. Gulliver may need commands to allow differencing of models to extract change sets, and automation examples and prompting to guide effective governance into teams and AIs. For example, a reference change set model for folding a programme case onto an enterprise architecture. 

### 3.8 Intended and observed architecture are distinct

The architecture an organisation intends to have must not be confused with the architecture discovered from code, configuration, infrastructure or telemetry.

Conformance is established by comparing intended and observed states.

---

## 4. Core conceptual model and implementation patterns

Not every concept here needs to be a first class element of the Gulliver root schema and command set, but many are in fact implementation patterns.
### 4.1 Architecture continuum

An **Architecture Continuum** is the governed collection of architectural identities, relationships, decisions, evidence and configurations for a managed entity.

It contains: 

Schema files
Model files
Fitness tests
Model mappings across schema and models
Change sets 
Reference source files
Simulation integrations

Schema and models support 'model arithmetic' - you can add, transform, and delete elements in one model from another via the change set definition.

The Change set may include model elements, or reference model files. If a file has an element the defailt assumption is 'add' but it could also 'merge', 'delete' depending on a change set instruction. 

### 4.2 Spaces

A **Space** is a first-class architectural element defining a recognised stratum or aspect of the continuum.

The purpose of a Space is to allow a set of supporting evidence and motivation for creating part of a model increment, join or variation, while keeping the change separate from other elements. As such a Space is a kind of Change Set.

Spaces may be nested or partially ordered. They shall not be required to form a rigid linear stack.

An architectural element may participate in more than one Space where its semantics justify this. Space membership must therefore support an explicit relationship rather than physical containment alone.

The process of creating model content from source pools via users and/or agents is a valuable part of the process of using Gulliver, hence the importance of linkage

### 4.3 Scenario

A **Scenario** is a named and versioned configuration describing a possible path through architecture change. The scenario takes existing model change sets and describes the motivation for their combination. 
    
A scenario is an overlay on the continuum. It is not an independent copy of the model.

### 4.4 Change set

A **Change Set** is an atomic, reviewable package of semantic changes. 

It contains or links to a set of model elements in a compliant schema, with possible mapping

Change sets may depend on, conflict with or exclude other change sets. It may add or remove, merge or change elements.

### 4.5 Stable state

A **Stable state** is a resolved architecture configuration intended to remain sufficiently stable during a defined interval or phase. The state is stable where a number of change sets satisfy a set of fitness criteria. 

    
### 4.6 Model linkage

A linkage can be used to map external references imported from one change set to exported elements in another.
### 4.8 Fitness specification

A **Fitness Specification** is an executable or assessable statement derived from a concern, requirement, principle or decision.
    

### 4.9 Evidence and observation

**Evidence** supports a claim, decision, requirement or test result.

**Observation** records something discovered or measured about the managed entity.

We may chose to use evidential schema for evidence.

### 4.10 Views 

A model which describes a structured definition for one of a pre-defined set of view putputs, where the view might or might not be a model instance, or may be some other binary formal. For example, creating GraphViz .dot files.

### 4.11 Automations and simulations

A mapping from an aggregate model into a state machine or other aithomation that can run a simulation or other activitiy. 

- State Machine execution - builds and runs a state machine with given parameters
- Model execution - e.g. Agent invocation, Random Forest, monte-carlo simulation

---

## 5. Stakeholders and users

Not every stakeholder will be a direct platform user. The system must nevertheless represent their concerns.

|Stakeholder or user|Primary concerns|
|---|---|
|Executive sponsor, board or accountable officer|Strategic alignment, outcomes, benefits, investment, risk and confidence|
|Programme director and PMO|Scope, milestones, dependencies, plateaus, delivery confidence, costs and benefits|
|Finance and commercial stakeholders|Funding, affordability, supplier commitments, benefits Realisation and scenario comparison|
|Enterprise architect|Cross-Space coherence, decisions, standards, dependencies, transition states and architectural integrity|
|Business architect and business analyst|Capabilities, value streams, operating model, requirements, processes and organisational impacts|
|Clinical, operational and service stakeholders|Safety, usability, workflow, service continuity, patient outcomes and operational feasibility|
|Patient, citizen or service-user representative|Experience, access, equity, privacy, transparency and outcomes|
|Information and data architect|Information meaning, ownership, lineage, quality, lifecycle and semantic interoperability|
|Integration and interoperability architect|Interfaces, events, FHIR profiles, terminology, compatibility and integration boundaries|
|Solution and software architect|System structure, patterns, quality attributes, decisions, dependencies and implementation constraints|
|Engineer and delivery team|Actionable contracts, code ownership, tests, APIs, build pipelines and deployable specifications|
|Platform engineer, operator and SRE|Deployment, capacity, reliability, recoverability, observability, cost and runtime drift|
|Security, privacy and clinical-safety authority|Threats, controls, trust boundaries, privacy, safety arguments and assurance evidence|
|Auditor, regulator or assurance reviewer|Traceability, provenance, compliance, decision history and reproducible evidence|
|Supplier or delivery partner|Contractual boundaries, permitted interfaces, standards, acceptance tests and dependencies|
|Model steward or architecture librarian|Identity, data quality, metamodel governance, duplicates, provenance and lifecycle|
|AI-assisted modelling user|Explainability, confidence, source citations, semantic diffs and controlled acceptance|

---
