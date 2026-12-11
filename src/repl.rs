//! The text front end over `command::COMMANDS` — Roadmap item 7
//! ("interactive mode"), simplified to match how this is actually used:
//! there is no session, no in-progress change set, nothing here mutates a
//! file. Two loops live here, chosen by whether stdin is an actual
//! terminal (`std::io::IsTerminal`): a plain `BufRead::lines()` loop for
//! piped/scripted input (every test and demo script in this repo goes
//! through this path, and it must keep behaving identically), and a
//! `rustyline`-backed interactive loop — history (up-arrow) and tab
//! completion — for a human typing at a real prompt. Both parse with the
//! same `tokenize`/`dispatch`; only how a line gets read differs.
//! `rustyline` is this file's one dependency exception (see CLAUDE.md's
//! dependency table) — the MCP front end in `mcp.rs` has the other,
//! `rmcp`/`tokio`, gated behind its own Cargo feature.
//!
//! Grammar: one command per line — whatever `command::COMMANDS` defines (the
//! CLI accepts exactly the same words and flags), plus `help` and `quit`/`exit`.
//! `help` lists them.
//!
//! Every line but `help`/`quit` is looked up in `command::COMMANDS`,
//! parsed into a `command::Command` and executed — the same commands, prose
//! and dispatcher the MCP server uses. This file is purely line reading,
//! tokenizing, help and tab completion.

use crate::command::{self, ArgError, FlagValue};
use rustyline::completion::{Completer, FilenameCompleter};
use rustyline::error::ReadlineError;
use rustyline::highlight::Highlighter;
use rustyline::hint::Hinter;
use rustyline::history::DefaultHistory;
use rustyline::validate::Validator;
use rustyline::{Context, Editor, Helper};
use std::io::{self, BufRead, IsTerminal, Write};

/// Runs the REPL to completion (until `quit`/`exit` or end-of-input).
/// Dispatches to whichever loop matches how stdin is connected — see the
/// module doc comment.
pub fn run() {
    // Commands that name no `--library` share one workspace, which follows the files on disk.
    if let Ok(standing) = crate::model::standing::Standing::open(&[]) {
        crate::model::standing::install(standing);
    }
    if io::stdin().is_terminal() {
        run_interactive();
    } else {
        run_piped();
    }
}

/// The original loop, unchanged: every piped/scripted invocation this
/// project's tests and demos rely on goes through this path.
fn run_piped() {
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
        dispatch(&tokens);
        print!("gulliver> ");
        let _ = io::stdout().flush();
    }
}

