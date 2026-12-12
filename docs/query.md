# Querying a model or schema

`gulliver query` runs a SPARQL **SELECT** or **ASK** over what a model (or a
schema) *is* — the same resolved view `view` draws and `check` checks — and
prints the answer.

```
gulliver query @my-model --sparql 'SELECT ?e WHERE { ?e a default:Capability }'
gulliver query @my-model --file reachable.rq --format table
gulliver query @my-schema --sparql 'SELECT ?c WHERE { ?c rdfs:subClassOf default:Capability }'
```

The target is a file or `@id`, as everywhere (one id at a time). Give the query
as `--sparql <text>` or `--file <path>`, not both. On the command line `--file -` reads
the query from standard input, so one can be piped in:
`cat reachable.rq | gulliver query @my-model --file - --format table`. (At the `repl`
prompt standard input is the prompt, so `-` is not offered there.) To *draw* what a query
selects rather than list it, see `--select` in `gulliver doc view`. Over MCP it is the `query`
tool; at the `repl` prompt quote the text with `'…'` or `"…"` — the other kind of quote
inside it is literal: `query @m --sparql 'SELECT ?e WHERE { ?e default:name "x" }'`.

## What the query sees

- **A model:** its own parts plus everything it `imports:`, with retractions
  applied — exactly what `view` shows. `--own` narrows it to the target's own
  parts. A model that retracts something no longer has it, and what it retracted
  from is unaffected.
- **The schemas it uses**, in the same dataset, so class hierarchies can be
  followed (`?e a/rdfs:subClassOf* default:Capability` finds instances of a class
  *and its descendants*).
- **A schema target:** the schema and the schemas it imports (`--own`: itself).
- The default graph is a merged, de-duplicated copy of that view, built for the
  query and discarded after, so parts that assert the same triple are not counted
  twice. The individual part graphs are available as named graphs —
  `GRAPH ?g { … }` says which part asserted something (a model that retracts has
  one resolved graph for everything it holds).

## Prefixes: no IRIs to write

The target's own labels are the prefixes, mapped to the namespaces they stand
for:

| prefix | is |
|---|---|
| `:` | the target's own namespace — its own element ids (`:cap-integrated-record`) |
| each `schemas:` label | that schema's namespace; `default:` is the default schema's, so `default:Capability` is a class |
| each `imports:` label | that model's namespace, for what it declared (`base:ambulance-clinician`) |
| `gul:` `rdf:` `rdfs:` `xsd:` `sh:` | built in |

For a schema target, `:` and `default:` are the schema's own namespace, and an
imported schema is reached by its label. An unknown prefix is reported with the
ones available, and where in the query it is.

**A viewpoint's query.** `gulliver query @model --viewpoint <id>` runs the `select:` query a
viewpoint carries (see `gulliver doc viewpoints`), in place of `--sparql` or `--file`. The prefixes
are then the viewpoint's own `schemas:` labels, not the model's, with the built-in ones and `:` as
above.

## How the data is shaped

```
?e   a default:Capability .              # an element is typed with its class
?e   default:name "Integrated record" .  # a property: the predicate is in the schema's namespace
?r   a default:serving ;                 # a relationship is a node…
     gul:source ?a ; gul:target ?b .     # …with a source and a target
?c   a rdfs:Class .                      # classes (and relationship types) are declared in the schema
?c   rdfs:subClassOf ?parent .
?c   gul:package "Domain::View" .        # where a class sits, if the schema says
```

A schema declares the properties of a class as SHACL: the class has a node shape (`sh:targetClass`), and each property is a blank node
under `sh:property` with its `sh:path` and, where stated, `sh:datatype` (a value type), `sh:class` (the class an element-valued property
points to), `sh:minCount` and `sh:maxCount` (1 for required, or single-valued). To list what a class declares, including what it inherits:

```
SELECT ?class ?path ?min ?max ?datatype ?range WHERE {
  default:Strategy rdfs:subClassOf* ?class .                  # the class and its ancestors
  ?shape sh:targetClass ?class ; sh:property ?prop .
  ?prop sh:path ?path .
  OPTIONAL { ?prop sh:minCount ?min }  OPTIONAL { ?prop sh:maxCount ?max }
  OPTIONAL { ?prop sh:datatype ?datatype }  OPTIONAL { ?prop sh:class ?range }
} ORDER BY ?class ?path
```

Run it against the **schema** (`query @phase`, or `--own` for the schema's own parts only). A property that a local schema part adds to a class
appears here too, with `?class` the class it was added to.

Property values are **strings**; compare numerically with a cast
(`xsd:integer(?v) > 3`).

**`--edges`** also offers, for every relationship, a direct triple
`?source <RelationshipType> ?target`, so a relationship can be followed with an
ordinary property path — `?x default:serving+ ?y`, or "everything that can reach
this through `realization`, any number of hops". The edges exist only for that
query.

## Output

`--format yaml` (default) prints `variables`, `count` and `rows` (an ASK prints
`ask: true|false`); IRIs in full. `--format csv` is a header row and one row per
solution, IRIs in full. `--format table` is an aligned text table with IRIs
written using the prefixes above, for reading.

## Limits, and what to watch for

- **SELECT and ASK only.** CONSTRUCT and DESCRIBE are refused; nothing here
  writes. There is no `FROM`/`FROM NAMED` (the dataset is the target's view) and
  no `SERVICE` (no network).
- **A query that matches nothing is not an error — but a name that occurs nowhere
  is warned about.** Each prefixed name that stands for something in the target's
  own vocabulary (its schemas, imports, own namespace — or a prefix you declare
  yourself) and appears nowhere in its data gets a warning: in YAML a `warnings:`
  list, in the table lines `warning: …`, for CSV on stderr. If the same local name
  exists under another prefix, or a similar one under the same, the warning says
  so — `:name` for `default:name`, `default:Capabilty` for `default:Capability`.
  The built-in prefixes (`rdf:`, `xsd:`, `gul:`…) are not checked, and neither are
  names inside strings or comments. A warning does not change the result.
- **Absence is closed-world.** `FILTER NOT EXISTS { … }` means "not in this
  view". That is the right reading for completeness questions, but it is the
  view's reading, not a claim about the world.
- A query's parse errors say the line and column, with the line quoted.
