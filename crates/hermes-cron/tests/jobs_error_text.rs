//! PARITY: `cron/jobs_error_text.py` and
//! `tests/cron/test_cron_jobs_error_redaction.py` @ a6d60ed.
//!
//! Error text written to `jobs.json` / `executions.db` is scrubbed and bounded
//! before it reaches disk. The key is built at runtime so no token-shaped
//! literal sits in the tree.

use hermes_cron::{
    sanitize_persisted_error, sanitize_persisted_error_with, scrub_retained_stamps,
    MAX_PERSISTED_ERROR_CHARS, REDACTION_FAILED_PLACEHOLDER,
};
use serde_json::json;

fn provider_key() -> String {
    format!("sk-{}-{}", "or-v1", "a1b2c3d4".repeat(8))
}

#[test]
fn persisted_provider_error_is_redacted_but_diagnosis_survives() {
    let key = provider_key();
    let error = format!("HTTP 401: invalid key {key} (Key limit exceeded)");
    let stored = sanitize_persisted_error(Some(&error)).expect("error recorded");

    assert!(!stored.contains(&key), "credential persisted: {stored}");
    assert!(!stored.contains("a1b2c3d4a1b2c3d4"), "token body persisted");
    assert!(stored.contains("Key limit exceeded"), "diagnosis lost");
    assert!(stored.contains("HTTP 401"), "non-secret context lost");
}

#[test]
fn ordinary_error_and_absent_error_are_unchanged() {
    assert_eq!(sanitize_persisted_error(None), None);
    assert_eq!(sanitize_persisted_error(Some("")), Some(String::new()));
    assert_eq!(
        sanitize_persisted_error(Some("Connection timed out")),
        Some("Connection timed out".to_string())
    );
}

#[test]
fn persisted_error_is_capped_at_2000_characters() {
    assert_eq!(MAX_PERSISTED_ERROR_CHARS, 2000);
    let stored = sanitize_persisted_error(Some(&"x".repeat(50_000))).expect("error recorded");
    assert_eq!(stored.chars().count(), MAX_PERSISTED_ERROR_CHARS);

    let unicode = sanitize_persisted_error(Some(&"é".repeat(2100))).expect("error recorded");
    assert_eq!(unicode.chars().count(), MAX_PERSISTED_ERROR_CHARS);
}

#[test]
fn url_credentials_in_error_are_redacted() {
    let error = "GET https://user:secret@api.example.com/v1?access_token=plainvalue123 -> 401";
    let stored = sanitize_persisted_error(Some(error)).expect("error recorded");

    assert!(!stored.contains("plainvalue123"), "query value persisted");
    assert!(
        !stored.contains("secret@api.example.com"),
        "password persisted"
    );
    assert!(stored.contains("api.example.com"), "host lost");
    assert!(
        stored.contains("access_token=***"),
        "redaction marker missing"
    );
}

#[test]
fn private_key_block_is_not_persisted() {
    let kind = "RSA";
    let begin = format!("-----BEGIN {kind} PRIVATE KEY-----");
    let end = format!("-----END {kind} PRIVATE KEY-----");
    let error = format!("{begin}\nabcdef123456\n{end}");
    let stored = sanitize_persisted_error(Some(&error)).expect("error recorded");
    assert!(!stored.contains("abcdef123456"));
    assert!(stored.contains("[REDACTED PRIVATE KEY]"));
}

#[test]
fn redactor_failure_stores_placeholder_not_raw_text() {
    let key = provider_key();
    let error = format!("HTTP 401: invalid key {key} (Key limit exceeded)");
    let stored = sanitize_persisted_error_with(Some(&error), |_| Err::<String, ()>(()))
        .expect("error recorded");

    assert_eq!(stored, REDACTION_FAILED_PLACEHOLDER);
    assert!(!stored.contains(&key));
}

#[test]
fn retained_sticky_stamps_are_scrubbed_on_rewrite() {
    let key = provider_key();
    let error = format!("HTTP 401: invalid key {key} (Key limit exceeded)");
    let mut job = json!({
        "last_status": "ok",
        "last_failure": {"at": "2026-01-01T00:00:00+00:00", "detail": error},
        "last_fire_error": {"at": "2026-01-01T00:00:00+00:00", "detail": error},
        "orphan": {"detail": error},
    })
    .as_object()
    .unwrap()
    .clone();

    scrub_retained_stamps(&mut job);

    for field in ["last_failure", "last_fire_error"] {
        let detail = job[field]["detail"].as_str().expect("detail text");
        assert!(!detail.contains(&key), "{field} kept the credential");
        assert!(
            detail.contains("Key limit exceeded"),
            "{field} lost diagnosis"
        );
    }
    assert_eq!(job["last_status"], "ok");
    assert_eq!(
        job["orphan"]["detail"],
        json!(error),
        "other stamps untouched"
    );
}
