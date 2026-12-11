//! Named sources (`dev_log/Sources.md`, step S0): the project file names a place once, and library entries are
//! paths inside it. Run through the binary, in the project's directory, because a source can be replaced from
//! the environment and the environment belongs to a process.

mod common;
use common::{scratch, write_in};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SCHEMA: &str = "id: t\nclasses:\n  - name: Thing\n";

/// `<dir>/vocab` holds schema `t`; `<dir>/project` is a project whose source `vocab` is that directory and
/// whose model uses the schema.
fn project() -> PathBuf {
    let dir = scratch();
    write_in(&dir, "vocab/schemas/t.schema.yaml", SCHEMA);
    write_in(
        &dir,
        "project/gulliver.yaml",
        "sources:\n  vocab: {path: ../vocab}\nlibrary:\n  - \"vocab:schemas/*.schema.yaml\"\n  - \"models/*.model.yaml\"\n",
    );
    write_in(
        &dir,
        "project/models/m.model.yaml",
        "id: m\nschemas: [default:@t]\nelements:\n  - {id: a, type: Thing}\n",
    );
    dir
}

fn run(dir: &Path, args: &[&str], env: &[(&str, &Path)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_gulliver"));
    command.args(args).current_dir(dir.join("project"));
    for (name, value) in env {
        command.env(name, value);
    }
    command.output().expect("gulliver runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn a_model_checks_against_a_schema_found_through_a_source() {
    let dir = project();
    let out = run(&dir, &["model", "@m"], &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("element_count: 1"));
}

#[test]
fn list_shows_the_sources_and_which_entries_read_from_them() {
    let dir = project();
    let out = text(&run(&dir, &["list"], &[]).stdout);
    assert!(out.contains("sources:"), "{out}");
    assert!(out.contains("name: vocab"), "{out}");
    assert!(out.contains("origin: project_file"), "{out}");
    assert!(out.contains("source: vocab"), "{out}");
}

#[test]
fn the_environment_replaces_a_source_for_one_process() {
    let dir = project();
    // Another copy of the vocabulary, with a different class: the model no longer conforms against it.
    write_in(
        &dir,
        "mine/schemas/t.schema.yaml",
        "id: t\nclasses:\n  - name: Other\n",
    );
    let mine = dir.join("mine");
    let out = run(&dir, &["model", "@m"], &[("GULLIVER_SOURCE_VOCAB", &mine)]);
    assert!(!out.status.success(), "the replaced source should be read");
    assert!(text(&out.stdout).contains("Thing") || text(&out.stderr).contains("Thing"));

    let listed = text(&run(&dir, &["list"], &[("GULLIVER_SOURCE_VOCAB", &mine)]).stdout);
    assert!(listed.contains("origin: environment"), "{listed}");

    // Without it, the project file's source is read again.
    assert!(run(&dir, &["model", "@m"], &[]).status.success());
}

// ---------------------------------------------------------------------
// A repository at a version (S1): `gulliver fetch`, the cache and the lock
// ---------------------------------------------------------------------

/// Runs `git` in `dir`, as a fixed author, and returns what it printed.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.org"])
        .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", text(&out.stderr));
    text(&out.stdout).trim().to_string()
}

/// A project whose source `vocab` is a git repository in `<dir>/remote`, tagged `v1` (class `Thing`), with the
/// cache in `<dir>/cache`. The model uses `Thing`.
struct Remote {
    dir: PathBuf,
}

fn remote_project(version: &str) -> Remote {
    let dir = scratch();
    let remote = dir.join("remote");
    write_in(&dir, "remote/schemas/t.schema.yaml", SCHEMA);
    git(&remote, &["init", "-q"]);
    git(&remote, &["checkout", "-q", "-b", "main"]);
    git(&remote, &["add", "."]);
    git(&remote, &["commit", "-q", "-m", "one"]);
    git(&remote, &["tag", "-a", "v1", "-m", "v1"]);
    write_in(
        &dir,
        "project/models/m.model.yaml",
        "id: m\nschemas: [default:@t]\nelements:\n  - {id: a, type: Thing}\n",
    );
    let it = Remote { dir };
    it.wants(version);
    it
}

impl Remote {
    fn wants(&self, version: &str) {
        write_in(
            &self.dir,
            "project/gulliver.yaml",
            &format!(
                "sources:\n  vocab: {{git: ../remote, version: {version}}}\nlibrary:\n  - \"vocab:schemas/*.schema.yaml\"\n  - \"models/*.model.yaml\"\n"
            ),
        );
    }
    /// A second commit on `main` that renames the class, so the model no longer conforms against it.
    fn moves_on(&self) -> String {
        write_in(
            &self.dir,
            "remote/schemas/t.schema.yaml",
            "id: t\nclasses:\n  - name: Other\n",
        );
        let remote = self.dir.join("remote");
        git(&remote, &["commit", "-q", "-am", "two"]);
        git(&remote, &["rev-parse", "HEAD"])
    }
    fn run(&self, args: &[&str]) -> Output {
        let cache = self.dir.join("cache");
        run(&self.dir, args, &[("GULLIVER_CACHE", &cache)])
    }
    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "{args:?} should work: {}{}",
            text(&out.stdout),
            text(&out.stderr)
        );
        text(&out.stdout)
    }
    fn fails(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(!out.status.success(), "{args:?} should fail");
        format!("{}{}", text(&out.stdout), text(&out.stderr))
    }
    fn lock(&self) -> String {
        std::fs::read_to_string(self.dir.join("project/gulliver.lock")).unwrap_or_default()
    }
    fn commit_of(&self, name: &str) -> String {
        git(
            &self.dir.join("remote"),
            &["rev-parse", &format!("{name}^{{commit}}")],
        )
    }
}

