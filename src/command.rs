//! Every REPL/MCP command, described once.
//!
//! There are exactly three: `check <path>`, `describe <path>`, and
//! `view <path>` — each a thin, stateless wrapper over the matching
//! `run_*_command` function in `lib.rs`, the same ones the CLI's one-shot
//! `gulliver schema`/`model`/`view` already call. There is no session, no
//! in-progress change set, and nothing here mutates a file: a change set
//! *is* a model file (its own `imports:`/`retract:` already do everything
//! composition needs — see "yaml-model.md"), authored directly (by hand or
//! by an agent), not built up one REPL command at a time. REPL/MCP's job is
//! only to check, inventory, and view whatever file you point it at.
//!
//! `Command` is the one representation both front ends produce: the REPL
//! parses a typed line into one (`CommandSpec::from_words`), the MCP server
//! deserializes a tool call's JSON into one (`CommandSpec::from_json`), and
//! `Command::execute` runs it — one dispatcher, one set of argument types,
//! one piece of prose per command (`COMMANDS`), shared by REPL `help`, tab
//! completion, and the MCP tool list.

use crate::render_yaml;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::path::Path;

#[cfg(feature = "mcp")]
use rmcp::schemars;

pub enum Command {
    Check(CheckArgs),
    Describe(DescribeArgs),
    View(ViewArgs),
}

#[derive(Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub struct CheckArgs {
    pub path: String,
    /// Where to find the schemas and models `path` names by id — files,
    /// directories (their `*.schema.*`/`*.model.*` files) or globs. The
    /// directory of `path` is always searched too.
    #[serde(default)]
    pub library: Vec<String>,
    /// Schema ids to check against, in addition to those the file names
    /// itself. Only matters for a hand-authored `.ttl`/`.turtle` model,
    /// which has no `schemas:` field of its own to declare this in.
    #[serde(default)]
    pub schemas: Vec<String>,
    /// Instead of checking a model, report what the library resolved to:
    /// the files behind each id, name collisions, and what each `retract:`
    /// removed.
    #[serde(default)]
    pub explain: bool,
}

#[derive(Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub struct DescribeArgs {
    pub path: String,
}

#[derive(Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub struct ViewArgs {
    pub path: String,
    /// Same meaning as `check`'s own `library`.
    #[serde(default)]
    pub library: Vec<String>,
    /// Same meaning as `check`'s own `schemas` — only matters for a
    /// hand-authored `.ttl`/`.turtle` model.
    #[serde(default)]
    pub schemas: Vec<String>,
    /// Draws only `path`'s own graph, none of what it imports — by
    /// default, `view` draws it unioned with its whole resolved import
    /// closure, since "what does this actually contain" is the more
    /// useful default for a file you haven't built a session around.
    #[serde(default)]
    pub own: bool,
    /// Keep only elements of this type (or a stereotype/subclass of it) —
    /// repeatable. A relationship survives only if both its endpoints do.
    #[serde(default)]
    pub types: Vec<String>,
    /// BFS start point(s) — repeatable. Omitted draws everything the
    /// scope/type filters leave.
    #[serde(default)]
    pub focus: Vec<String>,
    /// Hop limit from `focus`; only meaningful alongside it.
    #[serde(default)]
    pub depth: Option<usize>,
    /// A property whose value becomes each node's label, falling back to
    /// its own id when absent or unset.
    #[serde(default)]
    pub label_property: Option<String>,
    /// "text" (YAML, default), "dot" (Graphviz), "mermaid", or "html" (a
    /// plain page embedding the Mermaid diagram).
    #[serde(default)]
    pub format: crate::ViewFormat,
    /// Omit the `«Type»` line above each node's name (diagram formats).
    #[serde(default)]
    pub no_type: bool,
    /// REPL only: write the rendering here instead of printing it. Not
    /// offered over MCP (nothing there writes files on a caller's behalf).
    #[serde(default)]
    #[cfg_attr(feature = "mcp", schemars(skip))]
    pub save_to: Option<String>,
    /// REPL only: keep running, redoing the view whenever `path` or
    /// anything it loads changes. Not offered over MCP (it runs until interrupted).
    #[serde(default)]
    #[cfg_attr(feature = "mcp", schemars(skip))]
    pub live: bool,
    /// REPL only: implies `live`, and serves a self-refreshing page on
    /// localhost. Not offered over MCP.
    #[serde(default)]
    #[cfg_attr(feature = "mcp", schemars(skip))]
    pub serve: bool,
    /// REPL only: port for `serve` (default: any free port).
    #[serde(default)]
    #[cfg_attr(feature = "mcp", schemars(skip))]
    pub port: Option<u16>,
    /// REPL only: with `serve`, don't open the browser.
    #[serde(default)]
    #[cfg_attr(feature = "mcp", schemars(skip))]
    pub no_open: bool,
}

