//! Real provider turn execution bound to the [`crate::turn`] lifecycle.
//!
//! The named seam from PRs #145/#160: gateway (`TurnStream`) and ACP
//! (`server::turn::TurnStream`) each define their own handler trait with a
//! deterministic echo default; this module is the hermes-agent binding both
//! servers consume through their own glue (this crate stays dependency-free
//! of them — gateway depends on hermes-cli which depends on hermes-agent,
//! and acp-server takes the binding via its own seam call).
//!
//! One [`ProviderTurnHandler::run_turn`] drives a REAL provider turn:
//! [`TurnState`] lifecycle (`begin_provider_turn`, usage recording, phase
//! transitions, redacted snapshot) + [`hermes_providers::stream_chat`] event
//! mapping + credential resolution through the credential pool.
//!
//! Credential handling follows RULES §3/§8: [`CredentialSource`] is a
//! label-only description (env var name or pool store path + entry id); the
//! credential value itself is passed to the provider transport and never
//! stored, logged, or included in any error or `Debug` output.
//!
//! Cancellation: `hermes-agent` has no cancel cell in the turn lifecycle yet
//! (`turn.rs` documents provider-cancellation wiring as a named follow-up);
//! `run_turn` therefore runs to the stream's end. `Provider::cancel` stays
//! reachable on the held transport for the future wiring.

use crate::credential_pool::{
    get_env_prefer_dotenv, CredentialPool, EnvironmentSnapshot, PoolStrategy, PooledCredential,
};
use crate::credential_store::{auth_file_path, global_auth_file_path, read_credential_pool_at};
use crate::event::AgentEvent;
use crate::turn::{TurnBudget, TurnBudgetError, TurnOutcome, TurnPhase, TurnSnapshot, TurnState};
use hermes_constants::get_hermes_home;
use hermes_providers::{
    ChatCompletionsProvider, ChatEvent, ChatMessage, Provider, ProviderError, Role,
};
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// Where a turn's provider credential came from. Label only: never carries
/// the credential value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialSource {
    /// Resolved from the named environment variable (profile `.env` or the
    /// process environment).
    Env { var: String },
    /// Resolved from a credential-pool store entry.
    Pool { path: PathBuf, entry_id: String },
}