#[test]
fn a_repository_source_is_read_only_after_fetch_and_fetch_records_the_commit() {
    let p = remote_project("v1");
    // Nothing reads the network for itself: before a fetch the command stops and says what to run.
    let problem = p.fails(&["model", "@m"]);
    assert!(
        problem.contains("has not been fetched") && problem.contains("gulliver fetch"),
        "{problem}"
    );
    assert!(p.lock().is_empty(), "a command that reads writes no lock");

    let report = p.ok(&["fetch"]);
    assert!(report.contains("outcome: fetched"), "{report}");
    let commit = p.commit_of("v1");
    assert!(
        p.lock().contains(&commit),
        "the lock names the commit: {}",
        p.lock()
    );
    assert!(p.ok(&["model", "@m"]).contains("element_count: 1"));

    // The copy is the tree and nothing else, and is not to be written.
    let listed = p.ok(&["list"]);
    assert!(listed.contains(&format!("commit: {commit}")), "{listed}");
    let copy = std::fs::read_dir(p.dir.join("cache/sources/git"))
        .unwrap()
        .flatten()
        .next()
        .unwrap()
        .path()
        .join(&commit);
    assert!(copy.join("schemas/t.schema.yaml").is_file());
    assert!(!copy.join(".git").exists());
    assert!(
        std::fs::metadata(copy.join("schemas/t.schema.yaml"))
            .unwrap()
            .permissions()
            .readonly()
    );
}

#[test]
fn a_second_fetch_does_nothing() {
    let p = remote_project("v1");
    p.ok(&["fetch"]);
    let lock = p.lock();
    let report = p.ok(&["fetch"]);
    assert!(report.contains("outcome: present"), "{report}");
    assert!(
        !report.contains("lock:"),
        "the lock is not rewritten: {report}"
    );
    assert_eq!(p.lock(), lock);
}

#[test]
fn a_changed_version_makes_the_lock_stale_until_the_next_fetch() {
    let p = remote_project("v1");
    p.ok(&["fetch"]);
    p.moves_on();
    git(&p.dir.join("remote"), &["tag", "v2"]);
    p.wants("v2");
    let problem = p.fails(&["model", "@m"]);
    assert!(
        problem.contains("still records") && problem.contains("gulliver fetch"),
        "{problem}"
    );
    p.ok(&["fetch"]);
    assert!(p.lock().contains(&p.commit_of("v2")));
    // v2 has no `Thing`, so the model is now checked against the new copy and fails on its own account.
    assert!(p.fails(&["model", "@m"]).contains("Thing"));
}