/// Why a typed line didn't parse into a command.
pub enum ArgError {
    /// The wrong number or shape of arguments — show the command's usage.
    Usage,
    /// Something more specific to say.
    Invalid(String),
}

/// One flag a command accepts — enough to print it in `help` and to
/// drive REPL tab completion (both the flag name itself, and, for
/// `Enum`, its value).
pub struct FlagSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub value: FlagValue,
}

pub enum FlagValue {
    /// A boolean switch — no value follows (`--own`).
    None,
    /// A path — completes via the filename completer.
    Path,
    /// One of a fixed set — completes against these.
    Enum(&'static [&'static str]),
    /// Free text — no special completion offered for the value.
    Text,
}

/// One command, described once: its MCP tool name, its REPL words, the
/// prose both front ends show, its flags, and how each front end's input
/// becomes a `Command`.
pub struct CommandSpec {
    pub tool: &'static str,
    pub words: &'static [&'static str],
    pub usage: &'static str,
    pub description: &'static str,
    pub flags: &'static [FlagSpec],
    /// Parses the typed arguments after `words`.
    pub from_words: fn(&[&str]) -> Result<Command, ArgError>,
    /// Parses a tool call's JSON arguments.
    pub from_json: fn(Value) -> Result<Command, String>,
    /// The JSON Schema of the tool's arguments.
    #[cfg(feature = "mcp")]
    pub schema: fn() -> std::sync::Arc<rmcp::model::JsonObject>,
}

macro_rules! spec {
    (
        tool: $tool:literal,
        words: [$($word:literal),+],
        usage: $usage:literal,
        args: $args:ty,
        description: $description:literal,
        flags: $flags:expr,
        from_words: $from_words:expr,
        from_json: $from_json:expr $(,)?
    ) => {
        CommandSpec {
            tool: $tool,
            words: &[$($word),+],
            usage: $usage,
            description: $description,
            flags: $flags,
            from_words: $from_words,
            from_json: $from_json,
            #[cfg(feature = "mcp")]
            schema: rmcp::handler::server::tool::cached_schema_for_type::<$args>,
        }
    };
}

const LIBRARY_FLAG: FlagSpec = FlagSpec {
    name: "--library",
    description: "Where to find the schemas and models the file names by id — a file, a \
                  directory (its `*.schema.*`/`*.model.*` files) or a glob (`*`, `?`, `**`). \
                  Repeatable. The file's own directory is always searched too.",
    value: FlagValue::Path,
};

const SCHEMA_FLAG: FlagSpec = FlagSpec {
    name: "--schema",
    description: "A schema id to check against, in addition to whatever the file names \
                  itself. Repeatable. Only matters for a hand-authored `.ttl`/`.turtle` model, \
                  which has no `schemas:` field of its own to declare this in.",
    value: FlagValue::Text,
};

