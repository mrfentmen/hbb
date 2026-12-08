//! Rust parity tests for `agent/auxiliary_profile_gates.py` @ a6d60ed.
//!
//! Upstream `tests/agent/test_auxiliary_max_tokens_profile_optin.py` pins the
//! same gates through `_build_call_kwargs`: an opted-in profile forwards the
//! cap, the default drops it. Here the two predicates are pinned directly.

use hermes_agent::auxiliary_profile_gates::{
    contains_profile_reasoning_fields, profile_forwards_max_tokens,
};
use serde_json::json;

// TIER: unit — recursive reasoning-key detection and fail-closed cap routing.
// PARITY: agent/auxiliary_profile_gates.py @ a6d60ed.
#[test]
fn reasoning_fields_are_found_recursively_after_normalizing_keys() {
    assert!(!contains_profile_reasoning_fields(&json!("reasoning")));
    assert!(!contains_profile_reasoning_fields(
        &json!(["reasoning", { "think": 1 }])
    ));
    assert!(!contains_profile_reasoning_fields(
        &json!({ "other": "reasoning" })
    ));

    let nested = json!({
        "outer": { "inner": { "  REASONING_EFFORT ": "low" } },
        "siblings": [{ "verbosity": 2 }],
    });
    assert!(contains_profile_reasoning_fields(&nested));
    assert!(contains_profile_reasoning_fields(
        &json!({ "tHiNkInGcOnFiG": {} })
    ));
    assert!(!contains_profile_reasoning_fields(&json!({
        "outer": { "thinking_budget.x": 1 },
    })));
}

#[test]
fn max_tokens_gate_fails_closed_on_failed_or_missing_lookup() {
    let resolve = |name: &str| -> Result<Option<bool>, String> {
        match name {
            "direct-sdk" => Ok(Some(true)),
            "plain" => Ok(Some(false)),
            _ => Ok(None),
        }
    };
    assert!(profile_forwards_max_tokens("direct-sdk", resolve));
    assert!(!profile_forwards_max_tokens("plain", resolve));
    assert!(!profile_forwards_max_tokens("unknown", resolve));

    let raises =
        |_name: &str| -> Result<Option<bool>, String> { Err("plugin discovery failed".to_owned()) };
    assert!(!profile_forwards_max_tokens("direct-sdk", raises));
}
