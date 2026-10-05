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

    /// Draws a diagram of a model — Roadmap item 8, design record
    /// `dev_log/PHASE-8.md`. No selection at all draws everything in scope.
    View(ViewArgs),

    /// Compile a schema or model straight to Turtle text, without
    /// ingesting or validating it — a separate top-level command, not a
    /// flag on `schema`/`model`, since its output (raw Turtle) is a
    /// different shape entirely, not a check outcome.
    Convert {
        #[command(subcommand)]
        target: ConvertTarget,
    },

    /// Inspect the library path — the files imports are found in.
    Library {
        #[command(subcommand)]
        action: LibraryAction,
    },

    /// Enter an interactive prompt for `check`/`describe`/`view` — the
    /// same read-only commands as `mcp`, typed one at a time (Roadmap
    /// item 7).
    Repl,

    /// Starts the MCP stdio server (Roadmap item 7) — the same
    /// operations as `repl`, exposed as MCP tool calls instead of typed
    /// commands. Speaks MCP over stdin/stdout.
    Mcp,

    /// Show built-in documentation. Omit the topic to list what's available.
    Doc {
        /// Topic slug, e.g. `yaml-schema` or `ttl-schema`.
        topic: Option<String>,
    },
}

#[derive(Args)]
struct SchemaArgs {
    /// What to check: a schema file, a glob of files, or `@id` (every part of
    /// that schema on the library path). Several may be given.
    #[arg(required = true)]
    paths: Vec<String>,
    /// Check the schema. This is the default action regardless of whether
    /// it's given — there's nothing else `schema` can do yet.
    #[arg(long)]
    check: bool,
    /// Where to find the schemas this one imports by id — a file, a
    /// directory (its `*.schema.*`/`*.model.*` files) or a glob (`*`, `?`,
    /// `**`); repeatable. The directory of `path` is always searched too.
    #[arg(long)]
    library: Vec<String>,
}

#[derive(Args)]
struct ModelArgs {
    /// What to check: a model file (.yaml/.yml/.json, or .ttl/.turtle), a glob
    /// of files, or `@id` (every part of that model on the library path).
    /// Several may be given.
    #[arg(required = true)]
    paths: Vec<String>,
    /// Check the model against the schemas it names in its own `schemas:`
    /// (see `gulliver doc yaml-model`). This is the default action when
    /// neither `--check` nor `--test` is given.
    #[arg(long)]
    check: bool,
    /// Run test fixtures against the model (stub) — takes the fixture
    /// file's path.
    #[arg(long)]
    test: Option<String>,
    /// Where to find the schemas and models this one names by id — a file,
    /// a directory (its `*.schema.*`/`*.model.*` files) or a glob (`*`, `?`,
    /// `**`); repeatable. The directory of `path` is always searched too.
    #[arg(long)]
    library: Vec<String>,
    /// A schema id to check against, in addition to those the model names
    /// (repeatable). Only matters for a hand-authored `.ttl`/`.turtle`
    /// model, which has no `schemas:` field of its own to declare this in.
    #[arg(long = "schema")]
    schemas: Vec<String>,
    /// Instead of checking, report what the library resolved to: the files
    /// behind each id, name collisions, and what each `retract:` removed.
    #[arg(long)]
    explain: bool,
}

#[derive(Args)]
struct ViewArgs {
    /// Path to a model file (.yaml/.yml/.json — a hand-authored .ttl model
    /// has no `type:`/id prefixes to resolve `--type`/`--focus` against).
    path: String,
    /// Draw only `path`'s own graph — by default, `view` draws it
    /// unioned with its whole resolved import closure, since "what does
    /// this actually contain" is the more useful default for a file you
    /// haven't built a session around.
    #[arg(short, long)]
    own: bool,
    /// Where to find what the model names by id — same meaning as `model`'s
    /// own `--library`.
    #[arg(long)]
    library: Vec<String>,
    /// A schema id to check against — same meaning as `model`'s own
    /// `--schema`; only matters for a hand-authored `.ttl` model.
    #[arg(long = "schema")]
    schemas: Vec<String>,
    /// Keep only elements of this type (or a stereotype/subclass of it) —
    /// repeatable. A relationship survives only if both its endpoints do.
    #[arg(short = 't', long = "type")]
    types: Vec<String>,
    /// BFS start point(s) — repeatable. Omitted draws everything the
    /// scope/type filters leave.
    #[arg(short, long)]
    focus: Vec<String>,
    /// Hop limit from `--focus`; only meaningful alongside it.
    #[arg(short, long)]
    depth: Option<usize>,
    /// A property whose value becomes each node's label, falling back to
    /// its own id when absent or unset.
    #[arg(short, long = "label-property")]
    label_property: Option<String>,
    /// "text" (YAML, default), "dot" (Graphviz), "mermaid", or "html"
    /// (a plain page embedding the Mermaid diagram, rendered by mermaid.js
    /// from a CDN).
    #[arg(
        long,
        default_value = "text",
        value_parser = clap::builder::PossibleValuesParser::new(gulliver::ViewFormat::NAMES)
    )]
    format: String,
    /// Omit the `«Type»` line above each node's name in the diagram
    /// formats (`text` always lists types).
    #[arg(long = "no-type")]
    no_type: bool,
    /// Write the rendering to this file (atomically) instead of stdout. A
    /// static file — it never refreshes itself.
    #[arg(long = "save-to")]
    save_to: Option<String>,
    /// Keep running: watch `path` and everything it loads (imports,
    /// schemas) and redo the view whenever any of them changes — to
    /// stdout, or to `--save-to`. Stop with Ctrl-C. The saved file is
    /// static; use `--serve` for a page that refreshes itself.
    #[arg(long)]
    live: bool,
    /// Implies `--live`, and serves the diagram as a self-refreshing page
    /// on localhost (loopback only), opening it in your browser. Edit the
    /// model or anything it imports and the page updates.
    #[arg(long)]
    serve: bool,
    /// Port for `--serve` (default: any free port).
    #[arg(long)]
    port: Option<u16>,
    /// With `--serve`, don't open the browser — just print the URL.
    #[arg(long = "no-open")]
    no_open: bool,
}

