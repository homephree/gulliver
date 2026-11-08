//! Structured check results. `DiagnosticDocument` is what commands print
//! (as YAML) when a load or validation step finds problems.

use serde::Serialize;

/// One reported problem: a human-readable `message`, plus an optional
/// `path` pinpointing what it's about (e.g. a class or shape name) when
/// there's a natural one to give — omitted (not serialized, see the
/// `skip_serializing_if` below) rather than an empty string when there
/// isn't, so the printed YAML doesn't carry a meaningless `path: ""` on
/// every entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl Diagnostic {
    /// A problem with no natural single location to point at.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            path: None,
        }
    }

    /// A problem tied to a specific place (not currently called anywhere —
    /// today's checks fold the location into `message` itself, e.g. "shape
    /// {shape} references undeclared class {class}" — but kept as the
    /// deliberate escape hatch for once diagnostics need to be filtered or
    /// grouped by location rather than just read as prose).
    pub fn with_path(message: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            path: Some(path.into()),
        }
    }
}

/// The full set of problems found by one load/validation pass — what a
/// command actually prints (as YAML) when something's wrong. Empty means
/// clean; checker code accumulates into this (or builds one from an
/// iterator of `Diagnostic`s, see `FromIterator` below) rather than
/// returning on the first problem found, so a single run reports
/// everything wrong at once.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DiagnosticDocument {
    pub diagnostics: Vec<Diagnostic>,
}

impl DiagnosticDocument {
    pub fn is_empty(&self) -> bool {
        self.diagnostics.is_empty()
    }

    pub fn push(&mut self, diagnostic: Diagnostic) {
        self.diagnostics.push(diagnostic);
    }
}

impl Extend<Diagnostic> for DiagnosticDocument {
    fn extend<T: IntoIterator<Item = Diagnostic>>(&mut self, iter: T) {
        self.diagnostics.extend(iter);
    }
}

/// Lets a `Vec<Diagnostic>` (or any `Diagnostic` iterator) become a
/// `DiagnosticDocument` in one call — e.g. `turtle::compile_to_turtle`'s
/// `Err(Vec<Diagnostic>)` becomes one via
/// `.map_err(DiagnosticDocument::from_iter)` in `model/mod.rs`, so callers
/// outside this module never need to construct one field-by-field.
impl FromIterator<Diagnostic> for DiagnosticDocument {
    fn from_iter<T: IntoIterator<Item = Diagnostic>>(iter: T) -> Self {
        Self {
            diagnostics: iter.into_iter().collect(),
        }
    }
}

// ---- warnings: things a command did not fail on but the reader should see ----------------------------------------------------

static WARNINGS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Records a warning for the command now running (the same text twice is kept once). The front end prints them after the output:
/// on stderr from the command line, after the reply in a REPL, as a second block over MCP.
pub fn warn(message: impl Into<String>) {
    let message = message.into();
    let mut warnings = WARNINGS.lock().unwrap_or_else(|e| e.into_inner());
    if !warnings.contains(&message) {
        warnings.push(message);
    }
}

/// The warnings recorded since the last call, in the order they were recorded.
pub fn take_warnings() -> Vec<String> {
    std::mem::take(&mut *WARNINGS.lock().unwrap_or_else(|e| e.into_inner()))
}
