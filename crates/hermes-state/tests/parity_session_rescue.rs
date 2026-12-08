//! Source-derived parity oracle for `session_rescue.py` @ a6d60ed.
//!
//! Tier: unit. Temp dirs exercise the real append path; messages are parsed
//! back so JSON key order is not treated as part of the contract.

use hermes_state::session_rescue::divert_session_transcript_jsonl;
use serde_json::{json, Value};

#[test]
fn empty_input_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let sessions = dir.path().join("sessions");

    assert_eq!(
        divert_session_transcript_jsonl("", &[json!({"content": "x"})], &sessions).unwrap(),
        None
    );
    assert_eq!(
        divert_session_transcript_jsonl("abc", &[], &sessions).unwrap(),
        None
    );
    assert!(!sessions.exists());
}

#[test]
fn appends_objects_and_strings_skipping_nulls() {
    let dir = tempfile::tempdir().unwrap();
    let sessions = dir.path().join("nested").join("sessions");
    let messages = vec![
        json!({"role": "user", "content": "hello"}),
        Value::Null,
        json!("plain string"),
    ];

    let path = divert_session_transcript_jsonl("  abc  ", &messages, &sessions)
        .unwrap()
        .expect("path");
    assert_eq!(path, sessions.join("abc.jsonl"));

    let lines: Vec<Value> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], json!({"role": "user", "content": "hello"}));
    assert_eq!(lines[1], json!({"content": "plain string"}));

    divert_session_transcript_jsonl("abc", &[json!({"content": "again"})], &sessions).unwrap();
    let lines: Vec<Value> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[2], json!({"content": "again"}));
}

#[test]
fn creates_missing_parent_directories() {
    let dir = tempfile::tempdir().unwrap();
    let sessions = dir.path().join("a").join("b").join("sessions");
    let path = divert_session_transcript_jsonl("abc", &[json!({"content": "x"})], &sessions)
        .unwrap()
        .expect("path");
    assert!(path.is_file());
}
