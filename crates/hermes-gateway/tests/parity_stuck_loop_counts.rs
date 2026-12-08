//! Parity tests for `gateway/stuck_loop_counts.py` @ a6d60ed, mirroring the
//! counter-file cases in upstream `tests/gateway/test_stuck_loop.py`.
//! The runner/session-store cases (`_suspend_stuck_loop_sessions`) belong to
//! `gateway.run_shutdown`, which is not ported.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::{Barrier, Mutex};
use std::thread;

use hermes_gateway::stuck_loop_counts::{
    clear_restart_failure_count, counts_path, increment_restart_failure_counts,
};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn seed(path: &Path, entries: &[(&str, i64)]) {
    let map: BTreeMap<&str, i64> = entries.iter().copied().collect();
    fs::write(path, serde_json::to_string(&map).unwrap()).unwrap();
}

fn read_counts(path: &Path) -> BTreeMap<String, i64> {
    let raw = fs::read_to_string(path).unwrap();
    serde_json::from_str::<serde_json::Value>(&raw)
        .unwrap()
        .as_object()
        .unwrap()
        .iter()
        .map(|(key, value)| (key.clone(), value.as_i64().unwrap()))
        .collect()
}

#[test]
fn counts_path_is_inside_active_hermes_home() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let td = tempfile::TempDir::new().unwrap();
    // SAFETY: serialized by ENV_LOCK; restored before the guard drops.
    unsafe { std::env::set_var("HERMES_HOME", td.path()) };
    let path = counts_path();
    unsafe { std::env::remove_var("HERMES_HOME") };
    assert_eq!(path, td.path().join(".restart_failure_counts"));
}

#[test]
fn increment_creates_file_and_drops_inactive_sessions() {
    let td = tempfile::TempDir::new().unwrap();
    let path = td.path().join(".restart_failure_counts");
    seed(&path, &[("session:gone", 5), ("session:a", 1)]);

    increment_restart_failure_counts(&path, ["session:a", "session:b"]);

    assert_eq!(
        read_counts(&path),
        BTreeMap::from([("session:a".to_string(), 2), ("session:b".to_string(), 1)])
    );
}

#[test]
fn three_restarts_count_to_three() {
    let td = tempfile::TempDir::new().unwrap();
    let path = td.path().join(".restart_failure_counts");
    for _ in 0..3 {
        increment_restart_failure_counts(&path, ["session:a"]);
    }
    assert_eq!(
        read_counts(&path),
        BTreeMap::from([("session:a".to_string(), 3)])
    );
}

#[test]
fn clear_removes_one_counter_and_ignores_unknown_key() {
    let td = tempfile::TempDir::new().unwrap();
    let path = td.path().join(".restart_failure_counts");
    seed(&path, &[("session:a", 2), ("session:b", 2)]);

    clear_restart_failure_count(&path, "session:a");
    assert_eq!(
        read_counts(&path),
        BTreeMap::from([("session:b".to_string(), 2)])
    );

    clear_restart_failure_count(&path, "session:unknown");
    assert_eq!(
        read_counts(&path),
        BTreeMap::from([("session:b".to_string(), 2)])
    );
}

#[test]
fn last_clear_removes_counter_file() {
    let td = tempfile::TempDir::new().unwrap();
    let path = td.path().join(".restart_failure_counts");
    seed(&path, &[("session:a", 2)]);

    clear_restart_failure_count(&path, "session:a");

    assert!(!path.exists(), "last clear must remove the counter file");
}

#[test]
fn missing_or_corrupt_file_is_not_written_by_clear() {
    let td = tempfile::TempDir::new().unwrap();
    let path = td.path().join(".restart_failure_counts");
    clear_restart_failure_count(&path, "session:a");
    assert!(!path.exists());

    fs::write(&path, "{not json").unwrap();
    clear_restart_failure_count(&path, "session:a");
    assert_eq!(fs::read_to_string(&path).unwrap(), "{not json");
}

#[test]
fn concurrent_clears_do_not_resurrect_counters() {
    // Each round starts with every session counted; all clears race after one
    // barrier. A read/modify/write pair outside the shared lock lets a late
    // writer restore counters already removed by another clear.
    for round in 0..24 {
        let td = tempfile::TempDir::new().unwrap();
        let path = td.path().join(".restart_failure_counts");
        let keys: Vec<String> = (0..12).map(|i| format!("session:{i}")).collect();
        let entries: Vec<(&str, i64)> = keys.iter().map(|k| (k.as_str(), 2)).collect();
        seed(&path, &entries);

        let path = &path;
        let barrier = Barrier::new(keys.len());
        thread::scope(|scope| {
            for key in &keys {
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    clear_restart_failure_count(path, key);
                });
            }
        });

        assert!(!path.exists(), "round {round}: stale counter resurrected");
        assert_eq!(
            fs::read_dir(td.path()).unwrap().count(),
            0,
            "round {round}: temp files left behind"
        );
    }
}
