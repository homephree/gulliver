# Versioning

Semantic versions, `0.Y.Z`, from `Cargo.toml` (which is what `gulliver --version` prints).

- **X is 0** until the interface is settled.
- **Y increases when a new feature lands**, not for each commit. Up to 0.13 it was the phase number
  (`0.10.0` is Phase 10, `query`; `0.13.0` Phase 13, the incremental workspace). Since 0.15 it rises with
  each new feature whether or not it has a phase record: 0.15 is retraction in order, finished
  (`Retraction.md`: `unset:`, `unlink:` and `restore:` first released in 0.14.10, and `retract:`/`unset:`
  in schemas in 0.15.2); 0.16 is library sources (`Sources.md`, first tagged at 0.16.3); 0.17 is queries and filters in viewpoints
  (`ViewpointSelection.md`).
- **Z increases on each push** to the shared repository (more or less), and starts again when Y
  increases. It is a counter, not a promise about compatibility.

To release: edit `version` in `Cargo.toml`, run `cargo build` so `Cargo.lock` follows, and commit that
with the change (or alone, for a push that carries no feature). Reinstall with `cargo install --path .`.

**Tags.** A published release is a tag `v0.Y.Z` on the commit that sets that version; pushing the tag runs
the release workflow, which attaches the binaries. Tags start at `v0.14.4`. Not every version is tagged, so
a design note or the roadmap gives a feature the **first tagged version that carries it** (R2 and R3 of
`Retraction.md` were built as 0.14.9 and first released in 0.14.10, so they say 0.14.10). Versions before
0.14.4 were never released and are named as built.
