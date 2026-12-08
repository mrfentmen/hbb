//! How long `process_manage action=wait` may block for one call.
//!
//! PARITY: terminal_backends/process_registry_wait.py @ a6d60ed (32 LOC).
//!
//! Shared by `ProcessRegistry.wait`, which enforces the window, and by the
//! tool's `deadline_floor` declaration: the generic tool deadline must clear
//! that same window instead of cutting the wait short.
//!
//! DOCUMENTED DIVERGENCE: Python `int()`/`float()` accept underscore-separated
//! and non-ASCII digits; here trimmed ASCII numbers are parsed and anything
//! else falls back to the default/cap. No upstream test uses those spellings.

use serde_json::Value;

/// Default wait, and cap on a requested one (`TERMINAL_TIMEOUT`).
pub const DEFAULT_MAX_WAIT_TIMEOUT: i64 = 180;

/// PARITY: `max_wait_timeout()` — `TERMINAL_TIMEOUT` or 180 on a bad value.
pub fn max_wait_timeout() -> i64 {
    std::env::var("TERMINAL_TIMEOUT")
        .ok()
        .and_then(|raw| raw.trim().parse::<i64>().ok())
        .unwrap_or(DEFAULT_MAX_WAIT_TIMEOUT)
}

/// PARITY: `process_deadline_floor(args)` — the wait window declared to the
/// generic tool deadline, or `None` for every other action.
pub fn process_deadline_floor(args: &Value) -> Option<f64> {
    if args.get("action").and_then(Value::as_str) != Some("wait") {
        return None;
    }
    let max_timeout = max_wait_timeout() as f64;
    // PARITY: `requested = args.get("timeout")`; None/invalid -> max_timeout,
    // while a convertible but non-positive value means no floor at all.
    let requested = match args.get("timeout") {
        None | Some(Value::Null) => return Some(max_timeout),
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        Some(Value::Array(_) | Value::Object(_)) => None,
    };
    let Some(requested) = requested else {
        return Some(max_timeout);
    };
    if requested > 0.0 {
        Some(requested.min(max_timeout))
    } else {
        None
    }
}
