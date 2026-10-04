# Phase 1 — Hello World CLI (done)

Scaffolded the `gulliver` binary crate in place (`cargo init --bin`, git history
left untouched) with the five minimal dependencies: `clap`, `serde`,
`serde_json`, `serde-saphyr`, `thiserror`. Added a thin `main.rs` over a
testable `lib.rs`, with a `clap`-derived command skeleton (`hello`, `schema`,
`model check`/`model test`) stubbed to match the target CLI shape from the
roadmap. No schema or model logic yet — this phase only proved the toolchain,
project layout, and argument parser.

Verified `cargo run -- hello`, `--help`, and both stub subcommands produce the
expected output; `cargo fmt`, `cargo clippy`, and `cargo test` all pass clean.
Committed as `5d12c9c` ("Phase 1: hello world CLI scaffold with clap").
