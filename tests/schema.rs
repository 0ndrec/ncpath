//! The files in `schema/` match what the binary prints, and its output
//! validates against them.

use serde_json::Value;
use std::process::Command;

const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/sample.nc");

fn stdout(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_ncpath"))
        .args(args)
        .output()
        .expect("ncpath runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn committed(kind: &str) -> Value {
    let path = format!("{}/schema/{kind}.schema.json", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&text).unwrap()
}

fn validator(kind: &str) -> jsonschema::Validator {
    jsonschema::validator_for(&committed(kind)).expect("schema compiles")
}

fn assert_valid(v: &jsonschema::Validator, value: &Value, what: &str) {
    let errors: Vec<String> = v.iter_errors(value).map(|e| e.to_string()).collect();
    assert!(errors.is_empty(), "{what}: {errors:#?}");
}

#[test]
fn committed_schemas_match_the_binary() {
    for kind in ["document", "record", "settings"] {
        let printed: Value = serde_json::from_str(&stdout(&["--print-schema", kind])).unwrap();
        assert_eq!(
            printed,
            committed(kind),
            "schema/{kind}.schema.json is out of date: cargo run -- --print-schema {kind} > schema/{kind}.schema.json"
        );
    }
}

#[test]
fn document_output_is_valid() {
    let v = validator("document");
    for args in [
        &[SAMPLE][..],
        &["--full-precision", SAMPLE],
        &["--pretty", SAMPLE],
    ] {
        let doc: Value = serde_json::from_str(&stdout(args)).unwrap();
        assert_valid(&v, &doc, &format!("{args:?}"));
    }
}

#[test]
fn every_ndjson_record_is_valid() {
    let v = validator("record");
    for (i, line) in stdout(&["--ndjson", SAMPLE]).lines().enumerate() {
        let record: Value = serde_json::from_str(line).unwrap();
        assert_valid(&v, &record, &format!("line {}", i + 1));
    }
}

#[test]
fn default_settings_are_valid() {
    let settings: Value = serde_json::from_str(&stdout(&["--print-settings"])).unwrap();
    assert_valid(&validator("settings"), &settings, "settings");
}
