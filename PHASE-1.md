 # Phase 1 — Hello World CLI

**Goal:** a runnable `gulliver` binary with a `clap` command skeleton and the
minimal dependency set wired in. No schema or model logic yet — this phase
proves the toolchain, project layout, and argument parser. It sets up the
structure that Phases 2+ fill in.

**Definition of done**
- `cargo run -- hello` prints a greeting.
- `cargo run -- --help` lists the (stubbed) command skeleton.
- The five Phase-1 dependencies are in `Cargo.toml`.
- `src/main.rs` (thin) sits over `src/lib.rs` (testable).
- `cargo fmt`, `cargo clippy`, and `cargo test` all pass.
- Scaffold is committed and pushed.

## Step 1 — Create the cargo project in place

This repo **already exists** with git history and a Cargo-oriented `.gitignore`.
Do **not** run `cargo new` (it wants an empty dir and inits git). Use `init`
in place as a binary crate, leaving git untouched:

```bash
cargo init --name gulliver --vcs none --bin
```

## Step 2 — Add the Phase-1 dependencies

```bash
cargo add clap --features derive
cargo add serde --features derive
cargo add serde_json
cargo add serde-saphyr
cargo add thiserror
```

If `cargo add serde-saphyr` fails or resolves oddly, check the exact crate name
and pin the version (it is pre-1.0). Confirm the deserialize entry point
(`serde_saphyr::from_str` vs a builder) before relying on it in later phases.

## Step 3 — Library root (`src/lib.rs`)

Keep logic in the library so it is unit-testable. For Phase 1 this is tiny:

```rust
//! Gulliver library root.
//!
//! Modules (schema, model, loader, diagnostic) are added in later phases.

/// The greeting printed by the `hello` command. Returned (not printed) so it
/// can be unit-tested.
pub fn greeting() -> String {
    "Hello, world from Gulliver — an architecture compiler and runtime.".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greeting_is_non_empty() {
        assert!(greeting().contains("Gulliver"));
    }
}
```

## Step 4 — CLI entry point (`src/main.rs`)

Thin adapter: parse args, dispatch, print, set exit code. Subcommands are
stubbed to match the target CLI shape so the skeleton is visible in `--help`.

```rust
use clap::{Parser, Subcommand};

/// Gulliver — a command-line architecture compiler and runtime.
#[derive(Parser)]
#[command(name = "gulliver", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print a greeting (Phase 1 smoke test).
    Hello,

    /// Load and compile a schema (stub — Phase 2).
    Schema {
        /// Path to a schema file (.yaml/.yml/.json).
        path: String,
    },

    /// Model operations (stub — Phase 3+).
    Model {
        #[command(subcommand)]
        action: Option<ModelAction>,
    },
}

#[derive(Subcommand)]
enum ModelAction {
    /// Check a model against one or more schemas (stub).
    Check {
        path: String,
        /// Schema files to check against (repeatable).
        #[arg(long = "schema")]
        schemas: Vec<String>,
    },
    /// Run test fixtures against a model (stub).
    Test {
        path: String,
        #[arg(long = "model")]
        model: Option<String>,
    },
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Command::Hello => {
            println!("{}", gulliver::greeting());
        }
        Command::Schema { path } => {
            println!("(stub) would load schema: {path}");
        }
        Command::Model { action } => match action {
            Some(ModelAction::Check { path, schemas }) => {
                println!("(stub) would check {path} against schemas: {schemas:?}");
            }
            Some(ModelAction::Test { path, model }) => {
                println!("(stub) would run tests {path} against model: {model:?}");
            }
            None => println!("(stub) model subcommands land in Phase 2+"),
        },
    }
}
```

> Note: `gulliver::greeting()` requires the binary to see the library crate.
> With a default `cargo init --bin`, `src/lib.rs` and `src/main.rs` coexist and
> the binary can call the library by the crate name (`gulliver`). Confirm
> `Cargo.toml` doesn't need an explicit `[lib]`/`[[bin]]` split; add one only if
> the build complains.

## Step 5 — Build, run, verify

```bash
cargo run -- hello            # prints the greeting
cargo run -- --help          # shows the command skeleton
cargo run -- schema x.yaml   # (stub) would load schema: x.yaml
cargo run -- model check health-care.yaml --schema archimate.yaml --schema fhir.yaml

cargo fmt
cargo clippy
cargo test
```

## Step 6 — Commit and push

```bash
git add Cargo.toml Cargo.lock src CLAUDE.md PHASE-1.md
git commit -m "Phase 1: hello world CLI scaffold with clap"
git push origin main
```

## Out of scope for Phase 1 (do not build yet)

- Actual schema/model loading or the `load_document` implementation
- Schema compilation, model checking, fitness tests
- Change sets, scenarios, views, simulation
- Any dependency beyond the five listed above

These arrive in later phases per `Roadmap.md`. Keep the stubs as stubs.
