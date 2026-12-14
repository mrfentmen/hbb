//! Rust parity test for `agent/turn_tool_tally.py` @ a6d60ed.
//!
//! Mirrors the module's contract: every executed attempt counts; refusals
//! need a positive signal (middleware block or the terminal guard's
//! envelope); the export only fires when something was attempted; the
//! refused-names evidence dedups and caps at five.

use hermes_agent::turn_tool_tally::{guard_refused, record_attempt_outcome, TurnToolTally};
use serde_json::{json, Value};

// TIER: unit — attempts count even when the outcome is a success; the export
// only fires with at least one attempt.
// PARITY: agent/turn_tool_tally.py lines 14-19, 35-43
#[test]
fn attempts_count_and_export_only_after_attempts() {
    let mut tally = TurnToolTally::default();
    let mut result = json!({"success": true});
    tally.export_into(&mut result);
    assert_eq!(result, json!({"success": true}), "no attempts: no tally fields");

    tally.count_attempt();
    tally.export_into(&mut result);
    assert_eq!(result["tool_calls_attempted"], 1);
    assert_eq!(result["tool_calls_refused"], 0);
    assert_eq!(result["tool_calls_refused_names"], json!([]));
}

// TIER: unit — a middleware block is a positive refusal; the name evidence
// dedups and caps at five.
// PARITY: agent/turn_tool_tally.py lines 53-58
#[test]
fn blocked_attempts_record_refusals_with_capped_evidence() {
    let mut tally = TurnToolTally::default();
    for name in ["terminal", "terminal", "write", "edit", "search", "todo", "read"] {
        tally.count_attempt();
        record_attempt_outcome(&mut tally, name, true, None);
    }
    assert_eq!(tally.refused(), 7);
    assert_eq!(
        tally.refused_names(),
        ["terminal", "write", "edit", "search", "todo"]
    );
}

// TIER: unit — the terminal guard's refusal envelopes: exit_code -1 (the
// approval/workdir envelope) and 1 (the guards' blocked JSON); both need
// empty output, an error key, and a blocked/pending signal.
// PARITY: agent/turn_tool_tally.py lines 22-32
#[test]
fn terminal_guard_envelopes_are_refusals() {
    let blocked = json!(
        {"output": "", "exit_code": 1, "error": "workdir missing", "status": "blocked"}
    );
    let pending = json!(
        {"output": "", "exit_code": -1, "error": "needs approval", "approval_pending": true}
    );
    let flag_by_status = json!({"output": "", "exit_code": 1, "error": "e", "status": "pending_approval"});
    for envelope in [blocked.to_string(), pending.to_string(), flag_by_status.to_string()] {
        assert!(guard_refused("terminal", Some(&envelope)), "{envelope}");
    }

    // The negatives: wrong tool, non-JSON, real output, wrong exit code, no
    // error key, no refusal signal.
    assert!(!guard_refused("read", Some(&blocked.to_string())));
    assert!(!guard_refused("terminal", Some("not json")));
    let real_output =
        json!({"output": "did the thing", "exit_code": 0, "error": "e", "status": "ok"});
    assert!(!guard_refused("terminal", Some(&real_output.to_string())));
    let wrong_exit = json!({"output": "", "exit_code": 2, "error": "e", "status": "blocked"});
    assert!(!guard_refused("terminal", Some(&wrong_exit.to_string())));
    let no_error = json!({"output": "", "exit_code": 1, "status": "blocked"});
    assert!(!guard_refused("terminal", Some(&no_error.to_string())));
    let ok_status = json!({"output": "", "exit_code": 1, "error": "e", "status": "ok"});
    assert!(!guard_refused("terminal", Some(&ok_status.to_string())));
}

// TIER: unit — the shape gates: a huge result, a non-object body, and a
// non-string result are not refusals; a float-integral exit code matches
// like Python's `1.0 in (-1, 1)`.
// PARITY: agent/turn_tool_tally.py lines 23-28 (the len/JSON gates)
#[test]
fn envelope_shape_gates() {
    let huge = format!("{{}}{}", "x".repeat(65_536));
    assert!(!guard_refused("terminal", Some(&huge)));
    assert!(!guard_refused("terminal", Some("[1,2]")));
    let float_exit = json!({"output": "", "exit_code": 1.0, "error": "e", "status": "blocked"});
    assert!(guard_refused("terminal", Some(&float_exit.to_string())));
}

// TIER: unit — the tracked wrapper's full flow: count before the run, the
// outcome after; an exception-shaped outcome (blocked=false, no envelope) is
// an attempt, never a refusal.
// PARITY: agent/turn_tool_tally.py lines 46-59 (the docstring contract)
#[test]
fn attempts_are_never_refusals_without_a_positive_signal() {
    let mut tally = TurnToolTally::default();
    tally.count_attempt();
    record_attempt_outcome(&mut tally, "read", false, None);
    assert_eq!(tally.attempted(), 1);
    assert_eq!(tally.refused(), 0);
    assert!(tally.refused_names().is_empty());
}