const EXPLAIN_FLAG: FlagSpec = FlagSpec {
    name: "--explain",
    description: "Instead of checking a model, report what the library resolved to: the files \
                  behind each id, name collisions, and what each `retract:` removed.",
    value: FlagValue::None,
};

const CHECK_FLAGS: &[FlagSpec] = &[LIBRARY_FLAG, SCHEMA_FLAG, EXPLAIN_FLAG];

const VIEW_FLAGS: &[FlagSpec] = &[
    FlagSpec {
        name: "--own",
        description: "Draw only `path`'s own graph — by default, `view` draws it unioned with \
                      its whole resolved import closure.",
        value: FlagValue::None,
    },
    SCHEMA_FLAG,
    FlagSpec {
        name: "--type",
        description: "Keep only elements of this type (or a stereotype/subclass of it) — \
                      repeatable. A relationship survives only if both its endpoints do.",
        value: FlagValue::Text,
    },
    FlagSpec {
        name: "--focus",
        description: "BFS start point(s) — repeatable. Omitted draws everything the scope/type \
                      filters leave.",
        value: FlagValue::Text,
    },
    FlagSpec {
        name: "--depth",
        description: "Hop limit from `--focus`; only meaningful alongside it.",
        value: FlagValue::Text,
    },
    FlagSpec {
        name: "--label-property",
        description: "A property whose value becomes each node's label, falling back to its \
                      own id when absent or unset.",
        value: FlagValue::Text,
    },
    FlagSpec {
        name: "--format",
        description: "\"text\" (YAML, default), \"dot\" (Graphviz), \"mermaid\", or \"html\" \
                      (a plain page embedding the Mermaid diagram, rendered by mermaid.js).",
        value: FlagValue::Enum(crate::ViewFormat::NAMES),
    },
    FlagSpec {
        name: "--no-type",
        description: "Omit the `«Type»` line above each node's name in the diagram formats \
                      (the `text` format always lists types).",
        value: FlagValue::None,
    },
    FlagSpec {
        name: "--save-to",
        description: "Write the rendering to this file (atomically) instead of printing it.",
        value: FlagValue::Path,
    },
    FlagSpec {
        name: "--live",
        description: "Keep running: watch `path` and everything it loads (imports, schemas) \
                      and redo the view whenever any of them changes — to stdout, or to \
                      `--save-to`. Ctrl-C stops it and returns you to the prompt. \
                      The saved file is static; use `--serve` for a page that refreshes itself.",
        value: FlagValue::None,
    },
    FlagSpec {
        name: "--serve",
        description: "Implies `--live`, and serves the diagram as a self-refreshing page on \
                      localhost (loopback only), opening it in your browser. Edit the model \
                      or anything it imports and the page updates. Ctrl-C stops it.",
        value: FlagValue::None,
    },
    FlagSpec {
        name: "--port",
        description: "Port for `--serve` (default: any free port).",
        value: FlagValue::Text,
    },
    FlagSpec {
        name: "--no-open",
        description: "With `--serve`, don't open the browser — just print the URL.",
        value: FlagValue::None,
    },
];

