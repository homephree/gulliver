//! The text front end over `session::Session` — Roadmap item 7
//! ("interactive mode"). Two loops live here, chosen by whether stdin is
//! an actual terminal (`std::io::IsTerminal`): a plain `BufRead::lines()`
//! loop for piped/scripted input (every test and demo script in this repo
//! goes through this path, and it must keep behaving identically), and a
//! `rustyline`-backed interactive loop — history (up-arrow) and tab
//! completion — for a human typing at a real prompt. Both parse with the
//! same `tokenize`/`dispatch`; only how a line gets read differs.
//! `rustyline` is this file's one dependency exception (see CLAUDE.md's
//! dependency table) — the MCP front end in `mcp.rs` has the other,
//! `rmcp`/`tokio`, gated behind its own Cargo feature.
//!
//! Grammar (one command per line):
//!
//! ```text
//! load model [label] <path>
//! load schema <default|label> <path>
//! add element <id> --type <type> [--prop key=value]...
//! add relationship <id> --type <type> --source <id> --target <id>
//! delete <id>
//! retract <id>
//! use <label>
//! set id <id>
//! set namespace <iri>
//! list
//! show
//! describe schema <path|label>
//! describe model <path|label>
//! describe id <id>
//! check
//! save <path>
//! help
//! quit / exit
//! ```
//!
//! Every command maps directly to one `Session` method — see that
//! module's doc comment for what each one actually does; this file is
//! purely the text-parsing seam.

use crate::render_yaml;
use crate::session::{SchemaLabel, Session};
use rustyline::completion::{Completer, FilenameCompleter};
use rustyline::error::ReadlineError;
use rustyline::highlight::Highlighter;
use rustyline::hint::Hinter;
use rustyline::history::DefaultHistory;
use rustyline::validate::Validator;
use rustyline::{Context, Editor, Helper};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::Path;
use std::rc::Rc;

/// Runs the REPL to completion (until `quit`/`exit` or end-of-input).
/// `session` is handed in (rather than constructed here) so `gulliver
/// repl <path>` can seed it with an initial `load model` before the loop
/// starts. Dispatches to whichever loop matches how stdin is connected —
/// see the module doc comment.
pub fn run(session: Session) {
    if io::stdin().is_terminal() {
        run_interactive(session);
    } else {
        run_piped(session);
    }
}

/// The original loop, unchanged: every piped/scripted invocation this
/// project's tests and demos rely on goes through this path.
fn run_piped(mut session: Session) {
    let stdin = io::stdin();
    print!("gulliver> ");
    let _ = io::stdout().flush();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let tokens = tokenize(&line);
        if tokens.is_empty() {
            print!("gulliver> ");
            let _ = io::stdout().flush();
            continue;
        }
        if matches!(tokens[0].as_str(), "quit" | "exit") {
            break;
        }
        dispatch(&mut session, &tokens);
        print!("gulliver> ");
        let _ = io::stdout().flush();
    }
}

/// The interactive loop: `rustyline` gives history (up-arrow) and tab
/// completion in exchange for owning raw-terminal-mode line editing.
/// `session` is shared with `GulliverHelper` via `Rc<RefCell<_>>` — both
/// the loop (via `dispatch`) and the completer (for id completion) need
/// it, and everything here runs on one thread, so `Rc<RefCell<_>>` is
/// enough; no need for the `Arc<Mutex<_>>` the MCP front end uses under
/// `tokio`.
fn run_interactive(session: Session) {
    let session = Rc::new(RefCell::new(session));
    let mut editor: Editor<GulliverHelper, DefaultHistory> =
        Editor::new().expect("failed to start the line editor");
    editor.set_helper(Some(GulliverHelper::new(Rc::clone(&session))));
    loop {
        match editor.readline("gulliver> ") {
            Ok(line) => {
                let tokens = tokenize(&line);
                if tokens.is_empty() {
                    continue;
                }
                let _ = editor.add_history_entry(line.as_str());
                if matches!(tokens[0].as_str(), "quit" | "exit") {
                    break;
                }
                dispatch(&mut session.borrow_mut(), &tokens);
            }
            // Ctrl-C cancels the current line and reprompts, matching a
            // shell's own convention — only Ctrl-D (Eof) or a real read
            // error ends the session.
            Err(ReadlineError::Interrupted) => continue,
            Err(ReadlineError::Eof) => break,
            Err(_) => break,
        }
    }
}

