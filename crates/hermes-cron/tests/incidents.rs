//! Parity tests for `cron/incidents.py` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_cron_incidents.py` and
//! `tests/cron/test_cron_incidents_resolve.py`. Every case uses a real ledger
//! file under a temp `HERMES_HOME`-shaped directory; no fixture-backed
//! success path. Executable check deferred to CI (RULES §0.1).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use hermes_cron::incidents::{
    classify_failure_type, error_signature, redact_error, sha256_hex, IncidentStore,
    INCIDENT_STATES, MAX_ERROR_CHARS,
};

fn ledger() -> (tempfile::TempDir, PathBuf) {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("cron").join("incidents.jsonl");
    (home, path)
}

fn stamp(value: &str) -> chrono::DateTime<chrono::FixedOffset> {
    chrono::DateTime::parse_from_rfc3339(value).unwrap()
}

#[test]
fn sha256_matches_the_standard_vector() {
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(error_signature("job-1", "boom").len(), 12);
}

#[test]
fn failure_type_classification_follows_upstream_priority() {
    let cases = [
        ("delivery failed for telegram chat", "delivery"),
        ("Provider read timed out after 60s", "timeout"),
        ("authentication failed: invalid API key", "auth"),
        ("HTTP 429: rate limit exceeded", "rate_limit"),
        ("configuration validation blocked the run", "config"),
        ("script exited with code 1", "script"),
        ("agent crashed mid-conversation", "agent"),
        ("something completely unexpected happened", "unknown"),
        ("", "unknown"),
        ("status 4290 is not a rate limit code", "rate_limit"),
    ];
    for (error, expected) in cases {
        assert_eq!(classify_failure_type(error), expected, "error: {error}");
    }
}

#[test]
fn signature_dedups_normalized_case_whitespace_and_durations() {
    let first = error_signature("job-1", "Provider timeout: read timed out");
    let normalized = error_signature("job-1", "PROVIDER TIMEOUT: read timed out   ");
    assert_eq!(first, normalized);

    let changed = error_signature("job-1", "provider rate limit 429");
    assert_ne!(first, changed);
    let other_job = error_signature("job-2", "Provider timeout: read timed out");
    assert_ne!(first, other_job);

    let stall = |secs: u32| format!("Cron job 'x' idle for {secs}s (limit 600s) — last activity");
    assert_eq!(
        error_signature("job-1", &stall(601)),
        error_signature("job-1", &stall(604))
    );
    // Status codes are not durations: they still change the signature.
    assert_ne!(
        error_signature("job-1", "HTTP 429 rate limit"),
        error_signature("job-1", "HTTP 430 rate limit")
    );
}

#[test]
fn new_failure_creates_detected_incident_and_same_signature_dedups() {
    let (_home, path) = ledger();
    let store = IncidentStore::new(&path);

    let (id, is_new) = store
        .upsert_incident("job-1", "Provider timeout: read timed out", None, None)
        .unwrap();
    assert!(is_new);
    assert!(id.starts_with("job-1_"));
    let row = store.get_incident(&id).unwrap().unwrap();
    assert_eq!(row.job_id, "job-1");
    assert_eq!(row.state, "detected");
    assert_eq!(row.failure_type, "timeout");
    assert_eq!(row.first_seen_at, row.last_seen_at);
    assert_eq!(row.acked_at, None);
    assert_eq!(row.alerted_at, None);
    assert_eq!(row.closed_at, None);
    assert_eq!(store.count_incidents(None).unwrap(), 1);
    assert!(path.is_file(), "missing ledger must be created lazily");

    let (same, again) = store
        .upsert_incident("job-1", "PROVIDER TIMEOUT: read timed out   ", None, None)
        .unwrap();
    assert_eq!(same, id);
    assert!(!again);
    assert_eq!(store.count_incidents(None).unwrap(), 1);
    assert_eq!(store.get_incident(&id).unwrap().unwrap().state, "detected");

    let (changed, is_new) = store
        .upsert_incident("job-1", "provider rate limit 429", None, None)
        .unwrap();
    assert_ne!(changed, id);
    assert!(is_new);
    assert_eq!(store.count_incidents(None).unwrap(), 2);
}

#[test]
fn explicit_failure_type_output_file_and_redaction_are_persisted() {
    let (_home, path) = ledger();
    let store = IncidentStore::new(&path);
    let secret = concat!("ghp_", "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghij");

    let (id, _) = store
        .upsert_incident(
            "job-1",
            &format!("failed: {secret} boom token=sk-abcdefghijklmnop"),
            None,
            Some("/tmp/cron-output.txt"),
        )
        .unwrap();
    let row = store.get_incident(&id).unwrap().unwrap();
    assert!(!row.error.contains(secret), "{}", row.error);
    assert!(!row.error.contains("sk-abcdefghijklmnop"), "{}", row.error);
    assert!(row.error.contains("boom"), "{}", row.error);
    assert_eq!(row.output_file.as_deref(), Some("/tmp/cron-output.txt"));

    let (typed, _) = store
        .upsert_incident("job-2", "boom", Some("delivery"), Some("out"))
        .unwrap();
    let typed = store.get_incident(&typed).unwrap().unwrap();
    assert_eq!(typed.failure_type, "delivery");
    assert_eq!(typed.output_file.as_deref(), Some("out"));

    let (empty_kind, _) = store
        .upsert_incident("job-3", "boom", Some(""), None)
        .unwrap();
    assert_eq!(
        store
            .get_incident(&empty_kind)
            .unwrap()
            .unwrap()
            .failure_type,
        "unknown"
    );
}

