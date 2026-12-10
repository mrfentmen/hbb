//! The transcript size limits callers pass to the resume and export verbs.
//!
//! PARITY: `storage_limits.py` @ a6d60ed (whole module, 24 lines).

use std::path::Path;

use hermes_state::cfg::load_config_value;
use serde_yaml::Value;

/// Resume/export guard default.
///
/// PARITY: `_MAX_SAFE_MESSAGES`.
pub const MAX_SAFE_MESSAGES: usize = 20_000;

/// `sessions.<key>` from config.yaml, else `fallback`; `0` disables the guard.
/// An unreadable config, a missing key, a non-integer value, or a negative
/// limit all fall back.
///
/// PARITY: `_configured_transcript_limit` — upstream catches every exception
/// and returns the fallback, matching the observable slice here.
pub fn configured_transcript_limit(key: &str, fallback: usize) -> usize {
    configured_transcript_limit_at_path(&hermes_constants::get_config_path(), key, fallback)
}

/// Explicit-path form, the equivalent of upstream patching the config loader.
pub fn configured_transcript_limit_at_path(
    config_path: &Path,
    key: &str,
    fallback: usize,
) -> usize {
    let Some(config) = load_config_value(config_path) else {
        return fallback;
    };
    let Some(sessions) = config.get("sessions").and_then(Value::as_mapping) else {
        return fallback;
    };
    let Some(value) = sessions.get(Value::String(key.to_owned())) else {
        return fallback;
    };
    let Some(limit) = yaml_int(value) else {
        return fallback;
    };
    if limit >= 0 {
        usize::try_from(limit).unwrap_or(fallback)
    } else {
        fallback
    }
}

/// PARITY: `resolved_max_resume_messages`.
pub fn resolved_max_resume_messages() -> usize {
    configured_transcript_limit("max_resume_messages", MAX_SAFE_MESSAGES)
}

/// PARITY: `resolved_max_export_messages`.
pub fn resolved_max_export_messages() -> usize {
    configured_transcript_limit("max_export_messages", MAX_SAFE_MESSAGES)
}

/// Python `int(value)` over the YAML shapes a config can carry: bools map to
/// 0/1, numbers truncate toward zero, and strings must parse as base-10 ints.
/// Anything else raises upstream and is represented as `None` (fallback).
fn yaml_int(value: &Value) -> Option<i64> {
    match value {
        Value::Bool(value) => Some(if *value { 1 } else { 0 }),
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_u64().and_then(|value| i64::try_from(value).ok()))
            .or_else(|| {
                number
                    .as_f64()
                    .filter(|value| value.is_finite())
                    .map(|value| value.trunc() as i64)
            }),
        Value::String(value) => value.trim().parse::<i64>().ok(),
        _ => None,
    }
}
