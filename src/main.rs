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
    /// Load and validate a schema (.yaml/.yml, or .ttl/.turtle directly).
    Schema {
        /// Path to a schema file.
        path: String,
    },

    /// Model operations (stub — Phase 3+).
    Model {
        #[command(subcommand)]
        action: Option<ModelAction>,
    },

    /// Show built-in documentation. Omit the topic to list what's available.
    Doc {
        /// Topic slug, e.g. `yaml-schema` or `ttl-schema`.
        topic: Option<String>,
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

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Schema { path } => run_schema(&path),
        Command::Model { action } => {
            match action {
                Some(ModelAction::Check { path, schemas }) => {
                    println!("(stub) would check {path} against schemas: {schemas:?}");
                }
                Some(ModelAction::Test { path, model }) => {
                    println!("(stub) would run tests {path} against model: {model:?}");
                }
                None => println!("(stub) model subcommands land in Phase 2+"),
            }
            ExitCode::SUCCESS
        }
        Command::Doc { topic } => run_doc(topic.as_deref()),
    }
}

/// CLI entry point for `gulliver schema <path>`: runs the library pipeline,
/// then prints whichever of the two outcomes came back as YAML, mapping it
/// to a process exit code. This is the only place a `Schema`/diagnostic pair
/// gets rendered to text.
fn run_schema(path: &str) -> ExitCode {
    match gulliver::run_schema_command(Path::new(path)) {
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
/// for a human to read, not command data, so — unlike `run_schema` — the
/// success case is printed as-is rather than through `render_yaml`; only the
/// unknown-topic failure path goes through the shared YAML diagnostic
/// rendering.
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

/// Serializes any command output type to YAML text for printing.
fn render_yaml<T: serde::Serialize>(value: &T) -> String {
    serde_saphyr::to_string(value)
        .unwrap_or_else(|e| format!("(failed to render YAML output: {e})\n"))
}
