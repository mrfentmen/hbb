//! Contract tests for the runtime provider surface (LA0): trait
//! shape, event order, cancellation, HTTP error mapping, and runtime
//! registry resolution through aliases.
//!
//! The double below stands in for a transport. It lives only in this
//! test target; production code never selects it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use hermes_providers::contract::{
    stream_chat, ChatEvent, ChatMessage, ChatRequest, ChatResponse, FinishReason, Provider,
    ProviderError, Role, ToolCall, ToolSpec, Usage,
};
use hermes_providers::registry::{
    create_provider, mark_discovered_for_tests, register_provider, register_provider_factory,
    reset_registry_for_tests,
};
use hermes_providers::ProviderProfile;

static REGISTRY_TEST_LOCK: Mutex<()> = Mutex::new(());

struct DoubleProvider {
    profile: ProviderProfile,
    cancelled: Arc<AtomicBool>,
}

impl DoubleProvider {
    fn new(profile: ProviderProfile) -> Self {
        Self {
            profile,
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl Provider for DoubleProvider {
    fn name(&self) -> &str {
        &self.profile.name
    }

    fn profile(&self) -> &ProviderProfile {
        &self.profile
    }

    fn resolve(&self, model: &str) -> Result<String, ProviderError> {
        if model.is_empty() || model == "missing" {
            return Err(ProviderError::Model {
                provider: self.profile.name.clone(),
                model: model.to_string(),
            });
        }
        Ok(model.to_string())
    }

    fn request(&self, request: &ChatRequest) -> Result<ChatResponse, ProviderError> {
        self.resolve(&request.model)?;
        let content: String = request
            .messages
            .iter()
            .map(|message| message.content.as_str())
            .collect();
        Ok(ChatResponse {
            message: ChatMessage {
                role: Role::Assistant,
                content,
                ..ChatMessage::default()
            },
            usage: Some(Usage {
                prompt_tokens: 3,
                completion_tokens: 2,
                total_tokens: 5,
            }),
            finish_reason: Some(FinishReason::Stop),
        })
    }

    fn stream(
        &self,
        request: &ChatRequest,
        emit: &mut dyn FnMut(ChatEvent),
    ) -> Result<(), ProviderError> {
        self.resolve(&request.model)?;
        for chunk in ["a", "b"] {
            if self.cancelled.load(Ordering::SeqCst) {
                return Err(ProviderError::Transport {
                    provider: self.profile.name.clone(),
                    message: "stream cancelled".into(),
                });
            }
            emit(ChatEvent::TextDelta(chunk.into()));
        }
        emit(ChatEvent::Usage(Usage {
            prompt_tokens: 3,
            completion_tokens: 2,
            total_tokens: 5,
        }));
        emit(ChatEvent::Finish(FinishReason::Stop));
        Ok(())
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
}

fn request() -> ChatRequest {
    ChatRequest {
        model: "model-1".into(),
        messages: vec![ChatMessage {
            role: Role::User,
            content: "hello".into(),
            ..ChatMessage::default()
        }],
        tools: vec![ToolSpec {
            name: "read".into(),
            description: "Read a file".into(),
            parameters: serde_json::json!({"type": "object"}),
        }],
        temperature: Some(0.5),
        max_tokens: Some(128),
    }
}

#[test]
fn request_carries_the_contract_fields_and_returns_a_response() {
    let provider = DoubleProvider::new(ProviderProfile::new("alpha"));
    let request = request();
    assert_eq!(request.model, "model-1");
    assert_eq!(request.tools.len(), 1);
    assert_eq!(request.tools[0].name, "read");
    assert_eq!(request.temperature, Some(0.5));
    assert_eq!(request.max_tokens, Some(128));

    let response = provider.request(&request).unwrap();
    assert_eq!(response.message.role, Role::Assistant);
    assert_eq!(response.message.content, "hello");
    assert_eq!(response.usage.unwrap().total_tokens, 5);
    assert_eq!(response.finish_reason, Some(FinishReason::Stop));
}

#[test]
fn stream_chat_emits_events_in_order() {
    let provider = DoubleProvider::new(ProviderProfile::new("alpha"));
    let mut events = Vec::new();
    stream_chat(&provider, &request(), &mut |event| events.push(event)).unwrap();
    assert_eq!(
        events,
        vec![
            ChatEvent::TextDelta("a".into()),
            ChatEvent::TextDelta("b".into()),
            ChatEvent::Usage(Usage {
                prompt_tokens: 3,
                completion_tokens: 2,
                total_tokens: 5,
            }),
            ChatEvent::Finish(FinishReason::Stop),
        ]
    );
}

#[test]
fn cancel_stops_the_stream_and_cancel_before_start_fails_fast() {
    let provider = DoubleProvider::new(ProviderProfile::new("alpha"));
    let mut events = Vec::new();
    let result = provider.stream(&request(), &mut |event| {
        if matches!(event, ChatEvent::TextDelta(_)) {
            provider.cancel();
        }
        events.push(event);
    });
    assert_eq!(events, vec![ChatEvent::TextDelta("a".into())]);
    assert!(matches!(
        result,
        Err(ProviderError::Transport { ref message, .. }) if message == "stream cancelled"
    ));

    let provider = DoubleProvider::new(ProviderProfile::new("alpha"));
    provider.cancel();
    let mut events = Vec::new();
    let result = provider.stream(&request(), &mut |event| events.push(event));
    assert!(events.is_empty());
    assert!(result.is_err());
}

#[test]
fn resolve_rejects_a_model_the_provider_does_not_serve() {
    let provider = DoubleProvider::new(ProviderProfile::new("alpha"));
    assert_eq!(provider.resolve("model-1").unwrap(), "model-1");
    assert_eq!(
        provider.resolve("missing"),
        Err(ProviderError::Model {
            provider: "alpha".into(),
            model: "missing".into(),
        })
    );
}

#[test]
fn tool_call_and_tool_result_messages_keep_their_shape() {
    let call = ToolCall {
        id: "call-1".into(),
        name: "read".into(),
        arguments: "{\"path\":\"a.txt\"}".into(),
    };
    let assistant = ChatMessage {
        role: Role::Assistant,
        tool_calls: vec![call],
        ..ChatMessage::default()
    };
    assert_eq!(assistant.tool_calls[0].id, "call-1");
    let result = ChatMessage {
        role: Role::Tool,
        content: "file body".into(),
        tool_call_id: Some("call-1".into()),
        ..ChatMessage::default()
    };
    assert_eq!(result.tool_call_id.as_deref(), Some("call-1"));
}

#[test]
fn http_status_maps_to_the_typed_errors() {
    let cases: Vec<(u16, Option<&str>, ProviderError)> = vec![
        (
            401,
            None,
            ProviderError::Auth {
                provider: "alpha".into(),
            },
        ),
        (
            403,
            None,
            ProviderError::Auth {
                provider: "alpha".into(),
            },
        ),
        (
            402,
            None,
            ProviderError::Payment {
                provider: "alpha".into(),
            },
        ),
        (
            429,
            None,
            ProviderError::RateLimit {
                provider: "alpha".into(),
                retry_after: None,
            },
        ),
        (
            404,
            None,
            ProviderError::Model {
                provider: "alpha".into(),
                model: "model-1".into(),
            },
        ),
        (
            400,
            Some("{\"error\":{\"code\":\"context_length_exceeded\"}}"),
            ProviderError::Context {
                provider: "alpha".into(),
                message: "context length exceeded".into(),
            },
        ),
        (
            400,
            Some("bad request"),
            ProviderError::Transport {
                provider: "alpha".into(),
                message: "HTTP 400".into(),
            },
        ),
        (
            500,
            None,
            ProviderError::Transport {
                provider: "alpha".into(),
                message: "HTTP 500".into(),
            },
        ),
    ];
    for (status, body, expected) in cases {
        assert_eq!(
            ProviderError::from_http_status("alpha", "model-1", status, body),
            expected,
            "status {status}"
        );
    }
}

#[test]
fn error_output_never_contains_the_response_body() {
    let body = "{\"error\":{\"message\":\"invalid key sk-test-secret-123\"}}";
    let error = ProviderError::from_http_status("alpha", "model-1", 401, Some(body));
    assert!(!format!("{error}").contains("sk-test-secret-123"));
    assert!(!format!("{error:?}").contains("sk-test-secret-123"));
}

fn double_factory(profile: &ProviderProfile) -> Result<Box<dyn Provider>, ProviderError> {
    Ok(Box::new(DoubleProvider::new(profile.clone())))
}

#[test]
fn registry_resolves_alias_and_normalizes_the_name() {
    let _guard = REGISTRY_TEST_LOCK.lock().unwrap();
    reset_registry_for_tests();
    mark_discovered_for_tests();

    let mut profile = ProviderProfile::new("alpha");
    profile.aliases = vec!["a".into()];
    register_provider(profile);
    register_provider_factory("Alpha", double_factory);

    let provider = create_provider("  A ").unwrap();
    assert_eq!(provider.name(), "alpha");
    assert_eq!(provider.profile().name, "alpha");
    assert_eq!(provider.resolve("model-1").unwrap(), "model-1");
}

#[test]
fn registry_rejects_unknown_names_and_providers_without_a_transport() {
    let _guard = REGISTRY_TEST_LOCK.lock().unwrap();
    reset_registry_for_tests();
    mark_discovered_for_tests();

    register_provider(ProviderProfile::new("beta"));

    assert_eq!(
        create_provider("nope").err(),
        Some(ProviderError::Model {
            provider: "nope".into(),
            model: String::new(),
        })
    );
    // The profile exists, but no factory registered for it: resolution
    // fails as not available instead of inventing a provider.
    assert_eq!(
        create_provider("beta").err(),
        Some(ProviderError::Model {
            provider: "beta".into(),
            model: String::new(),
        })
    );
}

#[test]
fn error_bodies_classify_beyond_the_status_code() {
    // LA3 task 19: a structured error body that names a specific
    // failure wins over the status code (except on 401).
    let cases: Vec<(u16, &str, ProviderError)> = vec![
        (
            403,
            "{\"error\":{\"code\":\"rate_limit_exceeded\"}}",
            ProviderError::RateLimit {
                provider: "alpha".into(),
                retry_after: None,
            },
        ),
        (
            400,
            "{\"error\":{\"code\":\"model_not_found\"}}",
            ProviderError::Model {
                provider: "alpha".into(),
                model: "model-1".into(),
            },
        ),
        (
            400,
            "{\"error\":{\"type\":\"insufficient_quota\"}}",
            ProviderError::Payment {
                provider: "alpha".into(),
            },
        ),
        (
            400,
            "{\"error\":{\"type\":\"context_length_exceeded\"}}",
            ProviderError::Context {
                provider: "alpha".into(),
                message: "context length exceeded".into(),
            },
        ),
        // 401 is an auth failure whatever the body claims.
        (
            401,
            "{\"error\":{\"code\":\"rate_limit_exceeded\"}}",
            ProviderError::Auth {
                provider: "alpha".into(),
            },
        ),
    ];
    for (status, body, expected) in cases {
        assert_eq!(
            ProviderError::from_http_status("alpha", "model-1", status, Some(body)),
            expected,
            "status {status} body {body}"
        );
    }
}
