//! Rust parity tests for `storage_limits` @ a6d60ed.
//!
//! PARITY: `storage_limits.py` @ a6d60ed (whole module).
//!
//! The pinned tree has no dedicated test file for this resolver; these
//! cases are derived from its contract (fallback on missing/negative/
//! unparseable/`int()`-raising values, 0 disables) and make no oracle
//! claim beyond the module's documented behavior.

use hermes_cli::storage_limits::{
    configured_transcript_limit_at, resolved_max_export_messages_at,
    resolved_max_resume_messages_at, MAX_SAFE_MESSAGES,
};
use serde_json::{json, Map, Value};

fn config_with(sessions: Value) -> Map<String, Value> {
    let mut config = Map::new();
    config.insert("sessions".to_string(), sessions);
    config
}

// TIER: unit — missing section/key falls back to the guard default.
#[test]
fn unit_missing_config_falls_back_to_guard_default() {
    assert_eq!(
        resolved_max_resume_messages_at(&Map::new()),
        MAX_SAFE_MESSAGES
    );
    assert_eq!(
        resolved_max_export_messages_at(&config_with(json!({}))),
        MAX_SAFE_MESSAGES
    );
    assert_eq!(
        configured_transcript_limit_at(&config_with(json!({"other": 3})), "max_resume_messages", 7),
        7
    );
}

// TIER: unit — a non-mapping `sessions` section behaves as {} (`or {}`).
#[test]
fn unit_non_mapping_sessions_section_falls_back() {
    assert_eq!(
        resolved_max_resume_messages_at(&config_with(Value::Null)),
        MAX_SAFE_MESSAGES
    );
    assert_eq!(
        resolved_max_resume_messages_at(&config_with(json!("nope"))),
        MAX_SAFE_MESSAGES
    );
}

// TIER: unit — configured integers pass through; 0 disables.
#[test]
fn unit_configured_values_pass_through_including_zero() {
    assert_eq!(
        resolved_max_resume_messages_at(&config_with(json!({"max_resume_messages": 42}))),
        42
    );
    assert_eq!(
        resolved_max_export_messages_at(&config_with(json!({"max_export_messages": 0}))),
        0
    );
}

// TIER: unit — negative values fall back, never propagate.
#[test]
fn unit_negative_values_fall_back() {
    assert_eq!(
        resolved_max_resume_messages_at(&config_with(json!({"max_resume_messages": -1}))),
        MAX_SAFE_MESSAGES
    );
}

// TIER: unit — Python int() coercion: float truncation, bool, numeric string.
#[test]
fn unit_python_int_coercion_semantics() {
    assert_eq!(
        resolved_max_resume_messages_at(&config_with(json!({"max_resume_messages": 12.9}))),
        12
    );
    assert_eq!(
        resolved_max_resume_messages_at(&config_with(json!({"max_resume_messages": true}))),
        1
    );
    assert_eq!(
        resolved_max_resume_messages_at(&config_with(json!({"max_resume_messages": " 1_000 "}))),
        1000
    );
}

// TIER: unit — values int() raises on fall back.
#[test]
fn unit_unparseable_values_fall_back() {
    for bad in [
        json!({"max_resume_messages": "many"}),
        json!({"max_resume_messages": "1.5"}),
        json!({"max_resume_messages": [1]}),
        json!({"max_resume_messages": {"x": 1}}),
        json!({"max_resume_messages": null}),
    ] {
        assert_eq!(
            resolved_max_resume_messages_at(&config_with(bad)),
            MAX_SAFE_MESSAGES
        );
    }
}

// TIER: unit — the guard default is upstream's 20_000.
#[test]
fn unit_guard_default_is_20000() {
    assert_eq!(MAX_SAFE_MESSAGES, 20_000);
}
