

1. initial hello world CLI
2. read a simple schema
3. read a model file mapping to schema (with import reln)
4. test model to schema
5. compose models with `add` (model `imports:` becomes real data
   composition, plus `retract:` — see `PHASE-5.md`)
6. add change set definition 
7. add interactive mode
8. add views — query-selected (type/focus/depth, later SPARQL) diagrams
   over already-loaded graphs
	 a. text
	 b. .dot / graphviz / mermaid
	 c. an incremental, session-held view (build/edit/save, alongside the
	    change set) — see `PHASE-8.md`
9. add fitness tests
10. add `merge` command
11. add `remove` command
12. start planning the simulation phase