//! Every conformance case (`tests/conformance/`) gives the verdict it says it will. The same cases
//! are given to a real SHACL engine by `tests/conformance/run_shacl.py`.

use gulliver::run_check_command;
use std::path::Path;

#[test]
fn every_case_gives_its_expected_verdict() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/conformance");
    let library = vec![
        dir.join("*.schema.yaml").to_string_lossy().into_owned(),
        dir.join("*.model.yaml").to_string_lossy().into_owned(),
    ];
    let mut cases = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".model.yaml") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let expect = text
            .lines()
            .next()
            .and_then(|l| l.strip_prefix("# expect: "))
            .unwrap_or_else(|| panic!("{name} must begin with `# expect: ok|violation`"));
        let id = text
            .lines()
            .find_map(|l| l.strip_prefix("id: "))
            .unwrap()
            .to_string();
        let verdict = run_check_command(Path::new(&format!("@{id}")), &library, &[]);
        match (expect, &verdict) {
            ("ok", Ok(_)) | ("violation", Err(_)) => {}
            ("ok", Err(d)) => panic!("{name}: expected a conforming model, got {d:?}"),
            ("violation", Ok(_)) => panic!("{name}: expected a violation, got none"),
            (other, _) => panic!("{name}: unknown expectation {other:?}"),
        }
        cases += 1;
    }
    assert!(cases >= 19, "only {cases} cases found");
}
