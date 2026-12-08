//! How long `process_manage action=wait` may block for one call.
//!
//! PARITY: `terminal_backends/process_registry_wait.py` @ a6d60ed (32 lines).
//! `max_wait_timeout` is both the default wait and the cap on a requested one;
//! `process_deadline_floor` tells the generic tool deadline to clear that same
//! window so the tool's own timeout fires first.
//!
//! Divergences: Python's `args` dict becomes a `serde_json::Value` (a
//! non-object yields `None`, where Python would raise). Integers outside
//! `i64` fall back to 180; Python's ints are unbounded.

use serde_json::Value;

/// Upstream `max_wait_timeout`: `TERMINAL_TIMEOUT`, defaulting to 180 when
/// unset or unparsable. Python `int()` tolerates surrounding whitespace and
/// digit separators, so do we.
pub fn max_wait_timeout() -> i64 {
    std::env::var("TERMINAL_TIMEOUT")
        .ok()
        .and_then(|raw| strip_underscores(raw.trim()))
        .and_then(|text| text.parse::<i64>().ok())
        .unwrap_or(180)
}

/// Upstream `process_deadline_floor`: only `wait` declares a floor. A missing
/// or unusable timeout uses the configured maximum; a positive one is clamped
/// by it; zero, negative, and NaN declare no floor.
pub fn process_deadline_floor(args: &Value) -> Option<f64> {
    if args.get("action").and_then(Value::as_str) != Some("wait") {
        return None;
    }
    let max_timeout = max_wait_timeout() as f64;
    let requested = match args.get("timeout") {
        None | Some(Value::Null) => return Some(max_timeout),
        Some(Value::Number(number)) => number.as_f64(),
        Some(Value::String(text)) => parse_python_float(text),
        Some(Value::Bool(value)) => Some(if *value { 1.0 } else { 0.0 }),
        Some(_) => None,
    }
    .unwrap_or(max_timeout);
    if requested > 0.0 {
        Some(requested.min(max_timeout))
    } else {
        None
    }
}

/// Python `int()` and `float()` accept `_` only between digits.
fn strip_underscores(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'_' {
            if index == 0
                || index + 1 == bytes.len()
                || !bytes[index - 1].is_ascii_digit()
                || !bytes[index + 1].is_ascii_digit()
            {
                return None;
            }
        } else {
            out.push(char::from(*byte));
        }
    }
    Some(out)
}

/// Python `float()` on a string: decimal forms plus `nan`/`inf` spellings.
fn parse_python_float(text: &str) -> Option<f64> {
    let text = text.trim();
    match text.to_ascii_lowercase().as_str() {
        "nan" | "+nan" | "-nan" => return Some(f64::NAN),
        "inf" | "+inf" | "infinity" | "+infinity" => return Some(f64::INFINITY),
        "-inf" | "-infinity" => return Some(f64::NEG_INFINITY),
        _ => {}
    }
    strip_underscores(text)?.parse::<f64>().ok()
}