pub const COMMANDS: &[CommandSpec] = &[
    spec! {
        tool: "check",
        words: ["check"],
        usage: "check <path> [--library <entry>]... [--schema <id>]... [--explain]",
        args: CheckArgs,
        description: "Loads and checks a schema or model file — auto-detecting which it is — \
                      the same check `gulliver schema`/`gulliver model` run from the CLI. \
                      --library (repeatable) says where the ids it names are found; --schema \
                      <id> (repeatable) only matters for a hand-authored `.ttl`/`.turtle` \
                      model, which has no `schemas:` field of its own to declare this in.",
        flags: CHECK_FLAGS,
        from_words: |args| {
            if args.is_empty() {
                return Err(ArgError::Usage);
            }
            parse_path_and_schemas(args)
                .map(|(path, library, schemas, explain)| {
                    Command::Check(CheckArgs {
                        path,
                        library,
                        schemas,
                        explain,
                    })
                })
                .map_err(ArgError::Invalid)
        },
        from_json: |value| json(value).map(Command::Check),
    },
    spec! {
        tool: "describe",
        words: ["describe"],
        usage: "describe <path>",
        args: DescribeArgs,
        description: "Shows a schema's or model's own declared content as YAML (a `.ttl` \
                      file's raw text, as-is) — auto-detecting which kind `path` is — without \
                      checking it, and without resolving a model's own `imports:`.",
        flags: &[],
        from_words: |args| one(args).map(|path| Command::Describe(DescribeArgs { path })),
        from_json: |value| json(value).map(Command::Describe),
    },
    spec! {
        tool: "view",
        words: ["view"],
        usage: "view <path> [--own] [--library <entry>]... [--schema <id>]... [--type <type>]... [--focus <id>]... \
                [--depth <n>] [--label-property <name>] [--format text|dot|mermaid|html] \
                [--no-type] [--save-to <path>] [--live] [--serve [--port <n>] [--no-open]]",
        args: ViewArgs,
        description: "Draws a model file — by default unioned with its whole resolved import \
                      closure, since \"what does this actually contain\" is the useful default \
                      for a file you haven't built a session around. --own narrows to just \
                      `path`'s own graph. --type keeps only elements of that type (or a \
                      stereotype/subclass of it) and the relationships between kept elements; \
                      --focus/--depth then restricts to the reachable neighborhood.",
        flags: VIEW_FLAGS,
        from_words: |args| {
            if args.is_empty() {
                return Err(ArgError::Usage);
            }
            parse_view_args(args).map(Command::View).map_err(ArgError::Invalid)
        },
        from_json: |value| json(value).map(Command::View),
    },
];

/// The longest-matching command for a typed line: its spec, and the words
/// after its own.
pub fn lookup<'a>(words: &'a [&'a str]) -> Option<(&'static CommandSpec, &'a [&'a str])> {
    COMMANDS
        .iter()
        .filter(|spec| words.starts_with(spec.words))
        .max_by_key(|spec| spec.words.len())
        .map(|spec| (spec, &words[spec.words.len()..]))
}

/// A tool name's spec.
pub fn by_tool(name: &str) -> Option<&'static CommandSpec> {
    COMMANDS.iter().find(|spec| spec.tool == name)
}

/// What a command produced — success and failure alike, since both front
/// ends present them the same way and differ only in how they flag which.
pub struct Output(String);

impl Output {
    /// What the REPL prints.
    pub fn render(&self) -> String {
        self.0.clone()
    }

    /// What MCP returns.
    pub fn text(&self) -> String {
        self.0.clone()
    }
}

/// `Ok` for success, `Err` for failure — each carrying what to show.
pub type Outcome = Result<Output, Output>;

impl Command {
    pub fn execute(self) -> Outcome {
        match self {
            Command::Check(CheckArgs {
                path,
                library,
                schemas,
                explain,
            }) => if explain {
                crate::run_explain_command(Path::new(&path), &library, &schemas)
            } else {
                crate::run_check_command(Path::new(&path), &library, &schemas)
            }
            .map(Output)
            .map_err(|d| Output(render_yaml(&d))),
            Command::Describe(DescribeArgs { path }) => {
                crate::run_describe_command(Path::new(&path))
                    .map(Output)
                    .map_err(|d| Output(render_yaml(&d)))
            }
            Command::View(ViewArgs {
                path,
                library,
                schemas,
                own,
                types,
                focus,
                depth,
                label_property,
                format,
                save_to,
                live,
                serve,
                port,
                no_open,
                no_type,
            }) => crate::run_view_command(
                Path::new(&path),
                &crate::ViewOptions {
                    library,
                    schemas,
                    own,
                    types,
                    focus,
                    depth,
                    label_property,
                    format,
                    save_to: save_to.map(std::path::PathBuf::from),
                    live,
                    serve,
                    port,
                    open: !no_open,
                    no_type,
                },
            )
            .map(Output)
            .map_err(|d| Output(render_yaml(&d))),
        }
    }
}

