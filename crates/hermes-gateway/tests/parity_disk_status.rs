//! Parity tests for `gateway/disk_status.py` @ a6d60ed, mirroring upstream
//! `tests/gateway/test_disk_status.py` (NS-656). Synthetic byte counts reach
//! the port through `collect_disk_status_from_usage`, the Rust form of
//! upstream's monkeypatched `shutil.disk_usage`.

use hermes_gateway::disk_status::{
    classify_disk_pressure, collect_disk_status, collect_disk_status_from_usage,
};
use serde_json::{json, Value};

const GB: i64 = 1024; // MB per GB, as in the upstream fixtures.
const MB_BYTES: u64 = 1024 * 1024;
const GB_BYTES: u64 = 1024 * MB_BYTES;

fn assert_unknown(status: &Value) {
    assert_eq!(
        status,
        &json!({
            "pressure": "unknown",
            "total_mb": Value::Null,
            "free_mb": Value::Null,
            "used_percent": Value::Null,
        })
    );
}

#[test]
fn plentiful_disk_is_ok() {
    assert_eq!(classify_disk_pressure(Some(40 * GB), Some(100 * GB)), "ok");
}

#[test]
fn absolute_floor_is_critical_on_any_volume() {
    assert_eq!(classify_disk_pressure(Some(200), Some(500 * GB)), "critical");
}

#[test]
fn high_percent_with_low_headroom_is_critical() {
    assert_eq!(classify_disk_pressure(Some(800), Some(20 * GB)), "critical");
}

#[test]
fn high_percent_with_ample_headroom_is_not_critical() {
    assert_eq!(classify_disk_pressure(Some(20 * GB), Some(500 * GB)), "ok");
}

#[test]
fn low_free_is_elevated() {
    assert_eq!(classify_disk_pressure(Some(400), Some(4 * GB)), "elevated");
}

#[test]
fn elevated_percent_band() {
    assert_eq!(classify_disk_pressure(Some(2400), Some(20 * GB)), "elevated");
}

#[test]
fn elevated_percent_with_ample_headroom_is_ok() {
    assert_eq!(classify_disk_pressure(Some(50 * GB), Some(500 * GB)), "ok");
}

#[test]
fn missing_sample_is_unknown() {
    assert_eq!(classify_disk_pressure(None, None), "unknown");
}

#[test]
fn malformed_sample_is_unknown() {
    assert_eq!(classify_disk_pressure(Some(-5), Some(100)), "unknown");
    assert_eq!(classify_disk_pressure(Some(100), Some(0)), "unknown");
}

#[test]
fn reports_real_usage() {
    let dir = tempfile::tempdir().expect("temp dir");
    let status = collect_disk_status(Some(dir.path()));
    assert!(matches!(
        status["pressure"].as_str(),
        Some("ok" | "elevated" | "critical")
    ));
    assert!(status["total_mb"].as_u64().expect("total_mb") > 0);
    assert!(status["free_mb"].as_u64().is_some());
    let used = status["used_percent"].as_f64().expect("used_percent");
    assert!((0.0..=100.0).contains(&used));
}

#[test]
fn unreadable_filesystem_degrades_to_unknown() {
    let dir = tempfile::tempdir().expect("temp dir");
    let missing = dir.path().join("missing-volume");
    assert_unknown(&collect_disk_status(Some(&missing)));
}

#[test]
fn zero_total_degrades_to_unknown() {
    assert_unknown(&collect_disk_status_from_usage(0, 0, 0));
}

#[test]
fn synthetic_full_volume_is_critical() {
    let total = 10 * GB_BYTES;
    let free = 100 * MB_BYTES;
    let status = collect_disk_status_from_usage(total, total - free, free);
    assert_eq!(status["pressure"], "critical");
    assert_eq!(status["total_mb"], 10 * 1024u64);
    assert_eq!(status["free_mb"], 100u64);
    assert_eq!(status["used_percent"], 99.0);
}