/// The interactive loop: `rustyline` gives history (up-arrow) and tab
/// completion in exchange for owning raw-terminal-mode line editing.
fn run_interactive() {
    let mut editor: Editor<GulliverHelper, DefaultHistory> =
        Editor::new().expect("failed to start the line editor");
    editor.set_helper(Some(GulliverHelper::new()));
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
                dispatch(&tokens);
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

/// Tab completion for the interactive loop. Command/subcommand names come
/// from `help_entries()` — the same table `help` prints from, so the two
/// can never drift apart. Path-shaped arguments (every command here takes
/// a path) delegate to `FilenameCompleter`. There's no session to
/// complete ids/labels/types against any more — every command is a
/// one-shot read of whatever file you point it at.
struct GulliverHelper {
    filename_completer: FilenameCompleter,
    /// The library's ids, read for `@id` completion: kept for a few seconds per set of
    /// `--library` flags, so holding Tab does not re-read the library each time.
    ids: std::cell::RefCell<Option<CachedIds>>,
}

/// The `--library` flags the ids were read for, when, and the `(kind, id)` pairs.
type CachedIds = (Vec<String>, std::time::Instant, Vec<(String, String)>);

/// How long the library's ids are trusted before they are read again.
const IDS_TTL: std::time::Duration = std::time::Duration::from_secs(3);

impl GulliverHelper {
    fn new() -> Self {
        GulliverHelper {
            filename_completer: FilenameCompleter::new(),
            ids: std::cell::RefCell::new(None),
        }
    }

    /// `(kind, id)` for everything the library path selects, given `--library` entries typed
    /// on the line (else the project file's).
    fn library_ids(&self, flags: Vec<String>) -> Vec<(String, String)> {
        let mut cached = self.ids.borrow_mut();
        if let Some((have, at, ids)) = cached.as_ref()
            && *have == flags
            && at.elapsed() < IDS_TTL
        {
            return ids.clone();
        }
        let ids = crate::library_ids(&flags);
        *cached = Some((flags, std::time::Instant::now(), ids.clone()));
        ids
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
        let partial = &line[start..pos];

        // `@id`, or `schema:@id` / `model:@id` / `viewpoint:@id`: complete from the library path.
        if wants_path_completion(&words_before) && is_id_word(partial) {
            let ids = self.library_ids(library_flags(line));
            return Ok((start, id_candidates(&ids, partial)));
        }

        if wants_path_completion(&words_before) {
            let (fname_start, pairs) = self.filename_completer.complete(line, pos, ctx)?;
            let candidates: Vec<String> = pairs.into_iter().map(|pair| pair.replacement).collect();
            return Ok((fname_start, candidates));
        }

        // Past the path: completing one of this command's own flags, or
        // (if the previous word was a flag that takes one) that flag's
        // value.
        if let Some(spec) = command_spec_past_path(&words_before) {
            if let Some(flag) = words_before
                .last()
                .and_then(|word| spec.flags.iter().find(|flag| flag.name == *word))
            {
                return match flag.value {
                    FlagValue::Path => {
                        let (fname_start, pairs) =
                            self.filename_completer.complete(line, pos, ctx)?;
                        let candidates: Vec<String> =
                            pairs.into_iter().map(|pair| pair.replacement).collect();
                        Ok((fname_start, candidates))
                    }
                    FlagValue::Enum(values) => Ok((
                        start,
                        values
                            .iter()
                            .filter(|value| value.starts_with(partial))
                            .map(|value| value.to_string())
                            .collect(),
                    )),
                    // `--viewpoint <id>` and `--schema <id>` take a bare id of that kind.
                    FlagValue::Text if matches!(flag.name, "--viewpoint" | "--schema") => {
                        let kind = if flag.name == "--viewpoint" {
                            "viewpoint"
                        } else {
                            "schema"
                        };
                        let ids = self.library_ids(library_flags(line));
                        Ok((start, bare_ids_of_kind(&ids, kind, partial)))
                    }
                    FlagValue::None | FlagValue::Text => Ok((start, Vec::new())),
                };
            }
            return Ok((start, flag_name_candidates(spec, partial)));
        }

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

/// Whether `word` is (the start of) an id reference: `@…`, or a kind-qualified `schema:@…`.
fn is_id_word(word: &str) -> bool {
    word.starts_with('@')
        || ["schema:@", "model:@", "viewpoint:@"].iter().any(|prefix| {
            word.starts_with(prefix) || prefix.starts_with(word) && word.contains(':')
        })
}

/// The `--library` entries typed anywhere on `line`.
fn library_flags(line: &str) -> Vec<String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    words
        .windows(2)
        .filter(|pair| pair[0] == "--library")
        .map(|pair| pair[1].trim_matches(['"', '\'']).to_string())
        .collect()
}

/// Candidates for an id word: `@id` for every id whose name starts with what is typed (an id
/// that is both a schema and a model appears once), or `kind:@id` when the word names a kind.
fn id_candidates(ids: &[(String, String)], partial: &str) -> Vec<String> {
    let (kind, typed) = match partial.split_once(":@") {
        Some((kind, rest)) => (Some(kind), rest),
        None => (None, partial.strip_prefix('@').unwrap_or("")),
    };
    let mut out: Vec<String> = ids
        .iter()
        .filter(|(k, id)| kind.is_none_or(|wanted| wanted == k) && id.starts_with(typed))
        .map(|(_, id)| match kind {
            Some(kind) => format!("{kind}:@{id}"),
            None => format!("@{id}"),
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Bare ids of one kind starting with `partial`.
fn bare_ids_of_kind(ids: &[(String, String)], kind: &str, partial: &str) -> Vec<String> {
    let mut out: Vec<String> = ids
        .iter()
        .filter(|(k, id)| k == kind && id.starts_with(partial))
        .map(|(_, id)| id.clone())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The word family to complete against for a given `words_before` state.
/// Normally that's `words_before` itself, but `help <command...>` is
/// asking *about* a command rather than being one — `help check <TAB>`
/// should offer nothing extra, not treat `help` as part of the command
/// being completed. A leading `help` is stripped before matching against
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

/// Whether the word under the cursor is a path-shaped argument — true
/// right after any command's own name, since `check`/`describe`/`view`
/// all take a path as their first argument. A false positive past the
/// path position just offers filesystem completions that match nothing,
/// which is harmless.
fn wants_path_completion(words_before: &[&str]) -> bool {
    command::lookup(words_before).is_some_and(|(spec, rest)| spec.takes_path && rest.is_empty())
}

/// The command `words_before` names, once its required path has already
/// been typed (so what follows is flags) — `None` while still completing
/// the path itself, or for a command unrecognized this far.
fn command_spec_past_path(words_before: &[&str]) -> Option<&'static command::CommandSpec> {
    let (spec, rest) = command::lookup(words_before)?;
    (!rest.is_empty()).then_some(spec)
}

/// Flag-name candidates for `spec`, filtered by `partial` — `--` prefix
/// and all.
fn flag_name_candidates(spec: &command::CommandSpec, partial: &str) -> Vec<String> {
    let mut candidates: Vec<String> = spec
        .flags
        .iter()
        .map(|flag| flag.name)
        .filter(|name| name.starts_with(partial))
        .map(str::to_string)
        .collect();
    candidates.sort();
    candidates.dedup();
    candidates
}

fn dispatch(tokens: &[String]) {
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
        Ok(command) => match command
            .refused_in_standing()
            .map_or_else(|| command.execute(), Err)
        {
            Ok(output) | Err(output) => {
                print!("{}", output.render());
                for warning in crate::diagnostic::take_warnings() {
                    println!("warning: {warning}");
                }
            }
        },
        Err(ArgError::Usage) => println!("usage: {}", spec.usage),
        Err(ArgError::Invalid(message)) => println!("{message}"),
    }
}

/// Splits one REPL line into whitespace-separated tokens, honoring quoted
/// sections — a `--label-property` value with a space in it, or a whole SPARQL
/// query. Either `"…"` or `'…'` quotes a section, and the other kind of quote
/// inside it is literal (`'SELECT ?x WHERE { ?x default:name "a" }'`). Command
/// names and paths never need quoting, so this is the only tokenization rule the
/// REPL has — no shell-lexer dependency pulled in for it.
fn tokenize(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for c in line.chars() {
        match (c, quote) {
            ('"' | '\'', None) => quote = Some(c),
            (c, Some(open)) if c == open => quote = None,
            (c, None) if c.is_whitespace() => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            (c, _) => current.push(c),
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
    flags: &'static [command::FlagSpec],
}

/// The REPL's own commands — everything else is a command from
/// `command::COMMANDS`.
const REPL_ONLY: &[HelpEntry] = &[
    HelpEntry {
        prefix: &["help"],
        usage: "help [command...]",
        description: "Lists every command, or (given one, e.g. `help view`) shows that \
                       command's own usage, description, and flags.",
        flags: &[],
    },
    HelpEntry {
        prefix: &["quit"],
        usage: "quit / exit",
        description: "Ends the session.",
        flags: &[],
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
            flags: spec.flags,
        })
        .chain(REPL_ONLY.iter().copied())
}

enum HelpLookup {
    /// `help` with no arguments — every command's usage line.
    All,
    /// `rest` matched one entry exactly — its usage and description.
    Entry(HelpEntry),
    /// `rest` is a prefix of one or more entries but not an exact match
    /// itself — just their usage lines.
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
            if !entry.flags.is_empty() {
                println!();
                println!("Flags:");
                for flag in entry.flags {
                    println!("  {:<17} {}", flag.name, flag.description);
                }
            }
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

    fn sample_ids() -> Vec<(String, String)> {
        [
            ("model", "hospital"),
            ("model", "hospital-epr"),
            ("schema", "archlang"),
            ("schema", "hospital"),
            ("viewpoint", "ops-structure"),
        ]
        .iter()
        .map(|(k, i)| (k.to_string(), i.to_string()))
        .collect()
    }

    #[test]
    fn at_completes_ids_from_the_library_once_each() {
        assert!(is_id_word("@"));
        assert_eq!(
            id_candidates(&sample_ids(), "@hos"),
            vec!["@hospital", "@hospital-epr"]
        );
        // `@` alone offers everything, an id that is a schema *and* a model once.
        assert_eq!(id_candidates(&sample_ids(), "@").len(), 4);
    }

    #[test]
    fn a_kind_prefix_narrows_to_that_kind() {
        assert!(is_id_word("model:@h"));
        assert_eq!(
            id_candidates(&sample_ids(), "schema:@h"),
            vec!["schema:@hospital"]
        );
        assert_eq!(
            id_candidates(&sample_ids(), "viewpoint:@"),
            vec!["viewpoint:@ops-structure"]
        );
        assert!(!is_id_word("hospital.yaml"));
    }

    #[test]
    fn viewpoint_and_schema_flags_complete_bare_ids_of_their_kind() {
        assert_eq!(
            bare_ids_of_kind(&sample_ids(), "viewpoint", "ops"),
            vec!["ops-structure"]
        );
        assert_eq!(
            bare_ids_of_kind(&sample_ids(), "schema", ""),
            vec!["archlang", "hospital"]
        );
    }

    #[test]
    fn library_flags_are_read_from_anywhere_on_the_line() {
        assert_eq!(
            library_flags("view @x --library lib/a --format table --library 'b'"),
            vec!["lib/a", "b"]
        );
    }

    #[test]
    fn tokenize_splits_on_whitespace() {
        assert_eq!(
            tokenize("view x.yaml --type Capability"),
            vec!["view", "x.yaml", "--type", "Capability"]
        );
    }

    #[test]
    fn tokenize_accepts_single_quotes_and_leaves_the_other_kind_literal() {
        assert_eq!(
            tokenize(r#"query @m --sparql 'SELECT ?x WHERE { ?x a "A B" }' --format table"#),
            vec![
                "query",
                "@m",
                "--sparql",
                r#"SELECT ?x WHERE { ?x a "A B" }"#,
                "--format",
                "table"
            ]
        );
        assert_eq!(
            tokenize(r#"--sparql "ASK { ?s ?p 'it is' }""#),
            vec!["--sparql", "ASK { ?s ?p 'it is' }"]
        );
    }

    #[test]
    fn tokenize_keeps_a_quoted_section_as_one_token() {
        assert_eq!(
            tokenize(r#"--label-property "display name""#),
            vec!["--label-property", "display name"]
        );
    }

    #[test]
    fn tokenize_ignores_extra_whitespace() {
        assert_eq!(tokenize("   check x.yaml   "), vec!["check", "x.yaml"]);
        assert!(tokenize("   ").is_empty());
    }

    #[test]
    fn help_with_no_arguments_lists_everything() {
        assert!(matches!(lookup_help(&[]), HelpLookup::All));
    }

    #[test]
    fn help_with_an_exact_command_shows_one_entry() {
        match lookup_help(&["check"]) {
            HelpLookup::Entry(entry) => {
                assert_eq!(
                    entry.usage,
                    "check <target>... [--library <entry>]... [--schema <id>]... [--explain]"
                )
            }
            _ => panic!("expected an exact entry match for `check`"),
        }
    }

    #[test]
    fn help_with_an_unrecognized_command_reports_not_found() {
        assert!(matches!(lookup_help(&["nonsense"]), HelpLookup::NotFound));
    }

    #[test]
    fn current_word_start_finds_the_word_under_the_cursor() {
        assert_eq!(current_word_start("describe mo", 11), 9);
        assert_eq!(current_word_start("ch", 2), 0);
        assert_eq!(current_word_start("check ", 6), 6);
    }

    #[test]
    fn command_word_candidates_completes_the_first_word() {
        let candidates = command_word_candidates(&[], "de");
        assert_eq!(candidates, vec!["describe"]);
    }

    #[test]
    fn command_word_candidates_is_empty_past_a_commands_own_words() {
        assert!(command_word_candidates(&["quit"], "").is_empty());
    }

    #[test]
    fn completion_target_passes_through_when_not_completing_help() {
        assert_eq!(completion_target(&["check"]), &["check"]);
        assert_eq!(completion_target(&[]), Vec::<&str>::new());
    }

    #[test]
    fn completion_target_strips_a_leading_help() {
        assert_eq!(completion_target(&["help"]), Vec::<&str>::new());
        assert_eq!(completion_target(&["help", "check"]), &["check"]);
    }

    #[test]
    fn help_tab_completes_top_level_commands_after_bare_help() {
        let candidates = command_word_candidates(completion_target(&["help"]), "");
        assert_eq!(
            candidates,
            vec![
                "check",
                "convert",
                "describe",
                "doc",
                "fetch",
                "help",
                "list",
                "load",
                "model",
                "query",
                "quit",
                "retractions",
                "schema",
                "test",
                "view"
            ]
        );
    }

    #[test]
    fn wants_path_completion_matches_the_expected_commands() {
        assert!(wants_path_completion(&["check"]));
        assert!(wants_path_completion(&["describe"]));
        assert!(wants_path_completion(&["view"]));
        assert!(!wants_path_completion(&["quit"]));
    }

    #[test]
    fn wants_path_completion_never_fires_under_a_help_prefix() {
        assert!(!wants_path_completion(&["help", "check"]));
    }

    #[test]
    fn command_spec_past_path_is_none_while_still_typing_the_path() {
        assert!(command_spec_past_path(&["view"]).is_none());
        assert!(command_spec_past_path(&["bogus"]).is_none());
    }

    #[test]
    fn command_spec_past_path_fires_once_the_path_is_given() {
        let spec = command_spec_past_path(&["view", "x.yaml"]).unwrap();
        assert_eq!(spec.tool, "view");
        let spec = command_spec_past_path(&["check", "x.yaml", "--schema"]).unwrap();
        assert_eq!(spec.tool, "check");
    }

    #[test]
    fn flag_name_candidates_completes_views_own_flags() {
        let spec = command_spec_past_path(&["view", "x.yaml"]).unwrap();
        assert_eq!(
            flag_name_candidates(spec, "--f"),
            vec!["--focus", "--format"]
        );
        assert!(flag_name_candidates(spec, "--bogus").is_empty());
    }

    #[test]
    fn flag_name_candidates_is_empty_for_a_flagless_command() {
        let spec = command_spec_past_path(&["doc", "library"]).unwrap();
        assert!(flag_name_candidates(spec, "").is_empty());
    }

    #[test]
    fn format_flag_is_an_enum_offering_its_values() {
        let spec = command_spec_past_path(&["view", "x.yaml"]).unwrap();
        let format_flag = spec.flags.iter().find(|f| f.name == "--format").unwrap();
        let FlagValue::Enum(values) = format_flag.value else {
            panic!("--format should be an enum flag");
        };
        assert_eq!(values, &["text", "dot", "mermaid", "html", "json"]);
    }
}
