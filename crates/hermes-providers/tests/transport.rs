//! Transport tests for the chat-completions wire conversion (LA1,
//! tasks 10-12) and profile/environment resolution (task 8/9 parts
//! that do not need the missing `hermes-config` crate).
//!
//! No network: the wire functions are pure, and provider
//! construction only reads the environment.

use std::sync::Mutex;

use hermes_providers::contract::{
    ChatMessage, ChatRequest, Provider, ProviderError, Role, ToolCall, ToolSpec,
};
use hermes_providers::registry::{
    create_provider, mark_discovered_for_tests, register_provider, reset_registry_for_tests,
};
use hermes_providers::transport::{
    build_request_body, message_to_wire, parse_response, register_chat_completions_transport,
    tool_to_wire, ChatCompletionsProvider,
};
use hermes_providers::{FixedTemperature, ProviderProfile};

static REGISTRY_TEST_LOCK: Mutex<()> = Mutex::new(());

fn alpha_profile() -> ProviderProfile {
    let mut profile = ProviderProfile::new("alpha");
    profile.base_url = "https://example.invalid/v1".into();
    profile
}

fn request() -> ChatRequest {
    ChatRequest {
        model: "model-1".into(),
        messages: vec![ChatMessage {
            role: Role::User,
            content: "hello".into(),
            ..ChatMessage::default()
        }],
        tools: Vec::new(),
        temperature: None,
        max_tokens: None,
    }
}

#[test]
fn messages_convert_to_the_wire_shape() {
    let user = message_to_wire(&ChatMessage {
        role: Role::User,
        content: "hi".into(),
        ..ChatMessage::default()
    });
    assert_eq!(user, serde_json::json!({"role": "user", "content": "hi"}));

    let assistant = message_to_wire(&ChatMessage {
        role: Role::Assistant,
        tool_calls: vec![ToolCall {
            id: "call-1".into(),
            name: "read".into(),
            arguments: "{\"path\":\"a.txt\"}".into(),
        }],
        ..ChatMessage::default()
    });
    assert_eq!(
        assistant,
        serde_json::json!({
            "role": "assistant",
            "content": "",
            "tool_calls": [{
                "id": "call-1",
                "type": "function",
                "function": {"name": "read", "arguments": "{\"path\":\"a.txt\"}"},
            }],
        })
    );

    let result = message_to_wire(&ChatMessage {
        role: Role::Tool,
        content: "file body".into(),
        tool_call_id: Some("call-1".into()),
        ..ChatMessage::default()
    });
    assert_eq!(
        result,
        serde_json::json!({"role": "tool", "content": "file body", "tool_call_id": "call-1"})
    );
}

#[test]
fn tool_schemas_convert_to_the_wire_shape() {
    let wire = tool_to_wire(&ToolSpec {
        name: "read".into(),
        description: "Read a file".into(),
        parameters: serde_json::json!({"type": "object", "properties": {"path": {"type": "string"}}}),
    });
    assert_eq!(
        wire,
        serde_json::json!({
            "type": "function",
            "function": {
                "name": "read",
                "description": "Read a file",
                "parameters": {"type": "object", "properties": {"path": {"type": "string"}}},
            },
        })
    );
}

#[test]
fn request_body_resolves_temperature_and_max_tokens() {
    // Caller default: the caller's temperature and max tokens win.
    let mut body_request = request();
    body_request.temperature = Some(0.25);
    body_request.max_tokens = Some(64);
    let body = build_request_body(&alpha_profile(), &body_request, None, false);
    assert_eq!(body["model"], "model-1");
    assert_eq!(body["temperature"], 0.25);
    assert_eq!(body["max_tokens"], 64);
    assert_eq!(body["stream"], false);

    // Profile default fills max tokens when the caller leaves it unset.
    let mut profile = alpha_profile();
    profile.default_max_tokens = Some(999);
    let body = build_request_body(&profile, &request(), None, false);
    assert_eq!(body["max_tokens"], 999);
    assert!(body.get("temperature").is_none());

    // Omit: the field never appears, even with a caller value.
    let mut profile = alpha_profile();
    profile.fixed_temperature = FixedTemperature::Omit;
    let body = build_request_body(&profile, &body_request, None, false);
    assert!(body.get("temperature").is_none());

    // Fixed: the profile's value replaces the caller's.
    let mut profile = alpha_profile();
    profile.fixed_temperature = FixedTemperature::Value(0.0);
    let body = build_request_body(&profile, &body_request, None, false);
    assert_eq!(body["temperature"], 0.0);
}

