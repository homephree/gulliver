//! Every command, described once.
//!
//! `COMMANDS` is the one definition of what gulliver can do: each row says a
//! command's words, usage, prose, flags (with short forms), how a typed line
//! and how an MCP tool call become a `Command`, and whether MCP offers it.
//! Three front ends read it and nothing else:
//!
//! * the **CLI** (`main.rs`) looks its first word up here and hands the rest of
//!   the line to the same parser the REPL uses — `gulliver view x -t A` and
//!   `view x -t A` at the prompt are one code path;
//! * the **REPL** (`repl.rs`) parses a typed line, and generates `help` and tab
//!   completion from the table;
//! * the **MCP server** (`mcp.rs`) turns the rows marked `mcp` into tools and a
//!   call's JSON into a `Command`.
//!
//! Add a command or a flag here and it appears in all three; there is nothing
//! else to keep in step. Every command is a stateless wrapper over a `run_*`
//! function in `lib.rs`: nothing here mutates a file or holds a session. A
//! change set *is* a model file (see "yaml-model.md"), authored directly.

use crate::model::files::Kind;
use crate::render_yaml;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::path::Path;

use rmcp::schemars;

pub enum Command {
    Check(CheckArgs),
    Describe(DescribeArgs),
    View(ViewArgs),
    Query(QueryArgs),
    Test(TestArgs),
    Convert(ConvertArgs),
    List(ListArgs),
    Load(LoadArgs),
    Retractions(RetractionsArgs),
    Fetch(FetchArgs),
    Doc(DocArgs),
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct CheckArgs {
    /// What to check: a schema or model file, a glob of files, or `@id` (every
    /// part of that schema or model on the library path). Several may be
    /// given; each id is checked once.
    #[serde(alias = "path", deserialize_with = "one_or_many")]
    #[schemars(with = "Vec<String>")]
    pub paths: Vec<String>,
    /// Where to find the schemas and models the targets name by id — files,
    /// directories (their `*.schema.*`/`*.model.*` files) or globs. A file
    /// target is itself included, but its directory is not searched.
    #[serde(default)]
    pub library: Vec<String>,
    /// Schema ids to check against, in addition to those the model names
    /// itself. Only matters for a hand-authored `.ttl`/`.turtle` model, which
    /// has no `schemas:` field of its own to declare this in.
    #[serde(default)]
    pub schemas: Vec<String>,
    /// Instead of checking a model, report what the library resolved to: the
    /// files behind each id, name collisions, and what each `retract:` removed.
    #[serde(default)]
    pub explain: bool,
    /// `"schema"` or `"model"` — say which when the targets don't (an id that
    /// exists as both). Omitted, the kind is worked out from the target.
    #[serde(default)]
    pub kind: Option<String>,
    /// CLI only: `gulliver model --check` (the default action; accepted for symmetry).
    #[serde(default)]
    #[schemars(skip)]
    pub check: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct DescribeArgs {
    /// A schema or model file, a glob, or `@id` (each part is shown in turn).
    pub path: String,
    /// Where to find an `@id` or glob's files — see `check`'s `library`.
    #[serde(default)]
    pub library: Vec<String>,
    /// Fail, rather than warn, if a library file could not be read.
    #[serde(default)]
    pub strict: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct ViewArgs {
    /// A model or schema file, or `@id`. A schema is drawn as classes, their
    /// `extends`, and relationship types between them.
    pub path: String,
    /// Same meaning as `check`'s own `library`.
    #[serde(default)]
    pub library: Vec<String>,
    /// Fail, rather than warn, if a library file could not be read.
    #[serde(default)]
    pub strict: bool,
    /// Same meaning as `check`'s own `schemas` — only matters for a
    /// hand-authored `.ttl`/`.turtle` model.
    #[serde(default)]
    pub schemas: Vec<String>,
    /// Draws only the target's own parts, none of what it imports — by
    /// default, `view` draws it unioned with its whole resolved import closure.
    #[serde(default)]
    pub own: bool,
    /// Keep only elements of this type (or a stereotype/subclass of it) —
    /// repeatable. A relationship survives only if both its endpoints do. For
    /// a schema: a class and its descendants.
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
    /// A property whose values are listed under each node in the text format
    /// (e.g. `description`, `source`) — repeatable.
    #[serde(default)]
    pub detail_property: Vec<String>,
    /// Include every literal property of each element: listed under the node in `text` and
    /// `json`, and drawn inside the node in `dot`, `mermaid` and `html`.
    #[serde(default)]
    pub properties: bool,
    /// A SPARQL SELECT choosing which elements to draw: it binds `?e` (else its first variable)
    /// to element IRIs and only those are kept. Give this or `select_file`.
    #[serde(default)]
    pub select: Option<String>,
    /// A file holding the SELECT.
    #[serde(default)]
    pub select_file: Option<String>,
    /// A viewpoint id (a `*.viewpoint.yaml` on the library) — keep only what it
    /// selects, e.g. UAF's Operational Structure. Models only.
    #[serde(default)]
    pub viewpoint: Option<String>,
    /// Instead of drawing, list the viewpoints that apply to this model and
    /// what each would draw of it (`id`, `title`, `nodes`, `edges`).
    #[serde(default)]
    pub list_viewpoints: bool,
    /// "text" (YAML, default), "dot" (Graphviz), "mermaid", or "html" (a
    /// plain page embedding the Mermaid diagram).
    #[serde(default)]
    pub format: crate::ViewFormat,
    /// Omit the `«Type»` line above each node's name (diagram formats).
    #[serde(default)]
    pub no_type: bool,
    /// Not offered over MCP: write the rendering here instead of printing it.
    #[serde(default)]
    #[schemars(skip)]
    pub save_to: Option<String>,
    /// Not offered over MCP: keep running, redoing the view whenever anything
    /// it loads changes.
    #[serde(default)]
    #[schemars(skip)]
    pub live: bool,
    /// Not offered over MCP: implies `live`, and serves a self-refreshing page
    /// on localhost.
    #[serde(default)]
    #[schemars(skip)]
    pub serve: bool,
    /// Not offered over MCP: port for `serve` (default: any free port).
    #[serde(default)]
    #[schemars(skip)]
    pub port: Option<u16>,
    /// Not offered over MCP: with `serve`, don't open the browser.
    #[serde(default)]
    #[schemars(skip)]
    pub no_open: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct QueryArgs {
    /// The model or schema to query: a file, or `@id` (see `view`'s `path`).
    pub path: String,
    /// The SPARQL SELECT or ASK to run. Give this or `file`, not both. The
    /// target's `schemas:`/`imports:` labels are prefixes, `:` is its own
    /// namespace, and `gul:`, `rdf:`, `rdfs:`, `xsd:`, `sh:` are built in.
    #[serde(default)]
    pub sparql: Option<String>,
    /// A file holding the query.
    #[serde(default)]
    pub file: Option<String>,
    /// The id of a viewpoint whose `select:` query to run, in place of `sparql` or `file`. The prefixes are
    /// then the viewpoint's own `schemas:` labels.
    #[serde(default)]
    pub viewpoint: Option<String>,
    #[serde(default)]
    pub library: Vec<String>,
    /// Fail, rather than warn, if a library file could not be read.
    #[serde(default)]
    pub strict: bool,
    /// Only matters for a hand-authored `.ttl`/`.turtle` model, as `view`'s.
    #[serde(default)]
    pub schemas: Vec<String>,
    /// Query only the target's own parts, none of what it imports.
    #[serde(default)]
    pub own: bool,
    /// Also offer direct triples `?source <RelationshipType> ?target`, one per
    /// relationship, so a relationship can be followed with a property path.
    #[serde(default)]
    pub edges: bool,
    /// "yaml" (default), "csv", or "table" (IRIs written with the target's
    /// prefixes).
    #[serde(default)]
    pub format: crate::QueryFormat,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct TestArgs {
    /// The model or schema the tests run against: a file, or `@id`. Test files name no
    /// target of their own, so the same files run against any configuration.
    pub path: String,
    /// Test files (`*.test.yaml`, `.yml`, `.json`), directories of them, or globs.
    #[serde(deserialize_with = "one_or_many")]
    #[schemars(with = "Vec<String>")]
    pub tests: Vec<String>,
    /// Run only tests carrying one of these tags (all of them when none is given).
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub library: Vec<String>,
    /// Only matters for a hand-authored `.ttl`/`.turtle` model, as `view`'s.
    #[serde(default)]
    pub schemas: Vec<String>,
    /// Query only the target's own parts, none of what it imports.
    #[serde(default)]
    pub own: bool,
    /// "yaml" (default), "text" or "junit".
    #[serde(default)]
    pub format: crate::testing::TestFormat,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct ConvertArgs {
    /// `"schema"` or `"model"`.
    pub kind: String,
    /// A file, glob or `@id`; an id converts each of its parts in turn.
    pub path: String,
    /// Where to find an `@id` or glob's files — see `check`'s `library`.
    #[serde(default)]
    pub library: Vec<String>,
    /// Fail, rather than warn, if a library file could not be read.
    #[serde(default)]
    pub strict: bool,
    /// `"ttl"` (default), `"yaml"` or `"json"`: the syntax to write.
    #[serde(default)]
    pub to: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct ListArgs {
    /// Library entries (a file, a directory, or a glob). Omitted, the nearest
    /// `gulliver.yaml`'s `library:`, else `GULLIVER_LIBRARY`.
    #[serde(default)]
    pub library: Vec<String>,
    /// Fail, rather than warn, if a library file could not be read.
    #[serde(default)]
    pub strict: bool,
    /// Only the ids, one `kind id` per line, sorted — no files, titles or entries.
    #[serde(default)]
    pub ids: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct LoadArgs {
    /// Library entries to add (a file, a directory, or a glob), after the ones already loaded: where they
    /// declare the same slot as an earlier file, the later file wins.
    pub entries: Vec<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct RetractionsArgs {
    /// Library entries (a file, a directory, or a glob). Omitted, the loaded library.
    #[serde(default)]
    pub library: Vec<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct FetchArgs {
    /// The sources to fetch, by the name the project file gives them. Omitted, every repository source.
    #[serde(default)]
    pub sources: Vec<String>,
    /// Resolve each version again (a branch may have moved), not only those the lock has no commit for.
    #[serde(default)]
    pub update: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct DocArgs {
    /// A topic slug (`library`, `yaml-model`, …). Omitted, lists the topics.
    #[serde(default)]
    pub topic: Option<String>,
}

/// Why a typed line didn't parse into a command.
#[derive(Debug)]
pub enum ArgError {
    /// The wrong number or shape of arguments — show the command's usage.
    Usage,
    /// Something more specific to say.
    Invalid(String),
}

/// One flag a command accepts — enough to parse it, print it in `help`, and
/// drive tab completion (the flag name itself and, for `Enum`, its value).
pub struct FlagSpec {
    pub name: &'static str,
    pub short: Option<char>,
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

/// One command, described once.
pub struct CommandSpec {
    pub tool: &'static str,
    pub words: &'static [&'static str],
    pub usage: &'static str,
    pub description: &'static str,
    pub flags: &'static [FlagSpec],
    /// Whether the first argument is a path (drives tab completion).
    pub takes_path: bool,
    /// Whether the MCP server offers it as a tool.
    pub mcp: bool,
    /// Parses the typed arguments after `words`.
    pub from_words: fn(&[&str]) -> Result<Command, ArgError>,
    /// Parses a tool call's JSON arguments.
    pub from_json: fn(Value) -> Result<Command, String>,
    /// The JSON Schema of the tool's arguments.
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
        takes_path: $takes_path:literal,
        mcp: $mcp:literal,
        from_words: $from_words:expr,
        from_json: $from_json:expr $(,)?
    ) => {
        CommandSpec {
            tool: $tool,
            words: &[$($word),+],
            usage: $usage,
            description: $description,
            flags: $flags,
            takes_path: $takes_path,
            mcp: $mcp,
            from_words: $from_words,
            from_json: $from_json,
            schema: rmcp::handler::server::tool::schema_for_type::<$args>,
        }
    };
}

const fn flag(
    name: &'static str,
    short: Option<char>,
    value: FlagValue,
    description: &'static str,
) -> FlagSpec {
    FlagSpec {
        name,
        short,
        description,
        value,
    }
}

const LIBRARY_FLAG: FlagSpec = flag(
    "--library",
    None,
    FlagValue::Path,
    "Where to find the schemas and models the target names by id — a file, a directory (its \
     `*.schema.*`/`*.model.*` files) or a glob (`*`, `?`, `**`). Repeatable. A file target is \
     itself included; its directory is not searched.",
);

const STRICT_FLAG: FlagSpec = flag(
    "--strict",
    None,
    FlagValue::None,
    "Fail, instead of warning, if a library file could not be read (`check` and `test` always fail; `load` refuses a new one).",
);

const SCHEMA_FLAG: FlagSpec = flag(
    "--schema",
    None,
    FlagValue::Text,
    "A schema id to check against, in addition to whatever the target names itself. \
     Repeatable. Only matters for a hand-authored `.ttl`/`.turtle` model, which has no \
     `schemas:` field of its own to declare this in.",
);

const EXPLAIN_FLAG: FlagSpec = flag(
    "--explain",
    None,
    FlagValue::None,
    "Instead of checking a model, report what the library resolved to: the files behind each \
     id, name collisions, and what each `retract:`, `unset:`, `unlink:` and `restore:` did.",
);

const CHECK_SWITCH: FlagSpec = flag(
    "--check",
    None,
    FlagValue::None,
    "Check it. This is the default action; present for symmetry.",
);

const CHECK_FLAGS: &[FlagSpec] = &[LIBRARY_FLAG, SCHEMA_FLAG, EXPLAIN_FLAG];
const SCHEMA_FLAGS: &[FlagSpec] = &[CHECK_SWITCH, LIBRARY_FLAG];
const MODEL_FLAGS: &[FlagSpec] = &[CHECK_SWITCH, LIBRARY_FLAG, SCHEMA_FLAG, EXPLAIN_FLAG];
const CONVERT_FLAGS: &[FlagSpec] = &[
    STRICT_FLAG,
    flag(
        "--to",
        None,
        FlagValue::Text,
        "The syntax to write: `ttl` (default; the compiled RDF + SHACL), or `yaml` / `json` \
         to rewrite the same document in the other syntax (comments are not kept).",
    ),
    LIBRARY_FLAG,
];
const DESCRIBE_FLAGS: &[FlagSpec] = &[LIBRARY_FLAG, STRICT_FLAG];

const RETRACTIONS_FLAGS: &[FlagSpec] = &[LIBRARY_FLAG];

const FETCH_FLAGS: &[FlagSpec] = &[flag(
    "--update",
    None,
    FlagValue::None,
    "Resolve every version again (a branch may have moved) and record the commits in gulliver.lock.",
)];

const LIST_FLAGS: &[FlagSpec] = &[
    STRICT_FLAG,
    flag(
        "--ids",
        None,
        FlagValue::None,
        "Only the ids, one `kind id` per line, sorted — no files, titles or library entries.",
    ),
    LIBRARY_FLAG,
];

const QUERY_FLAGS: &[FlagSpec] = &[
    STRICT_FLAG,
    flag(
        "--sparql",
        None,
        FlagValue::Text,
        "The SPARQL SELECT or ASK to run (quote it). Give this or --file.",
    ),
    flag(
        "--file",
        None,
        FlagValue::Path,
        "A file holding the query (on the command line, `-` reads it from standard input). Give \
         this or --sparql.",
    ),
    flag(
        "--viewpoint",
        None,
        FlagValue::Text,
        "Run the `select:` query of this viewpoint (an id), with the viewpoint's own prefixes, in \
         place of --sparql or --file.",
    ),
    flag(
        "--own",
        None,
        FlagValue::None,
        "Query only the target's own parts, none of what it imports.",
    ),
    flag(
        "--edges",
        None,
        FlagValue::None,
        "Also offer direct triples `?source <RelationshipType> ?target`, one per relationship, \
         so a relationship can be followed with a property path.",
    ),
    flag(
        "--format",
        None,
        FlagValue::Enum(crate::QueryFormat::NAMES),
        "\"yaml\" (default), \"csv\", or \"table\" (IRIs written with the target's prefixes).",
    ),
    SCHEMA_FLAG,
    LIBRARY_FLAG,
];

const TEST_FLAGS: &[FlagSpec] = &[
    flag(
        "--tests",
        None,
        FlagValue::Path,
        "A test file (`*.test.yaml`), a directory of them, or a glob. Required; repeatable.",
    ),
    flag(
        "--tag",
        None,
        FlagValue::Text,
        "Run only tests with this tag; repeatable (any of them). Omitted, every test runs.",
    ),
    flag(
        "--own",
        None,
        FlagValue::None,
        "Query only the target's own parts, none of what it imports.",
    ),
    flag(
        "--format",
        None,
        FlagValue::Enum(crate::testing::TestFormat::NAMES),
        "\"yaml\" (default), \"text\" (one line per test) or \"junit\" (XML, for CI).",
    ),
    SCHEMA_FLAG,
    LIBRARY_FLAG,
];

const VIEW_FLAGS: &[FlagSpec] = &[
    STRICT_FLAG,
    flag(
        "--own",
        Some('o'),
        FlagValue::None,
        "Draw only the target's own parts — by default, `view` draws it unioned with its whole \
         resolved import closure.",
    ),
    LIBRARY_FLAG,
    SCHEMA_FLAG,
    flag(
        "--type",
        Some('t'),
        FlagValue::Text,
        "Keep only elements of this type (or a stereotype/subclass of it) — repeatable. A \
         relationship survives only if both its endpoints do. For a schema: a class and its \
         descendants.",
    ),
    flag(
        "--focus",
        Some('f'),
        FlagValue::Text,
        "BFS start point(s) — repeatable. Omitted draws everything the scope/type filters leave.",
    ),
    flag(
        "--depth",
        Some('d'),
        FlagValue::Text,
        "Hop limit from `--focus`; only meaningful alongside it.",
    ),
    flag(
        "--label-property",
        Some('l'),
        FlagValue::Text,
        "A property whose value becomes each node's label, falling back to its own id when \
         absent or unset.",
    ),
    flag(
        "--detail-property",
        None,
        FlagValue::Text,
        "A property whose values are listed under each node in the text format (e.g. \
         `description`) — repeatable.",
    ),
    flag(
        "--properties",
        Some('p'),
        FlagValue::None,
        "Include every literal property of each element: listed under the node in `text` and \
         `json`, and drawn inside the node in `dot`, `mermaid` and `html`. Named \
         `--detail-property` values are drawn there too.",
    ),
    flag(
        "--select",
        None,
        FlagValue::Text,
        "A SPARQL SELECT choosing which elements to draw: it binds `?e` (else its first variable) \
         to element IRIs, and only those are kept. Other filters still apply. Give this or \
         --select-file.",
    ),
    flag(
        "--select-file",
        None,
        FlagValue::Path,
        "A file holding the SELECT. On the command line `-` reads it from standard input.",
    ),
    flag(
        "--viewpoint",
        Some('v'),
        FlagValue::Text,
        "Keep only what this viewpoint selects — the id of a `*.viewpoint.yaml` on the library \
         (UAF's Operational Structure, say). Applies to a model; `--type`/`--focus` still narrow \
         it further.",
    ),
    flag(
        "--viewpoints",
        None,
        FlagValue::None,
        "Instead of drawing, list the viewpoints on the library that apply to this model — those \
         written against schemas it uses — with what each would draw of it. Pick an id from \
         the list for `--viewpoint`.",
    ),
    flag(
        "--format",
        None,
        FlagValue::Enum(crate::ViewFormat::NAMES),
        "\"text\" (YAML, default), \"dot\" (Graphviz), \"mermaid\", or \"html\" (a plain page \
         embedding the Mermaid diagram, rendered by mermaid.js).",
    ),
    flag(
        "--no-type",
        None,
        FlagValue::None,
        "Omit the `«Type»` line above each node's name in the diagram formats (the `text` \
         format always lists types).",
    ),
    flag(
        "--save-to",
        None,
        FlagValue::Path,
        "Write the rendering to this file (atomically) instead of printing it. A static file — \
         it never refreshes itself.",
    ),
    flag(
        "--live",
        None,
        FlagValue::None,
        "Keep running: watch the target and everything it loads (imports, schemas) and redo \
         the view whenever any of them changes — to stdout, or to `--save-to`. Ctrl-C stops \
         it. The saved file is static; use `--serve` for a page that refreshes itself.",
    ),
    flag(
        "--serve",
        None,
        FlagValue::None,
        "Implies `--live`, and serves the diagram as a self-refreshing page on localhost \
         (loopback only), opening it in your browser. Edit the model or anything it imports \
         and the page updates. Ctrl-C stops it.",
    ),
    flag(
        "--port",
        None,
        FlagValue::Text,
        "Port for `--serve` (default: any free port).",
    ),
    flag(
        "--no-open",
        None,
        FlagValue::None,
        "With `--serve`, don't open the browser — just print the URL.",
    ),
];

pub const COMMANDS: &[CommandSpec] = &[
    spec! {
        tool: "check",
        words: ["check"],
        usage: "check <target>... [--library <entry>]... [--schema <id>]... [--explain]",
        args: CheckArgs,
        description: "Loads and checks a schema or model — auto-detecting which it is. A target \
                      is a file, a glob of files, or `@id` (every part of that id on the \
                      library path; `schema:@x`/`model:@x` when an id is both); several may be \
                      given, each id is checked once. --library (repeatable) says where ids \
                      are found; --schema <id> only matters for a hand-authored \
                      `.ttl`/`.turtle` model, which has no `schemas:` field of its own. \
                      --explain reports what the library resolved to instead of checking.",
        flags: CHECK_FLAGS,
        takes_path: true,
        mcp: true,
        from_words: |args| check_from_words(args, CHECK_FLAGS, None),
        from_json: |value| json(value).map(Command::Check),
    },
    spec! {
        tool: "schema",
        words: ["schema"],
        usage: "schema <target>... [--library <entry>]... [--check]",
        args: CheckArgs,
        description: "Checks a schema (the CLI's spelling of `check` for a schema): a file, a \
                      glob, or `@id`; several may be given. The schemas it imports by id are \
                      found on the library path.",
        flags: SCHEMA_FLAGS,
        takes_path: true,
        mcp: false,
        from_words: |args| check_from_words(args, SCHEMA_FLAGS, Some(Kind::Schema)),
        from_json: |value| json(value).map(Command::Check),
    },
    spec! {
        tool: "model",
        words: ["model"],
        usage: "model <target>... [--library <entry>]... [--schema <id>]... [--explain] [--check]",
        args: CheckArgs,
        description: "Checks a model (the CLI's spelling of `check` for a model): a file, a \
                      glob, or `@id`; several may be given. --explain reports what the library \
                      resolved to instead of checking; --schema <id> is for a hand-authored \
                      `.ttl`/`.turtle` model. To run tests against a model, see `test`.",
        flags: MODEL_FLAGS,
        takes_path: true,
        mcp: false,
        from_words: |args| check_from_words(args, MODEL_FLAGS, Some(Kind::Model)),
        from_json: |value| json(value).map(Command::Check),
    },
    spec! {
        tool: "describe",
        words: ["describe"],
        usage: "describe <path> [--library <entry>]... [--strict]",
        args: DescribeArgs,
        description: "Shows a schema's or model's own declared content as YAML (a `.ttl` file's \
                      raw text, as-is) — auto-detecting which kind it is — without checking \
                      it, and without resolving a model's own `imports:`. `@id` or a glob \
                      shows each part in turn.",
        flags: DESCRIBE_FLAGS,
        takes_path: true,
        mcp: true,
        from_words: |args| {
            let parsed = parse_line(DESCRIBE_FLAGS, args)?;
            let [path] = parsed.positionals.as_slice() else {
                return Err(ArgError::Usage);
            };
            Ok(Command::Describe(DescribeArgs {
                path: path.clone(),
                library: parsed.values("--library"),
                strict: parsed.has("--strict"),
            }))
        },
        from_json: |value| json(value).map(Command::Describe),
    },
    spec! {
        tool: "view",
        words: ["view"],
        usage: "view <target> [--own] [--library <entry>]... [--schema <id>]... [--viewpoint <id> | --viewpoints] [--type <type>]... [--focus <id>]... \
                [--depth <n>] [--label-property <name>] [--detail-property <name>]... [--properties] [--select <sparql> | --select-file <path>] [--format text|dot|mermaid|html] \
                [--no-type] [--save-to <path>] [--live] [--serve [--port <n>] [--no-open]]",
        args: ViewArgs,
        description: "Draws a model — by default unioned with its whole resolved import closure \
                      — or a schema (classes, their `extends`, and the relationship types \
                      between them). The target is a file or `@id`. --own narrows to just the \
                      target's own parts. --type keeps only elements of that type (or a \
                      stereotype/subclass of it; for a schema, a class and its descendants) \
                      and the relationships between kept elements; --focus/--depth then \
                      restricts to the reachable neighborhood.",
        flags: VIEW_FLAGS,
        takes_path: true,
        mcp: true,
        from_words: |args| view_from_words(args).map(Command::View),
        from_json: |value| json(value).map(Command::View),
    },
    spec! {
        tool: "query",
        words: ["query"],
        usage: "query <target> (--sparql <text> | --file <path> | --viewpoint <id>) [--own] [--edges] [--format yaml|csv|table] [--library <entry>]... [--schema <id>]...",
        args: QueryArgs,
        description: "Runs a SPARQL SELECT or ASK over a model — its own parts and everything it \
                      imports, with retractions applied, plus the schemas it uses — or over a \
                      schema. The target is a file or `@id`. The target's `schemas:`/`imports:` \
                      labels are the query's prefixes and `:` is its own namespace, so no IRIs \
                      are written out; `gul:`, `rdf:`, `rdfs:`, `xsd:` and `sh:` are built in. \
                      A relationship is a node with `gul:source` and `gul:target`; --edges adds \
                      direct `?source <RelationshipType> ?target` triples for property paths. \
                      Read-only, and only SELECT and ASK.",
        flags: QUERY_FLAGS,
        takes_path: true,
        mcp: true,
        from_words: |args| {
            let parsed = parse_line(QUERY_FLAGS, args)?;
            let [path] = parsed.positionals.as_slice() else {
                return Err(ArgError::Usage);
            };
            Ok(Command::Query(QueryArgs {
                path: path.clone(),
                sparql: parsed.value("--sparql"),
                file: parsed.value("--file"),
                viewpoint: parsed.value("--viewpoint"),
                library: parsed.values("--library"),
                strict: parsed.has("--strict"),
                schemas: parsed.values("--schema"),
                own: parsed.has("--own"),
                edges: parsed.has("--edges"),
                format: match parsed.value("--format") {
                    Some(name) => name.parse().map_err(ArgError::Invalid)?,
                    None => crate::QueryFormat::default(),
                },
            }))
        },
        from_json: |value| json(value).map(Command::Query),
    },
    spec! {
        tool: "test",
        words: ["test"],
        usage: "test <target> --tests <file|dir|glob>... [--tag <tag>]... [--format yaml|text|junit] [--own] [--library <entry>]... [--schema <id>]...",
        args: TestArgs,
        description: "Runs test files against a model or schema. A test file names no target: \
                      the target is given here, so the same tests run against any \
                      configuration. Each test is a SPARQL query with an expected answer, or a \
                      check of the target with an expected verdict; it can be skipped, or \
                      expected to fail (and then a pass is a failure of its own kind). Exit \
                      status is non-zero if any test fails, errors, or passes unexpectedly. \
                      See `gulliver doc test`.",
        flags: TEST_FLAGS,
        takes_path: true,
        mcp: true,
        from_words: |args| {
            let parsed = parse_line(TEST_FLAGS, args)?;
            let [path] = parsed.positionals.as_slice() else {
                return Err(ArgError::Usage);
            };
            let tests = parsed.values("--tests");
            if tests.is_empty() {
                return Err(ArgError::Invalid("give --tests <file|dir|glob>".to_string()));
            }
            Ok(Command::Test(TestArgs {
                path: path.clone(),
                tests,
                tags: parsed.values("--tag"),
                library: parsed.values("--library"),
                schemas: parsed.values("--schema"),
                own: parsed.has("--own"),
                format: match parsed.value("--format") {
                    Some(name) => name.parse().map_err(ArgError::Invalid)?,
                    None => crate::testing::TestFormat::default(),
                },
            }))
        },
        from_json: |value| json(value).map(Command::Test),
    },
    spec! {
        tool: "convert",
        words: ["convert"],
        usage: "convert schema|model <path> [--to ttl|yaml|json] [--library <entry>]...",
        args: ConvertArgs,
        description: "Compiles a schema or model to Turtle text, without ingesting or \
                      validating it — the RDF + SHACL that checking reads. `--to yaml` or \
                      `--to json` instead rewrites the same document in the other syntax. \
                      `@id` or a glob converts each part in turn.",
        flags: CONVERT_FLAGS,
        takes_path: false,
        mcp: true,
        from_words: |args| {
            let parsed = parse_line(CONVERT_FLAGS, args)?;
            let [kind, path] = parsed.positionals.as_slice() else {
                return Err(ArgError::Usage);
            };
            if !matches!(kind.as_str(), "schema" | "model") {
                return Err(ArgError::Usage);
            }
            Ok(Command::Convert(ConvertArgs {
                kind: kind.clone(),
                path: path.clone(),
                library: parsed.values("--library"),
                strict: parsed.has("--strict"),
                to: parsed.value("--to"),
            }))
        },
        from_json: |value| json(value).map(Command::Convert),
    },
    spec! {
        tool: "list",
        words: ["list"],
        usage: "list [--ids] [--library <entry>]...",
        args: ListArgs,
        description: "Lists the library path's entries (and where each came from), then every \
                      schema and model id found with the files that make it up — which is how \
                      a stale or missing file becomes visible.",
        flags: LIST_FLAGS,
        takes_path: false,
        mcp: true,
        from_words: |args| {
            let parsed = parse_line(LIST_FLAGS, args)?;
            if !parsed.positionals.is_empty() {
                return Err(ArgError::Usage);
            }
            Ok(Command::List(ListArgs {
                library: parsed.values("--library"),
                strict: parsed.has("--strict"),
                ids: parsed.has("--ids"),
            }))
        },
        from_json: |value| json(value).map(Command::List),
    },
    spec! {
        tool: "load",
        words: ["load"],
        usage: "load <entry>...",
        args: LoadArgs,
        description: "Adds files (or a directory, or a glob) to the library after the ones already \
                      loaded, checks what they declare, and reports what changed. Everything is \
                      merged triple by triple; only a slot with exactly the same name is \
                      overwritten, and the later file wins. Nothing is added if a check fails.",
        flags: &[],
        takes_path: false,
        mcp: true,
        from_words: |args| {
            let parsed = parse_line(&[], args)?;
            if parsed.positionals.is_empty() {
                return Err(ArgError::Usage);
            }
            Ok(Command::Load(LoadArgs {
                entries: parsed.positionals,
            }))
        },
        from_json: |value| json(value).map(Command::Load),
    },
    spec! {
        tool: "retractions",
        words: ["retractions"],
        usage: "retractions [--library <entry>]...",
        args: RetractionsArgs,
        description: "Lists the `retract:`, `unset:`, `unlink:` and `restore:` entries in force for \
                      every model, and the `retract:` and `unset:` entries of every schema: which \
                      file declared each, what it removed or put back, and from which files.",
        flags: RETRACTIONS_FLAGS,
        takes_path: false,
        mcp: true,
        from_words: |args| {
            let parsed = parse_line(RETRACTIONS_FLAGS, args)?;
            if !parsed.positionals.is_empty() {
                return Err(ArgError::Usage);
            }
            Ok(Command::Retractions(RetractionsArgs {
                library: parsed.values("--library"),
            }))
        },
        from_json: |value| json(value).map(Command::Retractions),
    },
    spec! {
        tool: "fetch",
        words: ["fetch"],
        usage: "fetch [<source>...] [--update]",
        args: FetchArgs,
        description: "Brings the repository sources named in gulliver.yaml (`sources:`) onto this                       machine, by running git: a read-only copy of each at the commit its version                       names, recorded in gulliver.lock. The only command that uses the network;                       every other command reads those copies and stops if one is missing.",
        flags: FETCH_FLAGS,
        takes_path: false,
        mcp: true,
        from_words: |args| {
            let parsed = parse_line(FETCH_FLAGS, args)?;
            Ok(Command::Fetch(FetchArgs {
                update: parsed.has("--update"),
                sources: parsed.positionals,
            }))
        },
        from_json: |value| json(value).map(Command::Fetch),
    },
    spec! {
        tool: "doc",
        words: ["doc"],
        usage: "doc [topic]",
        args: DocArgs,
        description: "Prints a built-in documentation topic (how to write a schema or a model, \
                      the library path, profiles, views, …); with no topic, lists them.",
        flags: &[],
        takes_path: false,
        mcp: true,
        from_words: |args| {
            let parsed = parse_line(&[], args)?;
            match parsed.positionals.as_slice() {
                [] => Ok(Command::Doc(DocArgs { topic: None })),
                [topic] => Ok(Command::Doc(DocArgs {
                    topic: Some(topic.clone()),
                })),
                _ => Err(ArgError::Usage),
            }
        },
        from_json: |value| json(value).map(Command::Doc),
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

/// `usage`, `description` and the flag table — what `help <command>` and
/// `gulliver <command> --help` print.
pub fn help_text(spec: &CommandSpec) -> String {
    let mut out = format!("{}\n{}\n", spec.usage, spec.description);
    if !spec.flags.is_empty() {
        out.push_str("\nFlags:\n");
        for flag in spec.flags {
            let names = match flag.short {
                Some(short) => format!("-{short}, {}", flag.name),
                None => flag.name.to_string(),
            };
            out.push_str(&format!("  {names:<22} {}\n", flag.description));
        }
    }
    out
}

/// One line per command — what `gulliver --help` and bare `help` list.
pub fn command_list() -> String {
    COMMANDS
        .iter()
        .map(|spec| format!("  {:<14} {}\n", spec.words.join(" "), first_sentence(spec)))
        .collect()
}

/// The description up to its first clause break — enough for a one-line list.
fn first_sentence(spec: &CommandSpec) -> &str {
    let text = spec.description;
    let end = [". ", " — ", ": "]
        .iter()
        .filter_map(|delimiter| text.find(delimiter))
        .min()
        .unwrap_or(text.len());
    text[..end].trim_end_matches('.')
}

/// What a command produced — success and failure alike, since every front
/// end presents them the same way and differs only in how it flags which.
pub struct Output(String);

impl Output {
    /// What the REPL and CLI print.
    pub fn render(&self) -> String {
        crate::model::sources::shown(&self.0)
    }

    /// What MCP returns.
    pub fn text(&self) -> String {
        crate::model::sources::shown(&self.0)
    }
}

/// `Ok` for success, `Err` for failure — each carrying what to show.
pub type Outcome = Result<Output, Output>;

fn kind_of_word(word: &str) -> Result<Kind, crate::diagnostic::DiagnosticDocument> {
    match word {
        "schema" => Ok(Kind::Schema),
        "model" => Ok(Kind::Model),
        other => Err(crate::diagnostic::DiagnosticDocument::from_iter([
            crate::diagnostic::Diagnostic::new(format!(
                "kind {other:?} should be \"schema\" or \"model\""
            )),
        ])),
    }
}

impl Command {
    /// A REPL or server has one library, the standing one, changed by `load`: a command that names its own is
    /// refused there (the command line, which keeps nothing, still takes `--library`).
    pub fn refused_in_standing(&self) -> Option<Output> {
        let named = match self {
            Command::Check(a) => &a.library,
            Command::Describe(a) => &a.library,
            Command::View(a) => &a.library,
            Command::Query(a) => &a.library,
            Command::Test(a) => &a.library,
            Command::Convert(a) => &a.library,
            Command::List(a) => &a.library,
            Command::Retractions(a) => &a.library,
            Command::Load(_) | Command::Fetch(_) | Command::Doc(_) => return None,
        };
        if named.is_empty() || !crate::model::standing::installed() {
            return None;
        }
        Some(Output(
            "this session has one library (gulliver.yaml, then whatever `load` adds): drop --library \
             and `load` the files instead\n"
                .into(),
        ))
    }

    /// Whether the command was told `--strict`.
    fn strict_requested(&self) -> bool {
        match self {
            Command::Describe(a) => a.strict,
            Command::View(a) => a.strict,
            Command::Query(a) => a.strict,
            Command::Convert(a) => a.strict,
            Command::List(a) => a.strict,
            _ => false,
        }
    }

    pub fn execute(self) -> Outcome {
        crate::diagnostic::take_warnings(); // those of an earlier command are not this one's
        let _strict = crate::target::force_strict(self.strict_requested());
        let failed = |d: crate::diagnostic::DiagnosticDocument| Output(render_yaml(&d));
        match self {
            Command::Check(args) => {
                let run = || {
                    let hint = args.kind.as_deref().map(kind_of_word).transpose()?;
                    // `--check` is the default action; it is accepted for symmetry.
                    if args.explain {
                        crate::run_explain_targets(&args.paths, &args.library, &args.schemas)
                    } else {
                        crate::run_check_targets(&args.paths, hint, &args.library, &args.schemas)
                    }
                };
                run().map(Output).map_err(failed)
            }
            Command::Describe(DescribeArgs { path, library, .. }) => {
                crate::run_describe_target(Path::new(&path), &library)
                    .map(Output)
                    .map_err(failed)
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
                detail_property,
                properties,
                select,
                select_file,
                viewpoint,
                list_viewpoints,
                format,
                save_to,
                live,
                serve,
                port,
                no_open,
                no_type,
                ..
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
                    detail_properties: detail_property,
                    all_properties: properties,
                    select,
                    select_file,
                    viewpoint,
                    list_viewpoints,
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
            .map_err(failed),
            Command::Query(QueryArgs {
                path,
                sparql,
                file,
                library,
                schemas,
                own,
                edges,
                format,
                viewpoint,
                ..
            }) => crate::run_query_command(
                Path::new(&path),
                &crate::QueryOptions {
                    library,
                    schemas,
                    own,
                    edges,
                    sparql,
                    file,
                    viewpoint,
                    format,
                },
            )
            .map(Output)
            .map_err(failed),
            Command::Test(TestArgs {
                path,
                tests,
                tags,
                library,
                schemas,
                own,
                format,
            }) => {
                match crate::testing::run_test_command(
                    Path::new(&path),
                    &crate::testing::TestOptions {
                        library,
                        schemas,
                        tests,
                        tags,
                        own,
                        format,
                    },
                ) {
                    Ok((report, true)) => Ok(Output(report)),
                    Ok((report, false)) => Err(Output(report)),
                    Err(found) => Err(failed(found)),
                }
            }
            Command::Convert(ConvertArgs {
                kind,
                path,
                library,
                to,
                ..
            }) => kind_of_word(&kind)
                .and_then(|kind| {
                    let to = match to.as_deref() {
                        Some(name) => name.parse().map_err(|message: String| {
                            crate::diagnostic::DiagnosticDocument::from_iter([
                                crate::diagnostic::Diagnostic::new(message),
                            ])
                        })?,
                        None => crate::ConvertTo::default(),
                    };
                    crate::run_convert_target_as(Path::new(&path), kind, &library, to)
                })
                .map(Output)
                .map_err(failed),
            Command::List(ListArgs { library, ids, .. }) => crate::run_library_list(&library, ids)
                .map(Output)
                .map_err(failed),
            Command::Load(LoadArgs { entries }) => {
                crate::run_load(&entries).map(Output).map_err(failed)
            }
            Command::Retractions(RetractionsArgs { library }) => {
                crate::run_retractions(&library).map(Output).map_err(failed)
            }
            Command::Fetch(FetchArgs { sources, update }) => crate::run_fetch(&sources, update)
                .map(Output)
                .map_err(failed),
            Command::Doc(DocArgs { topic }) => crate::run_doc_command(topic.as_deref())
                .map(Output)
                .map_err(failed),
        }
    }
}

fn json<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| e.to_string())
}

/// Accepts `"x"` or `["x", "y"]`.
fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }
    Ok(match OneOrMany::deserialize(d)? {
        OneOrMany::One(one) => vec![one],
        OneOrMany::Many(many) => many,
    })
}

// ---------------------------------------------------------------------
// The one line parser
// ---------------------------------------------------------------------

/// A typed line's positional arguments and flags, matched against a command's
/// `FlagSpec`s — long (`--type`, `--type=A`) or short (`-t A`) alike.
pub struct Parsed {
    pub positionals: Vec<String>,
    flags: Vec<(&'static str, Option<String>)>,
}

impl Parsed {
    pub fn has(&self, name: &str) -> bool {
        self.flags.iter().any(|(flag, _)| *flag == name)
    }

    /// Every value given for a repeatable flag, in order.
    pub fn values(&self, name: &str) -> Vec<String> {
        self.flags
            .iter()
            .filter(|(flag, _)| *flag == name)
            .filter_map(|(_, value)| value.clone())
            .collect()
    }

    /// The last value given for a flag.
    pub fn value(&self, name: &str) -> Option<String> {
        self.values(name).pop()
    }
}

/// Splits `rest` into positionals and the flags `specs` declares. A word
/// starting with `-` (other than a lone `-`) must be a declared flag.
pub fn parse_line(specs: &'static [FlagSpec], rest: &[&str]) -> Result<Parsed, ArgError> {
    let mut parsed = Parsed {
        positionals: Vec::new(),
        flags: Vec::new(),
    };
    let mut i = 0;
    while i < rest.len() {
        let word = rest[i];
        i += 1;
        if word.len() < 2 || !word.starts_with('-') {
            parsed.positionals.push(word.to_string());
            continue;
        }
        // `-op` is `-o -p`: single-dash letters, each a declared short flag; only the last may take a value.
        if !word.starts_with("--") && word.chars().count() > 2 && !word.contains('=') {
            let letters: Vec<char> = word[1..].chars().collect();
            let bundle: Option<Vec<&'static FlagSpec>> = letters
                .iter()
                .map(|c| specs.iter().find(|spec| spec.short == Some(*c)))
                .collect();
            if let Some(bundle) = bundle {
                let last = bundle.len() - 1;
                if bundle[..last]
                    .iter()
                    .all(|spec| matches!(spec.value, FlagValue::None))
                {
                    for spec in &bundle[..last] {
                        parsed.flags.push((spec.name, None));
                    }
                    let spec = bundle[last];
                    if matches!(spec.value, FlagValue::None) {
                        parsed.flags.push((spec.name, None));
                    } else {
                        let value = rest.get(i).ok_or_else(|| {
                            ArgError::Invalid(format!("{} needs a value", spec.name))
                        })?;
                        i += 1;
                        parsed.flags.push((spec.name, Some(value.to_string())));
                    }
                    continue;
                }
            }
        }
        let (token, inline) = match word.split_once('=') {
            Some((token, value)) if word.starts_with("--") => (token, Some(value.to_string())),
            _ => (word, None),
        };
        let spec = specs
            .iter()
            .find(|spec| {
                spec.name == token
                    || token
                        .strip_prefix('-')
                        .is_some_and(|s| s.chars().count() == 1 && spec.short == s.chars().next())
            })
            .ok_or_else(|| ArgError::Invalid(format!("unrecognized argument: {word}")))?;
        match spec.value {
            FlagValue::None => {
                if inline.is_some() {
                    return Err(ArgError::Invalid(format!("{} takes no value", spec.name)));
                }
                parsed.flags.push((spec.name, None));
            }
            _ => {
                let value = match inline {
                    Some(value) => value,
                    None => {
                        let value = rest.get(i).ok_or_else(|| {
                            ArgError::Invalid(format!("{} needs a value", spec.name))
                        })?;
                        i += 1;
                        value.to_string()
                    }
                };
                parsed.flags.push((spec.name, Some(value)));
            }
        }
    }
    Ok(parsed)
}

fn check_from_words(
    args: &[&str],
    flags: &'static [FlagSpec],
    kind: Option<Kind>,
) -> Result<Command, ArgError> {
    let parsed = parse_line(flags, args)?;
    if parsed.positionals.is_empty() {
        return Err(ArgError::Usage);
    }
    Ok(Command::Check(CheckArgs {
        paths: parsed.positionals.clone(),
        library: parsed.values("--library"),
        schemas: parsed.values("--schema"),
        explain: parsed.has("--explain"),
        kind: kind.map(|k| k.word().to_string()),
        check: parsed.has("--check"),
    }))
}

fn view_from_words(args: &[&str]) -> Result<ViewArgs, ArgError> {
    let parsed = parse_line(VIEW_FLAGS, args)?;
    let [path] = parsed.positionals.as_slice() else {
        return Err(ArgError::Usage);
    };
    let number = |name: &str| -> Result<Option<usize>, ArgError> {
        parsed
            .value(name)
            .map(|value| {
                value
                    .parse()
                    .map_err(|_| ArgError::Invalid(format!("{name} {value:?} is not a number")))
            })
            .transpose()
    };
    Ok(ViewArgs {
        path: path.clone(),
        library: parsed.values("--library"),
        strict: parsed.has("--strict"),
        schemas: parsed.values("--schema"),
        own: parsed.has("--own"),
        types: parsed.values("--type"),
        focus: parsed.values("--focus"),
        depth: number("--depth")?,
        label_property: parsed.value("--label-property"),
        detail_property: parsed.values("--detail-property"),
        properties: parsed.has("--properties"),
        select: parsed.value("--select"),
        select_file: parsed.value("--select-file"),
        viewpoint: parsed.value("--viewpoint"),
        list_viewpoints: parsed.has("--viewpoints"),
        format: match parsed.value("--format") {
            Some(name) => name.parse().map_err(ArgError::Invalid)?,
            None => crate::ViewFormat::default(),
        },
        no_type: parsed.has("--no-type"),
        save_to: parsed.value("--save-to"),
        live: parsed.has("--live"),
        serve: parsed.has("--serve"),
        port: parsed
            .value("--port")
            .map(|value| {
                value.parse().map_err(|_| {
                    ArgError::Invalid(format!("--port {value:?} is not a port number"))
                })
            })
            .transpose()?,
        no_open: parsed.has("--no-open"),
    })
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
    fn every_flag_has_a_name_and_a_description_and_flag_names_and_shorts_are_unique() {
        for spec in COMMANDS {
            let names: HashSet<&str> = spec.flags.iter().map(|flag| flag.name).collect();
            assert_eq!(
                names.len(),
                spec.flags.len(),
                "{:?} repeats a flag",
                spec.tool
            );
            let shorts: Vec<char> = spec.flags.iter().filter_map(|flag| flag.short).collect();
            let unique: HashSet<&char> = shorts.iter().collect();
            assert_eq!(
                unique.len(),
                shorts.len(),
                "{:?} repeats a short flag",
                spec.tool
            );
            for flag in spec.flags {
                assert!(flag.name.starts_with("--"), "{:?} isn't a flag", flag.name);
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
            &["schema", "x.schema.yaml"],
            &["model", "x.model.yaml"],
            &["describe", "x.yaml"],
            &["view", "x.yaml"],
            &["query", "x.yaml", "--sparql", "ASK {}"],
            &["test", "x.yaml", "--tests", "x.test.yaml"],
            &["convert", "schema", "x.yaml"],
            &["list"],
            &["load", "x.yaml"],
            &["retractions"],
            &["fetch"],
            &["doc"],
        ];
        assert_eq!(examples.len(), COMMANDS.len());
        for words in examples {
            let (spec, rest) = lookup(words).expect("every example names a command");
            assert!((spec.from_words)(rest).is_ok(), "{words:?} should parse");
        }
    }

    #[test]
    fn every_mcp_command_parses_from_minimal_json() {
        let examples = [
            ("check", json!({"path": "x.yaml"})),
            ("describe", json!({"path": "x.yaml"})),
            ("view", json!({"path": "x.yaml"})),
            ("query", json!({"path": "x.yaml", "sparql": "ASK {}"})),
            ("test", json!({"path": "x.yaml", "tests": "x.test.yaml"})),
            ("convert", json!({"kind": "model", "path": "x.yaml"})),
            ("list", json!({})),
            ("load", json!({"entries": ["x.yaml"]})),
            ("retractions", json!({})),
            ("fetch", json!({})),
            ("doc", json!({})),
        ];
        assert_eq!(examples.len(), COMMANDS.iter().filter(|s| s.mcp).count());
        for (tool, args) in examples {
            let spec = by_tool(tool).expect("every example names a tool");
            assert!((spec.from_json)(args).is_ok(), "{tool} should parse");
        }
    }

    #[test]
    fn check_takes_a_path_or_a_list_of_paths_in_json() {
        let one: CheckArgs = serde_json::from_value(json!({"path": "a"})).unwrap();
        assert_eq!(one.paths, vec!["a"]);
        let many: CheckArgs = serde_json::from_value(json!({"paths": ["a", "@b"]})).unwrap();
        assert_eq!(many.paths, vec!["a", "@b"]);
    }

    #[test]
    fn wrong_arity_is_a_usage_error() {
        for words in [
            &["check"][..],
            &["describe"],
            &["view"],
            &["convert", "model"],
        ] {
            let (spec, rest) = lookup(words).unwrap();
            assert!(
                matches!((spec.from_words)(rest), Err(ArgError::Usage)),
                "{words:?}"
            );
        }
    }

    #[test]
    fn lookup_picks_the_longest_matching_words() {
        let (spec, rest) = lookup(&["view", "x.yaml", "--own"]).unwrap();
        assert_eq!(spec.tool, "view");
        assert_eq!(rest, &["x.yaml", "--own"]);
        let (spec, _) = lookup(&["list", "--ids"]).unwrap();
        assert_eq!(spec.tool, "list");
        assert!(lookup(&["bogus"]).is_none());
    }

    #[test]
    fn view_args_collect_repeated_flags_long_short_and_inline() {
        let args = view_from_words(&[
            "x.yaml",
            "--type",
            "A",
            "-t",
            "B",
            "--focus=e1",
            "-d",
            "2",
            "--format",
            "dot",
            "-o",
        ])
        .unwrap();
        assert_eq!(args.path, "x.yaml");
        assert_eq!(args.types, vec!["A".to_string(), "B".to_string()]);
        assert_eq!(args.focus, vec!["e1".to_string()]);
        assert_eq!(args.depth, Some(2));
        assert_eq!(args.format, crate::ViewFormat::Dot);
        assert!(args.own);
    }

    #[test]
    fn unknown_flags_and_missing_values_are_reported() {
        let Err(ArgError::Invalid(message)) = view_from_words(&["x", "--bogus"]) else {
            panic!("expected an invalid-argument error");
        };
        assert!(message.contains("--bogus"));
        let Err(ArgError::Invalid(message)) = view_from_words(&["x", "--type"]) else {
            panic!("expected a missing-value error");
        };
        assert!(message.contains("needs a value"));
        let Err(ArgError::Invalid(message)) = view_from_words(&["x", "--depth", "many"]) else {
            panic!("expected a bad-number error");
        };
        assert!(message.contains("not a number"));
    }

    #[test]
    fn check_collects_targets_and_flags_and_schema_model_set_the_kind() {
        let Ok(Command::Check(args)) = check_from_words(
            &["a", "@b", "--library", "lib", "--schema", "s", "--explain"],
            CHECK_FLAGS,
            None,
        ) else {
            panic!("should parse");
        };
        assert_eq!(args.paths, vec!["a", "@b"]);
        assert_eq!(args.library, vec!["lib"]);
        assert_eq!(args.schemas, vec!["s"]);
        assert!(args.explain && args.kind.is_none());
        let Ok(Command::Check(args)) = check_from_words(&["a"], MODEL_FLAGS, Some(Kind::Model))
        else {
            panic!("should parse");
        };
        assert_eq!(args.kind.as_deref(), Some("model"));
    }

    #[test]
    fn bundled_short_flags_are_each_flag_and_the_last_may_take_a_value() {
        let words = ["-op", "m.yaml"];
        let parsed = parse_line(VIEW_FLAGS, &words).unwrap();
        assert!(parsed.has("--own") && parsed.has("--properties"));
        assert_eq!(parsed.positionals, ["m.yaml"]);
        let words = ["-pt", "Person", "m.yaml"];
        let parsed = parse_line(VIEW_FLAGS, &words).unwrap();
        assert!(parsed.has("--properties"));
        assert_eq!(parsed.value("--type").as_deref(), Some("Person"));
        assert!(
            parse_line(VIEW_FLAGS, &["-tp", "x"]).is_err()
                || parse_line(VIEW_FLAGS, &["-tp", "x"])
                    .unwrap()
                    .value("--type")
                    .as_deref()
                    == Some("x")
        );
        assert!(parse_line(VIEW_FLAGS, &["-oz"]).is_err());
    }

    #[test]
    fn help_text_shows_short_flags() {
        let (spec, _) = lookup(&["view"]).unwrap();
        let help = help_text(spec);
        assert!(help.contains("-t, --type"), "{help}");
        assert!(command_list().contains("list "));
    }
}