#[derive(Subcommand)]
enum LibraryAction {
    /// List the library path's entries, and every id found with the files
    /// that make it up. With no `--library`, uses `gulliver.yaml`'s
    /// `library:` (nearest ancestor of the working directory), else
    /// `GULLIVER_LIBRARY`.
    List {
        /// A file, a directory (its `*.schema.*`/`*.model.*` files), or a glob
        /// (`*`, `?`, `**`) — repeatable.
        #[arg(long)]
        library: Vec<String>,
    },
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
    /// conversion resolves `type:` references against the namespaces of the
    /// schemas the model names, not a loaded schema.
    Model {
        /// Path to a model file (.yaml/.yml/.json).
        path: String,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Schema(args) => run_check(
            &args.paths,
            gulliver::model::files::Kind::Schema,
            &args.library,
            &[],
        ),
        Command::Model(args) => {
            if let Some(fixture) = &args.test {
                println!(
                    "(stub) would run tests {fixture} against model: {}",
                    args.paths.join(" ")
                );
            }
            // `--check` is the default action — it only needs to be
            // skipped when `--test` was given on its own (test-only).
            if args.explain {
                run_convert(gulliver::run_explain_targets(
                    &args.paths,
                    &args.library,
                    &args.schemas,
                ))
            } else if args.check || args.test.is_none() {
                run_check(
                    &args.paths,
                    gulliver::model::files::Kind::Model,
                    &args.library,
                    &args.schemas,
                )
            } else {
                ExitCode::SUCCESS
            }
        }
        Command::View(args) => run_view(&args),
        Command::Library { action } => match action {
            LibraryAction::List { library } => run_convert(gulliver::run_library_list(&library)),
        },
        Command::Convert { target } => match target {
            ConvertTarget::Schema { path } => {
                run_convert(gulliver::run_convert_schema_command(Path::new(&path)))
            }
            ConvertTarget::Model { path } => {
                run_convert(gulliver::run_convert_model_command(Path::new(&path)))
            }
        },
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
        Command::Doc { topic } => run_doc(topic.as_deref()),
    }
}

/// CLI entry point for `gulliver schema <target>...` and `gulliver model
/// <target>...`: checks every id the targets name (a file, a glob, or `@id`),
/// prints the outcome as YAML, and maps it to an exit code.
fn run_check(
    targets: &[String],
    kind: gulliver::model::files::Kind,
    library: &[String],
    schemas: &[String],
) -> ExitCode {
    match gulliver::run_check_targets(targets, Some(kind), library, schemas) {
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

/// CLI entry point for `gulliver view <path>`. Output is already rendered
/// text (YAML for `--format text`, raw Graphviz/Mermaid otherwise) —
/// printed as-is, the same convention `run_convert` uses, since the point
/// is to see (or pipe/save) exactly what got drawn.
fn run_view(args: &ViewArgs) -> ExitCode {
    run_convert(gulliver::run_view_command(
        Path::new(&args.path),
        &gulliver::ViewOptions {
            library: args.library.clone(),
            schemas: args.schemas.clone(),
            own: args.own,
            types: args.types.clone(),
            focus: args.focus.clone(),
            depth: args.depth,
            label_property: args.label_property.clone(),
            format: args
                .format
                .parse()
                .expect("clap only accepts the names ViewFormat parses"),
            save_to: args.save_to.as_ref().map(std::path::PathBuf::from),
            live: args.live,
            serve: args.serve,
            port: args.port,
            open: !args.no_open,
            no_type: args.no_type,
        },
    ))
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
