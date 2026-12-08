// Tier: unit — mirrors tests/providers/test_google_cutover_surface.py.

use hermes_agent::output_budget_timeout::{
    output_budget_hops, output_budget_stale_multiplier, OUTPUT_BUDGET_HOP_TOKENS,
};
use serde_json::{json, Number, Value};

#[test]
fn upstream_oracle_budget_of_262144_is_eight_hops() {
    let payload = json!({"extra_body": {"max_output_tokens": 262_144}});
    assert_eq!(output_budget_stale_multiplier(Some(&payload)), 8);
}

#[test]
fn hop_count_is_a_ceiling_with_a_one_floor() {
    assert_eq!(OUTPUT_BUDGET_HOP_TOKENS, 32_768);
    for (budget, expected) in [
        (0, 1),
        (1, 1),
        (32_768, 1),
        (32_769, 2),
        (65_536, 2),
        (262_144, 8),
        (-1, 1),
        (-32_768, 1),
    ] {
        assert_eq!(
            output_budget_hops(Some(&json!(budget))),
            expected,
            "budget {budget}"
        );
    }
}

#[test]
fn only_json_integers_count_as_a_budget() {
    // Python excludes bool even though it is an int subclass.
    let non_integers = [
        json!(true),
        json!(false),
        json!(32_768.0),
        json!("32768"),
        json!([32_768]),
        json!({"budget": 32_768}),
        Value::Null,
    ];
    for value in &non_integers {
        assert_eq!(output_budget_hops(Some(value)), 1, "value {value}");
    }
    assert_eq!(output_budget_hops(None), 1);
}

#[test]
fn non_mapping_payloads_and_extra_body_default_to_one() {
    let payloads = [
        Value::Null,
        json!([]),
        json!("extra_body"),
        json!({}),
        json!({"extra_body": null}),
        json!({"extra_body": []}),
        json!({"extra_body": {}}),
    ];
    for payload in &payloads {
        assert_eq!(
            output_budget_stale_multiplier(Some(payload)),
            1,
            "payload {payload}"
        );
    }
    assert_eq!(output_budget_stale_multiplier(None), 1);
}

#[test]
fn integer_above_i64_max_saturates() {
    let huge = Value::Number(Number::from(u64::MAX));
    assert_eq!(
        output_budget_hops(Some(&huge)),
        i64::MAX / OUTPUT_BUDGET_HOP_TOKENS + 1
    );
}
