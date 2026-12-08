# Profiles and stereotypes

UML, SysML and ArchiMate all have a *profile* mechanism: a way to extend a
metamodel without editing it — «stereotypes» that attach to existing
metaclasses and carry extra tagged values. Gulliver has no separate profile
feature, because in RDF a profile is just **a schema that imports other
schemas and declares rules about their vocabulary**.

This page is about that pattern. For the mechanics of `imports:` itself see
[`yaml-schema.md`](yaml-schema.md).

## Why there's no special mechanism

UML needs profiles because a UML element has exactly one metaclass — you
can't simply say a Component is also a Protocol. RDF has no such
restriction, so most of the mechanism dissolves into things RDF already
does:

| UML profile concept | In Gulliver |
|---|---|
| «Stereotype» applied to an element | An extra `rdf:type` on the node, *or* a related element (see below) |
| Stereotype extends a metaclass | `extends:` (`rdfs:subClassOf`), or a relationship type whose permitted source is that metaclass |
| Tagged value | An ordinary property on the stereotype's class |
| Profile application | `imports:` |

A node may carry several types, and SHACL applies *all* their shapes to it —
which is exactly stereotype semantics: the base metaclass's constraints plus
the stereotype's own.

## Two ways to apply a stereotype

**As an extra type**, when the stereotype is a *kind of* the base thing and
every stereotyped element is its own case:

```yaml
# in the profile
classes:
  - name: CriticalInterface
    extends: arch:ApplicationInterface
```

```yaml
# in an implementation model
elements:
  - id: payments-api
    type: prof:CriticalInterface     # gets ApplicationInterface's shape too
```

**As a related element**, when the stereotype is a reusable definition many
elements share — a protocol, a standard, a classification:

```yaml
# in the profile
classes:
  - name: Protocol
    properties:
      - name: technology
        range: Technology
relationships:
  - name: usesProtocol
    source: [arch:ApplicationInterface]   # the extension rule
    target: [Protocol]
```

```yaml
# in an implementation model
relationships:
  - id: ips-uses-protocol               # the binding
    type: prof:usesProtocol
    source: ips-interface
    target: ips-protocol
```

The second is usually right for anything definition-like: one `Protocol`
element can be referenced by many interfaces, and it has its own identity
and its own tagged values. The first is right when the stereotype really is
a subtype.

> **A profile class that extends another schema's class** (`extends: b:Thing`) and its elements: the properties it inherits
> belong to the parent's namespace, so an element writes them as `"b:name": [...]`, using the label its model gave the
> parent's schema. A bare key lands in the profile's own namespace and does not satisfy the parent's required properties.
> See "Property keys" in [`yaml-model.md`](yaml-model.md).

## Where rules live, and where bindings live

This is the distinction that matters most, and it's easy to get backwards:

- **The profile declares rules.** "A Protocol may attach to an
  ApplicationInterface." "A Protocol carries a FHIR Bundle." These say what
  an implementation is *allowed* to assert. The profile names no particular
  interface.
- **The implementation model declares bindings.** "*This* interface uses
  *this* protocol." Many implementation models reuse one profile, so a
  binding in the profile would be exactly backwards.

`tests/fixtures/interface-profile.schema.yaml` and
`tests/fixtures/hospital-epr.model.yaml` are a worked pair: the profile says a
protocol may attach to an interface and carry an IPS Bundle; the EPR model
says which interface, which protocol, which document.

The payoff is that the rule is *enforced*. Attaching «Protocol» to a
`BusinessActor` instead of an `ApplicationInterface` is reported:

```
wrong-attachment value for gul:source has type(s)
["...archlang-epr#BusinessActor"], expected one of
["...archlang-epr#ApplicationInterface"]
```

That's the profile's extension rule doing its job — nothing in the model
said BusinessActor was wrong; the profile did.

## Layering

```
archlang-epr.schema.yaml        fhir-lite.schema.yaml       base vocabularies, self-contained
              \                        /
               \                      /
              interface-profile.schema.yaml       imports both; declares rules only
                          |
                  hospital-epr.model.yaml                names all three; holds bindings
```

`interface-profile.schema.yaml` imports both base vocabularies at the *schema*
level (`imports: [arch:@archlang-epr, fhir:@fhir-lite]`), the mechanism
`yaml-schema.md` describes: without it, the profile couldn't reference
`arch:ApplicationInterface` or `fhir:Bundle` at all. The labels (`arch`,
`fhir`) are the profile's own choice, and where the two ids are found is the
library path's business (`gulliver doc library`).

The implementation model names the schema ids it's based on in its own
`schemas:`, each under a label *it* chooses:
`[default:@archlang-epr, fhir:@fhir-lite, prof:@interface-profile]`. Naming a
schema there gives the model its label for that vocabulary *and* folds the
schema into the set `gulliver model` validates against.

The one thing `schemas:` does **not** do is walk a named schema's own
`imports:` to give the model labels for more schemas. `hospital-epr.model.yaml`
writes `arch:`, `fhir:`, and `prof:`-qualified types directly, so it names
all three — even though `interface-profile` already imports two of them at
the schema level. A model that used *only* the profile's own stereotype
(writing nothing bare or `fhir:`-qualified) could get away with naming just
the profile; the base vocabularies would still be found, loaded and checked
through the profile's own schema-level closure, just not contributing any
label the model itself needs.

Naming a base vocabulary as well as the profile that imports it gives the
model a label, not a second copy: the base is seen through the profile. That
matters when the profile narrows the base.

## Narrowing a vocabulary

A profile can also take away what it imports: a class or relationship type
the programme does not use (`retract:`), or one property of a class
(`unset:`).

```yaml
id: northvale-profile
imports: [arch:@archlang-epr]
retract: [arch:BusinessActor]
unset:
  - {class: arch:ApplicationComponent, property: name}
```

A model that names the profile cannot use `BusinessActor`, even if it also
names `archlang-epr` for the `arch:` label; `archlang-epr` itself is
unchanged. A class of the base that extends a retracted one, or a
relationship type left with no source or target class, is reported against
the profile, naming the file. See "Taking things away" in `yaml-schema.md`
(`gulliver doc yaml-schema`).

`imports:` (a genuinely different field) is unrelated to any of this: it's
what composes *data* from another *model*, by id. So `hospital-epr` could
itself become an import target for a change set that adds or retracts some
of its bindings — `imports: [epr:@hospital-epr]` — that's `imports:`'s job.

## Modelling a payload

A protocol that "points at a FHIR type" is tempting to model as a property
whose value *is* a class (`payload: fhir:Bundle` as a type reference). That
would be OWL punning — treating a class as an individual — and Gulliver
doesn't support it.

Model the payload as a first-class element instead:

```yaml
relationships:
  - name: carriesPayload
    source: [Protocol]
    target: [fhir:Bundle]
```

The implementation model then has an actual `fhir:Bundle` element for the
document exchanged, with its own properties (`type: [document]`, a profile
URL, and so on) and its own `entry` relationships to what it contains. This
is better architecture modelling anyway — the payload is a thing in the
architecture, not a string naming a type — and it needs no machinery beyond
what relationships already do.
