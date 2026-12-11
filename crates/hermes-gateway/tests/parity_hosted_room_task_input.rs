//! Parity tests for `gateway/hosted_room_task_input.py` @ a6d60ed.
//!
//! PARITY: `gateway/hosted_room_task_input.py` @ a6d60ed (whole module).
//!
//! The pinned tree has no dedicated test file for this validator; these
//! cases are derived from its contract (exact key set, non-negative int
//! watermark with bool rejected, 1..=128 strictly-increasing seqs above
//! the watermark capped at 2**63-1, fresh-copy return) and make no oracle
//! claim beyond the module's documented behavior.

use hermes_gateway::hosted_room_task_input::{
    validate_task_input, validate_task_input_at, MAX_TASK_INPUT_EVENTS,
};
use serde_json::json;

fn message(value: serde_json::Value) -> &'static str {
    validate_task_input(&value).unwrap_err().message()
}

// TIER: unit — a well-formed context passes and is copied fresh.
#[test]
fn unit_valid_context_passes() {
    let validated =
        validate_task_input(&json!({"watermark": 7, "event_seqs": [8, 9, 42]})).unwrap();
    assert_eq!(validated.watermark, 7);
    assert_eq!(validated.event_seqs, vec![8, 9, 42]);

    let copy = validate_task_input_at(&json!({"watermark": 0, "event_seqs": [1]})).unwrap();
    assert_eq!(copy["watermark"], json!(0));
    assert_eq!(copy["event_seqs"], json!([1]));
}

// TIER: unit — the bound constant pins upstream's 128.
#[test]
fn unit_max_events_is_128() {
    assert_eq!(MAX_TASK_INPUT_EVENTS, 128);
}

// TIER: unit — key set must be exactly {watermark, event_seqs}.
#[test]
fn unit_exact_key_set_required() {
    for bad in [
        json!({"watermark": 0}),
        json!({"event_seqs": [1]}),
        json!({"watermark": 0, "event_seqs": [1], "extra": true}),
        json!([0, [1]]),
        json!("nope"),
        serde_json::Value::Null,
    ] {
        assert_eq!(message(bad), "invalid task input context");
    }
}

// TIER: unit — watermark must be a non-negative int; bool/float/str fail.
#[test]
fn unit_watermark_must_be_nonnegative_int() {
    for bad_watermark in [
        json!(-1),
        json!(true),
        json!(1.5),
        json!("3"),
        serde_json::Value::Null,
    ] {
        let value = json!({"watermark": bad_watermark, "event_seqs": [1]});
        assert_eq!(message(value), "invalid task input watermark");
    }
}

// TIER: unit — seqs must be a list of 1..=128 entries.
#[test]
fn unit_seqs_bound_enforced() {
    assert_eq!(
        message(json!({"watermark": 0, "event_seqs": []})),
        "task input context exceeded its bound"
    );
    assert_eq!(
        message(json!({"watermark": 0, "event_seqs": "1"})),
        "task input context exceeded its bound"
    );
    let too_many: Vec<i64> = (1..=129).collect();
    assert_eq!(
        message(json!({"watermark": 0, "event_seqs": too_many})),
        "task input context exceeded its bound"
    );
    // exactly 128 passes
    let at_bound: Vec<i64> = (1..=128).collect();
    assert!(validate_task_input(&json!({"watermark": 0, "event_seqs": at_bound})).is_ok());
}

// TIER: unit — seqs strictly increase after the watermark; bool/float fail.
#[test]
fn unit_seqs_must_strictly_increase() {
    for bad_seqs in [
        json!({"watermark": 5, "event_seqs": [5]}),
        json!({"watermark": 5, "event_seqs": [4]}),
        json!({"watermark": 0, "event_seqs": [3, 3]}),
        json!({"watermark": 0, "event_seqs": [3, 2]}),
        json!({"watermark": 0, "event_seqs": [true]}),
        json!({"watermark": 0, "event_seqs": [1.5]}),
    ] {
        assert_eq!(
            message(bad_seqs),
            "task input sequences must be increasing after the watermark"
        );
    }
}
