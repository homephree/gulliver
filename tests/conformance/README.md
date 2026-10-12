# Conformance cases

One case for each kind of condition a Gulliver schema can state, over one schema
(`conf.schema.yaml`). Each `NN-*.model.yaml` begins with three comment lines: `# expect:` (`ok`
or `violation`), the condition, and the standard SHACL construct that states it.

Two things run them:

* `cargo test --test conformance` checks that Gulliver's own `check` gives the expected verdict.
* `python3 tests/conformance/run_shacl.py` compiles the schema and each model to Turtle
  (`gulliver convert`) and gives the same cases to a real SHACL engine ([pySHACL](https://pypi.org/project/pyshacl/):
  `pip install pyshacl`). It fails if the engine's verdict differs from the expected one, so
  the shapes Gulliver emits are tested as SHACL, not only as Gulliver.

Adding a condition to the schema language means adding its case here.
