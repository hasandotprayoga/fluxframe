//! Schema parity (PRD §5, M2 gate): every fixture in packages/schema/fixtures
//! must be accepted/rejected by the JSON Schema and by the Rust validator
//! exactly as recorded in manifest.json.

use std::path::{Path, PathBuf};

use fluxframe_core::{load_composition, IssueKind, Limits, LoadError};
use serde_json::Value;

fn pkg() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/schema")
}

fn read_json(p: &Path) -> Value {
    let bytes = std::fs::read(p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("parse {}: {e}", p.display()))
}

/// ("valid" | "parse" | "invalid" | "asset", reported JSON paths)
fn rust_outcome(path: &Path) -> (&'static str, Vec<String>) {
    match load_composition(path, &Limits::default()) {
        Ok(_) => ("valid", vec![]),
        Err(LoadError::Parse { path, .. }) => ("parse", vec![path]),
        Err(LoadError::Invalid(issues)) => {
            let kind = if issues.iter().all(|i| i.kind == IssueKind::Asset) {
                "asset"
            } else {
                "invalid"
            };
            (kind, issues.into_iter().map(|i| i.path).collect())
        }
        Err(e) => panic!("{}: unexpected error {e}", path.display()),
    }
}

#[test]
fn schema_is_valid_draft_2020_12() {
    let schema = read_json(&pkg().join("composition.v1.schema.json"));
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    jsonschema::draft202012::new(&schema).expect("schema compiles");
}

#[test]
fn fixtures_match_schema_and_rust_expectations() {
    let schema = read_json(&pkg().join("composition.v1.schema.json"));
    let validator = jsonschema::draft202012::new(&schema).expect("schema compiles");
    let manifest = read_json(&pkg().join("fixtures/manifest.json"));
    let fixtures = manifest["fixtures"].as_array().expect("fixtures array");
    assert!(fixtures.len() >= 50, "fixture suite unexpectedly small");

    let mut failures = Vec::new();
    for f in fixtures {
        let file = f["file"].as_str().expect("file");
        let path = pkg().join("fixtures").join(file);
        let instance = read_json(&path);

        let want_schema = f["schema"].as_bool().expect("schema bool");
        let got_schema = validator.is_valid(&instance);
        if got_schema != want_schema {
            let errs: Vec<String> = validator
                .iter_errors(&instance)
                .map(|e| format!("{} at {}", e, e.instance_path()))
                .collect();
            failures.push(format!(
                "{file}: schema valid={got_schema}, expected {want_schema}; {errs:?}"
            ));
        }

        let want_rust = f["rust"].as_str().expect("rust kind");
        let (got_rust, paths) = rust_outcome(&path);
        if got_rust != want_rust {
            failures.push(format!(
                "{file}: rust {got_rust} {paths:?}, expected {want_rust}"
            ));
        }
        if let Some(want_path) = f["path"].as_str() {
            if !paths.iter().any(|p| p == want_path) {
                failures.push(format!(
                    "{file}: rust paths {paths:?} do not include {want_path}"
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} parity failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
