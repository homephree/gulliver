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
    /// Print a greeting (Phase 1 smoke test).
    Hello,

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
        Command::Hello => {
            println!("{}", gulliver::greeting());
            ExitCode::SUCCESS
        }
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
    }
}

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

fn render_yaml<T: serde::Serialize>(value: &T) -> String {
    serde_saphyr::to_string(value)
        .unwrap_or_else(|e| format!("(failed to render YAML output: {e})\n"))
}
