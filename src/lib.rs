//! Gulliver library root.
//!
//! Modules (schema, model, loader, diagnostic) are added in later phases.

/// The greeting printed by the `hello` command. Returned (not printed) so it
/// can be unit-tested.
pub fn greeting() -> String {
    "Hello, world from Gulliver — an architecture compiler and runtime.".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greeting_is_non_empty() {
        assert!(greeting().contains("Gulliver"));
    }
}
