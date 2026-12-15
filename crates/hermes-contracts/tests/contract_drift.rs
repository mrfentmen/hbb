//! Buffy B12: compile-time contract tests over the eight frozen interfaces.
//!
//! Each test names the exact frozen type, field, variant, or function
//! signature. If a signature drifts, this crate fails to build — that is
//! the test. Runtime asserts pin only stable semantics that hold without
//! I/O (no database, no network, no process environment).
//!
//! The `fn(...)` signature pins below are intentionally complex: the
//! complexity is the test. Clippy's type-complexity lint stays off here.
#![allow(clippy::type_complexity)]

use std::path::PathBuf;
use std::time::Duration;

use hermes_agent::event::{AgentEvent, EventEnvelope};
use hermes_agent::prompt::PromptInput;
use hermes_agent::turn::TurnId;
use hermes_config::home::resolve_home_from;
use hermes_config::{Config, HermesHome, Profile};
use hermes_providers::contract::{
    stream_chat, ChatEvent, ChatMessage, ChatRequest, ChatResponse, FinishReason, Provider,
    ProviderError, Role, ToolSpec, Usage,
};
use hermes_state::crud::{MessageInput, NewSession, SessionRow, StoredMessage};
use hermes_state::state::{SessionDB, WriteError};
use hermes_tools::tool::{Approval, Capability, Tool, ToolCall, ToolError, ToolResult};
use serde_json::json;

// B1-7: config/profile contract.
#[test]
fn home_profile_paths_match_the_frozen_layout() {
    let profile = Profile {
        name: "default".to_string(),
        path: PathBuf::from("/tmp/hbb-drift"),
    };
    assert!(profile.is_default());
    assert_eq!(
        profile.config_path(),
        PathBuf::from("/tmp/hbb-drift/config.yaml")
    );
    assert_eq!(profile.env_path(), PathBuf::from("/tmp/hbb-drift/.env"));

    let home = HermesHome {
        root: PathBuf::from("/tmp/hbb-drift"),
        profile,
    };
    assert_eq!(
        home.config_path(),
        PathBuf::from("/tmp/hbb-drift/config.yaml")
    );
    assert_eq!(home.env_path(), PathBuf::from("/tmp/hbb-drift/.env"));
    assert_eq!(home.auth_path(), PathBuf::from("/tmp/hbb-drift/auth.json"));

    let named = Profile {
        name: "work".to_string(),
        path: PathBuf::from("/tmp/hbb-drift/profiles/work"),
    };
    assert!(!named.is_default());
    assert_eq!(
        named.config_path(),
        PathBuf::from("/tmp/hbb-drift/profiles/work/config.yaml")
    );

    // Resolution and load entry points keep their signatures.
    let _resolve: fn(Option<String>, Option<String>, Option<&str>) -> anyhow::Result<HermesHome> =
        resolve_home_from;
    let _load: fn(&HermesHome) -> anyhow::Result<Config> = Config::load;
}

// B1-8: state/session contract — rows, inputs, and the CRUD signatures.
#[test]
fn session_rows_inputs_and_crud_signatures() {
    let row = SessionRow {
        id: "s1".to_string(),
        message_count: 3,
        archived: false,
        ..Default::default()
    };
    assert_eq!(row.id, "s1");

    let input = MessageInput {
        role: "user".to_string(),
        observed: true,
        ..Default::default()
    };
    assert!(input.observed);

    let opts = NewSession {
        model: Some("m".to_string()),
        ..Default::default()
    };
    assert_eq!(opts.model.as_deref(), Some("m"));

    let stored = StoredMessage {
        session_id: "s1".to_string(),
        role: "assistant".to_string(),
        ..Default::default()
    };
    assert_eq!(stored.session_id, "s1");

    // CRUD entry points keep their exact signatures.
    let _create: fn(&SessionDB, &str, &str, &NewSession) -> Result<String, WriteError> =
        SessionDB::create_session;
    let _get: fn(&SessionDB, &str) -> Result<Option<SessionRow>, WriteError> =
        SessionDB::get_session;
    let _append: fn(&SessionDB, &str, &MessageInput, Option<&str>) -> Result<i64, WriteError> =
        SessionDB::append_message;
    let _messages: fn(
        &SessionDB,
        &str,
        bool,
        Option<i64>,
        i64,
    ) -> Result<Vec<StoredMessage>, WriteError> = SessionDB::get_messages;
    let _sanitize: fn(&str) -> Result<Option<String>, String> = SessionDB::sanitize_title;
}

