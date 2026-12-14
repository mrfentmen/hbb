//! Rust parity tests for `agent/credential_pool_timestamps.py` @ a6d60ed.
//!
//! Source-derived: `tests/agent/test_anthropic_plan_window_scope.py` reads
//! `reset_at` through this parser and compares it against `time.time()` values.

use hermes_agent::credential_pool_timestamps::parse_absolute_timestamp;
use serde_json::{json, Value};

fn parsed(value: &Value) -> Option<f64> {
    parse_absolute_timestamp(Some(value))
}

// TIER: unit — bare numbers are epoch seconds; above the threshold they are ms.
#[test]
fn epoch_seconds_and_milliseconds() {
    assert_eq!(parsed(&json!(1_700_000_000)), Some(1_700_000_000.0));
    assert_eq!(parsed(&json!(1_700_000_000.5)), Some(1_700_000_000.5));
    assert_eq!(parsed(&json!(1_700_000_000_123_u64)), Some(1_700_000_000.123));
}

// TIER: unit — the same scales arrive as strings from auth.json and error bodies.
#[test]
fn numeric_strings_follow_the_same_scales() {
    assert_eq!(parsed(&json!("1700000000")), Some(1_700_000_000.0));
    assert_eq!(parsed(&json!(" 1700000000123 ")), Some(1_700_000_000.123));
    // shortcut pinned here: the string arm has no sign guard upstream.
    assert_eq!(parsed(&json!("0")), Some(0.0));
    assert_eq!(parsed(&json!("-5")), Some(-5.0));
}

// TIER: unit — ISO-8601 with an explicit offset, including fractional seconds.
#[test]
fn iso_8601_strings_become_epoch_seconds() {
    assert_eq!(parsed(&json!("2024-01-02T03:04:05Z")), Some(1_704_164_645.0));
    assert_eq!(
        parsed(&json!("2024-01-02T03:04:05.500Z")),
        Some(1_704_164_645.5),
    );
    assert_eq!(
        parsed(&json!("2024-01-02T05:04:05+02:00")),
        Some(1_704_164_645.0),
    );
}

// TIER: unit — missing, empty, non-positive numeric and unparseable values.
#[test]
fn empty_and_invalid_values_return_none() {
    assert_eq!(parse_absolute_timestamp(None), None);
    for value in [
        json!(null),
        json!(""),
        json!("   "),
        json!("not-a-time"),
        json!(true),
        json!([]),
        json!({}),
        json!(0),
        json!(-1),
    ] {
        assert_eq!(parsed(&value), None, "{value}");
    }
}
