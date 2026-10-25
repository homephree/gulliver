//! Built-in documentation topics for `gulliver doc`. Each topic's Markdown
//! is embedded into the binary at compile time via `include_str!` — the
//! idiomatic way to bundle small, fixed text resources in Rust without a
//! runtime file lookup or an extra dependency. Source files live in
//! `docs/` at the repo root; add a file there and a matching entry to
//! `TOPICS` to add a topic.

/// One doc topic: a stable `slug` for `gulliver doc <slug>`, a short `title`
/// for the topic list, and the Markdown `body` to print verbatim.
pub struct DocTopic {
    pub slug: &'static str,
    pub title: &'static str,
    pub body: &'static str,
}

pub const TOPICS: &[DocTopic] = &[
    DocTopic {
        slug: "yaml-schema",
        title: "Writing a schema in YAML",
        body: include_str!("../docs/yaml-schema.md"),
    },
    DocTopic {
        slug: "ttl-schema",
        title: "Writing a schema in Turtle",
        body: include_str!("../docs/ttl-schema.md"),
    },
    DocTopic {
        slug: "yaml-model",
        title: "Writing a model in YAML",
        body: include_str!("../docs/yaml-model.md"),
    },
    DocTopic {
        slug: "ttl-model",
        title: "Writing a model in Turtle",
        body: include_str!("../docs/ttl-model.md"),
    },
    DocTopic {
        slug: "library",
        title: "The library path, ids and parts",
        body: include_str!("../docs/library.md"),
    },
    DocTopic {
        slug: "viewpoints",
        title: "Viewpoints: saved view selections",
        body: include_str!("../docs/viewpoints.md"),
    },
    DocTopic {
        slug: "query",
        title: "Querying a model or schema with SPARQL",
        body: include_str!("../docs/query.md"),
    },
    DocTopic {
        slug: "test",
        title: "Testing a model with test files",
        body: include_str!("../docs/test.md"),
    },
    DocTopic {
        slug: "profiles",
        title: "Profiles and stereotypes",
        body: include_str!("../docs/profiles.md"),
    },
    DocTopic {
        slug: "view",
        title: "Drawing a model",
        body: include_str!("../docs/view.md"),
    },
    DocTopic {
        slug: "interactive",
        title: "The REPL and MCP server",
        body: include_str!("../docs/interactive.md"),
    },
];

pub fn find_topic(slug: &str) -> Option<&'static DocTopic> {
    TOPICS.iter().find(|topic| topic.slug == slug)
}

/// Rendered for bare `gulliver doc` — the list a user picks a slug from.
pub fn topic_list() -> String {
    let mut out = String::from("Available doc topics:\n\n");
    for topic in TOPICS {
        out.push_str(&format!("  {:<14} {}\n", topic.slug, topic.title));
    }
    out.push_str("\nRun `gulliver doc <topic>` to read one.\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_topic_body_is_non_empty() {
        for topic in TOPICS {
            assert!(!topic.body.is_empty(), "{} has an empty body", topic.slug);
        }
    }

    #[test]
    fn find_topic_matches_known_slug() {
        assert!(find_topic("yaml-schema").is_some());
    }

    #[test]
    fn find_topic_rejects_unknown_slug() {
        assert!(find_topic("nonexistent").is_none());
    }

    #[test]
    fn topic_list_mentions_every_slug() {
        let list = topic_list();
        for topic in TOPICS {
            assert!(list.contains(topic.slug));
        }
    }
}
