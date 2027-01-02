// SPDX-License-Identifier: MIT OR Apache-2.0
//! The host rules against the answers of the TypeScript engine they were
//! ported from. `tests/data/host_parity.json` is written by that engine's
//! own test suite (prep-workspace, `npm run addon:parity:sync`); every case
//! is a document, the client's capabilities, a level, and the result the
//! TypeScript engine gave. The two must agree on every value.

use rs_office_a11y::host;
use serde_json::Value;

fn differences(path: &str, want: &Value, got: &Value, out: &mut Vec<String>) {
    match (want, got) {
        (Value::Object(a), Value::Object(b)) => {
            let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
            keys.sort();
            keys.dedup();
            for key in keys {
                match (a.get(key), b.get(key)) {
                    (Some(x), Some(y)) => differences(&format!("{path}.{key}"), x, y, out),
                    (Some(x), None) => out.push(format!("{path}.{key}: missing, expected {x}")),
                    (None, Some(y)) => out.push(format!("{path}.{key}: unexpected {y}")),
                    (None, None) => {},
                }
            }
        },
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                out.push(format!("{path}: {} items, expected {}", b.len(), a.len()));
            }
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                differences(&format!("{path}[{i}]"), x, y, out);
            }
        },
        (Value::Number(a), Value::Number(b)) if a.as_f64() == b.as_f64() => {},
        (a, b) if a == b => {},
        (a, b) => out.push(format!("{path}: {b}, expected {a}")),
    }
}

#[test]
fn the_rust_engine_answers_as_the_typescript_engine_does() {
    let text = include_str!("data/host_parity.json");
    let golden: Value = serde_json::from_str(text).expect("the corpus is JSON");
    let cases = golden["cases"].as_array().expect("cases");
    assert!(cases.len() > 100, "the corpus is the full one");
    let mut failed = Vec::new();
    let mut findings = 0usize;
    for case in cases {
        let name = case["name"].as_str().unwrap_or("?");
        let got = host::check_json(
            &case["doc"].to_string(),
            &case["capabilities"].to_string(),
            case["level"].as_str().unwrap_or("AA"),
        );
        let got: Value = match got {
            Ok(json) => serde_json::from_str(&json).expect("the result is JSON"),
            Err(e) => {
                failed.push(format!("{name}: {e}"));
                continue;
            },
        };
        findings += got["findings"].as_array().map_or(0, Vec::len);
        let mut out = Vec::new();
        differences("", &case["expected"], &got, &mut out);
        if !out.is_empty() {
            failed.push(format!(
                "{name}:\n    {}",
                out.iter()
                    .take(6)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n    ")
            ));
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {} cases differ:\n{}",
        failed.len(),
        cases.len(),
        failed
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(findings > 1_000, "the corpus produced {findings} findings");
}

#[test]
fn a_request_that_cannot_be_read_is_an_error_with_a_code() {
    let caps = r#"{"write":{}}"#;
    assert_eq!(host::check_json("not json", caps, "AA").unwrap_err().code, "INVALID_ARGUMENT");
    assert_eq!(
        host::check_json(r#"{"schema":99}"#, caps, "AA")
            .unwrap_err()
            .code,
        "SCHEMA_MISMATCH"
    );
    let empty = r#"{"schema":1,"host":"word","kind":"document","fileName":"a","properties":{"title":{"state":"missing"},"language":{"state":"missing"}},"nodes":[]}"#;
    assert_eq!(host::check_json(empty, caps, "A").unwrap_err().code, "INVALID_ARGUMENT");
    assert!(host::check_json(empty, caps, "AA").is_ok());
    assert_eq!(host::rule_ids().len(), 16);
}
