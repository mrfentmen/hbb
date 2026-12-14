//! Parity tests for `gateway/restart_notice.py` @ a6d60ed.
//!
//! Upstream: `tests/gateway/test_planned_restart_marker_cli.py`
//! (`test_writer_stamps_the_marker_the_boot_pass_reads`) plus the
//! `planned_restart_marker_path` assertions in
//! `tests/gateway/test_home_shutdown_notice_lifecycle.py`. The reader belongs
//! to `gateway.run` (a separate ledger row), so these tests pin the writer's
//! half of the roundtrip: path, compact payload, flags and best-effort failure.

use std::fs;

use hermes_gateway::restart_notice::{
    planned_restart_marker_path_at, write_planned_restart_marker_at,
    PLANNED_RESTART_MARKER_FILENAME,
};
use serde_json::Value;

#[test]
fn writer_stamps_the_marker_the_boot_pass_reads() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let marker = planned_restart_marker_path_at(&home);

    assert_eq!(
        marker.file_name().unwrap().to_str().unwrap(),
        PLANNED_RESTART_MARKER_FILENAME
    );
    assert!(!marker.exists());

    write_planned_restart_marker_at(&home, true, false);

    let raw = fs::read_to_string(&marker).unwrap();
    // Upstream calls atomic_json_write(indent=None): compact, no trailing newline.
    assert!(!raw.ends_with('\n'), "{raw}");
    let payload: Value = serde_json::from_str(&raw).unwrap();
    assert!(payload["via_service"].as_bool().unwrap());
    assert!(!payload["detached"].as_bool().unwrap());
    assert!(
        payload["requested_at"].as_f64().is_some_and(|seconds| seconds > 0.0),
        "{payload}"
    );
}

#[test]
fn in_band_flags_and_overwrites_reach_the_same_marker() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let marker = planned_restart_marker_path_at(&home);

    write_planned_restart_marker_at(&home, false, true);
    let first: Value = serde_json::from_str(&fs::read_to_string(&marker).unwrap()).unwrap();
    assert!(!first["via_service"].as_bool().unwrap());
    assert!(first["detached"].as_bool().unwrap());

    // The CLI writer overwrites in place; a stale "detached" flag must not
    // survive a later CLI restart.
    write_planned_restart_marker_at(&home, true, false);
    let second: Value = serde_json::from_str(&fs::read_to_string(&marker).unwrap()).unwrap();
    assert!(second["via_service"].as_bool().unwrap());
    assert!(!second["detached"].as_bool().unwrap());
    assert!(!fs::read_dir(&home).unwrap().any(|entry| entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .ends_with(".tmp")));
}

#[test]
fn an_unwritable_home_costs_the_notice_not_the_restart() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("not-a-directory");
    fs::write(&home, b"occupied").unwrap();

    // Upstream catches every exception here; a panic would break stop().
    write_planned_restart_marker_at(&home, false, false);

    assert_eq!(fs::read_to_string(&home).unwrap(), "occupied");
    assert!(!planned_restart_marker_path_at(&home).exists());
}
