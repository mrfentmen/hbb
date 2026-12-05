//! Runtime provider contract: the surface the agent loop calls.
//!
//! Profiles (`base.rs`) describe a provider; this module is the live
//! interface a transport implements. Every provider-specific wire shape
//! is mapped into these types by the transport, so no provider-specific
//! type can leak into the agent loop.
//!
//! The workspace has no async runtime, and `reqwest` is built with its
//! blocking API, so streaming is a synchronous call that pushes events
//! to a callback. `Provider::cancel` stops the in-flight stream on the
//! same handle; week one runs one stream per handle at a time.

use std::fmt;
use std::time::Duration;

use serde_json::Value;

use crate::base::ProviderProfile;

/// A provider call failure, classified for the caller.
///
/// Error text is built from the provider name, the HTTP status, and
/// fixed strings only. Provider response bodies are inspected for
/// classification but never copied into an error, so a key or token in
/// a body cannot leak through `Display` or `Debug`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderError {
    /// Credentials missing or rejected (HTTP 401/403).
    Auth { provider: String },
    /// HTTP 429. `retry_after` is set when the provider named a delay.
    RateLimit {
        provider: String,
        retry_after: Option<Duration>,
    },
    /// HTTP 402: the account must pay before the provider answers.
    Payment { provider: String },
    /// The request exceeds the model's context window.
    Context { provider: String, message: String },
    /// The provider, or the requested model on it, is not available.
    /// `model` is empty when resolution failed before a model was
    /// chosen (unknown provider, or no transport registered for it).
    Model { provider: String, model: String },
    /// Network or HTTP failure not otherwise classified, including a
    /// cancelled stream.
    Transport { provider: String, message: String },
}

/// The specific failure a provider's structured error body names,
/// when it names one. Bodies in the wild are OpenAI-shaped:
/// `{"error": {"code": ..., "type": ...}}`.
enum BodyHint {
    Context,
    Model,
    Payment,
    RateLimit,
}

fn body_hint(body: Option<&str>) -> Option<BodyHint> {
    let value: Value = serde_json::from_str(body?).ok()?;
    let error = value.get("error")?;
    let code = error.get("code").and_then(Value::as_str).unwrap_or("");
    let kind = error.get("type").and_then(Value::as_str).unwrap_or("");
    if code == "context_length_exceeded" || kind == "context_length_exceeded" {
        Some(BodyHint::Context)
    } else if code == "model_not_found" || kind == "model_not_found" || kind == "invalid_model" {
        Some(BodyHint::Model)
    } else if code == "insufficient_quota" || kind == "insufficient_quota" {
        Some(BodyHint::Payment)
    } else if code == "rate_limit_exceeded" || kind.contains("rate_limit") {
        Some(BodyHint::RateLimit)
    } else {
        None
    }
}

/// Parse a `Retry-After` header value into a delay. Only the
/// delta-seconds form is supported; an HTTP-date value returns
/// `None` and the caller falls back to its own backoff.
pub fn parse_retry_after(value: &str) -> Option<Duration> {
    value.trim().parse::<u64>().ok().map(Duration::from_secs)
}

impl ProviderError {
    /// Classify an HTTP failure. A structured error body that names
    /// a specific failure wins over the status code, except on 401:
    /// a rejected credential is an auth failure whatever the body
    /// claims. `body` is read for classification only and never
    /// stored, so nothing in it can leak through the error.
    pub fn from_http_status(provider: &str, model: &str, status: u16, body: Option<&str>) -> Self {
        if status != 401 {
            match body_hint(body) {
                Some(BodyHint::Context) => {
                    return ProviderError::Context {
                        provider: provider.into(),
                        message: "context length exceeded".into(),
                    };
                }
                Some(BodyHint::Model) => {
                    return ProviderError::Model {
                        provider: provider.into(),
                        model: model.into(),
                    };
                }
                Some(BodyHint::Payment) => {
                    return ProviderError::Payment {
                        provider: provider.into(),
                    };
                }
                Some(BodyHint::RateLimit) => {
                    return ProviderError::RateLimit {
                        provider: provider.into(),
                        retry_after: None,
                    };
                }
                None => {}
            }
        }
        match status {
            401 | 403 => ProviderError::Auth {
                provider: provider.into(),
            },
            402 => ProviderError::Payment {
                provider: provider.into(),
            },
            429 => ProviderError::RateLimit {
                provider: provider.into(),
                retry_after: None,
            },
            404 => ProviderError::Model {
                provider: provider.into(),
                model: model.into(),
            },
            400 if body.is_some_and(|text| {
                text.contains("context_length_exceeded")
                    || text.contains("maximum context")
                    || text.contains("context length")
            }) =>
            {
                ProviderError::Context {
                    provider: provider.into(),
                    message: "context length exceeded".into(),
                }
            }
            _ => ProviderError::Transport {
                provider: provider.into(),
                message: format!("HTTP {status}"),
            },
        }
    }