fn json<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| e.to_string())
}

fn one(args: &[&str]) -> Result<String, ArgError> {
    match args {
        [value] => Ok(value.to_string()),
        _ => Err(ArgError::Usage),
    }
}

/// Parses `<path> [--library <entry>]... [--schema <id>]...` for `check`.
#[allow(clippy::type_complexity)]
fn parse_path_and_schemas(
    rest: &[&str],
) -> Result<(String, Vec<String>, Vec<String>, bool), String> {
    let [path, flags @ ..] = rest else {
        return Err("requires a path".to_string());
    };
    let mut library = Vec::new();
    let mut schemas = Vec::new();
    let mut explain = false;
    let mut i = 0;
    while i < flags.len() {
        match flags[i] {
            "--library" => library.push(next_arg(flags, &mut i, "--library")?),
            "--schema" => schemas.push(next_arg(flags, &mut i, "--schema")?),
            "--explain" => {
                explain = true;
                i += 1;
            }
            other => return Err(format!("unrecognized argument: {other}")),
        }
    }
    Ok((path.to_string(), library, schemas, explain))
}

/// Parses `view`'s flags — see its `usage` string in `COMMANDS`.
fn parse_view_args(rest: &[&str]) -> Result<ViewArgs, String> {
    let [path, flags @ ..] = rest else {
        return Err("requires a path".to_string());
    };
    let mut args = ViewArgs {
        path: path.to_string(),
        library: Vec::new(),
        schemas: Vec::new(),
        own: false,
        types: Vec::new(),
        focus: Vec::new(),
        depth: None,
        label_property: None,
        format: crate::ViewFormat::default(),
        save_to: None,
        live: false,
        serve: false,
        port: None,
        no_open: false,
        no_type: false,
    };
    let mut i = 0;
    while i < flags.len() {
        match flags[i] {
            "--library" => args.library.push(next_arg(flags, &mut i, "--library")?),
            "--schema" => args.schemas.push(next_arg(flags, &mut i, "--schema")?),
            "--own" => {
                args.own = true;
                i += 1;
            }
            "--type" => args.types.push(next_arg(flags, &mut i, "--type")?),
            "--focus" => args.focus.push(next_arg(flags, &mut i, "--focus")?),
            "--depth" => {
                let value = next_arg(flags, &mut i, "--depth")?;
                args.depth = Some(
                    value
                        .parse()
                        .map_err(|_| format!("--depth {value:?} is not a number"))?,
                );
            }
            "--label-property" => {
                args.label_property = Some(next_arg(flags, &mut i, "--label-property")?)
            }
            "--format" => args.format = next_arg(flags, &mut i, "--format")?.parse()?,
            "--save-to" => args.save_to = Some(next_arg(flags, &mut i, "--save-to")?),
            "--live" => {
                args.live = true;
                i += 1;
            }
            "--serve" => {
                args.serve = true;
                i += 1;
            }
            "--no-type" => {
                args.no_type = true;
                i += 1;
            }
            "--no-open" => {
                args.no_open = true;
                i += 1;
            }
            "--port" => {
                let value = next_arg(flags, &mut i, "--port")?;
                args.port = Some(
                    value
                        .parse()
                        .map_err(|_| format!("--port {value:?} is not a port number"))?,
                );
            }
            other => return Err(format!("unrecognized argument: {other}")),
        }
    }
    Ok(args)
}

