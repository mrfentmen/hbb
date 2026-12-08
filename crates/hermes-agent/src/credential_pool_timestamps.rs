//! Best-effort absolute timestamp parsing shared by credential-pool status,
//! refresh, and cooldown bookkeeping.
//!
//! PARITY: `agent/credential_pool_timestamps.py` @ a6d60ed (whole module).
//!
//! Python accepts `Any`; JSON values carry the same shape across the Rust
//! boundary. Naive ISO-8601 strings are read in local time, as
//! `datetime.timestamp()` does; strings with an offset keep that offset.

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime};
use serde_json::Value;

const EPOCH_MS_THRESHOLD: f64 = 1_000_000_000_000.0;

/// PARITY: `_parse_absolute_timestamp` (upstream lines 9-31): epoch seconds,
/// epoch milliseconds above `1_000_000_000_000`, or ISO-8601 become epoch
/// seconds; empty and unparseable values become `None`.
pub fn parse_absolute_timestamp(value: Option<&Value>) -> Option<f64> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::Number(number)) => {
            let numeric = number.as_f64()?;
            if numeric <= 0.0 {
                None
            } else {
                Some(to_seconds(numeric))
            }
        }
        Some(Value::String(raw)) => {
            let raw = raw.trim();
            if raw.is_empty() {
                return None;
            }
            if let Ok(numeric) = raw.parse::<f64>() {
                // shortcut: the string arm has no sign guard upstream, so "0"
                // parses to 0.0; upgrade only if callers start depending on it.
                return Some(to_seconds(numeric));
            }
            parse_iso_timestamp(raw)
        }
        _ => None,
    }
}

fn to_seconds(numeric: f64) -> f64 {
    if numeric > EPOCH_MS_THRESHOLD {
        numeric / 1000.0
    } else {
        numeric
    }
}

fn parse_iso_timestamp(raw: &str) -> Option<f64> {
    if let Ok(value) = DateTime::parse_from_rfc3339(raw) {
        return Some(value.timestamp_micros() as f64 / 1_000_000.0);
    }
    let naive = NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S%.f")
        .ok()
        .or_else(|| NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S%.f").ok())
        .or_else(|| NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M").ok())
        .or_else(|| {
            NaiveDate::parse_from_str(raw, "%Y-%m-%d")
                .ok()
                .and_then(|date| date.and_hms_opt(0, 0, 0))
        })?;
    Local
        .from_local_datetime(&naive)
        .single()
        .map(|value| value.timestamp_micros() as f64 / 1_000_000.0)
}