/// Typed failures of the turn-handler seam. No variant ever embeds
/// credential material (RULES §8): `NoCredential` names the provider, and
/// [`ProviderError`] is built from provider names, statuses, and fixed
/// strings only.
#[derive(Debug, thiserror::Error)]
pub enum TurnHandlerError {
    /// No environment variable the profile names and no usable pool entry.
    #[error("provider {provider}: no credential available")]
    NoCredential { provider: String },
    #[error(transparent)]
    Provider {
        #[from]
        source: ProviderError,
    },
    #[error(transparent)]
    Budget(#[from] TurnBudgetError),
    #[error("invalid turn state: {0}")]
    InvalidState(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// A credential resolved for one provider: the label for diagnostics and the
/// value for the transport. The value never re-enters errors or `Debug`.
struct ResolvedCredential {
    source: CredentialSource,
    value: String,
}

/// Resolve the profile's named environment variables first (`.env` at the
/// Hermes home wins over the process environment, the crate's standard
/// precedence), then the credential-pool store at the standard home paths.
pub fn resolve_credential(provider: &str) -> Result<CredentialSource, TurnHandlerError> {
    Ok(resolve_credential_value(provider)?.source)
}

/// Resolve the credential value plus its label. Label-only callers use
/// [`resolve_credential`]; the value stays inside the handler.
fn resolve_credential_value(provider: &str) -> Result<ResolvedCredential, TurnHandlerError> {
    let normalized = hermes_providers::normalize_provider_name(provider);
    let Some(profile) = hermes_providers::get_provider_profile(&normalized) else {
        return Err(TurnHandlerError::NoCredential {
            provider: normalized,
        });
    };

    let snapshot = EnvironmentSnapshot::from_dotenv_path(&get_hermes_home().join(".env"))?;
    for var in &profile.env_vars {
        let value = get_env_prefer_dotenv(var, &snapshot);
        if !value.trim().is_empty() {
            return Ok(ResolvedCredential {
                source: CredentialSource::Env { var: var.clone() },
                value,
            });
        }
    }

    // Profile store first, global store as the read-only fallback, matching
    // `read_credential_pool_at`'s precedence while keeping the label exact.
    let profile_path = auth_file_path();
    let global_path = global_auth_file_path();
    let mut raw = read_credential_pool_at(Some(&profile_path), None, Some(&normalized))?;
    let mut store_path = profile_path;
    if raw.as_array().is_none_or(|entries| entries.is_empty()) {
        if let Some(global) = &global_path {
            raw = read_credential_pool_at(Some(global), None, Some(&normalized))?;
            store_path = global.clone();
        }
    }
    let entries: Vec<PooledCredential> = raw
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|payload| PooledCredential::from_json(&normalized, payload))
        .collect();
    let mut pool = CredentialPool::new(&normalized, entries, PoolStrategy::FillFirst);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();
    let Some(entry) = pool.select(now) else {
        return Err(TurnHandlerError::NoCredential {
            provider: normalized,
        });
    };
    let value = entry.runtime_api_key();
    if value.trim().is_empty() {
        return Err(TurnHandlerError::NoCredential {
            provider: normalized,
        });
    }
    Ok(ResolvedCredential {
        source: CredentialSource::Pool {
            path: store_path,
            entry_id: entry.id,
        },
        value,
    })
}

/// Drives real provider turns through the [`TurnState`] lifecycle.
pub struct ProviderTurnHandler {
    provider: Arc<dyn Provider>,
    model: String,
    credential_source: CredentialSource,
}

impl fmt::Debug for ProviderTurnHandler {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProviderTurnHandler")
            .field("provider", &self.provider.name())
            .field("model", &self.model)
            .field("credential_source", &self.credential_source)
            .finish()
    }
}

impl ProviderTurnHandler {
    /// Build a handler for a provider profile by name, resolving its
    /// credential and passing it explicitly to the chat-completions
    /// transport.
    ///
    /// `create_provider` is deliberately not used: its transport factory
    /// registers only `api_key` profiles, so OAuth profiles like `nous`
    /// (`oauth_device_code`) have no factory and fail resolution there.
    /// Building [`ChatCompletionsProvider`] directly with the resolved
    /// credential is the real path for those profiles.
    pub fn new(provider: &str, model: &str) -> Result<Self, TurnHandlerError> {
        let normalized = hermes_providers::normalize_provider_name(provider);
        let resolved = resolve_credential_value(&normalized)?;
        let Some(profile) = hermes_providers::get_provider_profile(&normalized) else {
            return Err(TurnHandlerError::NoCredential {
                provider: normalized,
            });
        };
        let transport =
            ChatCompletionsProvider::from_profile(profile, None, Some(&resolved.value))?;
        Ok(Self {
            provider: Arc::new(transport),
            model: model.to_owned(),
            credential_source: resolved.source,
        })
    }

    /// The canonical provider name.
    pub fn provider_name(&self) -> &str {
        self.provider.name()
    }

    /// The model every turn requests.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// Label-only description of the credential source.
    pub fn credential_source(&self) -> &CredentialSource {
        &self.credential_source
    }

