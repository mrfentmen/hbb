//! Rust parity test for `agent/transports/types.py` @ a6d60ed.
//!
//! Source-as-oracle for the dataclass contracts: the OpenAI usage mapping,
//! the build_tool_call serialization, the finish-reason mapping (unknown and
//! None -> stop), and the provider_data accessors.

use hermes_agent::transports::types::{
    build_tool_call, map_finish_reason, NormalizedResponse, ToolCall, Usage,
};
use serde_json::{json, Value};

// TIER: unit — mirrors Usage.from_openai: missing/None counts are 0.
// PARITY: agent/transports/types.py lines 56-58
#[test]
fn usage_from_openai_treats_missing_as_zero() {
    let usage = Usage::from_openai(&json!({
        "prompt_tokens": 10,
        "completion_tokens": null,
        "total_tokens": 25,
    }));
    assert_eq!(usage.prompt_tokens, 10);
    assert_eq!(usage.completion_tokens, 0);
    assert_eq!(usage.total_tokens, 25);
    assert_eq!(usage.cached_tokens, 0);
    assert_eq!(Usage::from_openai(&json!({})), Usage::default());
}

// TIER: unit — mirrors build_tool_call: object arguments serialize to a JSON
// string; provider fields become provider_data.
// PARITY: agent/transports/types.py lines 87-89
#[test]
fn build_tool_call_serializes_object_arguments() {
    let call = build_tool_call(
        Some("call-1"),
        "lookup",
        &json!({"query": "safe"}),
        Some(json!({"call_id": "codex-1"})),
    );
    assert_eq!(call.id.as_deref(), Some("call-1"));
    assert_eq!(call.name, "lookup");
    assert_eq!(call.arguments, r#"{"query":"safe"}"#);
    assert_eq!(call.call_id(), Some("codex-1"));
    assert_eq!(call.response_item_id(), None);

    // A string argument passes through as-is.
    let raw = build_tool_call(None, "lookup", &Value::String("raw-args".into()), None);
    assert_eq!(raw.arguments, "raw-args");
    assert_eq!(raw.id, None);
}

// TIER: unit — mirrors map_finish_reason: None and unknown reasons map to
// "stop"; a mapped reason translates.
// PARITY: agent/transports/types.py lines 92-93
#[test]
fn map_finish_reason_unknown_or_none_is_stop() {
    let mapping = vec![("max_tokens".to_owned(), "length".to_owned())];
    assert_eq!(map_finish_reason(None, &mapping), "stop");
    assert_eq!(map_finish_reason(Some("max_tokens"), &mapping), "length");
    assert_eq!(map_finish_reason(Some("end_turn"), &mapping), "stop");
}

// TIER: unit — the normalized response's provider-data accessors: protocol
// state reached without widening the shared type.
// PARITY: agent/transports/types.py lines 62-84
#[test]
fn provider_data_accessors() {
    let response = NormalizedResponse {
        content: Some("answer".into()),
        tool_calls: Some(vec![build_tool_call(
            Some("tc-1"),
            "lookup",
            &json!({}),
            Some(json!({"call_id": "c1", "response_item_id": "ri1",
                        "extra_content": {"google": {"thought_signature": "sig"}}})),
        )]),
        finish_reason: "tool_calls".into(),
        reasoning: None,
        usage: None,
        provider_data: Some(json!({
            "reasoning_details": [{"type": "reasoning.text"}],
            "codex_reasoning_items": [{"type": "reasoning"}],
            "codex_message_items": [],
        })),
    };
    assert_eq!(response.reasoning_details(), Some(&json!([{"type": "reasoning.text"}])));
    assert_eq!(response.codex_reasoning_items(), Some(&json!([{"type": "reasoning"}])));
    assert_eq!(response.codex_message_items(), Some(&json!([])));
    assert_eq!(response.anthropic_content_blocks(), None);
    assert_eq!(response.bedrock_content_blocks(), None);
    let call = &response.tool_calls.as_ref().unwrap()[0];
    assert_eq!(call.extra_content(), Some(&json!({"google": {"thought_signature": "sig"}})));
}
