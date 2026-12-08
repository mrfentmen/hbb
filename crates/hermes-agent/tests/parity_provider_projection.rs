//! Rust parity test for `agent/provider_projection.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream has no dedicated test file (the consumers are
//! the agent-as-provider completion paths), so the tests derive from the
//! module source: the projection splice, the row filter, the int coercion,
//! and the nudge counter. The timestamp stamp arrives as a stand-in for
//! `agent/message_metadata.stamp_message_timestamp`.

use hermes_agent::provider_projection::splice_provider_projection;
use serde_json::{json, Value};

fn stamp(mut row: Value) -> Value {
    if let Some(map) = row.as_object_mut() {
        map.insert("timestamp".into(), json!(1_000_000.0));
    }
    row
}

// TIER: unit — the happy splice: object rows are stamped and appended in
// order; the count is returned; the nudge counter advances by the iteration
// count.
// PARITY: agent/provider_projection.py lines 31-45
#[test]
fn projected_rows_are_stamped_and_appended_in_order() {
    let mut messages = vec![json!({"role": "user", "content": "go"})];
    let response = json!({
        "hermes_projected_messages": [
            {"role": "assistant", "content": "did the thing"},
            {"role": "user", "content": "tool result"},
        ],
        "hermes_provider_tool_iterations": 3,
    });
    let mut iters = 7_u64;
    let spliced = splice_provider_projection(
        &mut messages,
        &response,
        Some("codex"),
        &mut iters,
        stamp,
    );
    assert_eq!(spliced, 2);
    assert_eq!(messages.len(), 3);
    assert_eq!(
        messages[1],
        json!({"role": "assistant", "content": "did the thing", "timestamp": 1_000_000.0})
    );
    assert_eq!(
        messages[2],
        json!({"role": "user", "content": "tool result", "timestamp": 1_000_000.0})
    );
    assert_eq!(iters, 10);
}

// TIER: unit — non-object rows are dropped from the splice; absent or
// non-list projections splice nothing.
// PARITY: agent/provider_projection.py lines 31-32
#[test]
fn non_object_rows_and_absent_projections_are_dropped() {
    let mut messages: Vec<Value> = vec![];
    let response = json!({
        "hermes_projected_messages": [
            {"role": "assistant", "content": "kept"},
            "a string row",
            42,
        ],
    });
    let mut iters = 0_u64;
    let spliced = splice_provider_projection(
        &mut messages,
        &response,
        None,
        &mut iters,
        stamp,
    );
    assert_eq!(spliced, 1);
    assert_eq!(messages.len(), 1);

    let mut no_projection = vec![];
    let spliced = splice_provider_projection(
        &mut no_projection,
        &json!({}),
        None,
        &mut iters,
        stamp,
    );
    assert_eq!(spliced, 0);
    assert!(no_projection.is_empty());
}

// TIER: unit — the iteration coercion mirrors Python's `int(... or 0)`:
// numbers truncate, bools are 1/0, numeric strings parse, garbage is 0; a
// zero or negative count never advances the nudge.
// PARITY: agent/provider_projection.py lines 40-45
#[test]
fn iteration_counts_coerce_like_python_int() {
    let cases = [
        (json!(3), 3_u64),
        (json!(3.9), 3),
        (json!(true), 1),
        (json!(false), 0),
        (json!("4"), 4),
        (json!(" 5 "), 5),
        (json!("not-a-number"), 0),
        (json!(null), 0),
        (json!(-2), 0),
        (json!([]), 0),
    ];
    for (raw, expected) in cases {
        let mut messages: Vec<Value> = vec![];
        let response = json!({ "hermes_provider_tool_iterations": raw });
        let mut iters = 0_u64;
        splice_provider_projection(
            &mut messages,
            &response,
            None,
            &mut iters,
            stamp,
        );
        assert_eq!(iters, expected, "{raw}");
    }
}
