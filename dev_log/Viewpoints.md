# Viewpoints — a design record

**Built** (after Phase 9, with `view`'s `--viewpoint`/`--viewpoints`). What a
viewpoint is, why it is a file, and what was decided. User-facing description:
`docs/viewpoints.md`; the code's account: `CLAUDE.md`, `model/viewpoint.rs`,
`model/workspace/viewpoint.rs`.

## Why

`PHASE-8.md` recorded that whatever selects a view must be one serialisable
value so it could later be saved as a reusable template. Architecture
frameworks define standard views as a grid — a viewpoint (a concern-driven
area) crossed with an aspect (taxonomy, structure, connectivity…) — and a
library that wants every model to get those views needs them as files, not as
strings of `--type` flags each user must know.

## Decisions

- **A viewpoint is a file kind** (`*.viewpoint.<ext>`), found by id on the
  library path like a schema or a model, and may be spread over parts that
  union. It is YAML/JSON only and **never ingested**: it is configuration for
  `view`, not part of the architecture graph, so it has no named graph and no
  IRI.
- **It selects classes and relationship types, not elements.** That is what lets
  one viewpoint apply to every model built on a schema. Selecting particular
  elements stays with `--focus`.
- **`types` include descendants** (as `--type` does), so a viewpoint written
  against an abstract class selects everything below it. **`packages` are
  exact**, because a package records where a class is *defined*, not what
  extends it.
- **`relationships`: omitted means all, `[]` means none** — `Option<Vec<_>>`, so
  a structure view (elements only) and "I did not say" are different things.
- **Applicable** to a model when every schema it names is one the model uses; to
  a schema when every schema it names is that schema or in its import closure.
  `--viewpoints` lists them with the node and edge counts *this* target would
  draw, zeroes included — an empty view is information, not an error.
- **It works on schemas too.** A viewpoint drawn over a schema shows its classes
  (plus `extends` edges between kept classes) and relationship types, so a view
  can be explained before any model uses it.
- **`label_property` lives in the viewpoint** (a view of kind X is labelled the
  same way every time); an explicit flag wins.
- **`description` is documentation.** It may run to several lines and carry
  labelled lines (who uses the view, its concerns); nothing parses it. Tools that
  render viewpoints may lay it out. Newcomers read it first.
- **`--detail-property` is a flag, not a viewpoint field**, and affects only the
  text format: which documentation to list with the items is a reader's choice,
  not part of what the view *is*. Revisit (Phase 10, "small items"): a
  viewpoint-level default may be worth having.
- **Unknown fields are errors** — here, in schemas and in models. A misspelt or
  misplaced field silently ignored is worse than a refused file: it once made a
  whole set of relationships vanish while every check passed.
- **A broken viewpoint breaks the index read, not just its own use.** Every file
  on the library path has its header read to learn its id, so a YAML error in any
  one fails every command. Quote plain scalars containing `: `.

## Considered and not done

- **Viewpoint inheritance** (`extends:`) — no use found yet; parts already union.
- **Parameterised viewpoints** (a class chosen at call time) — `--type` with a
  viewpoint already covers it.
- **Layout or styling in the viewpoint** — views are derived; presentation must
  not carry architectural truth.
- **A viewpoint that asserts completeness** ("this view must contain…") — that is
  a rule, not a view; see `PHASE-10.md`.
- **SPARQL selection** (Roadmap 8c) — kept as the escape hatch if the fixed
  selection forms prove too small. They have: `ViewpointSelection.md` proposes
  `select:` and `where:` in the viewpoint file (Roadmap 26).

## Open

- A viewpoint-level `detail_properties:` and a `matrix:` form (Phase 10).
- Whether `list` should say which models a viewpoint applies to (it says which
  schemas it is written against).
