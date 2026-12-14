//! Rust parity tests for `agent/tool_executor_deadline.py` @ a6d60ed.
//!
//! Source-derived: `tests/agent/test_tool_deadline_declared_floor.py` pins the
//! declared-floor regression (a shorter generic deadline must not win over a
//! tool's own timeout); `tests/agent/test_start_order_gate.py` pins the batch
//! deadline that bounds the concurrent start-order gate. The lookup closure is
//! a local test double for the registry's `get_deadline_floor`, keeping the
//! `hermes-tools` registry surface untouched.

use hermes_agent::tool_executor_deadline::{
    batch_deadline, declared_deadline_floor, deadline_with_floor, ParsedCall,
    DECLARED_DEADLINE_GRACE_S,
};
use serde_json::{json, Value};

/// Mirrors `ToolRegistry.get_deadline_floor`: no declaration, or a non-finite
/// non-positive one, means no floor.
fn floor_from_args(args: &Value) -> Option<f64> {
    match args.get("floor").and_then(Value::as_f64) {
        Some(value) if value > 0.0 && value.is_finite() => Some(value),
        _ => None,
    }
}

// TIER: unit — the declared floor is the tool's own budget plus the 5s grace,
// and the lookup receives this call's name and arguments.
#[test]
fn declared_floor_adds_the_grace_to_the_tool_budget() {
    assert_eq!(DECLARED_DEADLINE_GRACE_S, 5.0);
    let floor = declared_deadline_floor("slow_tool", &json!({"floor": 2.0}), |name, args| {
        assert_eq!(name, "slow_tool");
        assert_eq!(args["floor"].as_f64(), Some(2.0));
        floor_from_args(args)
    });
    assert_eq!(floor, Some(7.0));
}

// TIER: unit — an undeclared floor stays absent; the grace is never invented.
#[test]
fn absent_or_invalid_floor_stays_none() {
    for args in [
        json!({}),
        json!({"floor": 0.0}),
        json!({"floor": -1.0}),
        json!({"floor": null}),
    ] {
        assert_eq!(
            declared_deadline_floor("t", &args, |_, args| floor_from_args(args)),
            None
        );
    }
    assert_eq!(
        declared_deadline_floor("t", &json!({"floor": f64::INFINITY}), |_, args| {
            floor_from_args(args)
        }),
        None
    );
}

// TIER: unit — a floor only lengthens a present generic deadline.
#[test]
fn deadline_with_floor_only_lengthens_a_present_deadline() {
    assert_eq!(deadline_with_floor(None, None), None);
    assert_eq!(deadline_with_floor(None, Some(7.0)), None);
    assert_eq!(deadline_with_floor(Some(0.3), None), Some(0.3));
    assert_eq!(deadline_with_floor(Some(0.3), Some(7.0)), Some(7.0));
    assert_eq!(deadline_with_floor(Some(7.0), Some(0.3)), Some(7.0));
    assert_eq!(deadline_with_floor(Some(7.0), Some(7.0)), Some(7.0));
}

// TIER: unit — the batch deadline clears the longest declared floor; a parse
// error has no call to look up and must not be consulted.
#[test]
fn batch_deadline_takes_the_longest_floor_over_parseable_calls() {
    let calls = vec![
        ParsedCall {
            name: "short".to_owned(),
            args: json!({"floor": 1.0}),
            parse_error: false,
        },
        ParsedCall {
            name: "broken".to_owned(),
            args: json!({"floor": 1000.0}),
            parse_error: true,
        },
        ParsedCall {
            name: "long".to_owned(),
            args: json!({"floor": 30.0}),
            parse_error: false,
        },
        ParsedCall {
            name: "undeclared".to_owned(),
            args: json!({}),
            parse_error: false,
        },
    ];
    let lookup = |name: &str, args: &Value| {
        assert_ne!(name, "broken", "parse error was looked up");
        floor_from_args(args)
    };
    assert_eq!(batch_deadline(Some(10.0), &calls, &lookup), Some(35.0));
    assert_eq!(batch_deadline(None, &calls, &lookup), None);
    assert_eq!(batch_deadline(Some(60.0), &calls, &lookup), Some(60.0));
    assert_eq!(batch_deadline(Some(10.0), &[], &lookup), Some(10.0));
}
