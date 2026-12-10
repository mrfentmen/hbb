//! Rust parity tests for `cron/constants.py` @ a6d60ed.
//!
//! PARITY: `cron/constants.py` @ a6d60ed (whole module).
//!
//! The pinned tree has no dedicated test file for this constants module;
//! these cases are derived from its contract (constant values pinned by
//! the ticker contract §63, `is_recurring` over cron/interval vs one-shot,
//! null schedule not recurring) and make no oracle claim beyond the
//! module's documented behavior.

use hermes_cron::constants::{
    is_recurring, is_recurring_schedule, CLAIM_TTL_INACTIVITY_HEADROOM, FIRE_CLAIM_SKEW_SECONDS,
    FIRE_CLAIM_TTL_SECONDS, NOT_RUNNABLE_ERROR,
};
use hermes_cron::schedule::Schedule;
use serde_json::{json, Map, Value};

fn job_with(schedule: Value) -> Map<String, Value> {
    let mut job = Map::new();
    job.insert("schedule".to_string(), schedule);
    job
}

// TIER: unit — timing constants pin the upstream values (contract §63).
#[test]
fn unit_timing_constants_pin_upstream_values() {
    assert_eq!(FIRE_CLAIM_TTL_SECONDS, 300);
    assert_eq!(FIRE_CLAIM_SKEW_SECONDS, 60);
    assert_eq!(CLAIM_TTL_INACTIVITY_HEADROOM, 3);
}

// TIER: unit — ticker re-exports are the same constants (single source).
#[test]
fn unit_ticker_reexports_match_constants_module() {
    assert_eq!(
        hermes_cron::ticker::FIRE_CLAIM_TTL_SECONDS,
        FIRE_CLAIM_TTL_SECONDS
    );
    assert_eq!(
        hermes_cron::ticker::FIRE_CLAIM_SKEW_SECONDS,
        FIRE_CLAIM_SKEW_SECONDS
    );
    assert_eq!(
        hermes_cron::ticker::CLAIM_TTL_INACTIVITY_HEADROOM,
        CLAIM_TTL_INACTIVITY_HEADROOM
    );
}

// TIER: unit — refusal text pins upstream exactly.
#[test]
fn unit_not_runnable_error_text_is_upstream() {
    assert_eq!(
        NOT_RUNNABLE_ERROR,
        "Job is paused/disabled; resume it before running."
    );
}

// TIER: unit — cron/interval schedules are recurring, one-shot is not.
#[test]
fn unit_is_recurring_schedule_kinds() {
    assert!(is_recurring_schedule(&Schedule::Cron {
        expr: "0 9 * * *".to_string()
    }));
    assert!(is_recurring_schedule(&Schedule::Interval { minutes: 30 }));
    assert!(!is_recurring_schedule(&Schedule::Once {
        run_at: "2026-12-10T09:00:00Z".to_string()
    }));
}

// TIER: unit — raw-document form mirrors `(job.get("schedule") or {}).get("kind")`.
#[test]
fn unit_is_recurring_raw_document_forms() {
    assert!(is_recurring(&job_with(json!({"kind": "cron"}))));
    assert!(is_recurring(&job_with(json!({"kind": "interval"}))));
    assert!(!is_recurring(&job_with(json!({"kind": "once"}))));
    assert!(!is_recurring(&job_with(json!({"kind": "other"}))));
}

// TIER: unit — missing/null/non-mapping schedule counts as not recurring.
#[test]
fn unit_is_recurring_missing_or_null_schedule_is_false() {
    assert!(!is_recurring(&Map::new()));
    assert!(!is_recurring(&job_with(Value::Null)));
    assert!(!is_recurring(&job_with(json!("30m"))));
    assert!(!is_recurring(&job_with(json!({}))));
}
