# Versioning

Semantic versions, `0.Y.Z`, from `Cargo.toml` (which is what `gulliver --version` prints).

- **X is 0** until the interface is settled.
- **Y is the phase number** of the newest phase whose feature has landed (`dev_log/PHASE-<Y>.md`). It
  increases when a feature release lands, not for each commit: `0.10.0` is Phase 10 (`query` and what
  grew from it); Phase 11 (`gulliver test`) makes it `0.11.0` when it lands.
- **Z increases on each push** to the shared repository (more or less), and returns to 0 when Y
  increases. It is a counter, not a promise about compatibility.

To release: edit `version` in `Cargo.toml`, run `cargo build` so `Cargo.lock` follows, and commit that
with the change (or alone, for a push that carries no feature). Reinstall with `cargo install --path .`.

**Tags.** A published release is a tag `v0.Y.Z` on the commit that sets that version; pushing the tag runs
the release workflow, which attaches the binaries. Tags start at `v0.14.4`. Not every version is tagged, so
a design note or the roadmap gives a feature the **first tagged version that carries it** (R2 and R3 of
`Retraction.md` were built as 0.14.9 and first released in 0.14.10, so they say 0.14.10). Versions before
0.14.4 were never released and are named as built.
