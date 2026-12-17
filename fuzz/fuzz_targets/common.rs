//! What every target checks: the pipeline either refuses with an error or
//! gives a document that validates against the published schema, and an
//! NDJSON stream whose records validate too and carry the same segments.
//! A panic is a finding.

use ncpath::json::{SchemaKind, schema};
use ncpath::settings::Settings;
use serde_json::Value;
use std::sync::OnceLock;

fn validator(kind: SchemaKind) -> jsonschema::Validator {
    let value = serde_json::to_value(schema(kind)).unwrap();
    jsonschema::validator_for(&value).expect("schema compiles")
}

fn check(v: &jsonschema::Validator, value: &Value, what: &str) {
    if let Some(e) = v.iter_errors(value).next() {
        panic!("{what} does not match its schema: {e}\n{value}");
    }
}

pub fn run(source: &str, settings: &Settings, digits: Option<u32>) {
    static DOCUMENT: OnceLock<jsonschema::Validator> = OnceLock::new();
    static RECORD: OnceLock<jsonschema::Validator> = OnceLock::new();
    let document = DOCUMENT.get_or_init(|| validator(SchemaKind::Document));
    let record = RECORD.get_or_init(|| validator(SchemaKind::Record));
    let Ok((doc, ndjson)) = ncpath::with_parts(source, settings, digits, |p| {
        let mut lines = Vec::new();
        p.write_ndjson(&mut lines)
            .expect("NDJSON is written to memory");
        (p.document(), lines)
    }) else {
        return;
    };
    let text = serde_json::to_string(&doc).expect("the document serializes");
    let value: Value = serde_json::from_str(&text).expect("the document is JSON");
    check(document, &value, "the document");

    // The stream: every record but the segments against the schema (the
    // segments were checked in the document), and the segments equal to
    // the document's, in order.
    let segments = value["segments"].as_array().expect("segments");
    let mut next = 0;
    let mut count = 0;
    for line in String::from_utf8(ndjson).expect("NDJSON is UTF-8").lines() {
        let mut v: Value = serde_json::from_str(line).expect("each line is JSON");
        count += 1;
        if v["type"] == "segment" {
            v.as_object_mut().unwrap().remove("type");
            assert_eq!(Some(&v), segments.get(next), "NDJSON segment {next}");
            next += 1;
        } else {
            check(record, &v, "an NDJSON line");
        }
    }
    assert_eq!(next, segments.len(), "NDJSON has every segment");
    let records = doc.findings.len() + doc.skipped.len() + doc.diagnostics.len();
    assert_eq!(
        count,
        next + records + 2,
        "NDJSON has the document's records"
    );
}
