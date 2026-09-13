use clap::{Parser, Subcommand};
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

    /// Model operations — `check` is implemented; `test` (fitness tests) is
    /// still a stub.
    Model {
        #[command(subcommand)]
        action: ModelAction,
    },

    /// Show built-in documentation. Omit the topic to list what's available.
    Doc {
        /// Topic slug, e.g. `yaml-schema` or `ttl-schema`.
        topic: Option<String>,
    },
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
        /// Ids to exclude — but only from a directory named via `--schema`,
        /// never from `path` or a file named directly (repeatable). Use it
        /// to override one schema out of a directory with a file of your
        /// own: exclude the directory's copy, then pass yours as another
        /// `--schema`.
        #[arg(long = "noimport")]
        noimport: Vec<String>,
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
    /// Load a model and check it against one or more schemas.
    Check {
        path: String,
        /// Extra schemas to check against (repeatable) — a file, or a
        /// directory of `.yaml`/`.yml`/`.ttl`/`.turtle` files (not
        /// recursive). No longer mandatory: a model names its own schema
        /// needs via `schemas:` in its own file (see `gulliver doc
        /// yaml-model`); this flag adds more, or (with `--noimport`)
        /// excludes ones a directory would otherwise supply. At least one
        /// schema is still required overall, from either source.
        #[arg(long = "schema")]
        schemas: Vec<String>,
        /// Other model files this one may declare in `imports:` (repeatable,
        /// Phase 5) — a file, or a directory of them — supplied so their
        /// data composes into the view, the same way `--schema` supplies
        /// what a schema's own `imports:` needs. A model not actually named
        /// by `path`'s `imports:` is simply unused, same as an unreferenced
        /// `--schema`.
        #[arg(long = "model")]
        models: Vec<String>,
        /// Ids to exclude — but only from a directory named via `--schema`
        /// or `--model`, never from `path` or a file named directly
        /// (repeatable). Use it to override one schema or model out of a
        /// directory with a file of your own: exclude the directory's
        /// copy, then pass yours as another `--schema`/`--model`.
        #[arg(long = "noimport")]
        noimport: Vec<String>,
    },
    /// Run test fixtures against a model (stub).
    Test {
        path: String,
        #[arg(long = "model")]
        model: Option<String>,
    },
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
            SchemaAction::Check {
                path,
                imports,
                noimport,
            } => run_schema_check(&path, &imports, &noimport),
            SchemaAction::Convert { path } => {
                run_convert(gulliver::run_convert_schema_command(Path::new(&path)))
            }
        },
        Command::Model { action } => match action {
            ModelAction::Check {
                path,
                schemas,
                models,
                noimport,
            } => run_model_check(&path, &schemas, &models, &noimport),
            ModelAction::Test { path, model } => {
                println!("(stub) would run tests {path} against model: {model:?}");
                ExitCode::SUCCESS
            }
            ModelAction::Convert { path } => {
                run_convert(gulliver::run_convert_model_command(Path::new(&path)))
            }
        },
        Command::Doc { topic } => run_doc(topic.as_deref()),
    }
}

/// CLI entry point for `gulliver schema check <path>`: runs the library
/// pipeline, then prints whichever of the two outcomes came back as YAML,
/// mapping it to a process exit code. This is the only place a
/// `Schema`/diagnostic pair gets rendered to text.
fn run_schema_check(path: &str, imports: &[String], noimport: &[String]) -> ExitCode {
    match gulliver::run_schema_command(Path::new(path), imports, noimport) {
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

/// CLI entry point for `gulliver model check <path> --schema <path>...
/// --model <path>...`: same pattern as `run_schema_check` — run the library
/// pipeline, print whichever outcome came back as YAML, map it to an exit
/// code.
fn run_model_check(
    path: &str,
    schemas: &[String],
    models: &[String],
    noimport: &[String],
) -> ExitCode {
    match gulliver::run_model_check_command(Path::new(path), schemas, models, noimport) {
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
