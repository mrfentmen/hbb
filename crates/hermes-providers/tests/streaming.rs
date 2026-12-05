//! Streaming tests (LA2, tasks 13-18). The SSE consumer is fed
//! recorded bytes; no network. A local HTTP double is not needed:
//! `consume_sse_stream` takes any reader, and the transport passes
//! it the live response body.

use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use hermes_providers::contract::{ChatEvent, FinishReason, ProviderError, ToolCall, Usage};
use hermes_providers::transport::{consume_sse_stream, parse_response};

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|error| panic!("read {path}: {error}"))
}

fn run_stream(bytes: &[u8]) -> (Vec<ChatEvent>, Result<(), ProviderError>) {
    let cancelled = AtomicBool::new(false);
    let mut events = Vec::new();
    let result = consume_sse_stream(
        "alpha",
        Cursor::new(bytes.to_vec()),
        &cancelled,
        &mut |event| {
            events.push(event);
        },
    );
    (events, result)
}

#[test]
fn replayed_stream_reconstructs_the_json_response() {
    let (events, result) = run_stream(&fixture("chat_stream.sse"));
    result.unwrap();

    let wire: serde_json::Value = serde_json::from_slice(&fixture("chat_response.json")).unwrap();
    let response = parse_response("alpha", &wire).unwrap();

    let mut content = String::new();
    let mut reasoning = String::new();
    let mut tool_calls = Vec::new();
    let mut usage = None;
    let mut finish = None;
    for event in &events {
        match event {
            ChatEvent::TextDelta(text) => content.push_str(text),
            ChatEvent::ReasoningDelta(text) => reasoning.push_str(text),
            ChatEvent::ToolCall(call) => tool_calls.push(call.clone()),
            ChatEvent::Usage(value) => usage = Some(*value),
            ChatEvent::Finish(reason) => finish = Some(reason.clone()),
            ChatEvent::Error(error) => panic!("unexpected stream error: {error}"),
        }
    }

    // Text deltas arrive in order and rebuild the message exactly.
    assert_eq!(content, response.message.content);
    assert_eq!(content, "Hello, world");
    // Reasoning deltas accumulate separately from the text.
    assert_eq!(reasoning, "Let me think.");
    // Tool-call argument fragments assemble into the complete call.
    assert_eq!(
        tool_calls,
        vec![ToolCall {
            id: "call-1".into(),
            name: "read".into(),
            arguments: "{\"path\":\"a.txt\"}".into(),
        }]
    );
    assert_eq!(tool_calls, response.message.tool_calls);
    // Usage arrives at stream end; the finish reason is normalized.
    assert_eq!(
        usage,
        Some(Usage {
            prompt_tokens: 10,
            completion_tokens: 4,
            total_tokens: 14,
        })
    );
    assert_eq!(usage, response.usage);
    assert_eq!(finish, Some(FinishReason::ToolCalls));
    assert_eq!(finish, response.finish_reason);
    // Event order: deltas first, then tool call, usage, finish.
    assert!(matches!(events.first(), Some(ChatEvent::ReasoningDelta(_))));
    assert!(matches!(events[events.len() - 3], ChatEvent::ToolCall(_)));
    assert!(matches!(events[events.len() - 2], ChatEvent::Usage(_)));
    assert!(matches!(events.last(), Some(ChatEvent::Finish(_))));
}

#[test]
fn finish_reason_normalizes_and_usage_is_optional() {
    let sse = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"abc\"},\"finish_reason\":null}]}\n",
        "\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n",
        "\n",
        "data: [DONE]\n",
    );
    let (events, result) = run_stream(sse.as_bytes());
    result.unwrap();
    assert_eq!(
        events,
        vec![
            ChatEvent::TextDelta("abc".into()),
            ChatEvent::Finish(FinishReason::Length),
        ]
    );
}

#[test]
fn cancellation_stops_the_stream_at_the_next_frame() {
    let sse = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"one\"},\"finish_reason\":null}]}\n",
        "\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"two\"},\"finish_reason\":null}]}\n",
        "\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n",
        "\n",
        "data: [DONE]\n",
    );
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancelled);
    let mut events = Vec::new();
    let result = consume_sse_stream(
        "alpha",
        Cursor::new(sse.as_bytes().to_vec()),
        &cancelled,
        &mut |event| {
            if matches!(event, ChatEvent::TextDelta(_)) {
                flag.store(true, Ordering::SeqCst);
            }
            events.push(event);
        },
    );
    assert!(matches!(
        result,
        Err(ProviderError::Transport { ref message, .. }) if message == "stream cancelled"
    ));
    // Only the first delta was delivered; the error event closes it.
    assert_eq!(events.len(), 2);
    assert_eq!(events[0], ChatEvent::TextDelta("one".into()));
    assert!(matches!(events[1], ChatEvent::Error(_)));
}

#[test]
fn malformed_chunk_is_a_transport_error_not_a_panic() {
    let (events, result) = run_stream(b"data: {not json}\n\ndata: [DONE]\n");
    assert!(matches!(result, Err(ProviderError::Transport { .. })));
    assert!(matches!(events.last(), Some(ChatEvent::Error(_))));
}
