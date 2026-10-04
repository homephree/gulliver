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
