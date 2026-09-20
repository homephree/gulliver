use clap::{Args, Parser, Subcommand};
use gulliver::render_yaml;
use std::path::Path;
use std::process::ExitCode;

/// Gulliver — a command-line architecture compiler and runtime.
#[derive(Parser)]
#[command(name = "gulliver", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Load a schema (.yaml/.yml, or .ttl/.turtle directly) and check it.
    /// `--check` is the only action there is — present for symmetry with
    /// `model`, not because anything else could be selected instead.
    Schema(SchemaArgs),

    /// Load a model — a YAML model needs no flags at all, everything it
    /// needs is declared in the file itself (`schemas:`/`imports:`) —
    /// then `--check`/`--test` pick what to do with it.
    Model(ModelArgs),

    /// Compile a schema or model straight to Turtle text, without
    /// ingesting or validating it — a separate top-level command, not a
    /// flag on `schema`/`model`, since its output (raw Turtle) is a
    /// different shape entirely, not a check outcome.
    Convert {
        #[command(subcommand)]
        target: ConvertTarget,
    },

    /// Enter an interactive session for building a change set one
    /// operation at a time (Roadmap item 7) — `gulliver doc repl` for the
    /// command grammar. `path`, if given, is loaded first, the same as
    /// typing `load model <path>` as the session's first command.
    Repl { path: Option<String> },

    /// Starts the MCP stdio server (Roadmap item 7) — the same
    /// operations as `repl`, exposed as MCP tool calls instead of typed
    /// commands. Requires the crate to have been built with `--features
    /// mcp`; this is the only place `rmcp`/`tokio` are used at all.
    #[cfg(feature = "mcp")]
    Mcp,

    /// Show built-in documentation. Omit the topic to list what's available.
    Doc {
        /// Topic slug, e.g. `yaml-schema` or `ttl-schema`.
        topic: Option<String>,
    },
}

#[derive(Args)]
struct SchemaArgs {
    /// Path to a schema file.
    path: String,
    /// Check the schema. This is the default action regardless of whether
    /// it's given — there's nothing else `schema` can do yet.
    #[arg(long)]
    check: bool,
    /// Schemas this one declares in `imports:` (repeatable) — a file, or a
    /// directory of `.yaml`/`.yml`/`.ttl`/`.turtle` files (not recursive).
    /// Loaded so its references resolve; only the schema at `path` is
    /// reported on.
    #[arg(long = "schema")]
    imports: Vec<String>,
}

#[derive(Args)]
struct ModelArgs {
    /// Path to a model file (.yaml/.yml/.json, or .ttl/.turtle directly).
    path: String,
    /// Check the model against the schemas it names in its own `schemas:`
    /// (see `gulliver doc yaml-model`). This is the default action when
    /// neither `--check` nor `--test` is given.
    #[arg(long)]
    check: bool,
    /// Run test fixtures against the model (stub) — takes the fixture
    /// file's path.
    #[arg(long)]
    test: Option<String>,
    /// Schemas to check against — a file, or a directory of
    /// `.yaml`/`.yml`/`.ttl`/`.turtle` files (not recursive). Only matters
    /// for a hand-authored `.ttl`/`.turtle` model, which has no `schemas:`
    /// field of its own to declare this in; a YAML model already supplies
    /// everything it needs directly and normally needs this flag for
    /// nothing.
    #[arg(long = "schema")]
    schemas: Vec<String>,
}

