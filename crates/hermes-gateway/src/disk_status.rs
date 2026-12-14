//! Disk-usage rollup for `/api/status`.
//!
//! PARITY: `gateway/disk_status.py` @ a6d60ed (whole module, lines 1-60).
//!
//! Companion to `readiness`: a hosted agent can fill its data volume (SQLite
//! writes failing, config saves lost) while its dashboard looks healthy.
//! Sampled live via one `statvfs` call, so there is no `sampled_at`. The status
//! endpoint is unauthenticated: only coarse numbers (MB, one-decimal percent)
//! and an enum leave this module. Best-effort: an unreadable filesystem
//! degrades to `pressure="unknown"` rather than raising into the endpoint.
//!
//! TRANSLATION NOTE: upstream takes `Any` and rejects strings, bools and
//! negatives via `_nonneg_int`; here `Option<i64>` makes a missing sample
//! explicit and negatives are rejected in the classifier itself. Upstream's
//! `shutil.disk_usage` is [`readiness::disk_usage`], the same statvfs sampling
//! (total = `f_blocks`, free = `f_bavail`).

use std::path::Path;

use hermes_constants::get_hermes_home;
use serde_json::{json, Value};

use crate::readiness;

/// PARITY: `_BYTES_PER_MB` (upstream line 27).
const BYTES_PER_MB: u64 = 1024 * 1024;

/// PARITY: `_PRESSURE_TIERS` (upstream lines 23-26), worst first.
const PRESSURE_TIERS: [(&str, i64, f64, i64); 2] = [
    ("critical", 256, 95.0, 1024),
    ("elevated", 512, 85.0, 4096),
];

/// PARITY: `classify_disk_pressure` (upstream lines 30-40).
pub fn classify_disk_pressure(free_mb: Option<i64>, total_mb: Option<i64>) -> &'static str {
    let (free, total) = match (free_mb, total_mb) {
        (Some(free), Some(total)) if free >= 0 && total > 0 => (free, total),
        _ => return "unknown",
    };
    let used_percent = (1.0 - free as f64 / total as f64) * 100.0;
    for &(level, free_floor, percent_floor, headroom) in &PRESSURE_TIERS {
        if free < free_floor || (used_percent >= percent_floor && free < headroom) {
            return level;
        }
    }
    "ok"
}

/// Upstream's initial `status` dict (line 46) and every failure arm.
fn unknown_disk_status() -> Value {
    json!({
        "pressure": "unknown",
        "total_mb": Value::Null,
        "free_mb": Value::Null,
        "used_percent": Value::Null,
    })
}

/// PARITY: `collect_disk_status` after the `disk_usage` call (upstream lines
/// 55-59). Takes real sampled bytes — the Rust form of upstream's
/// monkeypatched `shutil.disk_usage` in tests.
pub fn collect_disk_status_from_usage(total: u64, used: u64, free: u64) -> Value {
    if total == 0 {
        return unknown_disk_status();
    }
    let total_mb = total / BYTES_PER_MB;
    let free_mb = free / BYTES_PER_MB;
    json!({
        "pressure": classify_disk_pressure(Some(free_mb as i64), Some(total_mb as i64)),
        "total_mb": total_mb,
        "free_mb": free_mb,
        "used_percent": (used as f64 / total as f64 * 100.0 * 10.0).round() / 10.0,
    })
}

/// PARITY: `collect_disk_status` (upstream lines 43-60). Never raises: a
/// failed `statvfs` degrades to the unknown block. `get_hermes_home` has no
/// failure arm in Rust, so only the sampling step can degrade.
pub fn collect_disk_status(home: Option<&Path>) -> Value {
    let home = home.map(Path::to_path_buf).unwrap_or_else(get_hermes_home);
    match readiness::disk_usage(&home) {
        Some((total, used, free)) => collect_disk_status_from_usage(total, used, free),
        None => unknown_disk_status(),
    }
}
