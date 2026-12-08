//! Parity oracles for inventory key `tests.tools.test_delegate`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_delegate.py — the child
//! output-contract seams (schema coercion, contract injection, fenced JSON
//! extraction, bounded retry message). Parent/child process lifecycle cases
//! need the delegation runtime and stay with the port lane.

use hermes_tools::delegation_output_schema::{
    append_output_contract, build_retry_message, coerce_output_schema, extract_json_candidate,
};
use serde_json::{json, Value};

#[test]
fn output_schema_accepts_object_and_double_encoded_object() {
    let schema = json!({"type": "object", "properties": {"answer": {"type": "string"}}});
    let (direct, error) = coerce_output_schema(schema.clone());
    assert_eq!(direct, Some(schema.clone()));
    assert_eq!(error, None);

    let encoded = serde_json::to_string(&schema).expect("encode schema");
    let (decoded, error) = coerce_output_schema(json!(encoded));
    assert_eq!(decoded, Some(schema));
    assert_eq!(error, None);
}

#[test]
fn output_schema_rejects_wrong_shapes_with_upstream_messages() {
    let (_, error) = coerce_output_schema(json!(["not", "an", "object"]));
    assert_eq!(
        error.as_deref(),
        Some("output_schema must be a JSON Schema object, got list.")
    );
    let (_, error) = coerce_output_schema(json!("not json at all"));
    assert_eq!(
        error.as_deref(),
        Some("output_schema must be a JSON Schema object, got a non-JSON string.")
    );
    let (schema, error) = coerce_output_schema(Value::Null);
    assert_eq!(schema, None);
    assert_eq!(error, None);
}

#[test]
fn append_output_contract_is_self_contained() {
    // Upstream: test_rich_reinjection_block_is_self_contained.
    let schema = json!({"type": "object", "properties": {"answer": {"type": "string"}}});
    let contract = append_output_contract(Some("Do the task."), &schema);
    assert!(contract.starts_with("Do the task.\n\nOUTPUT CONTRACT (machine-validated):\n"));
    assert!(contract.contains("must be a single JSON object"));
    assert!(contract.contains("\"answer\""));
    assert!(
        append_output_contract(None, &schema).starts_with("OUTPUT CONTRACT (machine-validated):\n")
    );
}

#[test]
fn fenced_json_and_surrounding_prose_extract_the_payload() {
    assert_eq!(
        extract_json_candidate("Here you go:\n```json\n{\"answer\": 42}\n```\nDone."),
        "{\"answer\": 42}"
    );
    assert_eq!(extract_json_candidate("[1, 2, 3]"), "[1, 2, 3]");
    assert_eq!(extract_json_candidate("no json here"), "no json here");
}

#[test]
fn retry_message_carries_bounded_errors_verbatim() {
    // Upstream: output-contract retry turn (single bounded re-injection).
    let message = build_retry_message(&["$.answer: field required".to_string()]);
    assert!(message.contains("- $.answer: field required"));
    assert!(message.contains("Reply with ONLY the corrected JSON object"));
    assert!(message.contains("No prose, no explanations."));
}
