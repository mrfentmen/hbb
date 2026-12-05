//! Redaction tests (LA3, task 24): API keys, tokens, and full URLs
//! must never appear in error text, `Debug` output, or emitted
//! stream errors — including secrets planted in provider response
//! bodies and the URL a failing request was sent to.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use hermes_providers::contract::{ChatEvent, ChatRequest, Provider, ProviderError};
use hermes_providers::transport::{consume_sse_stream, ChatCompletionsProvider};
use hermes_providers::{ProviderProfile, RetryPolicy};

const KEY: &str = "sk-live-secret-999";
const TOKEN: &str = "tok-abc-777";
const URL_HOST: &str = "api.example.com";

fn secret_body() -> String {
    format!(
        "{{\"error\":{{\"message\":\"key {KEY} rejected with {TOKEN} for https://{URL_HOST}/v1/chat\"}}}}"
    )
}

fn assert_clean(error: &ProviderError) {
    for rendered in [format!("{error}"), format!("{error:?}")] {
        assert!(!rendered.contains(KEY), "key leaked: {rendered}");
        assert!(!rendered.contains(TOKEN), "token leaked: {rendered}");
        assert!(!rendered.contains(URL_HOST), "url leaked: {rendered}");
    }
}

#[test]
fn error_bodies_never_reach_error_output() {
    let body = secret_body();
    for status in [400, 401, 403, 429, 500] {
        assert_clean(&ProviderError::from_http_status(
            "alpha",
            "model-1",
            status,
            Some(&body),
        ));
    }
    let rate_limit = ProviderError::from_http_status("alpha", "model-1", 429, Some(&body))
        .with_retry_after(Some(Duration::from_secs(3)));
    assert_clean(&rate_limit);
}

#[test]
fn provider_debug_never_contains_the_key() {
    let mut profile = ProviderProfile::new("alpha");
    profile.base_url = "https://example.invalid/v1".into();
    profile.env_vars = vec!["HBB_LAPIS_REDACTION_KEY".into()];
    std::env::set_var("HBB_LAPIS_REDACTION_KEY", KEY);
    let provider = ChatCompletionsProvider::from_profile(profile, None, None).unwrap();
    assert!(!format!("{provider:?}").contains(KEY));
    std::env::remove_var("HBB_LAPIS_REDACTION_KEY");
}

#[test]
fn send_failure_error_never_contains_the_request_url() {
    // A closed loopback port: the connect fails at once, and the
    // raw reqwest error for it names the full URL — the transport
    // must strip it before the error reaches the caller.
    let mut profile = ProviderProfile::new("alpha");
    profile.base_url = "http://127.0.0.1:1/v1".into();
    let provider = ChatCompletionsProvider::from_profile(profile, None, None)
        .unwrap()
        .with_retry_policy(RetryPolicy {
            max_attempts: 1,
            ..RetryPolicy::default()
        });
    let request = ChatRequest {
        model: "model-1".into(),
        messages: Vec::new(),
        tools: Vec::new(),
        temperature: None,
        max_tokens: None,
    };
    let error = provider.request(&request).err().unwrap();
    let text = format!("{error}");
    assert!(!text.contains("127.0.0.1"), "request url leaked: {text}");
}

#[test]
fn stream_error_chunks_never_reach_error_output() {
    let stream = format!(
        "data: {{\"error\":{{\"message\":\"failed for {KEY} at https://{URL_HOST}/v1\"}}}}\n\n"
    );
    let cancelled = AtomicBool::new(false);
    let mut events = Vec::new();
    let result = consume_sse_stream(
        "alpha",
        std::io::Cursor::new(stream.into_bytes()),
        &cancelled,
        &mut |event| events.push(event),
    );
    let error = result.err().unwrap();
    assert_clean(&error);
    match events.last() {
        Some(ChatEvent::Error(event_error)) => assert_clean(event_error),
        other => panic!("expected a final error event, got {other:?}"),
    }
}
