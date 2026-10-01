//! Everything a session can be asked to do, described once.
//!
//! `Command` is the one representation both session front ends produce:
//! the REPL parses a typed line into one (`CommandSpec::from_words`), the MCP
//! server deserializes a tool call's JSON into one (`CommandSpec::from_json`),
//! and `Command::execute` runs it against a `Session` — so there is one
//! dispatcher, one set of argument types, and one piece of prose per command
//! (`COMMANDS`), shared by REPL `help`, tab completion and the MCP tool list.
//!
//! The CLI's one-shot commands (`gulliver schema`/`model`/`convert`) aren't
//! here: they're process-level, not session operations, and clap already
//! describes them declaratively (`main.rs`).

use crate::diagnostic::Diagnostic;
use crate::render_yaml;
use crate::session::{SchemaLabel, Session};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

#[cfg(feature = "mcp")]
use rmcp::schemars;

pub enum Command {
    LoadSchema(LoadSchemaArgs),
    LoadModel(LoadModelArgs),
    AddElement(AddElementArgs),
    AddRelationship(AddRelationshipArgs),
    Delete(IdArgs),
    Retract(IdArgs),
    Use(LabelArgs),
    SetId(IdArgs),
    SetNamespace(NamespaceArgs),
    List,
    Show,
    Describe(PathArgs),
    DescribeSchema(PathArgs),
    DescribeModel(PathArgs),
    DescribeId(IdArgs),
    Check,
    View(ViewArgs),
    Save(PathArgs),
    Reload,
}

#[derive(Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub struct LoadSchemaArgs {
    pub path: String,
    /// Either the literal string `"default"` (exactly one schema must be)
    /// or a label this change set chooses for it.
    pub label: String,
}

#[derive(Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub struct LoadModelArgs {
    pub path: String,
    /// Makes this import reachable as `label:id` from `source:`/`target:`/
    /// `retract:` without sharing its namespace. Omit for an unlabeled
    /// import, which must share this change set's namespace.
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub struct AddElementArgs {
    pub id: String,
    /// Bare (resolves under the current default schema) or `label:Name`.
    pub type_name: String,
    #[serde(default)]
    pub properties: BTreeMap<String, Vec<String>>,
}

#[derive(Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub struct AddRelationshipArgs {
    pub id: String,
    pub type_name: String,
    /// Bare (this change set's own namespace) or `label:id` (a labeled import).
    pub source: String,
    /// Same resolution rule as `source`.
    pub target: String,
}

#[derive(Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub struct IdArgs {
    pub id: String,
}

#[derive(Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub struct LabelArgs {
    pub label: String,
}

#[derive(Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub struct NamespaceArgs {
    pub namespace: String,
}

#[derive(Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub struct PathArgs {
    /// A file path — or, for `describe_schema`/`describe_model`, a label
    /// already loaded this session.
    pub path: String,
}

/// The empty argument object of a command that takes none.
#[derive(Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub struct NoArgs {}

#[derive(Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub struct ViewArgs {
    /// Draws only this `imports:` label alongside the change set —
    /// repeatable, and implies `own` (by default, `view` already draws
    /// every loaded import; naming one or more labels here narrows to
    /// just those).
    #[serde(default)]
    pub model: Vec<String>,
    /// Draws only the change set's own graph, none of what it imports —
    /// by default, `view` draws the change set unioned with *every*
    /// loaded import, since that's the useful default right after a
    /// plain `load model`, before you've added anything of your own.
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
    /// "text" (YAML, default), "dot" (Graphviz), or "mermaid".
    #[serde(default = "default_view_format")]
    pub format: String,
}

fn default_view_format() -> String {
    "text".to_string()
}

/// Why a typed line didn't parse into a command.
pub enum ArgError {
    /// The wrong number or shape of arguments — show the command's usage.
    Usage,
    /// Something more specific to say.
    Invalid(String),
}

/// One command, described once: its MCP tool name, its REPL words, the
/// prose both front ends show, and how each front end's input becomes a
/// `Command`.
pub struct CommandSpec {
    pub tool: &'static str,
    pub words: &'static [&'static str],
    pub usage: &'static str,
    pub description: &'static str,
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
        from_words: $from_words:expr,
        from_json: $from_json:expr $(,)?
    ) => {
        CommandSpec {
            tool: $tool,
            words: &[$($word),+],
            usage: $usage,
            description: $description,
            from_words: $from_words,
            from_json: $from_json,
            #[cfg(feature = "mcp")]
            schema: rmcp::handler::server::tool::cached_schema_for_type::<$args>,
        }
    };
}