#[test]
fn a_lock_without_its_copy_says_to_fetch_and_fetch_brings_it_back() {
    let p = remote_project("v1");
    p.ok(&["fetch"]);
    // Another machine: the lock is committed with the project, the cache is not.
    let cache = p.dir.join("cache");
    std::fs::rename(&cache, p.dir.join("cache-elsewhere")).unwrap();
    let problem = p.fails(&["model", "@m"]);
    assert!(problem.contains("no copy on this machine"), "{problem}");
    let lock = p.lock();
    assert!(p.ok(&["fetch"]).contains("outcome: fetched"));
    assert_eq!(p.lock(), lock, "the locked commit is what is fetched");
    p.ok(&["model", "@m"]);
}

#[test]
fn a_branch_stays_at_the_locked_commit_until_fetch_update() {
    let p = remote_project("main");
    p.ok(&["fetch"]);
    let first = p.commit_of("main");
    let second = p.moves_on();
    // The branch has moved; the project has not.
    assert!(p.ok(&["fetch"]).contains("outcome: present"));
    assert!(p.lock().contains(&first));
    p.ok(&["model", "@m"]);

    let report = p.ok(&["fetch", "--update"]);
    assert!(report.contains(&format!("was: {first}")), "{report}");
    assert!(p.lock().contains(&second) && !p.lock().contains(&first));
    assert!(p.fails(&["model", "@m"]).contains("Thing"));
}

#[test]
fn a_commit_id_is_a_version_too() {
    let p = remote_project("v1");
    let commit = p.commit_of("v1");
    p.moves_on();
    p.wants(&commit);
    p.ok(&["fetch"]);
    p.ok(&["model", "@m"]);
}

#[test]
fn the_environment_still_replaces_a_repository_source_and_needs_no_fetch() {
    let p = remote_project("v1");
    let checkout = p.dir.join("remote");
    let out = run(
        &p.dir,
        &["model", "@m"],
        &[("GULLIVER_SOURCE_VOCAB", &checkout)],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
}

#[test]
fn fetch_refuses_what_it_cannot_do_and_says_why() {
    let p = remote_project("v9");
    let problem = p.fails(&["fetch"]);
    assert!(
        problem.contains("no tag or branch called") && problem.contains("v9"),
        "{problem}"
    );
    let problem = p.fails(&["fetch", "nope"]);
    assert!(
        problem.contains("declares no source") && problem.contains("nope"),
        "{problem}"
    );

    for (spec, says) in [
        ("{github: homephree/phase}", "needs a `version`"),
        ("{github: phase, version: v1}", "owner/repo"),
        ("{path: ../remote, version: v1}", "has no `version`"),
        (
            "{path: ../remote, git: ../remote, version: v1}",
            "exactly one of",
        ),
        ("{git: \"--upload-pack=x\", version: v1}", "cannot be used"),
    ] {
        write_in(
            &p.dir,
            "project/gulliver.yaml",
            &format!("sources:\n  vocab: {spec}\n"),
        );
        let problem = p.fails(&["fetch"]);
        assert!(problem.contains(says), "{spec}: {problem}");
    }
}

#[test]
fn reports_write_a_file_in_a_fetched_copy_as_source_at_version() {
    let p = remote_project("v1");
    p.ok(&["fetch"]);
    let listed = p.ok(&["list"]);
    assert!(listed.contains("vocab@v1:schemas"), "{listed}");
    assert!(listed.contains("t.schema.yaml"), "{listed}");
    // The copy's own directory is still given, once, as the source's root.
    assert!(listed.contains(&p.commit_of("v1")), "{listed}");
    let explained = p.ok(&["model", "@m", "--explain"]);
    assert!(
        explained.contains("vocab@v1:") && !explained.contains("cache"),
        "{explained}"
    );
}
