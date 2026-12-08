//! Rust parity tests for `agent/auxiliary_wire.py` @ a6d60ed.
//!
//! Source-derived: `tests/agent/test_auxiliary_wire_messages.py` and
//! `tests/agent/transports/test_chat_completions_reasoning_details_replay.py`.
//! Every test builds the real chat-completions transport locally; no request
//! is sent and no live provider is used.

use hermes_agent::auxiliary_wire::{prepare_chat_messages, relay_chat_metadata, AuxiliaryWireClient};
use hermes_providers::{ChatCompletionsProvider, ProviderProfile};
use serde_json::{json, Map, Value};

fn chat_client(base_url: &str) -> ChatCompletionsProvider {
    ChatCompletionsProvider::from_profile(
        ProviderProfile::new("custom"),
        Some(base_url),
        Some("fixture-key"),
    )
    .expect("chat-completions transport builds")
}

fn kwargs(messages: Value) -> Map<String, Value> {
    json!({"model": "fixture-model", "messages": messages})
        .as_object()
        .expect("kwargs object")
        .clone()
}

// TIER: unit — mirrors test_auxiliary_chat_wire_sanitizes_without_mutating_history.
#[test]
fn chat_client_sanitizes_the_wire_copy_without_mutating_history() {
    let history = json!([{
        "role": "assistant",
        "content": "answer",
        "_db_persisted": true,
        "timestamp": 12,
        "tool_calls": [],
        "reasoning": "private",
    }]);
    let request = kwargs(history.clone());
    let client = chat_client("http://127.0.0.1:1/v1");

    let wire = prepare_chat_messages(&AuxiliaryWireClient::ChatCompletions(&client), &request);

    assert_eq!(
        wire["messages"],
        json!([{"role": "assistant", "content": "answer", "reasoning": "private"}])
    );
    assert_eq!(request["messages"], history);
}

// TIER: unit — mirrors test_auxiliary_native_adapters_keep_replay_and_tool_fields.
#[test]
fn native_adapters_keep_replay_sidecars_and_tool_fields() {
    let history = json!([{
        "role": "assistant",
        "content": "",
        "_db_persisted": true,
        "codex_reasoning_items": [{"type": "reasoning", "id": "rs_fixture"}],
        "thinking_blocks": [{"type": "thinking", "thinking": "native", "signature": "sig"}],
        "tool_calls": [{
            "id": "call_fixture",
            "type": "function",
            "function": {"name": "fixture", "arguments": "{}"},
        }],
    }]);
    let request = kwargs(history);

    let wire = prepare_chat_messages(&AuxiliaryWireClient::NativeAdapter, &request);

    assert_eq!(wire, request);
}

// TIER: unit — mirrors test_auxiliary_wire_drops_reasoning_details_only_for_non_replaying_routes.
#[test]
fn reasoning_details_replay_follows_the_resolved_route() {
    let history = json!([
        {"role": "user", "content": "hi"},
        {"role": "assistant", "content": "ok", "reasoning_details": [
            {"type": "reasoning.text", "text": "x", "signature": "E"}
        ]},
        {"role": "user", "content": "again"},
    ]);
    let original = history.clone();
    let request = kwargs(history);

    let strict = chat_client("https://api.groq.com/openai/v1");
    let strict_wire =
        prepare_chat_messages(&AuxiliaryWireClient::ChatCompletions(&strict), &request);
    assert!(strict_wire["messages"]
        .as_array()
        .expect("array")
        .iter()
        .all(|message| message.get("reasoning_details").is_none()));

    let gateway = chat_client("https://openrouter.ai/api/v1");
    let gateway_wire =
        prepare_chat_messages(&AuxiliaryWireClient::ChatCompletions(&gateway), &request);
    assert!(gateway_wire["messages"]
        .as_array()
        .expect("array")
        .iter()
        .any(|message| message.get("reasoning_details").is_some()));

    assert_eq!(request["messages"], original);
}

// TIER: unit — native assistant carriers are private to durable history.
#[test]
fn native_assistant_carriers_are_stripped_from_the_wire_copy_only() {
    let history = json!([{
        "role": "assistant",
        "content": "ok",
        "reasoning_details": [{
            "type": "hermes.native_assistant",
            "extra_content": {"google": {"thought_signature": "sig"}},
        }],
    }]);
    let original = history.clone();
    let request = kwargs(history);
    let client = chat_client("https://openrouter.ai/api/v1");

    let wire = prepare_chat_messages(&AuxiliaryWireClient::ChatCompletions(&client), &request);

    assert!(wire["messages"][0].get("reasoning_details").is_none());
    assert_eq!(request["messages"], original);
}

// TIER: unit — the guard leaves a kwargs object without messages alone.
#[test]
fn missing_messages_is_a_noop() {
    let request = json!({"model": "fixture-model"}).as_object().unwrap().clone();
    let client = chat_client("https://api.groq.com/openai/v1");

    let wire = prepare_chat_messages(&AuxiliaryWireClient::ChatCompletions(&client), &request);

    assert_eq!(wire, request);
}

// TIER: unit — mirrors relay_chat_metadata's api_mode stamp.
#[test]
fn relay_metadata_stamps_chat_completions_and_preserves_other_fields() {
    let metadata = json!({
        "auxiliary_task": "compression",
        "api_mode": "codex_responses",
    })
    .as_object()
    .unwrap()
    .clone();

    let relayed = relay_chat_metadata(&metadata);

    assert_eq!(relayed["api_mode"], "chat_completions");
    assert_eq!(relayed["auxiliary_task"], "compression");
    assert_eq!(metadata["api_mode"], "codex_responses");
}

#[test]
fn relay_metadata_stamps_empty_metadata() {
    let relayed = relay_chat_metadata(&Map::new());
    assert_eq!(relayed, json!({"api_mode": "chat_completions"}).as_object().unwrap().clone());
}
