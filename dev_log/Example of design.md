# Example of design: an ArchiMate/FHIR vertical slice

*An early illustration (before Phase 1) of how packages, a configuration and a compiled operational model fit together. The metamodel names are examples; Gulliver itself ships no ArchiMate or FHIR schema (see `PHASE-9.md`).*

Here is a deliberately small Gulliver vertical slice. The key distinction is that Gulliver would not “simulate ArchiMate” directly. It resolves an architecture configuration and compiles the operationally relevant parts into a simulation model.

## 1. Metamodel packages

ArchiMate and FHIR are separate packages that can coexist and cross-reference one another.

```
# metamodels/archlang-lite.yaml
metamodel:
  id: archlang-lite
  version: 0.1

  types:
    - id: Capability
      kind: element
      layer: strategy

    - id: BusinessActor
      kind: element
      layer: business

    - id: BusinessService
      kind: element
      layer: business

# etc...

  relationships:
    - id: assignment
      from: [BusinessActor, ApplicationComponent]
      to: [ApplicationFunction]

    - id: realization:
      from: [ApplicationFunction, ApplicationService]
      to: [Capability, BusinessService, ApplicationService]

# etc...  
```


## 2. Health-and-care architecture model

An EPR’s internal features are modelled as `ApplicationFunction`s. I would reserve ArchiMate `Capability` for what the organisation or system-of-interest is able to do.

```
# models/health-and-care.yaml
model:
  id: health-and-care
  schema:
    - id: archlang-lite@0.1
      as: arch

  elements:

    # Enterprise capability
    - id: cap-integrated-record
      type: arc.Capability
      name: Integrated longitudinal care record

    # Users and services
    - id: ambulance-clinician
      type: arc.BusinessActor
      name: Ambulance clinician

    - id: summary-service
      type: BusinessService
      name: Retrieve patient summary

  relationships:
  
    - type: serving
      from: summary-service
      to: ambulance-clinician
# etc...
```


## 3. Runtime annotations

Architecture elements remain stable. Runtime characteristics are attached separately so that estimates, observations and simulated values are not confused with architectural facts.

TBD

# implementation hints

Use immutable models
Import yaml or json using a crate
May need Arc references for simulation and linkage from model to metamodel?

## specification

Remember this is a simple command line like a compiler / interpreter for architecture model files using arbitrarily mapped schema. 

