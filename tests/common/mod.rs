//! Helpers shared by the integration tests.
//!
//! A file's own directory is not searched, so a test passes the library it
//! needs (`fx()` for the fixtures, `--library <dir>` for files it wrote). A test
//! that writes files gets a directory of its own: never share one, or
//! `std::env::temp_dir()` itself, or it would pick up other tests' files as
//! parts of its ids.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

pub fn fixture_str(name: &str) -> String {
    fixture(name).to_str().unwrap().to_string()
}

/// A fresh, empty directory unique to the caller.
pub fn scratch() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "gulliver-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes `contents` to `dir/name` (creating subdirectories) and returns the path.
pub fn write_in(dir: &Path, name: &str, contents: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, contents).unwrap();
    path
}

/// Copies one fixture into a fresh directory of its own, so it is checked
/// without its siblings (such as its other-encoding twin) on the path.
pub fn isolated(name: &str) -> PathBuf {
    let dir = scratch();
    let to = dir.join(name);
    std::fs::copy(fixture(name), &to).unwrap();
    to
}

/// A schema file's id as a library entry: the fixture's own path.
pub fn lib(name: &str) -> String {
    fixture_str(name)
}

/// The fixtures directory, as a library entry.
pub fn fixtures_dir_str() -> String {
    fixture("").to_str().unwrap().to_string()
}

/// The fixtures directory as a `--library` list: what a test that checks a
/// fixture file passes, since a file's own directory is not searched.
pub fn fx() -> Vec<String> {
    vec![fixtures_dir_str()]
}