// B1-9: provider contract — request, stream event, typed error.
#[test]
fn provider_request_stream_event_and_typed_error() {
    let request = ChatRequest {
        model: "m".to_string(),
        messages: vec![ChatMessage {
            role: Role::User,
            content: "hi".to_string(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }],
        tools: vec![ToolSpec {
            name: "read".to_string(),
            description: "read a file".to_string(),
            parameters: json!({"type": "object"}),
        }],
        temperature: Some(0.2),
        max_tokens: Some(128),
    };
    assert_eq!(request.model, "m");

    let response = ChatResponse {
        message: request.messages[0].clone(),
        usage: Some(Usage {
            prompt_tokens: 1,
            completion_tokens: 1,
            total_tokens: 2,
        }),
        finish_reason: Some(FinishReason::Stop),
    };
    assert_eq!(response.usage.map(|u| u.total_tokens), Some(2));

    // Every stream-event and error variant keeps its shape.
    let events = [
        ChatEvent::TextDelta("t".to_string()),
        ChatEvent::ReasoningDelta("r".to_string()),
        ChatEvent::ToolCall(hermes_providers::contract::ToolCall::default()),
        ChatEvent::Usage(Usage::default()),
        ChatEvent::Finish(FinishReason::Length),
        ChatEvent::Finish(FinishReason::ToolCalls),
        ChatEvent::Finish(FinishReason::Other("x".to_string())),
        ChatEvent::Error(ProviderError::Transport {
            provider: "p".to_string(),
            message: "m".to_string(),
        }),
    ];
    assert_eq!(events.len(), 8);
    let errors = [
        ProviderError::Auth {
            provider: "p".to_string(),
        },
        ProviderError::RateLimit {
            provider: "p".to_string(),
            retry_after: Some(Duration::from_secs(1)),
        },
        ProviderError::Payment {
            provider: "p".to_string(),
        },
        ProviderError::Context {
            provider: "p".to_string(),
            message: "m".to_string(),
        },
        ProviderError::Model {
            provider: "p".to_string(),
            model: "m".to_string(),
        },
    ];
    assert_eq!(errors.len(), 5);
    let roles = [Role::System, Role::User, Role::Assistant, Role::Tool];
    assert_eq!(roles.len(), 4);

    // The frozen loop entry point keeps its signature.
    let _entry: fn(
        &dyn Provider,
        &ChatRequest,
        &mut dyn FnMut(ChatEvent),
    ) -> Result<(), ProviderError> = stream_chat;
}

// The Provider trait keeps its six methods; checked at definition time.
#[allow(dead_code)]
fn exercise_provider(provider: &dyn Provider, request: &ChatRequest) {
    let _ = provider.name();
    let _ = provider.profile().name.clone();
    let _ = provider.resolve("model");
    let _ = provider.request(request);
    let _ = provider.stream(request, &mut |_| {});
    provider.cancel();
}

#[test]
fn provider_trait_object_is_usable() {
    let _f = exercise_provider as fn(&dyn Provider, &ChatRequest) -> ();
}

// B1-10: prompt contract.
#[test]
fn prompt_input_keeps_its_slots_and_caps() {
    let input = PromptInput {
        home: PathBuf::from("/tmp/hbb-drift"),
        cwd: PathBuf::from("/tmp/hbb-drift/proj"),
        base_identity: "hermes".to_string(),
        memory_char_limit: 1000,
        user_char_limit: 500,
        file_char_limit: 2000,
    };
    assert_eq!(input.memory_char_limit, 1000);
    assert_eq!(input.file_char_limit, 2000);
}

// B1-11: tool, approval, and event contracts.
struct StubTool;

impl Tool for StubTool {
    fn name(&self) -> &str {
        "stub"
    }

    fn description(&self) -> &str {
        "drift pin"
    }

    fn schema(&self) -> serde_json::Value {
        json!({"type": "object"})
    }

    fn capability(&self) -> Capability {
        Capability::Read
    }

    fn execute(&self, call: &ToolCall) -> Result<ToolResult, ToolError> {
        Ok(ToolResult {
            text: call.name.clone(),
            data: json!(null),
            truncated: false,
        })
    }
}

#[test]
fn tool_trait_approval_mapping_and_envelope() {
    let tool = StubTool;
    assert_eq!(tool.name(), "stub");
    // Default approval follows the capability mapping; fail-closed elsewhere.
    assert_eq!(tool.approval(), Approval::Auto);
    assert_eq!(Capability::Read.default_approval(), Approval::Auto);
    assert_eq!(
        Capability::Write.default_approval(),
        Approval::NeedsApproval
    );
    assert_eq!(
        Capability::Network.default_approval(),
        Approval::NeedsApproval
    );
    assert_eq!(
        Capability::Destructive.default_approval(),
        Approval::NeedsApproval
    );

    let call = ToolCall::new("stub", json!({}));
    assert!(call.id.starts_with("call-"));
    let result = tool.execute(&call).expect("stub never fails");
    assert!(!result.truncated);

    let failures = [
        ToolError::InvalidArgs("a".to_string()),
        ToolError::Denied("d".to_string()),
        ToolError::NotFound("n".to_string()),
        ToolError::Transport("t".to_string()),
    ];
    assert_eq!(failures.len(), 4);

    // Every agent-event variant keeps its fields and wire names.
    let cases: Vec<(AgentEvent, &str)> = vec![
        (
            AgentEvent::MessageStart {
                turn_id: TurnId::new(),
            },
            "message.start",
        ),
        (
            AgentEvent::MessageDelta {
                turn_id: TurnId::new(),
                text: "t".to_string(),
            },
            "message.delta",
        ),
        (
            AgentEvent::MessageComplete {
                turn_id: TurnId::new(),
                text: "t".to_string(),
            },
            "message.complete",
        ),
        (
            AgentEvent::ReasoningDelta {
                turn_id: TurnId::new(),
                text: "r".to_string(),
            },
            "reasoning.delta",
        ),
        (
            AgentEvent::ToolStart {
                turn_id: TurnId::new(),
                call_id: "c".to_string(),
                name: "n".to_string(),
            },
            "tool.start",
        ),
        (
            AgentEvent::ToolComplete {
                turn_id: TurnId::new(),
                call_id: "c".to_string(),
                result: json!({}),
            },
            "tool.complete",
        ),
        (
            AgentEvent::ToolError {
                turn_id: TurnId::new(),
                call_id: "c".to_string(),
                message: "m".to_string(),
            },
            "tool.error",
        ),
        (
            AgentEvent::Usage {
                turn_id: TurnId::new(),
                input_tokens: Some(1),
                output_tokens: Some(2),
            },
            "usage",
        ),
        (
            AgentEvent::Status {
                turn_id: TurnId::new(),
                message: "s".to_string(),
            },
            "status",
        ),
        (
            AgentEvent::Error {
                turn_id: TurnId::new(),
                message: "e".to_string(),
            },
            "error",
        ),
    ];
    for (event, wire) in &cases {
        assert_eq!(event.event_type(), *wire);
        let _ = event.turn_id();
    }
    assert_eq!(cases.len(), 10);

    // The transport envelope keeps its accessor without needing an ID.
    let _envelope_type: fn(&EventEnvelope) -> &'static str = EventEnvelope::event_type;
}
