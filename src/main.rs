use clap::{Args, Parser, Subcommand};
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
    /// Schema operations.
    Schema {
        #[command(subcommand)]
        action: SchemaAction,
    },

    /// Model operations. `gulliver model <path>` loads a model — a YAML
    /// model needs no flags at all, everything it needs is declared in the
    /// file itself (`schemas:`/`imports:`) — and `--check`/`--test` pick
    /// what to do with it. `convert` is a separate subcommand: its output
    /// (raw Turtle) is a different shape entirely, not a check outcome.
    Model(ModelArgs),

    /// Show built-in documentation. Omit the topic to list what's available.
    Doc {
        /// Topic slug, e.g. `yaml-schema` or `ttl-schema`.
        topic: Option<String>,
    },
}

#[derive(Args)]
struct ModelArgs {
    #[command(subcommand)]
    action: Option<ModelAction>,
    /// Path to a model file (.yaml/.yml/.json). Required unless a
    /// subcommand (`convert`) is given instead.
    path: Option<String>,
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
enum SchemaAction {
    /// Load and validate a schema (.yaml/.yml, or .ttl/.turtle directly).
    Check {
        /// Path to a schema file.
        path: String,
        /// Schemas this one declares in `imports:` (repeatable) — a file, or
        /// a directory of `.yaml`/`.yml`/`.ttl`/`.turtle` files (not
        /// recursive). Loaded so its references resolve; only the schema at
        /// `path` is reported on.
        #[arg(long = "schema")]
        imports: Vec<String>,
    },
    /// Compile a schema straight to Turtle text, without ingesting or
    /// validating it. Prints the Turtle itself, not a YAML summary — pipe
    /// or redirect it to save as a `.ttl` file.
    Convert {
        /// Path to a schema file (.yaml/.yml/.json — already-Turtle input
        /// is rejected, there's nothing to convert).
        path: String,
    },
}

#[derive(Subcommand)]
enum ModelAction {
    /// Compile a model straight to Turtle text, without ingesting or
    /// validating it. Needs no `--schema` — conversion resolves `type:`
    /// references against the model's own `prefixes`, not a loaded schema.
    Convert {
        /// Path to a model file (.yaml/.yml/.json).
        path: String,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Schema { action } => match action {
            SchemaAction::Check { path, imports } => run_schema_check(&path, &imports),
            SchemaAction::Convert { path } => {
                run_convert(gulliver::run_convert_schema_command(Path::new(&path)))
            }
        },
        Command::Model(args) => match args.action {
            Some(ModelAction::Convert { path }) => {
                run_convert(gulliver::run_convert_model_command(Path::new(&path)))
            }
            None => {
                let Some(path) = args.path else {
                    eprintln!(
                        "error: a model path is required (or use `gulliver model convert <path>`)"
                    );
                    return ExitCode::FAILURE;
                };
                if let Some(fixture) = &args.test {
                    println!("(stub) would run tests {fixture} against model: {path}");
                }
                // `--check` is the default action — it only needs to be
                // skipped when `--test` was given on its own (test-only).
                if args.check || args.test.is_none() {
                    run_model_check(&path, &args.schemas)
                } else {
                    ExitCode::SUCCESS
                }
            }
        },
        Command::Doc { topic } => run_doc(topic.as_deref()),
    }
}

/// CLI entry point for `gulliver schema check <path>`: runs the library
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

/// Shared tail for `gulliver schema convert`/`gulliver model convert`.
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

/// Serializes any command output type to YAML text for printing.
fn render_yaml<T: serde::Serialize>(value: &T) -> String {
    serde_saphyr::to_string(value)
        .unwrap_or_else(|e| format!("(failed to render YAML output: {e})\n"))
}
