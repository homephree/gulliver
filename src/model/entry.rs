//! The `[label:]@id` entries of a `schemas:`/`imports:` list: a local name
//! for one remote id (`dev_log/PHASE-9.md`). The label may be left out, in
//! which case it is the id.

use crate::model::turtle::is_valid_label;

/// One parsed entry: the local `label`, and the `id` it stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub label: String,
    pub id: String,
}

/// Parses `"<label>:@<id>"` or `"@<id>"`. Labels and ids both become Turtle
/// prefixes, so both must be prefix-safe.
pub fn parse_entry(entry: &str) -> Result<Entry, String> {
    let (label, id) = match entry.split_once(":@") {
        Some((label, id)) => (label, id),
        None => match entry.strip_prefix('@') {
            Some(id) => (id, id),
            None => {
                return Err(format!(
                    "{entry:?} must be `<label>:@<id>` or `@<id>` — an id, not a path"
                ));
            }
        },
    };
    if !is_valid_label(id) {
        return Err(format!("{entry:?} names {id:?}, which is not a valid id"));
    }
    if !is_valid_label(label) {
        return Err(format!(
            "{entry:?} uses {label:?} as its label, which is not a valid label"
        ));
    }
    Ok(Entry {
        label: label.to_string(),
        id: id.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_and_an_id_or_just_an_id() {
        assert_eq!(
            parse_entry("hosp:@hospital").unwrap(),
            Entry {
                label: "hosp".into(),
                id: "hospital".into()
            }
        );
        assert_eq!(
            parse_entry("@fhir-r4").unwrap(),
            Entry {
                label: "fhir-r4".into(),
                id: "fhir-r4".into()
            }
        );
    }

    #[test]
    fn a_path_is_not_an_entry() {
        assert!(parse_entry("default:archlang.schema.yaml").is_err());
        assert!(parse_entry("hospital").is_err());
        assert!(parse_entry("bad label:@x").is_err());
        assert!(parse_entry("x:@").is_err());
    }
}

/// Deserializes a `schemas:` or `imports:` field written either as a list of entry strings (`["default:@phase", "b:@base", "@x"]`) or as a map
/// from label to id (`{default: phase, b: base}`), which needs no `@` (a YAML value cannot start with one) and no `:@`. Both give the entry
/// strings `parse_entry` reads, in the order written, so nothing downstream knows there are two forms.
pub fn deserialize_entries<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::{MapAccess, SeqAccess, Visitor};
    use std::fmt;

    struct Entries;
    impl<'de> Visitor<'de> for Entries {
        type Value = Vec<String>;

        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("a list of `label:@id` entries, or a map from label to id")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(entry) = seq.next_element::<String>()? {
                out.push(entry);
            }
            Ok(out)
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some((label, id)) = map.next_entry::<String, String>()? {
                // `{b: base}` and `{b: "@base"}` both mean `b:@base`.
                out.push(format!("{label}:@{}", id.strip_prefix('@').unwrap_or(&id)));
            }
            Ok(out)
        }
    }
    deserializer.deserialize_any(Entries)
}

#[cfg(test)]
mod entry_form_tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Holder {
        #[serde(deserialize_with = "deserialize_entries")]
        entries: Vec<String>,
    }

    fn parse(json: &str) -> Vec<String> {
        serde_json::from_str::<Holder>(json).unwrap().entries
    }

    #[test]
    fn a_list_and_a_map_give_the_same_entry_strings_in_the_order_written() {
        assert_eq!(
            parse(r#"{"entries": ["default:@phase", "b:@base", "@x"]}"#),
            ["default:@phase", "b:@base", "@x"]
        );
        assert_eq!(
            parse(r#"{"entries": {"default": "phase", "b": "base"}}"#),
            ["default:@phase", "b:@base"]
        );
        assert_eq!(parse(r#"{"entries": {"b": "@base"}}"#), ["b:@base"]);
        assert!(parse(r#"{"entries": []}"#).is_empty() && parse(r#"{"entries": {}}"#).is_empty());
    }

    #[test]
    fn both_forms_are_read_back_by_parse_entry() {
        for text in parse(r#"{"entries": {"default": "phase", "b": "base"}}"#) {
            assert!(parse_entry(&text).is_ok(), "{text}");
        }
    }
}