/// Which command position a word being completed is in, for id
/// completion — `describe id`/`retract` can reach a labeled import
/// (`label:id`) as well as this session's own ids, but `delete` only
/// ever reaches this session's own (see its own doc comment).
#[derive(Clone, Copy)]
enum IdCompletionKind {
    OwnOnly,
    OwnAndImports,
}

/// Whether `words_before` is a position where the word being typed is an
/// id, and if so, what it can resolve against.
fn id_completion_kind(words_before: &[&str]) -> Option<IdCompletionKind> {
    match words_before {
        ["describe", "id"] | ["retract"] => Some(IdCompletionKind::OwnAndImports),
        ["delete"] => Some(IdCompletionKind::OwnOnly),
        _ => None,
    }
}

/// Id candidates for `partial` against the live `session` — a bare
/// partial completes against `own_ids` (plus, for `OwnAndImports`, each
/// loaded label as `"label:"`, inviting a drill-in); a `label:rest`
/// partial completes against that label's own imported ids instead. Kept
/// as a free function (rather than a `GulliverHelper` method) so it's
/// testable directly against a `Session`, without a `rustyline::Context`.
fn id_candidates(session: &Session, kind: IdCompletionKind, partial: &str) -> Vec<String> {
    if let (IdCompletionKind::OwnAndImports, Some((label, rest))) = (kind, partial.split_once(':'))
    {
        let mut candidates: Vec<String> = session
            .imported_ids(label)
            .into_iter()
            .filter(|id| id.starts_with(rest))
            .map(|id| format!("{label}:{id}"))
            .collect();
        candidates.sort();
        candidates.dedup();
        return candidates;
    }

    let mut candidates: Vec<String> = session
        .own_ids()
        .into_iter()
        .filter(|id| id.starts_with(partial))
        .map(str::to_string)
        .collect();
    if matches!(kind, IdCompletionKind::OwnAndImports) {
        candidates.extend(
            session
                .import_labels()
                .into_iter()
                .map(|label| format!("{label}:"))
                .filter(|labeled| labeled.starts_with(partial)),
        );
    }
    candidates.sort();
    candidates.dedup();
    candidates
}

/// Label candidates `describe schema`/`describe model` can additionally
/// offer alongside a path — a loaded schema/model is reachable by the
/// label it was given at load time too (see `Session::describe_schema`/
/// `describe_model`). A free function for the same testability reason as
/// `id_candidates`.
fn label_candidates(session: &Session, words_before: &[&str], partial: &str) -> Vec<String> {
    let labels: Vec<&str> = match words_before {
        ["describe", "schema"] => session.schema_labels(),
        ["describe", "model"] => session.import_labels(),
        _ => Vec::new(),
    };
    labels
        .into_iter()
        .filter(|label| label.starts_with(partial))
        .map(str::to_string)
        .collect()
}

/// Tab completion for the interactive loop. Command/subcommand names come
/// from `HELP_ENTRIES` — the same table `help` prints from, so the two
/// can never drift apart. Path-shaped arguments delegate to
/// `FilenameCompleter`. Id-shaped arguments (`describe id`/`delete`/
/// `retract`) complete against the live `session`'s own state via
/// `id_candidates`.
struct GulliverHelper {
    filename_completer: FilenameCompleter,
    session: Rc<RefCell<Session>>,
}

impl GulliverHelper {
    fn new(session: Rc<RefCell<Session>>) -> Self {
        GulliverHelper {
            filename_completer: FilenameCompleter::new(),
            session,
        }
    }
}

impl Completer for GulliverHelper {
    type Candidate = String;