#[test]
fn error_is_bounded_to_max_error_chars() {
    let long = "x".repeat(2000);
    let redacted = redact_error(&long);
    assert_eq!(redacted.chars().count(), MAX_ERROR_CHARS);

    let (_home, path) = ledger();
    let store = IncidentStore::new(&path);
    let (id, _) = store.upsert_incident("job-1", &long, None, None).unwrap();
    assert!(
        store
            .get_incident(&id)
            .unwrap()
            .unwrap()
            .error
            .chars()
            .count()
            <= MAX_ERROR_CHARS
    );
}

#[test]
fn lifecycle_transitions_and_ack_are_terminal_only_for_closed() {
    let (_home, path) = ledger();
    let store = IncidentStore::new(&path);
    let (id, _) = store.upsert_incident("job-1", "boom", None, None).unwrap();

    assert!(store.set_incident_state(&id, "alerted").unwrap());
    let row = store.get_incident(&id).unwrap().unwrap();
    assert_eq!(row.state, "alerted");
    assert!(row.alerted_at.is_some());
    // Re-alerting restarts the window; it is never a no-op.
    assert!(store.set_incident_state(&id, "alerted").unwrap());

    assert!(store.set_incident_state(&id, "closed").unwrap());
    let row = store.get_incident(&id).unwrap().unwrap();
    assert_eq!(row.state, "closed");
    assert!(row.acked_at.is_some() && row.closed_at.is_some());

    assert!(!store.set_incident_state(&id, "alerted").unwrap());
    assert!(!store.set_incident_state(&id, "closed").unwrap());
    assert!(!store.ack_incident(&id).unwrap());
    assert!(!store.set_incident_state(&id, "bogus").unwrap());
    assert!(!store.set_incident_state("missing", "closed").unwrap());
    assert!(store.list_incidents(Some("bogus")).unwrap().is_empty());
    assert_eq!(store.count_incidents(Some("bogus")).unwrap(), 0);
    assert_eq!(store.count_incidents(Some("closed")).unwrap(), 1);
    assert_eq!(INCIDENT_STATES.len(), 4);
}

#[test]
fn ack_survives_a_same_signature_refresh() {
    let (_home, path) = ledger();
    let store = IncidentStore::new(&path);
    let (id, _) = store
        .upsert_incident("job-1", "same failure text", None, None)
        .unwrap();
    assert!(store.ack_incident(&id).unwrap());

    let (same, is_new) = store
        .upsert_incident("job-1", "SAME FAILURE TEXT", None, None)
        .unwrap();
    assert_eq!(same, id);
    assert!(!is_new);
    assert_eq!(store.get_incident(&id).unwrap().unwrap().state, "closed");
    assert!(store.get_incident("nope").unwrap().is_none());
}

#[test]
fn recovery_resolves_open_incidents_and_a_repeat_reopens_them() {
    let (_home, path) = ledger();
    let store = IncidentStore::new(&path);
    let (id, _) = store
        .upsert_incident("job-1", "provider 503", None, None)
        .unwrap();
    store.set_incident_state(&id, "alerted").unwrap();
    let (other, _) = store
        .upsert_incident("job-2", "provider 503", None, None)
        .unwrap();

    assert_eq!(store.close_incidents_for_recovered_job("job-1").unwrap(), 1);
    let row = store.get_incident(&id).unwrap().unwrap();
    assert_eq!(row.state, "resolved");
    assert!(row.closed_at.is_some());
    assert_eq!(
        store.get_incident(&other).unwrap().unwrap().state,
        "detected"
    );
    assert_eq!(store.count_incidents(Some("resolved")).unwrap(), 1);

    let (same, reopened) = store
        .upsert_incident("job-1", "provider 503", None, None)
        .unwrap();
    assert_eq!(same, id);
    assert!(reopened);
    let row = store.get_incident(&id).unwrap().unwrap();
    assert_eq!(row.state, "detected");
    assert_eq!(row.closed_at, None);
    assert_eq!(row.alerted_at, None);

    let (acked, _) = store
        .upsert_incident("job-1", "known flaky", None, None)
        .unwrap();
    assert!(store.ack_incident(&acked).unwrap());
    assert_eq!(store.close_incidents_for_recovered_job("job-1").unwrap(), 0);
    let (same, reopened) = store
        .upsert_incident("job-1", "known flaky", None, None)
        .unwrap();
    assert_eq!(same, acked);
    assert!(!reopened);
    assert_eq!(store.get_incident(&acked).unwrap().unwrap().state, "closed");
}

#[test]
fn listing_orders_by_instant_across_dst_fall_back() {
    let (_home, path) = ledger();
    let earlier = stamp("2026-11-01T01:50:00-04:00");
    let later = stamp("2026-11-01T01:10:00-05:00");
    let index = AtomicUsize::new(0);
    let stamps = [earlier, later];
    let store = IncidentStore::with_clock(path.clone(), move || {
        stamps[index.fetch_add(1, Ordering::Relaxed)].clone()
    });

    let (first, _) = store
        .upsert_incident("job-1", "first failure", None, None)
        .unwrap();
    let (second, _) = store
        .upsert_incident("job-2", "second failure", None, None)
        .unwrap();
    let ids: Vec<String> = store
        .list_incidents(None)
        .unwrap()
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(
        ids,
        vec![second, first],
        "01:10-05:00 is later than 01:50-04:00"
    );
}

#[test]
fn ledger_survives_reopen_and_keeps_all_rows() {
    let (_home, path) = ledger();
    let (id, _) = IncidentStore::new(&path)
        .upsert_incident("job-1", "boom", None, None)
        .unwrap();
    let reopened = IncidentStore::new(&path);
    assert_eq!(reopened.count_incidents(None).unwrap(), 1);
    assert_eq!(
        reopened.get_incident(&id).unwrap().unwrap().state,
        "detected"
    );
}