#[test]
fn request_body_applies_the_profiles_reasoning_hook() {
    // A reasoning-passthrough profile turns the hook's default
    // reasoning config into the body's `reasoning` object.
    let mut profile = alpha_profile();
    profile.reasoning_passthrough = true;
    let body = build_request_body(&profile, &request(), None, false);
    assert_eq!(body["reasoning"]["effort"], "medium");
    assert_eq!(body["reasoning"]["enabled"], true);

    // Without the profile flag, no reasoning keys appear.
    let body = build_request_body(&alpha_profile(), &request(), None, false);
    assert!(body.get("reasoning").is_none());
}

#[test]
fn request_body_carries_tools_and_stream_flag() {
    let mut body_request = request();
    body_request.tools = vec![ToolSpec {
        name: "read".into(),
        description: "Read a file".into(),
        parameters: serde_json::json!({"type": "object"}),
    }];
    let body = build_request_body(&alpha_profile(), &body_request, None, true);
    assert_eq!(body["stream"], true);
    assert_eq!(body["tools"][0]["function"]["name"], "read");
    assert_eq!(body["messages"][0]["role"], "user");
}

#[test]
fn response_parses_into_the_contract_shape() {
    let wire = serde_json::json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": "done",
                "tool_calls": [{
                    "id": "call-1",
                    "type": "function",
                    "function": {"name": "read", "arguments": "{}"},
                }],
            },
            "finish_reason": "tool_calls",
        }],
        "usage": {"prompt_tokens": 10, "completion_tokens": 4, "total_tokens": 14},
    });
    let response = parse_response("alpha", &wire).unwrap();
    assert_eq!(response.message.content, "done");
    assert_eq!(response.message.tool_calls.len(), 1);
    assert_eq!(response.message.tool_calls[0].name, "read");
    assert_eq!(response.usage.unwrap().total_tokens, 14);
    assert_eq!(
        response.finish_reason,
        Some(hermes_providers::contract::FinishReason::ToolCalls)
    );

    let empty = parse_response("alpha", &serde_json::json!({}));
    assert!(matches!(empty, Err(ProviderError::Transport { .. })));
}

#[test]
fn key_resolves_from_the_named_env_var_and_never_enters_debug() {
    let mut profile = alpha_profile();
    profile.env_vars = vec!["HBB_LAPIS_TEST_KEY".into()];
    std::env::set_var("HBB_LAPIS_TEST_KEY", "test-key-value-123");
    let provider = ChatCompletionsProvider::from_profile(profile, None, None).unwrap();
    assert_eq!(provider.name(), "alpha");
    assert!(!format!("{provider:?}").contains("test-key-value-123"));
    std::env::remove_var("HBB_LAPIS_TEST_KEY");

    // The env var is gone and no explicit key was passed: auth failure
    // at construction, not a request sent without credentials.
    let mut profile = alpha_profile();
    profile.env_vars = vec!["HBB_LAPIS_TEST_KEY".into()];
    let missing = ChatCompletionsProvider::from_profile(profile, None, None);
    assert_eq!(
        missing.err(),
        Some(ProviderError::Auth {
            provider: "alpha".into()
        })
    );
}

#[test]
fn missing_base_url_is_a_transport_error() {
    let profile = ProviderProfile::new("alpha");
    let result = ChatCompletionsProvider::from_profile(profile, None, None);
    assert!(matches!(
        result,
        Err(ProviderError::Transport { ref message, .. }) if message == "no base URL configured"
    ));
}

#[test]
fn transport_registers_only_for_chat_completions_api_key_profiles() {
    let _guard = REGISTRY_TEST_LOCK.lock().unwrap();
    reset_registry_for_tests();
    mark_discovered_for_tests();

    let mut served = alpha_profile();
    served.env_vars = vec!["HBB_LAPIS_TEST_KEY".into()];
    register_provider(served);
    let mut other = ProviderProfile::new("beta");
    other.api_mode = "anthropic_messages".into();
    register_provider(other);

    std::env::set_var("HBB_LAPIS_TEST_KEY", "test-key-value-123");
    register_chat_completions_transport();
    let provider = create_provider("alpha").unwrap();
    assert_eq!(provider.name(), "alpha");
    // The anthropic-messages profile has no registered transport yet.
    assert!(matches!(
        create_provider("beta"),
        Err(ProviderError::Model { .. })
    ));
    std::env::remove_var("HBB_LAPIS_TEST_KEY");
}