    fn complete(
        &self,
        line: &str,
        pos: usize,
        ctx: &Context<'_>,
    ) -> rustyline::Result<(usize, Vec<String>)> {
        let start = current_word_start(line, pos);
        let words_before: Vec<&str> = line[..start].split_whitespace().collect();

        if let Some(kind) = id_completion_kind(&words_before) {
            let partial = &line[start..pos];
            return Ok((start, id_candidates(&self.session.borrow(), kind, partial)));
        }

        if wants_path_completion(&words_before) {
            let (fname_start, pairs) = self.filename_completer.complete(line, pos, ctx)?;
            let mut candidates: Vec<String> =
                pairs.into_iter().map(|pair| pair.replacement).collect();

            // Labels never contain '/', so only worth trying alongside a
            // path when the partial doesn't already look like one — a
            // loaded schema/model can be described by the label it was
            // given at load time as well as by its file path (see
            // `Session::describe_schema`/`describe_model`). Uses the
            // *same* start FilenameCompleter chose, which matches
            // `current_word_start` exactly whenever partial has no '/'
            // (the only case labels are offered in anyway).
            let partial = &line[start..pos];
            if !partial.contains('/') {
                candidates.extend(label_candidates(
                    &self.session.borrow(),
                    &words_before,
                    partial,
                ));
            }
            candidates.sort();
            candidates.dedup();
            return Ok((fname_start, candidates));
        }

        let partial = &line[start..pos];
        Ok((
            start,
            command_word_candidates(completion_target(&words_before), partial),
        ))
    }
}

impl Hinter for GulliverHelper {
    type Hint = String;
}

impl Highlighter for GulliverHelper {}

impl Validator for GulliverHelper {}

impl Helper for GulliverHelper {}

/// The start (byte offset) of the word under the cursor — scans backward
/// from `pos` for whitespace, the same notion of "current word" a shell
/// uses for completion.
fn current_word_start(line: &str, pos: usize) -> usize {
    line[..pos]
        .rfind(char::is_whitespace)
        .map(|i| i + 1)
        .unwrap_or(0)
}

