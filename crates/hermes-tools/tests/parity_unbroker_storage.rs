//! Parity oracles for `optional-skills/security/unbroker/scripts/storage.py` @ a6d60ed.
//!
//! Upstream ships no dedicated test for this module; the contract below is the
//! module's observable behavior plus its call sites (`ledger.py` holds
//! `locked()` across the read-modify-write and `append_jsonl`s the audit log;
//! `dossier.py`/`config.py`/`registry.py` persist via `write_json`; `report.py`
//! documents the local-json default).

use std::fs;

use hermes_tools::unbroker_storage::{
    acquire_lock, append_jsonl, ensure_dir, read_json, read_jsonl, write_json,
};

fn json_entries() -> serde_json::Value {
    serde_json::json!({"subject_id": "alice", "entries": [{"id": 1}]})
}

#[test]
fn ensure_dir_creates_nested_and_returns_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let nested = dir.path().join("a").join("b");
    let back = ensure_dir(&nested).expect("ensure_dir");
    assert_eq!(back, nested);
    assert!(nested.is_dir());
}

#[test]
fn write_then_read_json_roundtrip_with_trailing_newline() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("ledger.json");
    let value = json_entries();
    let written = write_json(&path, &value).expect("write_json");
    assert_eq!(written, path);

    let raw = fs::read_to_string(&path).expect("read file");
    assert!(raw.ends_with('\n'), "upstream appends a trailing newline");
    assert_eq!(read_json(&path).expect("read_json"), Some(value));
}

#[test]
fn read_json_missing_returns_none() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(read_json(&dir.path().join("nope.json")).expect("read"), None);
}

#[test]
fn read_json_malformed_errors() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("bad.json");
    fs::write(&path, b"{not json").expect("write");
    assert!(read_json(&path).is_err());
}

#[test]
fn write_json_drops_stale_age_sidecar_when_plaintext() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.json");
    let mut stale_name = path.file_name().unwrap().to_os_string();
    stale_name.push(".age");
    let stale = path.with_file_name(stale_name);
    fs::write(&stale, b"old").expect("write stale");
    write_json(&path, &json_entries()).expect("write_json");
    assert!(!stale.exists(), "encryption off drops stale ciphertext");
}

#[test]
fn append_and_read_jsonl_roundtrip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("audit.jsonl");
    assert_eq!(read_jsonl(&path).expect("read"), Vec::new());
    append_jsonl(&path, &serde_json::json!({"state": "a"})).expect("append");
    append_jsonl(&path, &serde_json::json!({"state": "b"})).expect("append");
    fs::write(&path, "\n".to_string() + &fs::read_to_string(&path).expect("read"))
        .expect("prepend blank");
    let rows = read_jsonl(&path).expect("read_jsonl");
    assert_eq!(
        rows,
        vec![
            serde_json::json!({"state": "a"}),
            serde_json::json!({"state": "b"}),
        ]
    );
}

#[test]
fn read_jsonl_malformed_line_errors() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("audit.jsonl");
    fs::write(&path, "{\"ok\": true}\nboom\n").expect("write");
    assert!(read_jsonl(&path).is_err());
}

#[test]
fn lock_acquire_holds_pid_and_releases_on_drop() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("ledger.json");
    let guard = acquire_lock(&target, 5.0, 30.0).expect("acquire");
    let pid: u32 = fs::read_to_string(guard.lock_path())
        .expect("read lock")
        .trim()
        .parse()
        .expect("pid");
    assert_eq!(pid, std::process::id());
    let lock = guard.lock_path().to_path_buf();
    drop(guard);
    assert!(!lock.exists(), "drop unlinks the lockfile");
    // Re-acquire after release.
    let guard = acquire_lock(&target, 5.0, 30.0).expect("re-acquire");
    assert!(guard.lock_path().exists());
}

#[test]
fn lock_second_acquire_times_out_with_upstream_message() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("ledger.json");
    let _held = acquire_lock(&target, 5.0, 3600.0).expect("acquire");
    let err = acquire_lock(&target, 0.2, 3600.0).expect_err("must time out");
    assert!(
        err.to_string().contains("could not acquire lock")
            && err.to_string().contains("within 0.2s"),
        "unexpected message: {err}"
    );
}

#[test]
fn lock_stale_lockfile_is_broken() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("ledger.json");
    let mut name = target.file_name().unwrap().to_os_string();
    name.push(".lock");
    let lock = target.with_file_name(name);
    fs::write(&lock, b"0").expect("plant stale lock");
    // Zero staleness: any pre-existing lock reads older than now on re-poll.
    let guard = acquire_lock(&target, 5.0, 0.0).expect("break stale");
    assert_eq!(guard.lock_path(), lock.as_path());
}
