use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use gulliver::command::{self, ArgError};
use std::process::ExitCode;

/// Gulliver — a command-line architecture compiler and runtime.
///
/// Every command except `repl` and `mcp` is defined once, in
/// `command::COMMANDS`, and is spelled the same here, at the `repl` prompt and
/// as an MCP tool: `gulliver view x.model.yaml -t Capability` and
/// `view x.model.yaml -t Capability` at the prompt are one code path.
#[derive(Parser)]
#[command(name = "gulliver", version, about, disable_help_subcommand = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Enter an interactive prompt: the same commands, typed one at a time.
    Repl,

    /// Start the MCP stdio server — the same commands, as MCP tool calls.
    Mcp,

    /// Any command from the shared table (`gulliver <command> --help`).
    #[command(external_subcommand)]
    External(Vec<String>),
}

fn main() -> ExitCode {
    let matches = Cli::command()
        .after_help(format!(
            "Commands (each takes `--help`):\n{}",
            command::command_list()
        ))
        .get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    match cli.command {
        Command::Repl => {
            gulliver::repl::run();
            ExitCode::SUCCESS
        }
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
        Command::External(args) => run_command(&args),
    }
}

/// Looks `args` up in the shared table, parses the rest of the line the way the
/// REPL would, runs it, and prints what it produced.
fn run_command(args: &[String]) -> ExitCode {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let Some((spec, rest)) = command::lookup(&words) else {
        eprintln!(
            "unknown command {:?}\n\nCommands:\n{}",
            words.first().copied().unwrap_or(""),
            command::command_list()
        );
        return ExitCode::from(2);
    };
    if rest.iter().any(|word| matches!(*word, "--help" | "-h")) {
        print!("{}", command::help_text(spec));
        return ExitCode::SUCCESS;
    }
    match (spec.from_words)(rest) {
        Ok(parsed) => match parsed.execute() {
            Ok(output) => {
                print!("{}", output.render());
                ExitCode::SUCCESS
            }
            Err(output) => {
                print!("{}", output.render());
                ExitCode::FAILURE
            }
        },
        Err(ArgError::Usage) => {
            eprintln!("usage: {}", spec.usage);
            ExitCode::from(2)
        }
        Err(ArgError::Invalid(message)) => {
            eprintln!("{message}\nusage: {}", spec.usage);
            ExitCode::from(2)
        }
    }
}
