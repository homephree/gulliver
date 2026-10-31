# Phase 12 — a default `package` for a schema file

**Built** (0.12.0). A small feature, found while rewriting PHASe (a separate repository) so that a concern is
a `package` rather than an abstract root class.

## What

A schema file may carry a top-level `package: <string>`. It is the `package` of every class in that file
that does not state its own; a class's own `package` still wins. So a file that is all one package says it
once instead of on every class.

```yaml
id: phase
namespace: "https://humphries.tech/phase#"
package: Delivery          # every class below, unless it says otherwise
classes:
  - name: Project
  - name: Risk
```

## Decisions

- **Per file, not per id.** An id is the union of its parts, and a part is the unit an author thinks in
  ("the Delivery file"). Each part has its own default, and a part with none leaves its classes unpackaged.
- **Applied at compile time** (`turtle.rs`, where `gul:package` is written), not at load, so `describe` still
  prints only what was authored. Nothing after compilation can tell a defaulted package from a stated one.
- **No change to viewpoints or `view`**: they read `gul:package` from the compiled schema, as before. A
  package is still exact and still not inherited (`docs/viewpoints.md`).
- **Class level stays.** The default is an addition; nothing that was written before changes meaning.

## Not done

A package is not inherited by subclasses, and a viewpoint's `packages:` is still an exact match. A schema
whose classes extend another schema's classes (a profile over a core) gets no package for them unless it states
one. Whether `packages:` in a viewpoint should reach subclasses is open.
