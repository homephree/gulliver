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
