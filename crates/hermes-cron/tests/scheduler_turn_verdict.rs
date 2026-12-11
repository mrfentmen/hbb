//! Verdict parity for `cron/scheduler_turn_verdict.py` @ a6d60ed.
//! Upstream: `tests/cron/test_scheduler_turn_verdict.py` drives these
//! verdicts through the scheduler/tally seam; here the module contract
//! is pinned directly (marker suppression, all-refused requirement).

use hermes_cron::scheduler_turn_verdict::{
    cron_failure_marker_error, refused_turn_error, CRON_FAILURE_MARKER,
};
use serde_json::json;

const REFUSED_MSG: &str = "Every tool call in this run was refused before it ran (by a plugin, guardrail, scope, terminal guard or approval policy); no work was done.";

fn tally(attempted: i64, refused: i64) -> serde_json::Value {
    json!({
        "tool_calls_attempted": attempted,
        "tool_calls_refused": refused,
        "tool_calls_refused_names": ["terminal"],
    })
}

#[test]
fn marker_const_matches_upstream() {
    assert_eq!(CRON_FAILURE_MARKER, "[CRON_FAILURE]");
}

#[test]
fn marker_error_keeps_evidence_after_first_line() {
    assert_eq!(
        cron_failure_marker_error("[CRON_FAILURE]\nchild failed\nmore"),
        Some("child failed\nmore".to_owned())
    );
}

#[test]
fn marker_error_defaults_when_no_evidence() {
    assert_eq!(
        cron_failure_marker_error("[CRON_FAILURE]"),
        Some("Cron agent reported failure.".to_owned())
    );
    assert_eq!(
        cron_failure_marker_error("[CRON_FAILURE]\n  \n"),
        Some("Cron agent reported failure.".to_owned())
    );
}

#[test]
fn marker_requires_exact_standalone_first_line() {
    assert_eq!(cron_failure_marker_error(""), None);
    assert_eq!(cron_failure_marker_error("hello\n[CRON_FAILURE]"), None);
    assert_eq!(cron_failure_marker_error(" [CRON_FAILURE]\nx"), None);
    assert_eq!(
        cron_failure_marker_error("[CRON_FAILURE] trailing\nx"),
        None
    );
    assert_eq!(
        cron_failure_marker_error("[CRON_FAILURE]  \nx"),
        Some("x".to_owned())
    );
}

#[test]
fn all_refused_turn_is_failure() {
    assert_eq!(
        refused_turn_error(&tally(1, 1), "done"),
        Some(REFUSED_MSG.to_owned())
    );
    assert_eq!(
        refused_turn_error(&tally(3, 3), "done"),
        Some(REFUSED_MSG.to_owned())
    );
}

#[test]
fn partial_or_zero_attempts_are_not_failure() {
    assert_eq!(refused_turn_error(&tally(2, 1), "done"), None);
    assert_eq!(refused_turn_error(&tally(0, 0), "done"), None);
    assert_eq!(refused_turn_error(&json!({}), "done"), None);
    assert_eq!(
        refused_turn_error(&json!({"tool_calls_attempted": 2}), "done"),
        None
    );
}

#[test]
fn failure_marker_suppresses_refusal_verdict() {
    assert_eq!(
        refused_turn_error(&tally(1, 1), "[CRON_FAILURE]\nchild failed"),
        None
    );
}

#[test]
fn refused_names_absent_still_verdicts() {
    let result = json!({
        "tool_calls_attempted": 1,
        "tool_calls_refused": 1,
    });
    assert_eq!(
        refused_turn_error(&result, "done"),
        Some(REFUSED_MSG.to_owned())
    );
}