#[derive(Subcommand)]
enum ConvertTarget {
    /// Compile a schema straight to Turtle text. Prints the Turtle
    /// itself, not a YAML summary — pipe or redirect it to save as a
    /// `.ttl` file.
    Schema {
        /// Path to a schema file (.yaml/.yml/.json — already-Turtle input
        /// is rejected, there's nothing to convert).
        path: String,
    },
    /// Compile a model straight to Turtle text. Needs no `--schema` —
    /// conversion resolves `type:` references against the model's own
    /// `prefixes`, not a loaded schema.
    Model {
        /// Path to a model file (.yaml/.yml/.json).
        path: String,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Schema(args) => run_schema_check(&args.path, &args.imports),
        Command::Model(args) => {
            if let Some(fixture) = &args.test {
                println!(
                    "(stub) would run tests {fixture} against model: {}",
                    args.path
                );
            }
            // `--check` is the default action — it only needs to be
            // skipped when `--test` was given on its own (test-only).
            if args.check || args.test.is_none() {
                run_model_check(&args.path, &args.schemas)
            } else {
                ExitCode::SUCCESS
            }
        }
        Command::Convert { target } => match target {
            ConvertTarget::Schema { path } => {
                run_convert(gulliver::run_convert_schema_command(Path::new(&path)))
            }
            ConvertTarget::Model { path } => {
                run_convert(gulliver::run_convert_model_command(Path::new(&path)))
            }
        },
        Command::Repl { path } => {
            let mut session = gulliver::session::Session::new();
            if let Some(path) = &path {
                match session.load_model(Path::new(path), None) {
                    // Printed, not silent — so it's never ambiguous
                    // whether this already happened, the way a silent
                    // load invited someone to type `load model <path>`
                    // again "just in case" and get a literal duplicate.
                    Ok(()) => println!("loaded {path}"),
                    Err(diagnostic) => {
                        eprintln!("{}", diagnostic.message);
                        return ExitCode::FAILURE;
                    }
                }
            }
            gulliver::repl::run(session);
            ExitCode::SUCCESS
        }
        #[cfg(feature = "mcp")]
        Command::Mcp => {
            let runtime =
                tokio::runtime::Runtime::new().expect("failed to start the async runtime");
            match runtime.block_on(gulliver::mcp::serve()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("mcp server error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Command::Doc { topic } => run_doc(topic.as_deref()),
    }
}

/// CLI entry point for `gulliver schema <path>`: runs the library
/// pipeline, then prints whichever of the two outcomes came back as YAML,
/// mapping it to a process exit code. This is the only place a
/// `Schema`/diagnostic pair gets rendered to text.
fn run_schema_check(path: &str, imports: &[String]) -> ExitCode {
    match gulliver::run_schema_command(Path::new(path), imports) {
        Ok(summary) => {
            print!("{}", render_yaml(&summary));
            ExitCode::SUCCESS
        }
        Err(diagnostics) => {
            print!("{}", render_yaml(&diagnostics));
            ExitCode::FAILURE
        }
    }
}

/// CLI entry point for `gulliver model <path> --check`: same pattern as
/// `run_schema_check` — run the library pipeline, print whichever outcome
/// came back as YAML, map it to an exit code. `--model` is gone entirely
/// (a model's own `imports:` replaces it); `--schema` survives narrowly,
/// for `.ttl`/`.turtle` models with no `schemas:` field of their own.
fn run_model_check(path: &str, schemas: &[String]) -> ExitCode {
    match gulliver::run_model_check_command(Path::new(path), schemas) {
        Ok(summary) => {
            print!("{}", render_yaml(&summary));
            ExitCode::SUCCESS
        }
        Err(diagnostics) => {
            print!("{}", render_yaml(&diagnostics));
            ExitCode::FAILURE
        }
    }
}

/// CLI entry point for `gulliver doc [topic]`. Doc output is Markdown meant
/// for a human to read, not command data, so — unlike the other commands —
/// the success case is printed as-is rather than through `render_yaml`;
/// only the unknown-topic failure path goes through the shared YAML
/// diagnostic rendering.
fn run_doc(topic: Option<&str>) -> ExitCode {
    match gulliver::run_doc_command(topic) {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(diagnostics) => {
            print!("{}", render_yaml(&diagnostics));
            ExitCode::FAILURE
        }
    }
}

/// Shared tail for `gulliver convert schema`/`gulliver convert model`.
/// Unlike every other command, the success case is the Turtle text itself,
/// printed as-is — not a YAML summary — since the whole point is to see
/// (or save) exactly what got compiled. Only the failure path goes through
/// the shared YAML diagnostic rendering, same as everywhere else.
fn run_convert(result: Result<String, gulliver::diagnostic::DiagnosticDocument>) -> ExitCode {
    match result {
        Ok(turtle) => {
            print!("{turtle}");
            ExitCode::SUCCESS
        }
        Err(diagnostics) => {
            print!("{}", render_yaml(&diagnostics));
            ExitCode::FAILURE
        }
    }
}