/// Reads the value following a `--flag` token, advancing `i` past both.
fn next_arg(rest: &[&str], i: &mut usize, flag: &str) -> Result<String, String> {
    let value = rest
        .get(*i + 1)
        .ok_or_else(|| format!("{flag} needs a value"))?;
    *i += 2;
    Ok(value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashSet;

    #[test]
    fn tool_names_and_words_are_unique() {
        let tools: HashSet<_> = COMMANDS.iter().map(|spec| spec.tool).collect();
        let words: HashSet<_> = COMMANDS.iter().map(|spec| spec.words).collect();
        assert_eq!(tools.len(), COMMANDS.len());
        assert_eq!(words.len(), COMMANDS.len());
    }

    #[test]
    fn every_flag_has_a_name_and_a_description_and_flag_names_are_unique_per_command() {
        for spec in COMMANDS {
            let names: HashSet<&str> = spec.flags.iter().map(|flag| flag.name).collect();
            assert_eq!(
                names.len(),
                spec.flags.len(),
                "{:?} has duplicate flag names",
                spec.tool
            );
            for flag in spec.flags {
                assert!(
                    flag.name.starts_with("--"),
                    "{:?} doesn't look like a flag",
                    flag.name
                );
                assert!(
                    !flag.description.is_empty(),
                    "{} has no description",
                    flag.name
                );
            }
        }
    }

    #[test]
    fn every_command_parses_from_a_minimal_typed_line() {
        let examples: &[&[&str]] = &[
            &["check", "x.yaml"],
            &["describe", "x.yaml"],
            &["view", "x.yaml"],
        ];
        assert_eq!(examples.len(), COMMANDS.len());
        for words in examples {
            let (spec, rest) = lookup(words).expect("every example names a command");
            assert!((spec.from_words)(rest).is_ok(), "{words:?} should parse");
        }
    }

    #[test]
    fn every_command_parses_from_minimal_json() {
        let examples = [
            ("check", json!({"path": "x.yaml"})),
            ("describe", json!({"path": "x.yaml"})),
            ("view", json!({"path": "x.yaml"})),
        ];
        assert_eq!(examples.len(), COMMANDS.len());
        for (tool, args) in examples {
            let spec = by_tool(tool).expect("every example names a tool");
            assert!((spec.from_json)(args).is_ok(), "{tool} should parse");
        }
    }

    #[test]
    fn wrong_arity_is_a_usage_error() {
        let (spec, rest) = lookup(&["check"]).unwrap();
        assert!(matches!((spec.from_words)(rest), Err(ArgError::Usage)));
        let (spec, rest) = lookup(&["describe"]).unwrap();
        assert!(matches!((spec.from_words)(rest), Err(ArgError::Usage)));
    }

    #[test]
    fn lookup_picks_the_longest_matching_words() {
        let (spec, rest) = lookup(&["view", "x.yaml", "--own"]).unwrap();
        assert_eq!(spec.tool, "view");
        assert_eq!(rest, &["x.yaml", "--own"]);
        assert!(lookup(&["bogus"]).is_none());
    }

    #[test]
    fn parse_view_args_collects_repeated_flags() {
        let args = parse_view_args(&[
            "x.yaml", "--type", "A", "--type", "B", "--focus", "e1", "--depth", "2", "--format",
            "dot",
        ])
        .unwrap();
        assert_eq!(args.path, "x.yaml");
        assert_eq!(args.types, vec!["A".to_string(), "B".to_string()]);
        assert_eq!(args.focus, vec!["e1".to_string()]);
        assert_eq!(args.depth, Some(2));
        assert_eq!(args.format, crate::ViewFormat::Dot);
    }

    #[test]
    fn parse_path_and_schemas_collects_repeated_schema_flags() {
        let (path, library, schemas, _) = parse_path_and_schemas(&[
            "x.ttl",
            "--library",
            "lib",
            "--schema",
            "a",
            "--schema",
            "b",
        ])
        .unwrap();
        assert_eq!(library, vec!["lib".to_string()]);
        assert_eq!(path, "x.ttl");
        assert_eq!(schemas, vec!["a".to_string(), "b".to_string()]);
    }
}
