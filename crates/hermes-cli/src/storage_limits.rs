//! Transcript size limits callers pass to the resume and export verbs.
//!
//! PARITY: `storage_limits.py` @ a6d60ed (whole module, 24 lines).
//!
//! Upstream resolves the config itself through
//! `hermes_cli.config.load_config_readonly()`; this crate stays a dependency
//! leaf, so resolution is layered like `timeouts.rs`: the process-home
//! wrappers [`resolved_max_resume_messages`] / [`resolved_max_export_messages`]
//! read the process config path, the `_at_path` forms take an explicit file,
//! and the `_at` forms work on an already-loaded document. The `sessions`
//! section default carries no `max_resume_messages` / `max_export_messages`
//! keys, so reading the raw file is equivalent to the source's merged read
//! for these two knobs.
//!
//! Python `int(value)` semantics: bools become 1/0, floats truncate toward
//! zero, numeric strings (with optional sign, underscores, surrounding
//! whitespace) parse, anything else raises and falls back. A negative
//! result falls back; 0 disables the limit and is returned as-is.

use serde_json::{Map, Value};
use std::path::Path;

/// PARITY: `_MAX_SAFE_MESSAGES` (upstream line 4) — resume/export guard default.
pub const MAX_SAFE_MESSAGES: i64 = 20_000;

/// PARITY: `_configured_transcript_limit` (upstream lines 7-17) on an
/// already-loaded document.
///
/// The source navigates `(load_config().get("sessions") or {})`; a
/// non-mapping `sessions` section therefore behaves as `{}` and yields the
/// fallback, while a present key goes through `int()` coercion.
pub fn configured_transcript_limit_at(
    config: &Map<String, Value>,
    key: &str,
    fallback: i64,
) -> i64 {
    let sessions = match config.get("sessions") {
        Some(Value::Object(sessions)) => sessions,
        _ => return fallback,
    };
    match sessions.get(key) {
        None | Some(Value::Null) => fallback,
        Some(value) => coerce_limit(value).map_or(fallback, |limit| {
            if limit >= 0 {
                limit
            } else {
                fallback
            }
        }),
    }
}

/// PARITY: `_configured_transcript_limit` with an explicit config value in
/// `sessions.<key>` position — the loaded-document layer's inner step.
fn coerce_limit(value: &Value) -> Option<i64> {
    match value {
        Value::Bool(flag) => Some(i64::from(*flag)),
        Value::Number(number) => {
            if let Some(int) = number.as_i64() {
                Some(int)
            } else if let Some(uint) = number.as_u64() {
                i64::try_from(uint).ok()
            } else {
                // `int(float)` truncates toward zero; a float outside i64
                // range saturates in Python but is rejected here (no config
                // value in practice reaches it).
                number.as_f64().map(|float| float as i64)
            }
        }
        Value::String(text) => parse_python_int(text),
        _ => None,
    }
}

/// Python `int(str)`: optional sign, digit runs with single underscores
/// between them, surrounding whitespace ignored; decimal point/exponent
/// forms raise `ValueError`.
fn parse_python_int(text: &str) -> Option<i64> {
    let trimmed = text.trim();
    let (sign, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (-1i64, rest),
        None => (1i64, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
        || !digits.chars().all(|c| c.is_ascii_digit() || c == '_')
    {
        return None;
    }
    let cleaned: String = digits.chars().filter(|c| *c != '_').collect();
    cleaned.parse::<i64>().ok().map(|value| sign * value)
}

/// Explicit-file form of [`configured_transcript_limit_at`]. A missing or
/// malformed file is the source's except arm: the fallback applies.
pub fn configured_transcript_limit_at_path(path: &Path, key: &str, fallback: i64) -> i64 {
    match read_config(path) {
        Some(config) => configured_transcript_limit_at(&config, key, fallback),
        None => fallback,
    }
}

/// PARITY: `resolved_max_resume_messages` (upstream line 20), from the
/// process Hermes home config.
pub fn resolved_max_resume_messages() -> i64 {
    resolved_max_resume_messages_at_path(&hermes_constants::get_config_path())
}

/// Explicit-file form of [`resolved_max_resume_messages`].
pub fn resolved_max_resume_messages_at_path(path: &Path) -> i64 {
    configured_transcript_limit_at_path(path, "max_resume_messages", MAX_SAFE_MESSAGES)
}

/// Loaded-document form of [`resolved_max_resume_messages`].
pub fn resolved_max_resume_messages_at(config: &Map<String, Value>) -> i64 {
    configured_transcript_limit_at(config, "max_resume_messages", MAX_SAFE_MESSAGES)
}

/// PARITY: `resolved_max_export_messages` (upstream lines 23-24), from the
/// process Hermes home config.
pub fn resolved_max_export_messages() -> i64 {
    resolved_max_export_messages_at_path(&hermes_constants::get_config_path())
}

/// Explicit-file form of [`resolved_max_export_messages`].
pub fn resolved_max_export_messages_at_path(path: &Path) -> i64 {
    configured_transcript_limit_at_path(path, "max_export_messages", MAX_SAFE_MESSAGES)
}

/// Loaded-document form of [`resolved_max_export_messages`].
pub fn resolved_max_export_messages_at(config: &Map<String, Value>) -> i64 {
    configured_transcript_limit_at(config, "max_export_messages", MAX_SAFE_MESSAGES)
}

fn read_config(path: &Path) -> Option<Map<String, Value>> {
    let text = std::fs::read_to_string(path).ok()?;
    let yaml = hermes_utils::fast_safe_load(&text).ok()?;
    match serde_json::to_value(yaml).ok()? {
        Value::Object(config) => Some(config),
        _ => Some(Map::new()),
    }
}
