//! Wire tests (LA4, tasks 27-28): the real chat-completions
//! transport runs over real HTTP against the local test server
//! (task 27), exchanging the saved redacted fixtures (task 28).
//! The fixtures carry synthetic values only; the credential below
//! is a test string, not a key.

mod common;

use std::time::Duration;

use common::{Route, TestServer};
use hermes_providers::base::ProviderProfile;
use hermes_providers::contract::{
    ChatEvent, ChatMessage, ChatRequest, FinishReason, Provider, ProviderError, Role,
};
use hermes_providers::retry::RetryPolicy;
use hermes_providers::transport::ChatCompletionsProvider;

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|error| panic!("read {path}: {error}"))
}

fn fixture_json(name: &str) -> serde_json::Value {
    serde_json::from_slice(&fixture(name)).expect("fixture is JSON")
}

/// The request pinned by `chat_request.json`.
fn request() -> ChatRequest {
    ChatRequest {
        model: "model-1".into(),
        messages: vec![ChatMessage {
            role: Role::User,
            content: "Say hello.".into(),
            ..ChatMessage::default()
        }],
        tools: Vec::new(),
        temperature: Some(0.5),
        max_tokens: Some(64),
    }
}

fn provider(base: &str) -> ChatCompletionsProvider {
    ChatCompletionsProvider::from_profile(
        ProviderProfile::new("alpha"),
        Some(base),
        Some("test-key-not-real"),
    )
    .expect("provider")
    .with_retry_policy(RetryPolicy {
        max_attempts: 1,
        ..RetryPolicy::default()
    })
}

#[test]
fn chat_request_and_response_cross_the_wire() {
    let server = TestServer::start(vec![Route::new(
        "POST",
        "/v1/chat/completions",
        200,
        fixture("chat_response.json"),
    )
    .header("content-type", "application/json")]);
    let base = format!("{}/v1", server.base_url());

    let response = provider(&base).request(&request()).expect("response");
    assert_eq!(response.message.content, "Hello, world");
    assert_eq!(response.finish_reason, Some(FinishReason::ToolCalls));
    let usage = response.usage.expect("usage");
    assert_eq!(usage.prompt_tokens, 10);
    assert_eq!(usage.completion_tokens, 4);
    assert_eq!(usage.total_tokens, 14);

    let recorded = server.requests();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].method, "POST");
    assert_eq!(recorded[0].path, "/v1/chat/completions");
    assert_eq!(
        recorded[0].header("authorization"),
        Some("Bearer test-key-not-real")
    );
    // The bytes on the wire are exactly the saved request fixture.
    let sent: serde_json::Value =
        serde_json::from_slice(&recorded[0].body).expect("request body is JSON");
    assert_eq!(sent, fixture_json("chat_request.json"));
}

#[test]
fn streamed_reply_crosses_the_wire() {
    let server = TestServer::start(vec![Route::new(
        "POST",
        "/v1/chat/completions",
        200,
        fixture("chat_stream.sse"),
    )
    .header("content-type", "text/event-stream")]);
    let base = format!("{}/v1", server.base_url());

    let mut events = Vec::new();
    provider(&base)
        .stream(&request(), &mut |event| events.push(event))
        .expect("stream");
    let mut content = String::new();
    let mut finish = None;
    let mut usage = None;
    for event in &events {
        match event {
            ChatEvent::TextDelta(text) => content.push_str(text),
            ChatEvent::Finish(reason) => finish = Some(reason.clone()),
            ChatEvent::Usage(value) => usage = Some(*value),
            ChatEvent::Error(error) => panic!("unexpected stream error: {error}"),
            _ => {}
        }
    }
    assert_eq!(content, "Hello, world");
    assert_eq!(finish, Some(FinishReason::ToolCalls));
    assert_eq!(usage.expect("usage").total_tokens, 14);
}

#[test]
fn http_error_maps_to_a_typed_error_over_the_wire() {
    let server = TestServer::start(vec![
        Route::new(
            "POST",
            "/v1/chat/completions",
            429,
            b"{\"error\":{\"code\":\"rate_limit_exceeded\",\"type\":\"rate_limit_error\",\"message\":\"slow down\"}}".to_vec(),
        )
        .header("retry-after", "7"),
    ]);
    let base = format!("{}/v1", server.base_url());

    let error = provider(&base).request(&request()).expect_err("429 fails");
    assert_eq!(
        error,
        ProviderError::RateLimit {
            provider: "alpha".into(),
            retry_after: Some(Duration::from_secs(7)),
        }
    );
}
