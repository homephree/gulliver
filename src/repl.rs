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
//! reload
//! help
//! quit / exit
//! ```
//!
//! Every line but `help`/`quit` is looked up in `command::COMMANDS`,
//! parsed into a `command::Command` and executed — the same commands, prose
//! and dispatcher the MCP server uses. This file is purely line reading,
//! tokenizing, help and tab completion.

use crate::command::{self, ArgError};
use crate::session::Session;
use rustyline::completion::{Completer, FilenameCompleter};
use rustyline::error::ReadlineError;
use rustyline::highlight::Highlighter;
use rustyline::hint::Hinter;
use rustyline::history::DefaultHistory;
use rustyline::validate::Validator;
use rustyline::{Context, Editor, Helper};
use std::cell::RefCell;
use std::io::{self, BufRead, IsTerminal, Write};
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

/// Label candidates `describe`/`describe schema`/`describe model` can
/// additionally offer alongside a path — a loaded schema/model is
/// reachable by the label it was given at load time too (see
/// `Session::describe`/`describe_schema`/`describe_model`). Bare
/// `describe` offers both kinds of label, since it accepts either. A
/// free function for the same testability reason as `id_candidates`.
fn label_candidates(session: &Session, words_before: &[&str], partial: &str) -> Vec<String> {
    let labels: Vec<&str> = match words_before {
        ["describe"] => session
            .schema_labels()
            .into_iter()
            .chain(session.import_labels())
            .collect(),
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

/// Type-name candidates for the word after a `--type` flag (`add
/// element`/`add relationship`/`view`) — every type declared by a loaded
/// schema, qualified as `label:Name` (so it's visible which schema each
/// came from), plus the bare `Name` form wherever that's the `default`
/// schema. A free function for the same testability reason as
/// `id_candidates`.
fn type_candidates(session: &Session, partial: &str) -> Vec<String> {
    session
        .type_candidates()
        .into_iter()
        .filter(|candidate| candidate.starts_with(partial))
        .collect()
}

/// Tab completion for the interactive loop. Command/subcommand names come
/// from `help_entries()` — the same table `help` prints from, so the two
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

        if words_before.last() == Some(&"--type") {
            let partial = &line[start..pos];
            return Ok((start, type_candidates(&self.session.borrow(), partial)));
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
/// `help_entries()`, mirroring `lookup_help`'s own `rest` handling.
fn completion_target<'a>(words_before: &'a [&'a str]) -> &'a [&'a str] {
    match words_before.split_first() {
        Some((&"help", rest)) => rest,
        _ => words_before,
    }
}

/// Command/subcommand-name candidates for the word at position
/// `words_before.len()`, sourced from `help_entries()`'s own prefixes.
fn command_word_candidates(words_before: &[&str], partial: &str) -> Vec<String> {
    let mut candidates: Vec<String> = help_entries()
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
            | ["describe"]
            | ["describe", "schema"]
            | ["describe", "model"]
            | ["save"]
    )
}

fn dispatch(session: &mut Session, tokens: &[String]) {
    let words: Vec<&str> = tokens.iter().map(String::as_str).collect();
    if let ["help", rest @ ..] = words.as_slice() {
        print_help(rest);
        return;
    }
    let Some((spec, args)) = command::lookup(&words) else {
        println!("unrecognized command — try `help`");
        return;
    };
    match (spec.from_words)(args) {
        Ok(command) => match command.execute(session) {
            Ok(output) | Err(output) => print!("{}", output.render()),
        },
        Err(ArgError::Usage) => println!("usage: {}", spec.usage),
        Err(ArgError::Invalid(message)) => println!("{message}"),
    }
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

#[derive(Clone, Copy)]
struct HelpEntry {
    prefix: &'static [&'static str],
    usage: &'static str,
    description: &'static str,
}

/// The REPL's own commands — everything else is a session command from
/// `command::COMMANDS`.
const REPL_ONLY: &[HelpEntry] = &[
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

/// Every command the REPL accepts, in `help`'s order — the one source for
/// `help` and tab completion alike.
fn help_entries() -> impl Iterator<Item = HelpEntry> {
    command::COMMANDS
        .iter()
        .map(|spec| HelpEntry {
            prefix: spec.words,
            usage: spec.usage,
            description: spec.description,
        })
        .chain(REPL_ONLY.iter().copied())
}

enum HelpLookup {
    /// `help` with no arguments — every command's usage line.
    All,
    /// `rest` matched one entry exactly — its usage and description.
    Entry(HelpEntry),
    /// `rest` is a prefix of one or more entries but not an exact match
    /// itself (`help describe` matching `describe schema`/`model`/`id`) —
    /// just their usage lines.
    Menu(Vec<HelpEntry>),
    /// Nothing matched at all.
    NotFound,
}

/// Pure lookup, kept separate from `print_help` so it's directly
/// testable without capturing stdout.
fn lookup_help(rest: &[&str]) -> HelpLookup {
    if rest.is_empty() {
        return HelpLookup::All;
    }
    if let Some(entry) = help_entries().find(|entry| entry.prefix == rest) {
        return HelpLookup::Entry(entry);
    }
    let matches: Vec<HelpEntry> = help_entries()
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
            for entry in help_entries() {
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
    use crate::session::SchemaLabel;
    use std::collections::BTreeMap;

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
        match lookup_help(&["set"]) {
            HelpLookup::Menu(entries) => assert_eq!(entries.len(), 2),
            _ => panic!("expected a menu of set id/set namespace"),
        }
    }

    #[test]
    fn help_with_bare_describe_shows_the_unified_command() {
        // `describe` is now also a command in its own right (tries a
        // label, then a session id, then a path), not just a family
        // prefix over `describe schema`/`model`/`id` — those still exist
        // for when you want to be unambiguous.
        match lookup_help(&["describe"]) {
            HelpLookup::Entry(entry) => assert_eq!(entry.usage, "describe <id|label|path>"),
            _ => panic!("expected bare `describe` to be its own entry"),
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
                "add", "check", "delete", "describe", "help", "list", "load", "quit", "reload",
                "retract", "save", "set", "show", "use", "view",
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
        assert!(wants_path_completion(&["describe"]));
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
    fn type_candidates_lists_loaded_schema_types_qualified_by_label() {
        let mut session = Session::new();
        session
            .load_schema(&fixture("archimate-lite.schema.yaml"), SchemaLabel::Default)
            .unwrap();

        // A bare partial only matches the bare (default-schema) form;
        // the qualified `default:...` form needs its own prefix typed —
        // ordinary prefix completion, not a special case.
        assert_eq!(
            type_candidates(&session, "App"),
            vec!["ApplicationComponent"]
        );
        assert_eq!(
            type_candidates(&session, "default:App"),
            vec!["default:ApplicationComponent"]
        );
    }

    #[test]
    fn type_candidates_is_empty_with_no_schema_loaded() {
        let session = Session::new();
        assert!(type_candidates(&session, "").is_empty());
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
