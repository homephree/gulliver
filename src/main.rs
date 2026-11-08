use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use gulliver::command::{self, ArgError};
use std::process::ExitCode;

/// Gulliver — a command-line architecture compiler and runtime.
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
    // One list: clap would show only `repl` and `mcp` under "Commands", so the
    // template prints the shared table's commands and those two together.
    let template = format!(
        "{{about}}\n\nUsage: {{usage}}\n\nCommands (each takes --help):\n{}  {:<14} Enter an interactive prompt: the same commands, typed one at a time\n  {:<14} Start the MCP stdio server: the same commands, as MCP tool calls\n\nOptions:\n{{options}}\n\nThe commands are the same on the command line, at the `repl` prompt and over MCP\n(the prompt adds `help` and `quit`; `repl` and `mcp` are launched from here).\nSee `gulliver doc interactive`.",
        command::command_list(),
        "repl",
        "mcp",
    );
    let matches = Cli::command().help_template(template).get_matches();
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

/// `--file -` (query) and `--select-file -` (view) read the query from standard input, so one can
/// be piped in: the pair becomes `--sparql <text>` / `--select <text>`. Command line only — at
/// the REPL, standard input is the prompt.
fn stdin_queries(args: &[String]) -> Result<Vec<String>, String> {
    let is_dash = |i: usize| {
        matches!(args[i].as_str(), "--file" | "--select-file")
            && args.get(i + 1).is_some_and(|next| next == "-")
    };
    if !(0..args.len()).any(is_dash) {
        return Ok(args.to_vec());
    }
    let mut text = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
        .map_err(|e| format!("could not read the query from standard input: {e}"))?;
    let mut out = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        if is_dash(i) {
            out.push(
                if args[i] == "--file" {
                    "--sparql"
                } else {
                    "--select"
                }
                .to_string(),
            );
            out.push(text.clone());
            i += 2;
        } else {
            out.push(args[i].clone());
            i += 1;
        }
    }
    Ok(out)
}

/// Looks `args` up in the shared table, parses the rest of the line the way the
/// REPL would, runs it, and prints what it produced.
fn run_command(args: &[String]) -> ExitCode {
    let args = match stdin_queries(args) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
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
        Ok(parsed) => {
            let outcome = parsed.execute();
            for warning in gulliver::diagnostic::take_warnings() {
                eprintln!("warning: {warning}");
            }
            match outcome {
                Ok(output) => {
                    print!("{}", output.render());
                    ExitCode::SUCCESS
                }
                Err(output) => {
                    print!("{}", output.render());
                    ExitCode::FAILURE
                }
            }
        }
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
