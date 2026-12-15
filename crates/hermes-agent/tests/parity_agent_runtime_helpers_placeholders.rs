//! Rust parity tests for `agent/agent_runtime_helpers_placeholders.py` @ a6d60ed.
//!
//! Source-derived: `tests/agent/test_turn_api_call_interrupt.py` pins the hidden
//! row shape and wording; `tests/agent/test_replay_echo_retirement.py` pins the
//! legacy spelling as something to retire, never to emit.

use hermes_agent::agent_runtime_helpers_placeholders::{
    hidden_interrupt_placeholder_row, INTERRUPTED_PLACEHOLDER, LEGACY_INTERRUPTED_PLACEHOLDER,
};
use serde_json::json;

// TIER: unit — the full wire row, not just the constant.
#[test]
fn hidden_row_matches_upstream_shape_and_wording() {
    let row = hidden_interrupt_placeholder_row();
    assert_eq!(
        row,
        json!({
            "role": "assistant",
            "content": "",
            "display_kind": "hidden",
            "api_content": "[interrupt: no assistant output for this turn]",
        })
    );
    assert_eq!(row["api_content"], INTERRUPTED_PLACEHOLDER);
}

// TIER: unit — "a fresh assistant row": callers may add fields to their copy.
#[test]
fn each_call_returns_an_independent_row() {
    let mut first = hidden_interrupt_placeholder_row();
    first["content"] = json!("mutated");
    first["api_content"] = json!("mutated");
    let second = hidden_interrupt_placeholder_row();
    assert_eq!(second["content"], "");
    assert_eq!(second["api_content"], INTERRUPTED_PLACEHOLDER);
}

// TIER: unit — `turn_api_call.py` layers `finish_reason` onto the helper row.
#[test]
fn hidden_row_keeps_its_shape_when_the_caller_marks_an_interrupt() {
    let mut row = hidden_interrupt_placeholder_row();
    row["finish_reason"] = json!("interrupted");
    assert_eq!(row["role"], "assistant");
    assert_eq!(row["content"], "");
    assert_eq!(row["display_kind"], "hidden");
    assert_eq!(row["api_content"], INTERRUPTED_PLACEHOLDER);
    assert_eq!(row["finish_reason"], "interrupted");
}

// TIER: unit — the old spelling identifies poisoned replay rows; the helper
// supplies the new one when such a row is neutralised.
#[test]
fn legacy_wording_is_a_retirement_marker_only() {
    assert_eq!(LEGACY_INTERRUPTED_PLACEHOLDER, "[response interrupted]");
    assert_ne!(INTERRUPTED_PLACEHOLDER, LEGACY_INTERRUPTED_PLACEHOLDER);

    let mut poisoned = json!({
        "role": "assistant",
        "content": "",
        "display_kind": "hidden",
        "api_content": LEGACY_INTERRUPTED_PLACEHOLDER,
    });
    poisoned["api_content"] = hidden_interrupt_placeholder_row()["api_content"].clone();
    assert_eq!(poisoned["api_content"], INTERRUPTED_PLACEHOLDER);
    assert_eq!(poisoned["role"], "assistant");
    assert_eq!(poisoned["content"], "");
    assert_eq!(poisoned["display_kind"], "hidden");
}