/// The word family to complete against for a given `words_before` state.
/// Normally that's `words_before` itself, but `help <command...>` is
/// asking *about* a command rather than being one — `help load <TAB>`
/// should offer the same next word plain `load <TAB>` would
/// (`model`/`schema`), not treat `help` as part of the command being
/// completed. A leading `help` is stripped before matching against
/// `HELP_ENTRIES`, mirroring `lookup_help`'s own `rest` handling.
fn completion_target<'a>(words_before: &'a [&'a str]) -> &'a [&'a str] {
    match words_before.split_first() {
        Some((&"help", rest)) => rest,
        _ => words_before,
    }
}

/// Command/subcommand-name candidates for the word at position
/// `words_before.len()`, sourced from `HELP_ENTRIES`'s own prefixes.
fn command_word_candidates(words_before: &[&str], partial: &str) -> Vec<String> {
    let mut candidates: Vec<String> = HELP_ENTRIES
        .iter()
        .filter(|entry| {
            entry.prefix.len() > words_before.len() && entry.prefix.starts_with(words_before)
        })
        .map(|entry| entry.prefix[words_before.len()])
        .filter(|word| word.starts_with(partial))
        .map(str::to_string)
        .collect();
    candidates.sort();
    candidates.dedup();
    candidates
}

/// Whether the word under the cursor is a path-shaped argument. A
/// deliberately coarse per-command check, not full grammar tracking — a
/// false positive (e.g. mid-way through `load schema <label>`) just
/// offers filesystem completions that match nothing, which is harmless.
fn wants_path_completion(words_before: &[&str]) -> bool {
    matches!(
        words_before,
        ["load", "model", ..]
            | ["load", "schema", ..]
            | ["describe", "schema"]
            | ["describe", "model"]
            | ["save"]
    )
}

fn dispatch(session: &mut Session, tokens: &[String]) {
    let words: Vec<&str> = tokens.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["load", "model", rest @ ..] => match rest {
            [label, path] => report_load(path, session.load_model(Path::new(path), Some(label))),
            [path] => report_load(path, session.load_model(Path::new(path), None)),
            _ => println!("usage: load model [label] <path>"),
        },
        ["load", "schema", rest @ ..] => match rest {
            [label, path] => {
                let schema_label = if *label == "default" {
                    SchemaLabel::Default
                } else {
                    SchemaLabel::Named((*label).to_string())
                };
                report_load(path, session.load_schema(Path::new(path), schema_label));
            }
            _ => println!("usage: load schema <default|label> <path>"),
        },
        ["add", "element", id, rest @ ..] => match parse_type_and_props(rest) {
            Ok((type_name, properties)) => {
                report_unit(session.add_element(id, &type_name, properties))
            }
            Err(message) => println!("{message}"),
        },
        ["add", "relationship", id, rest @ ..] => match parse_relationship(rest) {
            Ok((type_name, source, target)) => {
                report_unit(session.add_relationship(id, &type_name, &source, &target))
            }
            Err(message) => println!("{message}"),
        },
        ["delete", id] => report_unit(session.delete(id)),
        ["retract", id] => report_unit(session.retract(id)),
        ["use", label] => report_unit(session.use_default(label)),
        ["set", "id", id] => {
            session.set_id(id);
        }
        ["set", "namespace", namespace] => {
            session.set_namespace(namespace);
        }
        ["list"] => print!("{}", render_yaml(&session.list())),
        ["show"] => match session.show() {
            Ok(yaml) => print!("{yaml}"),
            Err(diagnostics) => print!("{}", render_yaml(&diagnostics)),
        },
        ["describe", "schema", arg] => match session.describe_schema(arg) {
            Ok(yaml) => print!("{yaml}"),
            Err(diagnostic) => println!("{}", diagnostic.message),
        },
        ["describe", "model", arg] => match session.describe_model(arg) {
            Ok(yaml) => print!("{yaml}"),
            Err(diagnostic) => println!("{}", diagnostic.message),
        },
        ["describe", "id", id] => match session.describe_id(id) {
            Ok(yaml) => print!("{yaml}"),
            Err(diagnostic) => println!("{}", diagnostic.message),
        },
        ["check"] => match session.check() {
            Ok(summary) => print!("{}", render_yaml(&summary)),
            Err(diagnostics) => print!("{}", render_yaml(&diagnostics)),
        },
        ["save", path] => match session.save(Path::new(path)) {
            Ok(()) => println!("saved {path}"),
            Err(diagnostics) => print!("{}", render_yaml(&diagnostics)),
        },
        ["help", rest @ ..] => print_help(rest),
        _ => println!("unrecognized command — try `help`"),
    }
}

fn report_unit(result: Result<(), crate::diagnostic::Diagnostic>) {
    if let Err(diagnostic) = result {
        println!("{}", diagnostic.message);
    }
}

/// Like `report_unit`, but `load model`/`load schema` print a
/// confirmation on success too — unlike `add`/`delete`/`retract`, a
/// silent `load` is genuinely ambiguous (did it already run? is this
/// path already loaded?), which is exactly what led to a duplicate
/// `imports:` entry in practice: `gulliver repl <path>`'s own initial
/// load followed by someone typing `load model <path>` again "just in
/// case" (see `Session::load_model`'s doc comment on why that's now a
/// harmless no-op rather than a literal duplicate either way).
fn report_load(path: &str, result: Result<(), crate::diagnostic::Diagnostic>) {
    match result {
        Ok(()) => println!("loaded {path}"),
        Err(diagnostic) => println!("{}", diagnostic.message),
    }
}

