//! The single boundary where YAML/JSON text becomes Rust values. Nothing
//! outside this module touches a parser directly.

use serde::de::DeserializeOwned;
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LoadError {
    #[error("unsupported file extension in {path}")]
    UnsupportedExtension { path: String },
    #[error("failed to read {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse YAML in {path}: {source}")]
    Yaml {
        path: String,
        #[source]
        source: Box<serde_saphyr::Error>,
    },
    #[error("failed to parse JSON in {path}: {source}")]
    Json {
        path: String,
        #[source]
        source: serde_json::Error,
    },
}

/// Loads and deserializes a document, picking the decoder by file extension:
/// `.yaml`/`.yml` -> `serde-saphyr`, `.json` -> `serde_json`.
pub fn load_document<T: DeserializeOwned>(path: &Path) -> Result<T, LoadError> {
    let display_path = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|source| LoadError::Io {
        path: display_path.clone(),
        source,
    })?;
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("yaml") | Some("yml") => {
            serde_saphyr::from_str(&text).map_err(|source| LoadError::Yaml {
                path: display_path,
                source: Box::new(source),
            })
        }
        Some("json") => serde_json::from_str(&text).map_err(|source| LoadError::Json {
            path: display_path,
            source,
        }),
        _ => Err(LoadError::UnsupportedExtension { path: display_path }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Deserialize, PartialEq)]
    struct Sample {
        name: String,
        count: u32,
    }

    fn write_temp(filename: &str, contents: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(filename);
        std::fs::write(&path, contents).unwrap();
        path
    }

    #[test]
    fn loads_yaml() {
        let path = write_temp("gulliver_loader_test.yaml", "name: widget\ncount: 3\n");
        let sample: Sample = load_document(&path).unwrap();
        assert_eq!(
            sample,
            Sample {
                name: "widget".to_string(),
                count: 3
            }
        );
    }

    #[test]
    fn loads_yml_extension() {
        let path = write_temp("gulliver_loader_test.yml", "name: widget\ncount: 3\n");
        let sample: Sample = load_document(&path).unwrap();
        assert_eq!(sample.name, "widget");
    }

    #[test]
    fn loads_json() {
        let path = write_temp(
            "gulliver_loader_test.json",
            r#"{"name": "widget", "count": 3}"#,
        );
        let sample: Sample = load_document(&path).unwrap();
        assert_eq!(
            sample,
            Sample {
                name: "widget".to_string(),
                count: 3
            }
        );
    }

    #[test]
    fn rejects_unknown_extension() {
        let path = write_temp("gulliver_loader_test.txt", "name: widget\ncount: 3\n");
        let result: Result<Sample, LoadError> = load_document(&path);
        assert!(matches!(
            result,
            Err(LoadError::UnsupportedExtension { .. })
        ));
    }

    #[test]
    fn rejects_missing_file() {
        let path = std::env::temp_dir().join("gulliver_loader_test_missing.yaml");
        let _ = std::fs::remove_file(&path);
        let result: Result<Sample, LoadError> = load_document(&path);
        assert!(matches!(result, Err(LoadError::Io { .. })));
    }

    #[test]
    fn rejects_malformed_yaml() {
        let path = write_temp("gulliver_loader_test_bad.yaml", "name: [unterminated\n");
        let result: Result<Sample, LoadError> = load_document(&path);
        assert!(matches!(result, Err(LoadError::Yaml { .. })));
    }

    #[test]
    fn rejects_malformed_json() {
        let path = write_temp("gulliver_loader_test_bad.json", "{not valid json");
        let result: Result<Sample, LoadError> = load_document(&path);
        assert!(matches!(result, Err(LoadError::Json { .. })));
    }

    #[test]
    fn rejects_missing_required_field() {
        let path = write_temp("gulliver_loader_test_incomplete.yaml", "name: widget\n");
        let result: Result<Sample, LoadError> = load_document(&path);
        assert!(matches!(result, Err(LoadError::Yaml { .. })));
    }
}