    /// Run one real provider turn: lifecycle start, streaming, event
    /// mapping, and a redacted snapshot.
    ///
    /// Event mapping: `TextDelta`→`message.delta`, `ReasoningDelta`→
    /// `reasoning.delta`, `ToolCall`→`tool.start` + `tool.error` (no tool
    /// executor is bound yet — typed, not faked), `Usage`→budget recording
    /// + `usage`, `Finish`→`message.complete` with the accumulated text.
    pub fn run_turn(
        &mut self,
        session_id: &str,
        prompt: &str,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<TurnSnapshot, TurnHandlerError> {
        // Adapter-shape carrier: the servers key their registries on session
        // ids; agent events key on the minted turn id.
        let _ = session_id;
        let budget = TurnBudget {
            max_turns: 150,
            max_tool_calls: 0,
            max_tokens: None,
            timeout_ms: None,
            max_output_tokens: None,
            max_input_tokens: None,
        };
        let mut turn = TurnState::new(prompt, budget);
        emit(AgentEvent::TurnStart {
            turn_id: turn.id.clone(),
        });

        turn.transition_to(TurnPhase::Prompting)
            .map_err(|error| TurnHandlerError::InvalidState(error.to_string()))?;
        turn.begin_provider_turn(emit)
            .map_err(TurnHandlerError::Budget)?;
        turn.transition_to(TurnPhase::Streaming)
            .map_err(|error| TurnHandlerError::InvalidState(error.to_string()))?;

        // system-lite + the user prompt.
        turn.messages.push(ChatMessage {
            role: Role::System,
            content: "You are Hermes.".into(),
            ..ChatMessage::default()
        });
        let request = turn.build_chat_request(&self.model, &[], Vec::new());

        let turn_id = turn.id.clone();
        let mut text = String::new();
        let mut finished = false;
        let mut tool_unbound = false;
        let mut budget_error: Option<TurnBudgetError> = None;
        let stream_result = hermes_providers::stream_chat(
            self.provider.as_ref(),
            &request,
            &mut |event| match event {
                ChatEvent::TextDelta(delta) => {
                    text.push_str(&delta);
                    emit(AgentEvent::MessageDelta {
                        turn_id: turn_id.clone(),
                        text: delta,
                    });
                }
                ChatEvent::ReasoningDelta(delta) => emit(AgentEvent::ReasoningDelta {
                    turn_id: turn_id.clone(),
                    text: delta,
                }),
                ChatEvent::ToolCall(call) => {
                    if turn.transition_to(TurnPhase::Tools).is_ok() {
                        tool_unbound = true;
                        turn.outcome = TurnOutcome::ToolFailed;
                        emit(AgentEvent::ToolStart {
                            turn_id: turn_id.clone(),
                            call_id: call.id.clone(),
                            name: call.name.clone(),
                        });
                        emit(AgentEvent::ToolError {
                            turn_id: turn_id.clone(),
                            call_id: call.id,
                            message: "tool execution not bound".into(),
                        });
                    }
                }
                ChatEvent::Usage(usage) => {
                    if budget_error.is_none() {
                        if let Err(error) = turn.record_usage(usage, emit) {
                            budget_error = Some(error);
                        }
                    }
                    emit(AgentEvent::Usage {
                        turn_id: turn_id.clone(),
                        input_tokens: Some(usage.prompt_tokens),
                        output_tokens: Some(usage.completion_tokens),
                    });
                }
                // The transport already surfaced this error as its `Err`.
                ChatEvent::Error(_) => {}
                ChatEvent::Finish(_) => finished = true,
            },
        );

        if let Err(error) = stream_result {
            turn.outcome = match &error {
                ProviderError::Transport { .. } => TurnOutcome::ProviderTransportFailed,
                _ => TurnOutcome::Failed,
            };
            emit(AgentEvent::Error {
                turn_id: turn_id.clone(),
                message: error.to_string(),
            });
            turn.transition_to(TurnPhase::Done)
                .map_err(|turn_error| TurnHandlerError::InvalidState(turn_error.to_string()))?;
            emit(AgentEvent::TurnEnd { turn_id });
            return Err(TurnHandlerError::Provider { source: error });
        }
        if let Some(error) = budget_error {
            emit(AgentEvent::TurnEnd { turn_id });
            return Err(TurnHandlerError::Budget(error));
        }
        if tool_unbound {
            turn.transition_to(TurnPhase::Done)
                .map_err(|turn_error| TurnHandlerError::InvalidState(turn_error.to_string()))?;
            emit(AgentEvent::TurnEnd { turn_id });
            return Err(TurnHandlerError::InvalidState(
                "tool execution not bound".into(),
            ));
        }
        if !finished {
            let error = ProviderError::Transport {
                provider: self.provider.name().into(),
                message: "stream ended without finish".into(),
            };
            turn.outcome = TurnOutcome::ProviderTransportFailed;
            emit(AgentEvent::Error {
                turn_id: turn_id.clone(),
                message: error.to_string(),
            });
            turn.transition_to(TurnPhase::Done)
                .map_err(|turn_error| TurnHandlerError::InvalidState(turn_error.to_string()))?;
            emit(AgentEvent::TurnEnd { turn_id });
            return Err(TurnHandlerError::Provider { source: error });
        }

        turn.outcome = TurnOutcome::Completed;
        emit(AgentEvent::MessageComplete {
            turn_id: turn_id.clone(),
            text,
        });
        turn.transition_to(TurnPhase::Done)
            .map_err(|error| TurnHandlerError::InvalidState(error.to_string()))?;
        emit(AgentEvent::TurnEnd { turn_id });
        Ok(turn.snapshot())
    }
}

/// Minimal handler shape mirroring the servers' turn-handler traits, so
/// gateway/ACP glue can adapt without this crate depending on them. Errors
/// and non-text events collapse to an empty reply — callers that need the
/// full event stream use [`ProviderTurnHandler::run_turn`] directly.
#[derive(Debug)]
pub struct AgentTurnHandler(pub Arc<Mutex<ProviderTurnHandler>>);

/// The servers' minimal shape: one prompt in, final text out.
pub trait SimpleTurnHandler {
    fn run_turn(&mut self, session_id: &str, prompt: &str) -> String;
}

impl SimpleTurnHandler for AgentTurnHandler {
    fn run_turn(&mut self, session_id: &str, prompt: &str) -> String {
        let mut handler = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut events: Vec<AgentEvent> = Vec::new();
        let result = handler.run_turn(session_id, prompt, &mut |event| events.push(event));
        result.ok().map_or_else(String::new, |_| {
            events
                .iter()
                .find_map(|event| match event {
                    AgentEvent::MessageComplete { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .unwrap_or_default()
        })
    }
}

#[cfg(test)]
use hermes_providers::ProviderProfile as _HbbTestProviderProfile;

#[cfg(test)]
impl ProviderTurnHandler {
    /// Test-only constructor: an explicit profile (local SSE double) with an
    /// explicit credential. Never reachable from production code.
    fn for_profile(profile: _HbbTestProviderProfile, credential: &str, model: &str) -> Self {
        let transport = ChatCompletionsProvider::from_profile(profile, None, Some(credential))
            .expect("test transport builds");
        Self {
            provider: Arc::new(transport),
            model: model.to_owned(),
            credential_source: CredentialSource::Env {
                var: "HBB_TEST_CREDENTIAL".into(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Minimal OpenAI chat-completions SSE double on an ephemeral localhost
    /// port. Serves the given data frames, then closes the connection.
    fn serve_sse(frames: &[String]) -> (std::net::SocketAddr, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let address = listener.local_addr().expect("local addr");
        let owned_frames = frames.to_vec();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("one request");
            let mut buffer = [0u8; 4096];
            let mut received = Vec::new();
            // Read until the blank line that ends the request headers; the
            // request body is irrelevant to the double.
            loop {
                let read = stream.read(&mut buffer).expect("read request");
                received.extend_from_slice(&buffer[..read]);
                if received.windows(4).any(|window| window == b"\r\n\r\n") || read == 0 {
                    break;
                }
            }
            let mut response = String::from(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            );
            for frame in &owned_frames {
                response.push_str(&format!("data: {frame}\n\n"));
            }
            stream
                .write_all(response.as_bytes())
                .expect("write sse body");
        });
        (address, handle)
    }

    fn nous_profile_at(address: &std::net::SocketAddr) -> _HbbTestProviderProfile {
        let mut profile =
            hermes_providers::get_provider_profile("nous").expect("nous profile registered");
        profile.base_url = format!("http://{address}/v1");
        profile
    }

    #[test]
    fn run_turn_maps_a_local_sse_stream_to_the_agent_event_sequence() {
        let (address, server) = serve_sse(&[
            serde_json::json!({"choices":[{"delta":{"content":"hello"}}]}).to_string(),
            serde_json::json!({"choices":[{"delta":{"content":" world"}}]}).to_string(),
            serde_json::json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":3,"completion_tokens":2,"total_tokens":5}}).to_string(),
            "[DONE]".to_string(),
        ]);
        let mut handler = ProviderTurnHandler::for_profile(
            nous_profile_at(&address),
            "test-credential",
            "test-model",
        );
        let mut events = Vec::new();

        let snapshot = handler
            .run_turn("sess-1", "say hello", &mut |event| events.push(event))
            .expect("turn completes");
        server.join().expect("sse server thread");

        let types: Vec<&str> = events.iter().map(AgentEvent::event_type).collect();
        assert_eq!(
            types,
            [
                "turn.start",
                "message.delta",
                "message.delta",
                "usage",
                "message.complete",
                "turn.end",
            ]
        );
        assert_eq!(
            events[1],
            AgentEvent::MessageDelta {
                turn_id: events[0].turn_id().clone(),
                text: "hello".into(),
            }
        );
        assert_eq!(
            events[3],
            AgentEvent::Usage {
                turn_id: events[0].turn_id().clone(),
                input_tokens: Some(3),
                output_tokens: Some(2),
            }
        );
        assert_eq!(
            events[4],
            AgentEvent::MessageComplete {
                turn_id: events[0].turn_id().clone(),
                text: "hello world".into(),
            }
        );
        assert_eq!(snapshot.outcome, TurnOutcome::Completed);
        assert_eq!(snapshot.phase, TurnPhase::Done);
    }

    #[test]
    fn run_turn_reports_an_unbound_tool_call_as_tool_start_then_tool_error() {
        let (address, server) = serve_sse(&[
            serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call-1","function":{"name":"read_file","arguments":"{}"}}]}},{"finish_reason":"tool_calls"}]}).to_string(),
            "[DONE]".to_string(),
        ]);
        let mut handler = ProviderTurnHandler::for_profile(
            nous_profile_at(&address),
            "test-credential",
            "test-model",
        );
        let mut events = Vec::new();

        let error = handler
            .run_turn("sess-1", "read the file", &mut |event| events.push(event))
            .expect_err("tool execution is not bound");
        server.join().expect("sse server thread");

        assert!(
            matches!(error, TurnHandlerError::InvalidState(message) if message == "tool execution not bound")
        );
        let types: Vec<&str> = events.iter().map(AgentEvent::event_type).collect();
        assert_eq!(
            types,
            ["turn.start", "tool.start", "tool.error", "turn.end"]
        );
    }

    #[test]
    fn run_turn_maps_a_failed_stream_to_a_typed_error_without_credentials() {
        // A server that answers 401 exercises the failure classification
        // path: the credential never appears in the error text.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let address = listener.local_addr().expect("local addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("one request");
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            stream
                .write_all(
                    b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .expect("write failure response");
        });
        let mut handler = ProviderTurnHandler::for_profile(
            nous_profile_at(&address),
            "test-credential",
            "test-model",
        );
        let mut events = Vec::new();

        let error = handler
            .run_turn("sess-1", "hello", &mut |event| events.push(event))
            .expect_err("auth failure");
        server.join().expect("sse server thread");

        assert!(matches!(
            error,
            TurnHandlerError::Provider {
                source: ProviderError::Auth { .. }
            }
        ));
        assert!(!format!("{error:?}").contains("test-credential"));
        assert!(!format!("{error}").contains("test-credential"));
        let types: Vec<&str> = events.iter().map(AgentEvent::event_type).collect();
        assert_eq!(types, ["turn.start", "error", "turn.end"]);
    }
}
