//! Parity tests for `gateway/hosted_room_task_input.py` @ a6d60ed.
//!
//! Upstream has no dedicated test file. These cases come from the four
//! `ValueError` branches of `validate_task_input` plus the invalid-context
//! case in `tests/contracts/gateway/test_hosted_room_policy_contract.py`.

use serde_json::{json, Value};

use hermes_gateway::hosted_room_task_input::{self, TaskInputError, MAX_TASK_INPUT_EVENTS};

fn context(watermark: Value, seqs: Value) -> Value {
    json!({"watermark": watermark, "event_seqs": seqs})
}

fn error(value: &Value) -> String {
    hosted_room_task_input::validate_task_input(value)
        .unwrap_err()
        .to_string()
}

#[test]
fn valid_context_returns_normalized_object() {
    let value = context(json!(7), json!([8, 9]));
    assert_eq!(
        hosted_room_task_input::validate_task_input(&value).unwrap(),
        json!({"watermark": 7, "event_seqs": [8, 9]})
    );
}

#[test]
fn context_must_be_object_with_exactly_two_keys() {
    for value in [
        json!(null),
        json!([]),
        json!(0),
        json!("x"),
        json!({"watermark": 0}),
        json!({"event_seqs": [1]}),
        json!({"watermark": 0, "event_seqs": [1], "extra": true}),
    ] {
        assert_eq!(error(&value), "invalid task input context");
    }
}

#[test]
fn watermark_must_be_a_nonnegative_integer() {
    for watermark in [json!(-1), json!(1.0), json!(true), json!("1"), json!(null)] {
        assert_eq!(error(&context(watermark, json!([1]))), "invalid task input watermark");
    }
}

#[test]
fn event_seqs_must_be_an_array_within_the_bound() {
    let too_many: Vec<u64> = (1..=MAX_TASK_INPUT_EVENTS as u64 + 1).collect();
    for seqs in [
        json!([]),
        json!(too_many),
        json!("1"),
        json!(null),
        json!({}),
    ] {
        assert_eq!(error(&context(json!(0), seqs)), "task input context exceeded its bound");
    }
}

#[test]
fn exactly_max_event_count_is_accepted() {
    let seqs: Vec<u64> = (1..=MAX_TASK_INPUT_EVENTS as u64).collect();
    let value = context(json!(0), json!(seqs));
    let result = hosted_room_task_input::validate_task_input(&value).unwrap();
    let admitted = result["event_seqs"].as_array().unwrap();
    assert_eq!(admitted.len(), MAX_TASK_INPUT_EVENTS);
    assert_eq!(admitted[MAX_TASK_INPUT_EVENTS - 1].as_u64(), Some(MAX_TASK_INPUT_EVENTS as u64));
}

#[test]
fn sequences_must_strictly_increase_after_the_watermark() {
    for (watermark, seqs) in [
        (json!(0), json!([0])),
        (json!(0), json!([2, 1])),
        (json!(0), json!([1, 1])),
        (json!(5), json!([6, 3])),
    ] {
        assert_eq!(
            error(&context(watermark, seqs)),
            "task input sequences must be increasing after the watermark"
        );
    }
}

#[test]
fn sequences_must_be_integers_bounded_by_i64_max() {
    let above_ceiling = i64::MAX as u64 + 1;
    for seqs in [
        json!([true]),
        json!([1.0]),
        json!(["1"]),
        json!([null]),
        json!([above_ceiling]),
    ] {
        assert_eq!(
            error(&context(json!(0), seqs)),
            "task input sequences must be increasing after the watermark"
        );
    }
}

#[test]
fn i64_max_sequence_is_accepted() {
    let max = i64::MAX as u64;
    let value = context(json!(max - 2), json!([max - 1, max]));
    assert_eq!(
        hosted_room_task_input::validate_task_input(&value).unwrap(),
        json!({"watermark": max - 2, "event_seqs": [max - 1, max]})
    );
}

#[test]
fn watermark_at_i64_max_leaves_no_admissible_sequence() {
    let max = i64::MAX as u64;
    assert_eq!(
        error(&context(json!(max), json!([1]))),
        "task input sequences must be increasing after the watermark"
    );
}

#[test]
fn error_messages_match_upstream_value_errors() {
    assert_eq!(TaskInputError::InvalidContext.as_str(), "invalid task input context");
    assert_eq!(TaskInputError::InvalidWatermark.as_str(), "invalid task input watermark");
    assert_eq!(TaskInputError::BoundExceeded.as_str(), "task input context exceeded its bound");
    assert_eq!(
        TaskInputError::NotIncreasing.as_str(),
        "task input sequences must be increasing after the watermark"
    );
}