/// Parses `--type <type> [--prop key=value]...` for `add element`.
fn parse_type_and_props(rest: &[&str]) -> Result<(String, BTreeMap<String, Vec<String>>), String> {
    let mut type_name = None;
    let mut properties: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut i = 0;
    while i < rest.len() {
        match rest[i] {
            "--type" => {
                type_name = Some(next_arg(rest, &mut i, "--type")?);
            }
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

/// Reads the value following a `--flag` token, advancing `i` past both.
fn next_arg(rest: &[&str], i: &mut usize, flag: &str) -> Result<String, String> {
    let value = rest
        .get(*i + 1)
        .ok_or_else(|| format!("{flag} needs a value"))?;
    *i += 2;
    Ok(value.to_string())
}

/// Splits one REPL line into whitespace-separated tokens, honoring
/// double-quoted sections — the REPL's one concession beyond plain
/// whitespace splitting, since a property value (`"Integrated
/// longitudinal care record"`, straight from `hospital-baseline.yaml`'s
/// own worked example) routinely contains spaces. Command names, ids, and
/// paths never need quoting, so this is the only tokenization rule the
/// REPL has — no shell-lexer dependency pulled in for it.
fn tokenize(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for c in line.chars() {
        match c {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

struct HelpEntry {
    prefix: &'static [&'static str],
    usage: &'static str,
    description: &'static str,
}

/// One entry per REPL command — the single source of truth for both
/// `help`'s output and (once tab completion is added) its candidate
/// list, so the two can never drift apart. Descriptions are adapted from
/// each operation's own doc comment in `session.rs`, not invented fresh.
const HELP_ENTRIES: &[HelpEntry] = &[
    HelpEntry {
        prefix: &["load", "model"],
        usage: "load model [label] <path>",
        description: "Adds a model file to imports: — its data composes into this change \
                       set's view at `check` time. An optional label makes it reachable as \
                       `label:id` from source:/target:/retract: without sharing its namespace.",
    },
    HelpEntry {
        prefix: &["load", "schema"],
        usage: "load schema <default|label> <path>",
        description: "Adds a schema file to schemas: — exactly one loaded schema must be \
                       `default` (bare type: references resolve against it); every other one \
                       needs its own label, chosen by you, not borrowed from the schema's own \
                       header.",
    },
    HelpEntry {
        prefix: &["add", "element"],
        usage: "add element <id> --type <type> [--prop key=value]...",
        description: "Adds an element. type is bare (resolves under whichever schema is \
                       currently `default`) or `label:Name`. Repeat --prop for a \
                       multi-valued property; quote a value with spaces (--prop \
                       name=\"Some Value\").",
    },
    HelpEntry {
        prefix: &["add", "relationship"],
        usage: "add relationship <id> --type <type> --source <id> --target <id>",
        description: "Adds a relationship connecting two elements. source/target are bare \
                       (this change set's own namespace) or `label:id` (a labeled import).",
    },
    HelpEntry {
        prefix: &["delete"],
        usage: "delete <id>",
        description: "Removes an element or relationship *added this session*. For \
                       something that came from an imported model, use `retract` instead.",
    },
    HelpEntry {
        prefix: &["retract"],
        usage: "retract <id>",
        description: "Marks an id (bare, or `label:id` for a labeled import) to be excluded \
                       from the checked view. Whether it actually matches anything is decided \
                       at `check` time, not here.",
    },
    HelpEntry {
        prefix: &["use"],
        usage: "use <label>",
        description: "Changes which loaded schema is `default`. Elements already added keep \
                       resolving against whichever schema was default when they were added — \
                       switching the default never reinterprets them.",
    },
    HelpEntry {
        prefix: &["set", "id"],
        usage: "set id <id>",
        description: "Sets this change set's own id.",
    },
    HelpEntry {
        prefix: &["set", "namespace"],
        usage: "set namespace <iri>",
        description: "Sets this change set's own namespace — the base IRI bare element/\
                       relationship ids are appended to.",
    },
    HelpEntry {
        prefix: &["list"],
        usage: "list",
        description: "Shows this session's current state: schemas, imports, element/\
                       relationship counts, retractions. Only ever reflects what *this \
                       session* has itself added or loaded — never an imported model's own \
                       content (see `show`/`describe` for what those mean).",
    },
    HelpEntry {
        prefix: &["show"],
        usage: "show",
        description: "Renders the full change set built so far as YAML — every element and \
                       relationship, not just counts. Exactly what `save` would write, \
                       without touching disk.",
    },
    HelpEntry {
        prefix: &["describe", "schema"],
        usage: "describe schema <path|label>",
        description: "Shows a schema's own declared content — classes, properties, \
                       relationship types, enums. Takes a file path (loaded or not), or the \
                       label a schema was already loaded under this session with `load \
                       schema` — tried first, so a loaded label always wins over a \
                       same-named path.",
    },
    HelpEntry {
        prefix: &["describe", "model"],
        usage: "describe model <path|label>",
        description: "Shows a model's own declared elements/relationships, without resolving \
                       *its* imports — the shallow view of that one file, not the fully \
                       composed one. Takes a file path (loaded or not), or the label a model \
                       was already loaded under this session with `load model`.",
    },
    HelpEntry {
        prefix: &["describe", "id"],
        usage: "describe id <id>",
        description: "Shows one element or relationship's own declaration as YAML. A bare id \
                       looks it up among what this session has itself added; `label:id` \
                       looks it up in that labeled import's own file instead — one file's \
                       own declared content, not walking that file's further imports.",
    },
    HelpEntry {
        prefix: &["check"],
        usage: "check",
        description: "Checks the change set as it stands right now against its schemas, via \
                       the same pipeline `gulliver model` uses.",
    },
    HelpEntry {
        prefix: &["save"],
        usage: "save <path>",
        description: "Writes the change set to `path` as YAML — always an explicit path, \
                       never back over whatever was loaded: a change set is a new artifact, \
                       not a mutation of its baseline.",
    },
    HelpEntry {
        prefix: &["help"],
        usage: "help [command...]",
        description: "Lists every command, or (given one, e.g. `help describe model`) shows \
                       that command's own usage and description.",
    },
    HelpEntry {
        prefix: &["quit"],
        usage: "quit / exit",
        description: "Ends the session. Nothing is saved automatically — run `save <path>` \
                       first if you want to keep what you built.",
    },
];

enum HelpLookup {
    /// `help` with no arguments — every command's usage line.
    All,
    /// `rest` matched one entry exactly — its usage and description.
    Entry(&'static HelpEntry),
    /// `rest` is a prefix of one or more entries but not an exact match
    /// itself (`help describe` matching both `describe schema`/`describe
    /// model`) — just their usage lines.
    Menu(Vec<&'static HelpEntry>),
    /// Nothing matched at all.
    NotFound,
}

/// Pure lookup, kept separate from `print_help` so it's directly
/// testable without capturing stdout.
fn lookup_help(rest: &[&str]) -> HelpLookup {
    if rest.is_empty() {
        return HelpLookup::All;
    }
    if let Some(entry) = HELP_ENTRIES.iter().find(|entry| entry.prefix == rest) {
        return HelpLookup::Entry(entry);
    }
    let matches: Vec<&'static HelpEntry> = HELP_ENTRIES
        .iter()
        .filter(|entry| entry.prefix.starts_with(rest))
        .collect();
    if matches.is_empty() {
        HelpLookup::NotFound
    } else {
        HelpLookup::Menu(matches)
    }
}

fn print_help(rest: &[&str]) {
    match lookup_help(rest) {
        HelpLookup::All => {
            for entry in HELP_ENTRIES {
                println!("{}", entry.usage);
            }
        }
        HelpLookup::Entry(entry) => {
            println!("{}", entry.usage);
            println!("{}", entry.description);
        }
        HelpLookup::Menu(entries) => {
            for entry in entries {
                println!("{}", entry.usage);
            }
        }
        HelpLookup::NotFound => println!("no help for that — try `help`"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    #[test]
    fn tokenize_splits_on_whitespace() {
        assert_eq!(
            tokenize("add element cap1 --type Capability"),
            vec!["add", "element", "cap1", "--type", "Capability"]
        );
    }

    #[test]
    fn tokenize_keeps_a_quoted_section_as_one_token() {
        assert_eq!(
            tokenize(r#"--prop name="Integrated longitudinal care record""#),
            vec!["--prop", "name=Integrated longitudinal care record"]
        );
    }

    #[test]
    fn tokenize_ignores_extra_whitespace() {
        assert_eq!(tokenize("   list   "), vec!["list"]);
        assert!(tokenize("   ").is_empty());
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

    #[test]
    fn help_with_no_arguments_lists_everything() {
        assert!(matches!(lookup_help(&[]), HelpLookup::All));
    }

    #[test]
    fn help_with_an_exact_compound_command_shows_one_entry() {
        match lookup_help(&["describe", "model"]) {
            HelpLookup::Entry(entry) => assert_eq!(entry.usage, "describe model <path|label>"),
            _ => panic!("expected an exact entry match for `describe model`"),
        }
    }

    #[test]
    fn help_with_a_family_prefix_shows_a_menu() {
        match lookup_help(&["describe"]) {
            HelpLookup::Menu(entries) => assert_eq!(entries.len(), 3),
            _ => panic!("expected a menu of describe schema/describe model/describe id"),
        }
    }

    #[test]
    fn help_with_an_unrecognized_command_reports_not_found() {
        assert!(matches!(lookup_help(&["nonsense"]), HelpLookup::NotFound));
    }

    #[test]
    fn current_word_start_finds_the_word_under_the_cursor() {
        assert_eq!(current_word_start("describe mo", 11), 9);
        assert_eq!(current_word_start("lo", 2), 0);
        assert_eq!(current_word_start("load model ", 11), 11);
    }

    #[test]
    fn command_word_candidates_completes_the_first_word() {
        let candidates = command_word_candidates(&[], "de");
        assert_eq!(candidates, vec!["delete", "describe"]);
    }

    #[test]
    fn command_word_candidates_completes_a_compound_second_word() {
        let candidates = command_word_candidates(&["load"], "");
        assert_eq!(candidates, vec!["model", "schema"]);
    }

    #[test]
    fn command_word_candidates_is_empty_past_a_commands_own_words() {
        assert!(command_word_candidates(&["quit"], "").is_empty());
    }

    #[test]
    fn completion_target_passes_through_when_not_completing_help() {
        assert_eq!(completion_target(&["load"]), &["load"]);
        assert_eq!(completion_target(&[]), Vec::<&str>::new());
    }

    #[test]
    fn completion_target_strips_a_leading_help() {
        assert_eq!(completion_target(&["help"]), Vec::<&str>::new());
        assert_eq!(completion_target(&["help", "load"]), &["load"]);
    }

    #[test]
    fn help_tab_completes_top_level_commands_after_bare_help() {
        let candidates = command_word_candidates(completion_target(&["help"]), "");
        assert_eq!(
            candidates,
            vec![
                "add", "check", "delete", "describe", "help", "list", "load", "quit", "retract",
                "save", "set", "show", "use",
            ]
        );
    }

    #[test]
    fn help_tab_completes_a_compound_commands_second_word() {
        let candidates = command_word_candidates(completion_target(&["help", "load"]), "");
        assert_eq!(candidates, vec!["model", "schema"]);
    }

    #[test]
    fn help_tab_completes_nothing_past_a_full_match() {
        let candidates =
            command_word_candidates(completion_target(&["help", "describe", "schema"]), "");
        assert!(candidates.is_empty());
    }

    #[test]
    fn wants_path_completion_matches_the_expected_commands() {
        assert!(wants_path_completion(&["load", "model"]));
        assert!(wants_path_completion(&["load", "schema", "default"]));
        assert!(wants_path_completion(&["describe", "schema"]));
        assert!(wants_path_completion(&["describe", "model"]));
        assert!(wants_path_completion(&["save"]));
        assert!(!wants_path_completion(&["describe"]));
        assert!(!wants_path_completion(&["delete"]));
    }

    #[test]
    fn id_completion_kind_matches_the_expected_positions() {
        assert!(matches!(
            id_completion_kind(&["describe", "id"]),
            Some(IdCompletionKind::OwnAndImports)
        ));
        assert!(matches!(
            id_completion_kind(&["retract"]),
            Some(IdCompletionKind::OwnAndImports)
        ));
        assert!(matches!(
            id_completion_kind(&["delete"]),
            Some(IdCompletionKind::OwnOnly)
        ));
        assert!(id_completion_kind(&["describe", "schema"]).is_none());
        assert!(id_completion_kind(&["add", "element"]).is_none());
    }

    #[test]
    fn id_candidates_completes_own_ids() {
        let mut session = Session::new();
        session
            .add_element("actor1", "BusinessActor", BTreeMap::new())
            .unwrap();
        session
            .add_element("actor2", "BusinessActor", BTreeMap::new())
            .unwrap();
        session
            .add_relationship("rel1", "serving", "actor1", "actor2")
            .unwrap();

        let candidates = id_candidates(&session, IdCompletionKind::OwnOnly, "act");
        assert_eq!(candidates, vec!["actor1", "actor2"]);
    }

    #[test]
    fn id_candidates_offers_import_labels_for_a_bare_partial() {
        let mut session = Session::new();
        session
            .load_model(&fixture("hospital-baseline.yaml"), Some("baseline"))
            .unwrap();

        let candidates = id_candidates(&session, IdCompletionKind::OwnAndImports, "");
        assert!(candidates.contains(&"baseline:".to_string()));
    }

    #[test]
    fn id_candidates_completes_inside_a_labeled_import_after_the_colon() {
        let mut session = Session::new();
        session
            .load_model(&fixture("hospital-baseline.yaml"), Some("baseline"))
            .unwrap();

        let candidates = id_candidates(&session, IdCompletionKind::OwnAndImports, "baseline:amb");
        assert_eq!(candidates, vec!["baseline:ambulance-clinician"]);
    }

    #[test]
    fn id_candidates_own_only_never_offers_import_labels() {
        let mut session = Session::new();
        session
            .load_model(&fixture("hospital-baseline.yaml"), Some("baseline"))
            .unwrap();

        let candidates = id_candidates(&session, IdCompletionKind::OwnOnly, "");
        assert!(candidates.is_empty());
    }

    #[test]
    fn label_candidates_completes_a_loaded_schema_label() {
        let mut session = Session::new();
        session
            .load_schema(
                &fixture("fhir-lite.schema.yaml"),
                SchemaLabel::Named("fhir".to_string()),
            )
            .unwrap();

        let candidates = label_candidates(&session, &["describe", "schema"], "fh");
        assert_eq!(candidates, vec!["fhir"]);
    }

    #[test]
    fn label_candidates_completes_a_loaded_import_label() {
        let mut session = Session::new();
        session
            .load_model(&fixture("hospital-baseline.yaml"), Some("baseline"))
            .unwrap();

        let candidates = label_candidates(&session, &["describe", "model"], "");
        assert_eq!(candidates, vec!["baseline"]);
    }

    #[test]
    fn label_candidates_is_empty_outside_describe_schema_or_model() {
        let mut session = Session::new();
        session
            .load_schema(
                &fixture("fhir-lite.schema.yaml"),
                SchemaLabel::Named("fhir".to_string()),
            )
            .unwrap();

        assert!(label_candidates(&session, &["load", "schema"], "").is_empty());
    }

    #[test]
    fn wants_path_completion_never_fires_under_a_help_prefix() {
        // `help describe schema <TAB>` has nothing left to complete —
        // help never takes a path argument, so this must not offer
        // filesystem completions the way `describe schema <TAB>` does.
        assert!(!wants_path_completion(&["help", "describe", "schema"]));
        assert!(!wants_path_completion(&["help", "load", "model"]));
        assert!(!wants_path_completion(&["help", "save"]));
    }
}
