//! The text front end over `session::Session` — Roadmap item 7
//! ("interactive mode"). A plain blocking stdin/stdout loop: no new
//! dependencies, matching the rest of this codebase's synchronous style
//! (the MCP front end in `mcp.rs` is where the async/SDK dependency
//! weight lives, gated behind its own Cargo feature).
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
//! describe schema <path>
//! describe model <path>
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
use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::path::Path;

/// Runs the REPL to completion (until `quit`/`exit` or end-of-input),
/// reading from stdin and printing to stdout. `session` is handed in
/// (rather than constructed here) so `gulliver repl <path>` can seed it
/// with an initial `load model` before the loop starts.
pub fn run(mut session: Session) {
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

fn dispatch(session: &mut Session, tokens: &[String]) {
    let words: Vec<&str> = tokens.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["load", "model", rest @ ..] => match rest {
            [label, path] => report_load(path, session.load_model(Path::new(path), Some(label))),
            [path] => report_load(path, session.load_model(Path::new(path), None)),
            _ => println!("usage: load model [label] <path>"),
        },
        ["load", "schema", label, path] => {
            let schema_label = if *label == "default" {
                SchemaLabel::Default
            } else {
                SchemaLabel::Named((*label).to_string())
            };
            report_load(path, session.load_schema(Path::new(path), schema_label));
        }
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
        ["describe", "schema", path] => match Session::describe_schema(Path::new(path)) {
            Ok(yaml) => print!("{yaml}"),
            Err(diagnostic) => println!("{}", diagnostic.message),
        },
        ["describe", "model", path] => match Session::describe_model(Path::new(path)) {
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
        ["help"] => print!("{}", HELP),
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

const HELP: &str = "\
load model [label] <path>
load schema <default|label> <path>
add element <id> --type <type> [--prop key=value]...
add relationship <id> --type <type> --source <id> --target <id>
delete <id>
retract <id>
use <label>
set id <id>
set namespace <iri>
list
show
describe schema <path>
describe model <path>
check
save <path>
help
quit / exit
";

#[cfg(test)]
mod tests {
    use super::*;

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
}
