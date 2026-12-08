//! Parity tests for `gateway/status_pid_records.py` @ a6d60ed.
//!
//! Mirrors the upstream strict-identity cases: a missing, stale or recycled PID
//! file must drop out beside a held lock; a garbled PID file, a malformed record
//! and a PID naming another live instance must stay in the comparison so the
//! caller fails closed. The live-process probes are supplied here as test
//! doubles — upstream monkeypatches `status._pid_exists` and
//! `status._get_process_start_time` the same way.

use std::fs;

use hermes_gateway::status_pid_records::{pid_from_record, read_pid_record, strict_identity_records};
use serde_json::{json, Value};

fn record(pid: i64, start_time: f64) -> Value {
    json!({
        "pid": pid,
        "start_time": start_time,
        "kind": "hermes-gateway",
    })
}

fn absent(_pid: i64) -> bool {
    false
}

fn live(_pid: i64) -> bool {
    true
}

fn no_start_time(_pid: i64) -> Option<f64> {
    None
}

fn write(path: &std::path::Path, value: &Value) {
    fs::write(path, serde_json::to_string(value).unwrap()).unwrap();
}

#[test]
fn missing_pid_file_resolves_from_the_lock_record() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("gateway.pid");
    let lock = record(123, 10.0);

    let records = strict_identity_records(&path, Some(&lock), false, &live, &no_start_time);

    assert_eq!(records, vec![Some(lock)]);
}

#[test]
fn stale_pid_file_from_the_replaced_gateway_drops_out() {
    // #143331: the replaced gateway left its own PID and earlier start time.
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("gateway.pid");
    write(&path, &record(999, 9.5));
    let lock = record(123, 10.0);

    let records = strict_identity_records(&path, Some(&lock), true, &absent, &no_start_time);

    assert_eq!(records, vec![Some(lock)]);
}

#[test]
fn stale_pid_recycled_by_a_live_process_drops_out() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("gateway.pid");
    write(&path, &record(999, 9.5));
    let lock = record(123, 10.0);
    let recycled_start = |pid: i64| (pid == 999).then_some(20.0);

    let records = strict_identity_records(&path, Some(&lock), true, &live, &recycled_start);

    assert_eq!(records, vec![Some(lock)]);
}

#[test]
fn pid_file_naming_another_live_instance_keeps_both_records() {
    // A live PID with the recorded start time is a rival gateway, not a
    // leftover: the caller must see both records and abort on the mismatch.
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("gateway.pid");
    let pid = record(999, 9.5);
    write(&path, &pid);
    let lock = record(123, 10.0);
    let same_start = |pid: i64| (pid == 999).then_some(9.5);

    let records = strict_identity_records(&path, Some(&lock), true, &live, &same_start);

    assert_eq!(records, vec![Some(pid), Some(lock)]);
}

#[test]
fn pid_file_claiming_the_lock_start_time_keeps_both_records() {
    // Same start time under another PID is garbled state, not a previous
    // gateway: it must reach the strict comparison even when the PID is gone.
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("gateway.pid");
    let pid = record(999, 10.0);
    write(&path, &pid);
    let lock = record(123, 10.0);

    let records = strict_identity_records(&path, Some(&lock), true, &absent, &no_start_time);

    assert_eq!(records, vec![Some(pid), Some(lock)]);
}

#[test]
fn start_time_drift_within_tolerance_is_the_same_instance() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("gateway.pid");
    let pid = record(999, 9.9995);
    write(&path, &pid);
    let lock = record(123, 10.0);

    let within = strict_identity_records(&path, Some(&lock), true, &absent, &no_start_time);
    assert_eq!(within, vec![Some(pid.clone()), Some(lock.clone())]);

    let beyond = record(999, 9.99);
    write(&path, &beyond);
    let records = strict_identity_records(&path, Some(&lock), true, &absent, &no_start_time);
    assert_eq!(records, vec![Some(lock)]);
}

#[test]
fn missing_or_malformed_start_times_keep_both_records() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("gateway.pid");
    let lock = record(123, 10.0);

    let no_times = json!({ "pid": 999 });
    write(&path, &no_times);
    assert_eq!(
        strict_identity_records(&path, Some(&lock), true, &absent, &no_start_time),
        vec![Some(no_times), Some(lock.clone())]
    );

    let junk = json!({ "pid": 999, "start_time": "not a time" });
    write(&path, &junk);
    assert_eq!(
        strict_identity_records(&path, Some(&lock), true, &absent, &no_start_time),
        vec![Some(junk), Some(lock.clone())]
    );

    let pid = record(999, 9.5);
    write(&path, &pid);
    let no_lock_time = json!({ "pid": 123 });
    assert_eq!(
        strict_identity_records(&path, Some(&no_lock_time), true, &absent, &no_start_time),
        vec![Some(pid), Some(no_lock_time)]
    );
}

#[test]
fn malformed_pid_file_keeps_a_falsy_record_slot() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("gateway.pid");
    fs::write(&path, "not a record").unwrap();
    let lock = record(123, 10.0);

    let records = strict_identity_records(&path, Some(&lock), true, &absent, &no_start_time);

    assert_eq!(records.len(), 2);
    assert!(records[0].is_none());
    assert_eq!(records[1], Some(lock));
}

#[test]
fn pid_file_reader_accepts_bare_pids_and_rejects_rubbish() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("gateway.pid");

    fs::write(&path, " 4242 \n").unwrap();
    assert_eq!(read_pid_record(&path), Some(json!({ "pid": 4242 })));

    // utf-8-sig, as upstream's reader.
    fs::write(&path, "\u{feff}{\"pid\": 7, \"start_time\": 1.5}").unwrap();
    assert_eq!(read_pid_record(&path), Some(json!({ "pid": 7, "start_time": 1.5 })));

    fs::write(&path, "12.0").unwrap();
    assert_eq!(read_pid_record(&path), None);
}

#[test]
fn pid_from_record_matches_python_int_coercion() {
    assert_eq!(pid_from_record(Some(&json!({ "pid": "007" }))), Some(7));
    assert_eq!(pid_from_record(Some(&json!({ "pid": 12.9 }))), Some(12));
    assert_eq!(pid_from_record(Some(&json!({ "pid": true }))), Some(1));
    assert_eq!(pid_from_record(Some(&json!({ "pid": "x" }))), None);
    assert_eq!(pid_from_record(Some(&json!({ "other": 1 }))), None);
    assert_eq!(pid_from_record(None), None);
}