pub const COMMANDS: &[CommandSpec] = &[
    spec! {
        tool: "load_model",
        words: ["load", "model"],
        usage: "load model [label] <path>",
        args: LoadModelArgs,
        description: "Adds a model file to imports: — its data composes into this change set's \
                      view at `check` time. An optional label makes it reachable as `label:id` \
                      from source:/target:/retract: without sharing its namespace.",
        from_words: |args| match args {
            [label, path] => Ok(Command::LoadModel(LoadModelArgs {
                path: path.to_string(),
                label: Some(label.to_string()),
            })),
            [path] => Ok(Command::LoadModel(LoadModelArgs {
                path: path.to_string(),
                label: None,
            })),
            _ => Err(ArgError::Usage),
        },
        from_json: |value| json(value).map(Command::LoadModel),
    },
    spec! {
        tool: "load_schema",
        words: ["load", "schema"],
        usage: "load schema <default|label> <path>",
        args: LoadSchemaArgs,
        description: "Adds a schema file to schemas: — exactly one loaded schema must be \
                      `default` (bare type: references resolve against it); every other one \
                      needs its own label, chosen by you, not borrowed from the schema's own \
                      header.",
        from_words: |args| match args {
            [label, path] => Ok(Command::LoadSchema(LoadSchemaArgs {
                path: path.to_string(),
                label: label.to_string(),
            })),
            _ => Err(ArgError::Usage),
        },
        from_json: |value| json(value).map(Command::LoadSchema),
    },
    spec! {
        tool: "add_element",
        words: ["add", "element"],
        usage: "add element <id> --type <type> [--prop key=value]...",
        args: AddElementArgs,
        description: "Adds an element. type is bare (resolves under whichever schema is \
                      currently `default`) or `label:Name`. Repeat --prop for a multi-valued \
                      property; quote a value with spaces (--prop name=\"Some Value\").",
        from_words: |args| {
            let [id, rest @ ..] = args else {
                return Err(ArgError::Usage);
            };
            let (type_name, properties) = parse_type_and_props(rest).map_err(ArgError::Invalid)?;
            Ok(Command::AddElement(AddElementArgs {
                id: id.to_string(),
                type_name,
                properties,
            }))
        },
        from_json: |value| json(value).map(Command::AddElement),
    },
    spec! {
        tool: "add_relationship",
        words: ["add", "relationship"],
        usage: "add relationship <id> --type <type> --source <id> --target <id>",
        args: AddRelationshipArgs,
        description: "Adds a relationship connecting two elements. source/target are bare (this \
                      change set's own namespace) or `label:id` (a labeled import).",
        from_words: |args| {
            let [id, rest @ ..] = args else {
                return Err(ArgError::Usage);
            };
            let (type_name, source, target) = parse_relationship(rest).map_err(ArgError::Invalid)?;
            Ok(Command::AddRelationship(AddRelationshipArgs {
                id: id.to_string(),
                type_name,
                source,
                target,
            }))
        },
        from_json: |value| json(value).map(Command::AddRelationship),
    },
    spec! {
        tool: "delete",
        words: ["delete"],
        usage: "delete <id>",
        args: IdArgs,
        description: "Removes an element or relationship *added this session*. For something \
                      that came from an imported model, use `retract` instead.",
        from_words: |args| one(args).map(|id| Command::Delete(IdArgs { id })),
        from_json: |value| json(value).map(Command::Delete),
    },
    spec! {
        tool: "retract",
        words: ["retract"],
        usage: "retract <id>",
        args: IdArgs,
        description: "Marks an id (bare, or `label:id` for a labeled import) to be excluded from \
                      the checked view. Whether it actually matches anything is decided at \
                      `check` time, not here.",
        from_words: |args| one(args).map(|id| Command::Retract(IdArgs { id })),
        from_json: |value| json(value).map(Command::Retract),
    },
    spec! {
        tool: "use_default",
        words: ["use"],
        usage: "use <label>",
        args: LabelArgs,
        description: "Changes which loaded schema is `default`. Elements already added keep \
                      resolving against whichever schema was default when they were added — \
                      switching the default never reinterprets them.",
        from_words: |args| one(args).map(|label| Command::Use(LabelArgs { label })),
        from_json: |value| json(value).map(Command::Use),
    },
    spec! {
        tool: "set_id",
        words: ["set", "id"],
        usage: "set id <id>",
        args: IdArgs,
        description: "Sets this change set's own id.",
        from_words: |args| one(args).map(|id| Command::SetId(IdArgs { id })),
        from_json: |value| json(value).map(Command::SetId),
    },
    spec! {
        tool: "set_namespace",
        words: ["set", "namespace"],
        usage: "set namespace <iri>",
        args: NamespaceArgs,
        description: "Sets this change set's own namespace — the base IRI bare element/\
                      relationship ids are appended to.",
        from_words: |args| {
            one(args).map(|namespace| Command::SetNamespace(NamespaceArgs { namespace }))
        },
        from_json: |value| json(value).map(Command::SetNamespace),
    },
    spec! {
        tool: "list",
        words: ["list"],
        usage: "list",
        args: NoArgs,
        description: "Shows this session's current state: schemas, imports, element/\
                      relationship counts, retractions. Only ever reflects what *this session* \
                      has itself added or loaded — never an imported model's own content (see \
                      `show`/`describe` for what those mean).",
        from_words: |args| none(args, Command::List),
        from_json: |_| Ok(Command::List),
    },
    spec! {
        tool: "show",
        words: ["show"],
        usage: "show",
        args: NoArgs,
        description: "Renders the full change set built so far as YAML — every element and \
                      relationship, not just counts. Exactly what `save` would write, without \
                      touching disk.",
        from_words: |args| none(args, Command::Show),
        from_json: |_| Ok(Command::Show),
    },
    spec! {
        tool: "describe",
        words: ["describe"],
        usage: "describe <id|label|path>",
        args: PathArgs,
        description: "Describes whatever `arg` turns out to be — tried in order as a loaded \
                      schema label, a loaded import label, a session id (bare or `label:id`), \
                      a schema file path, then a model file path. Use `describe schema`/\
                      `describe model`/`describe id` instead when you already know which one \
                      it is and want to be unambiguous.",
        from_words: |args| one(args).map(|path| Command::Describe(PathArgs { path })),
        from_json: |value| json(value).map(Command::Describe),
    },
    spec! {
        tool: "describe_schema",
        words: ["describe", "schema"],
        usage: "describe schema <path|label>",
        args: PathArgs,
        description: "Shows a schema's own declared content — classes, properties, \
                      relationship types, enums. Takes a file path (loaded or not), or the \
                      label a schema was already loaded under this session with `load schema` \
                      — tried first, so a loaded label always wins over a same-named path.",
        from_words: |args| one(args).map(|path| Command::DescribeSchema(PathArgs { path })),
        from_json: |value| json(value).map(Command::DescribeSchema),
    },
    spec! {
        tool: "describe_model",
        words: ["describe", "model"],
        usage: "describe model <path|label>",
        args: PathArgs,
        description: "Shows a model's own declared elements/relationships, without resolving \
                      *its* imports — the shallow view of that one file, not the fully composed \
                      one. Takes a file path (loaded or not), or the label a model was already \
                      loaded under this session with `load model`.",
        from_words: |args| one(args).map(|path| Command::DescribeModel(PathArgs { path })),
        from_json: |value| json(value).map(Command::DescribeModel),
    },
    spec! {
        tool: "describe_id",
        words: ["describe", "id"],
        usage: "describe id <id>",
        args: IdArgs,
        description: "Shows one element or relationship's own declaration as YAML. A bare id \
                      looks it up among what this session has itself added; `label:id` looks \
                      it up in that labeled import's own file instead — one file's own declared \
                      content, not walking that file's further imports.",
        from_words: |args| one(args).map(|id| Command::DescribeId(IdArgs { id })),
        from_json: |value| json(value).map(Command::DescribeId),
    },
    spec! {
        tool: "check",
        words: ["check"],
        usage: "check",
        args: NoArgs,
        description: "Checks the change set as it stands right now against its schemas. What \
                      it loads is compiled and checked once per session; only the change set \
                      itself is recompiled each time.",
        from_words: |args| none(args, Command::Check),
        from_json: |_| Ok(Command::Check),
    },
    spec! {
        tool: "view",
        words: ["view"],
        usage: "view [--own] [--model <label>]... [--type <type>]... [--focus <id>]... \
                [--depth <n>] [--label-property <name>] [--format text|dot|mermaid]",
        args: ViewArgs,
        description: "Draws the change set as it stands right now (always recompiled first, so \
                      this reflects edits since the last `check`), by default unioned with \
                      every loaded import — the useful default right after a plain `load \
                      model`, before you've added anything of your own. --own narrows to just \
                      the change set's own graph; naming --model <label> (repeatable) narrows \
                      further to just those imports alongside it, and implies --own. --type \
                      keeps only elements of that type (or a stereotype/subclass of it) and the \
                      relationships between kept elements; --focus/--depth then restricts to \
                      the reachable neighborhood.",
        from_words: |args| parse_view_args(args).map(Command::View).map_err(ArgError::Invalid),
        from_json: |value| json(value).map(Command::View),
    },
    spec! {
        tool: "save",
        words: ["save"],
        usage: "save <path>",
        args: PathArgs,
        description: "Writes the change set to `path` as YAML — always an explicit path, never \
                      back over whatever was loaded: a change set is a new artifact, not a \
                      mutation of its baseline.",
        from_words: |args| one(args).map(|path| Command::Save(PathArgs { path })),
        from_json: |value| json(value).map(Command::Save),
    },
    spec! {
        tool: "reload",
        words: ["reload"],
        usage: "reload",
        args: NoArgs,
        description: "Re-reads every schema and model this change set names — files are cached \
                      for the session once loaded, so this is how edits made on disk since are \
                      picked up. Nothing added in this session is lost.",
        from_words: |args| none(args, Command::Reload),
        from_json: |_| Ok(Command::Reload),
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
pub enum Output {
    /// A state change with nothing to report — the REPL stays quiet; MCP
    /// returns the word.
    Ack(&'static str),
    /// A one-line message ("loaded …", or a single diagnostic).
    Message(String),
    /// Rendered content: YAML summaries, diagnostics, describe/show text.
    Text(String),
}

impl Output {
    /// What the REPL prints — nothing for a bare acknowledgement.
    pub fn render(&self) -> String {
        match self {
            Output::Ack(_) => String::new(),
            Output::Message(message) => format!("{message}\n"),
            Output::Text(text) => text.clone(),
        }
    }

    /// What MCP returns — always something.
    pub fn text(&self) -> String {
        match self {
            Output::Ack(word) => (*word).to_string(),
            Output::Message(text) | Output::Text(text) => text.clone(),
        }
    }
}

/// `Ok` for success, `Err` for failure — each carrying what to show.
pub type Outcome = Result<Output, Output>;

impl Command {
    pub fn execute(self, session: &mut Session) -> Outcome {
        match self {
            Command::LoadSchema(LoadSchemaArgs { path, label }) => {
                let label = if label == "default" {
                    SchemaLabel::Default
                } else {
                    SchemaLabel::Named(label)
                };
                session
                    .load_schema(Path::new(&path), label)
                    .map(|()| Output::Message(format!("loaded {path}")))
                    .map_err(message)
            }
            Command::LoadModel(LoadModelArgs { path, label }) => session
                .load_model(Path::new(&path), label.as_deref())
                .map(|warning| {
                    let message = match warning {
                        Some(warning) => format!("loaded {path}\n{warning}"),
                        None => format!("loaded {path}"),
                    };
                    Output::Message(message)
                })
                .map_err(message),
            Command::AddElement(AddElementArgs {
                id,
                type_name,
                properties,
            }) => ack(session.add_element(&id, &type_name, properties), "added"),
            Command::AddRelationship(AddRelationshipArgs {
                id,
                type_name,
                source,
                target,
            }) => ack(
                session.add_relationship(&id, &type_name, &source, &target),
                "added",
            ),
            Command::Delete(IdArgs { id }) => ack(session.delete(&id), "deleted"),
            Command::Retract(IdArgs { id }) => ack(session.retract(&id), "retracted"),
            Command::Use(LabelArgs { label }) => {
                ack(session.use_default(&label), "default changed")
            }
            Command::SetId(IdArgs { id }) => {
                session.set_id(&id);
                Ok(Output::Ack("id set"))
            }
            Command::SetNamespace(NamespaceArgs { namespace }) => {
                session.set_namespace(&namespace);
                Ok(Output::Ack("namespace set"))
            }
            Command::List => Ok(Output::Text(render_yaml(&session.list()))),
            Command::Show => session
                .show()
                .map(Output::Text)
                .map_err(|d| Output::Text(render_yaml(&d))),
            Command::Describe(PathArgs { path }) => {
                session.describe(&path).map(Output::Text).map_err(message)
            }
            Command::DescribeSchema(PathArgs { path }) => session
                .describe_schema(&path)
                .map(Output::Text)
                .map_err(message),
            Command::DescribeModel(PathArgs { path }) => session
                .describe_model(&path)
                .map(Output::Text)
                .map_err(message),
            Command::DescribeId(IdArgs { id }) => {
                session.describe_id(&id).map(Output::Text).map_err(message)
            }
            Command::Check => session
                .check()
                .map(|summary| Output::Text(render_yaml(&summary)))
                .map_err(|d| Output::Text(render_yaml(&d))),
            Command::View(ViewArgs {
                model,
                own,
                types,
                focus,
                depth,
                label_property,
                format,
            }) => {
                let raw = crate::model::view::RawSelection {
                    types,
                    focus,
                    depth,
                    label_property,
                };
                session
                    .view(own, &model, raw)
                    .map_err(|d| render_yaml(&d))
                    .and_then(|graph| {
                        crate::render_view(&graph, &format).map_err(|d| render_yaml(&d))
                    })
                    .map(Output::Text)
                    .map_err(Output::Text)
            }
            Command::Save(PathArgs { path }) => session
                .save(Path::new(&path))
                .map(|()| Output::Message(format!("saved {path}")))
                .map_err(|d| Output::Text(render_yaml(&d))),
            Command::Reload => session
                .reload()
                .map(|()| Output::Message("reloaded".to_string()))
                .map_err(|d| Output::Text(render_yaml(&d))),
        }
    }
}

fn ack(result: Result<(), Diagnostic>, word: &'static str) -> Outcome {
    result.map(|()| Output::Ack(word)).map_err(message)
}

fn message(diagnostic: Diagnostic) -> Output {
    Output::Message(diagnostic.message)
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

fn none(args: &[&str], command: Command) -> Result<Command, ArgError> {
    if args.is_empty() {
        Ok(command)
    } else {
        Err(ArgError::Usage)
    }
}

/// Parses `--type <type> [--prop key=value]...` for `add element`.
fn parse_type_and_props(rest: &[&str]) -> Result<(String, BTreeMap<String, Vec<String>>), String> {
    let mut type_name = None;
    let mut properties: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut i = 0;
    while i < rest.len() {
        match rest[i] {
            "--type" => type_name = Some(next_arg(rest, &mut i, "--type")?),
            "--prop" => {
                let pair = next_arg(rest, &mut i, "--prop")?;
                let (key, value) = pair
                    .split_once('=')
                    .ok_or_else(|| format!("--prop {pair:?} must be key=value"))?;
                properties
                    .entry(key.to_string())
                    .or_default()
                    .push(value.to_string());
            }
            other => return Err(format!("unrecognized argument: {other}")),
        }
    }
    let type_name = type_name.ok_or("add element requires --type")?;
    Ok((type_name, properties))
}

/// Parses `--type <type> --source <id> --target <id>` for `add relationship`.
fn parse_relationship(rest: &[&str]) -> Result<(String, String, String), String> {
    let mut type_name = None;
    let mut source = None;
    let mut target = None;
    let mut i = 0;
    while i < rest.len() {
        match rest[i] {
            "--type" => type_name = Some(next_arg(rest, &mut i, "--type")?),
            "--source" => source = Some(next_arg(rest, &mut i, "--source")?),
            "--target" => target = Some(next_arg(rest, &mut i, "--target")?),
            other => return Err(format!("unrecognized argument: {other}")),
        }
    }
    let type_name = type_name.ok_or("add relationship requires --type")?;
    let source = source.ok_or("add relationship requires --source")?;
    let target = target.ok_or("add relationship requires --target")?;
    Ok((type_name, source, target))
}

/// Parses `view`'s flags — see its `usage` string in `COMMANDS`.
fn parse_view_args(rest: &[&str]) -> Result<ViewArgs, String> {
    let mut args = ViewArgs {
        model: Vec::new(),
        own: false,
        types: Vec::new(),
        focus: Vec::new(),
        depth: None,
        label_property: None,
        format: default_view_format(),
    };
    let mut i = 0;
    while i < rest.len() {
        match rest[i] {
            "--model" => args.model.push(next_arg(rest, &mut i, "--model")?),
            "--own" => {
                args.own = true;
                i += 1;
            }
            "--type" => args.types.push(next_arg(rest, &mut i, "--type")?),
            "--focus" => args.focus.push(next_arg(rest, &mut i, "--focus")?),
            "--depth" => {
                let value = next_arg(rest, &mut i, "--depth")?;
                args.depth = Some(
                    value
                        .parse()
                        .map_err(|_| format!("--depth {value:?} is not a number"))?,
                );
            }
            "--label-property" => {
                args.label_property = Some(next_arg(rest, &mut i, "--label-property")?)
            }
            "--format" => args.format = next_arg(rest, &mut i, "--format")?,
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
    fn every_command_parses_from_a_minimal_typed_line() {
        let examples: &[&[&str]] = &[
            &["load", "model", "x.yaml"],
            &["load", "schema", "default", "x.yaml"],
            &["add", "element", "e1", "--type", "Actor"],
            &[
                "add",
                "relationship",
                "r1",
                "--type",
                "t",
                "--source",
                "a",
                "--target",
                "b",
            ],
            &["delete", "e1"],
            &["retract", "e1"],
            &["use", "fhir"],
            &["set", "id", "x"],
            &["set", "namespace", "https://example.org/x#"],
            &["list"],
            &["show"],
            &["describe", "x.yaml"],
            &["describe", "schema", "x.yaml"],
            &["describe", "model", "x.yaml"],
            &["describe", "id", "e1"],
            &["check"],
            &["view"],
            &["save", "x.yaml"],
            &["reload"],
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
            ("load_model", json!({"path": "x.yaml"})),
            ("load_schema", json!({"path": "x.yaml", "label": "default"})),
            ("add_element", json!({"id": "e1", "type_name": "Actor"})),
            (
                "add_relationship",
                json!({"id": "r1", "type_name": "t", "source": "a", "target": "b"}),
            ),
            ("delete", json!({"id": "e1"})),
            ("retract", json!({"id": "e1"})),
            ("use_default", json!({"label": "fhir"})),
            ("set_id", json!({"id": "x"})),
            (
                "set_namespace",
                json!({"namespace": "https://example.org/x#"}),
            ),
            ("list", json!({})),
            ("show", json!({})),
            ("describe", json!({"path": "x.yaml"})),
            ("describe_schema", json!({"path": "x.yaml"})),
            ("describe_model", json!({"path": "x.yaml"})),
            ("describe_id", json!({"id": "e1"})),
            ("check", json!({})),
            ("view", json!({})),
            ("save", json!({"path": "x.yaml"})),
            ("reload", json!({})),
        ];
        assert_eq!(examples.len(), COMMANDS.len());
        for (tool, args) in examples {
            let spec = by_tool(tool).expect("every example names a tool");
            assert!((spec.from_json)(args).is_ok(), "{tool} should parse");
        }
    }

    #[test]
    fn wrong_arity_is_a_usage_error() {
        let (spec, rest) = lookup(&["delete"]).unwrap();
        assert!(matches!((spec.from_words)(rest), Err(ArgError::Usage)));
        let (spec, rest) = lookup(&["list", "extra"]).unwrap();
        assert!(matches!((spec.from_words)(rest), Err(ArgError::Usage)));
    }

    #[test]
    fn lookup_picks_the_longest_matching_words() {
        let (spec, rest) = lookup(&["describe", "id", "x"]).unwrap();
        assert_eq!(spec.tool, "describe_id");
        assert_eq!(rest, &["x"]);
        assert!(lookup(&["bogus"]).is_none());
    }

    #[test]
    fn parse_type_and_props_collects_repeated_prop_flags() {
        let (type_name, properties) = parse_type_and_props(&[
            "--type",
            "Capability",
            "--prop",
            "status=Active",
            "--prop",
            "status=Deprecated",
        ])
        .unwrap();
        assert_eq!(type_name, "Capability");
        assert_eq!(
            properties.get("status"),
            Some(&vec!["Active".to_string(), "Deprecated".to_string()])
        );
    }

    #[test]
    fn parse_type_and_props_requires_type() {
        assert!(parse_type_and_props(&["--prop", "a=b"]).is_err());
    }

    #[test]
    fn parse_relationship_requires_all_three_flags() {
        assert!(parse_relationship(&["--type", "serving"]).is_err());
        let (type_name, source, target) =
            parse_relationship(&["--type", "serving", "--source", "a", "--target", "b"]).unwrap();
        assert_eq!(
            (type_name.as_str(), source.as_str(), target.as_str()),
            ("serving", "a", "b")
        );
    }
}