    /// Attach the provider's `Retry-After` delay to a rate-limit
    /// error; a no-op on every other kind.
    pub fn with_retry_after(mut self, retry_after: Option<Duration>) -> Self {
        if let ProviderError::RateLimit {
            retry_after: slot, ..
        } = &mut self
        {
            *slot = retry_after;
        }
        self
    }

    /// Whether retrying the same request can succeed. Rate limits
    /// clear and transport failures (network errors, unclassified
    /// HTTP failures such as 5xx) pass; auth, payment, context, and
    /// model failures are final and must fail immediately.
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            ProviderError::RateLimit { .. } | ProviderError::Transport { .. }
        )
    }
}

impl fmt::Display for ProviderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProviderError::Auth { provider } => {
                write!(formatter, "provider {provider}: authentication failed")
            }
            ProviderError::RateLimit { provider, .. } => {
                write!(formatter, "provider {provider}: rate limited")
            }
            ProviderError::Payment { provider } => {
                write!(formatter, "provider {provider}: payment required")
            }
            ProviderError::Context { provider, message } => {
                write!(formatter, "provider {provider}: {message}")
            }
            ProviderError::Model { provider, model } if model.is_empty() => {
                write!(formatter, "provider {provider}: not available")
            }
            ProviderError::Model { provider, model } => {
                write!(
                    formatter,
                    "provider {provider}: model {model} not available"
                )
            }
            ProviderError::Transport { provider, message } => {
                write!(formatter, "provider {provider}: transport error: {message}")
            }
        }
    }
}

impl std::error::Error for ProviderError {}

/// Who authored a message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    System,
    #[default]
    User,
    Assistant,
    Tool,
}

/// One tool invocation issued by the assistant. `arguments` is the
/// JSON argument object as text, the shape providers stream it in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// One conversation message. A tool result is a message with
/// `role: Role::Tool` and `tool_call_id` set to the call it answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub tool_call_id: Option<String>,
    pub name: Option<String>,
}

/// A tool the model may call. `parameters` is the JSON Schema object
/// for the tool's arguments.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// One chat completion request, in provider-neutral terms. The
/// transport converts it to the provider's wire format.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolSpec>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
}

/// Token counts reported by the provider.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
}

/// Why a completion stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FinishReason {
    Stop,
    Length,
    ToolCalls,
    Other(String),
}

/// The result of a non-streaming request.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatResponse {
    pub message: ChatMessage,
    pub usage: Option<Usage>,
    pub finish_reason: Option<FinishReason>,
}

/// One event from a streaming request, in arrival order. A stream
/// ends with `Finish`, or with `Error` and an `Err` return.
#[derive(Clone, Debug, PartialEq)]
pub enum ChatEvent {
    TextDelta(String),
    ReasoningDelta(String),
    /// One complete tool call; the transport assembles streamed
    /// argument fragments before emitting it.
    ToolCall(ToolCall),
    Usage(Usage),
    Finish(FinishReason),
    Error(ProviderError),
}

/// A live provider transport. Implementations hold their own
/// configuration and credentials; credentials never appear in errors,
/// `Debug` output, or logs.
pub trait Provider: Send + Sync {
    /// Canonical provider name, matching the profile name.
    fn name(&self) -> &str;

    /// The profile this provider was built from.
    fn profile(&self) -> &ProviderProfile;

    /// Resolve a requested model id to the canonical id this provider
    /// serves, or `ProviderError::Model` if it does not serve it.
    fn resolve(&self, model: &str) -> Result<String, ProviderError>;

    /// Run a request to completion and return the whole reply.
    fn request(&self, request: &ChatRequest) -> Result<ChatResponse, ProviderError>;

    /// Run a request, pushing each event to `emit` in arrival order.
    /// Returns `Err` on failure, including cancellation via `cancel`.
    fn stream(
        &self,
        request: &ChatRequest,
        emit: &mut dyn FnMut(ChatEvent),
    ) -> Result<(), ProviderError>;

    /// Cancel the in-flight stream on this handle. A stream that has
    /// not started or has already finished is unaffected.
    fn cancel(&self);
}

/// Stream a chat request through `provider`. The frozen entry point
/// the agent loop calls; it forwards to `Provider::stream`.
pub fn stream_chat(
    provider: &dyn Provider,
    request: &ChatRequest,
    emit: &mut dyn FnMut(ChatEvent),
) -> Result<(), ProviderError> {
    provider.stream(request, emit)
}
