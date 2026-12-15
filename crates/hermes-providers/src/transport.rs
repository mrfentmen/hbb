//! First transport: OpenAI-compatible chat completions.
//!
//! Serves every profile whose `api_mode` is `chat_completions` and
//! whose `auth_type` is `api_key` — the majority of the catalog. The
//! wire conversion is pure: Hermes messages and tool schemas become
//! the provider's JSON shape, with the profile's own hooks
//! (`prepare_messages`, `build_api_kwargs_extras`, `build_extra_body`)
//! applied on top, so provider-specific rules stay in the profile.
//!
//! Blocked, by name: choosing this transport from the locally
//! configured provider (task 7) and resolving values from
//! `config.yaml` (task 8) need the `hermes-config` crate, which does
//! not exist yet (Lyra L1), and this machine has no `~/.hermes`
//! config at all. Until then, values resolve from the profile and the
//! environment variables the profile names, and a caller that has
//! config passes base URL and key in explicitly.
//!
//! Reliability (LA3): requests retry transient failures on the
//! bounded schedule in `retry.rs`; the client carries a connect
//! timeout and non-streaming requests a read bound, honors the
//! proxy named by the environment, and validates TLS (rustls),
//! with a custom CA bundle taken from `SSL_CERT_FILE` when that
//! variable is set — the configuration channel this crate has
//! until `hermes-config` exists.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use reqwest::blocking::{Client, Response};
use reqwest::Certificate;
use serde_json::{json, Map, Value};

use crate::base::{profile_user_agent, FixedTemperature, ProviderProfile};
use crate::catalog::{read_model_catalog, ModelCatalog, CATALOG_TIMEOUT_SECS};
use crate::contract::{
    parse_retry_after, ChatEvent, ChatMessage, ChatRequest, ChatResponse, FinishReason, Provider,
    ProviderError, Role, ToolCall, ToolSpec, Usage,
};
use crate::registry::{list_providers, register_provider_factory};
use crate::retry::{run_with_retry, RetryPolicy};

/// Time to establish a connection before the attempt fails.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Bound on one non-streaming request, send through body read.
/// shortcut: blocking reqwest 0.12 exposes no per-read timeout, so
/// streaming reads are bounded by cancellation, not this value;
/// revisit when the transport goes async or reqwest exposes one.
const READ_TIMEOUT: Duration = Duration::from_secs(120);

/// Resolve the proxy URL from the environment: the first non-empty
/// of `HTTPS_PROXY`, `https_proxy`, `ALL_PROXY`, `all_proxy`,
/// `HTTP_PROXY`, `http_proxy`. The getter is injected so the order
/// is testable without mutating the process environment.
pub fn proxy_url_from_env(get: impl Fn(&str) -> Option<String>) -> Option<String> {
    [
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "HTTP_PROXY",
        "http_proxy",
    ]
    .iter()
    .find_map(|name| get(name).filter(|value| !value.trim().is_empty()))
}

/// Add every certificate in a PEM bundle to the client builder.
/// Error text names the source, never the bundle contents.
fn add_pem_certificates(
    provider: &str,
    mut builder: reqwest::blocking::ClientBuilder,
    pem: &[u8],
) -> Result<reqwest::blocking::ClientBuilder, ProviderError> {
    let transport = |message: &str| ProviderError::Transport {
        provider: provider.to_string(),
        message: message.to_string(),
    };
    let text = String::from_utf8_lossy(pem);
    let mut found = false;
    for block in text.split("-----BEGIN CERTIFICATE-----").skip(1) {
        let Some(end) = block.find("-----END CERTIFICATE-----") else {
            return Err(transport("invalid CA bundle named by SSL_CERT_FILE"));
        };
        let pem_block = format!(
            "-----BEGIN CERTIFICATE-----{}-----END CERTIFICATE-----",
            &block[..end]
        );
        let certificate = Certificate::from_pem(pem_block.as_bytes())
            .map_err(|_| transport("invalid CA bundle named by SSL_CERT_FILE"))?;
        builder = builder.add_root_certificate(certificate);
        found = true;
    }
    if !found {
        return Err(transport("invalid CA bundle named by SSL_CERT_FILE"));
    }
    Ok(builder)
}

/// Build the HTTP client: a connect timeout, TLS validation on,
/// the given proxy when one is configured (with `NO_PROXY`
/// honored), and the custom CA bundle at `ca_bundle` when one is
/// configured. A proxy URL may embed credentials, so
/// configuration errors never echo it.
pub fn build_client(
    provider: &str,
    proxy_url: Option<&str>,
    ca_bundle: Option<&Path>,
) -> Result<Client, ProviderError> {
    let transport = |message: &str| ProviderError::Transport {
        provider: provider.to_string(),
        message: message.to_string(),
    };
    let mut builder = Client::builder().connect_timeout(CONNECT_TIMEOUT);
    if let Some(url) = proxy_url {
        let proxy = reqwest::Proxy::all(url)
            .map_err(|_| transport("invalid proxy configuration in the environment"))?
            .no_proxy(reqwest::NoProxy::from_env());
        builder = builder.proxy(proxy);
    }
    if let Some(path) = ca_bundle {
        let pem = std::fs::read(path)
            .map_err(|_| transport("could not read the CA bundle named by SSL_CERT_FILE"))?;
        builder = add_pem_certificates(provider, builder, &pem)?;
    }
    builder
        .build()
        .map_err(|error| transport(&error.without_url().to_string()))
}

/// Convert one Hermes message to the chat-completions wire shape.
pub fn message_to_wire(message: &ChatMessage) -> Value {
    let role = match message.role {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
    };
    let mut wire = Map::new();
    wire.insert("role".into(), json!(role));
    wire.insert("content".into(), json!(message.content));
    if !message.tool_calls.is_empty() {
        let calls: Vec<Value> = message
            .tool_calls
            .iter()
            .map(|call| {
                json!({
                    "id": call.id,
                    "type": "function",
                    "function": {"name": call.name, "arguments": call.arguments},
                })
            })
            .collect();
        wire.insert("tool_calls".into(), Value::Array(calls));
    }
    if let Some(tool_call_id) = &message.tool_call_id {
        wire.insert("tool_call_id".into(), json!(tool_call_id));
    }
    if let Some(name) = &message.name {
        wire.insert("name".into(), json!(name));
    }
    Value::Object(wire)
}

/// Convert one Hermes tool schema to the chat-completions wire shape.
pub fn tool_to_wire(tool: &ToolSpec) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": tool.name,
            "description": tool.description,
            "parameters": tool.parameters,
        },
    })
}

/// Build the request body for a chat-completions call. Model,
/// temperature, and max tokens are resolved here: the profile's
/// fixed-temperature rule wins over the caller's temperature, and
/// the profile's per-model max-token default fills an unset
/// `max_tokens`. Reasoning and provider extras come from the
/// profile's own hooks.
pub fn build_request_body(
    profile: &ProviderProfile,
    request: &ChatRequest,
    reasoning_config: Option<&Map<String, Value>>,
    stream: bool,
) -> Value {
    let messages: Vec<Value> = request.messages.iter().map(message_to_wire).collect();
    let prepared = profile.prepare_messages(&messages);
    let mut body = Map::new();
    body.insert("model".into(), json!(request.model));
    body.insert("messages".into(), Value::Array(prepared));
    body.insert("stream".into(), json!(stream));
    if stream {
        // Ask for the closing usage chunk. Providers that never send
        // one simply leave the stream without usage.
        body.insert("stream_options".into(), json!({"include_usage": true}));
    }
    if !request.tools.is_empty() {
        let tools: Vec<Value> = request.tools.iter().map(tool_to_wire).collect();
        body.insert("tools".into(), Value::Array(tools));
    }
    match profile.fixed_temperature {
        FixedTemperature::Omit => {}
        FixedTemperature::Value(value) => {
            body.insert("temperature".into(), json!(value));
        }
        FixedTemperature::CallerDefault => {
            if let Some(temperature) = request.temperature {
                body.insert("temperature".into(), json!(temperature));
            }
        }
    }
    if let Some(max_tokens) = request
        .max_tokens
        .or_else(|| profile.get_max_tokens(Some(&request.model)))
    {
        body.insert("max_tokens".into(), json!(max_tokens));
    }
    let context = Map::new();
    let (extra_body, top_level) = profile.build_api_kwargs_extras(reasoning_config, &context);
    for (key, value) in top_level {
        body.entry(key).or_insert(value);
    }
    for (key, value) in profile.build_extra_body(None, &context) {
        body.entry(key).or_insert(value);
    }
    for (key, value) in extra_body {
        body.entry(key).or_insert(value);
    }
    Value::Object(body)
}

/// Map a wire finish reason to the contract's.
pub fn finish_reason_from_wire(reason: &str) -> FinishReason {
    match reason {
        "stop" => FinishReason::Stop,
        "length" => FinishReason::Length,
        "tool_calls" => FinishReason::ToolCalls,
        other => FinishReason::Other(other.to_string()),
    }
}

fn message_from_wire(wire: &Value) -> ChatMessage {
    let role = match wire.get("role").and_then(Value::as_str) {
        Some("system") => Role::System,
        Some("user") => Role::User,
        Some("tool") => Role::Tool,
        _ => Role::Assistant,
    };
    let tool_calls = wire
        .get("tool_calls")
        .and_then(Value::as_array)
        .map(|calls| {
            calls
                .iter()
                .map(|call| ToolCall {
                    id: call
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    name: call
                        .get("function")
                        .and_then(|function| function.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    arguments: call
                        .get("function")
                        .and_then(|function| function.get("arguments"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    ChatMessage {
        role,
        content: wire
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        tool_calls,
        tool_call_id: wire
            .get("tool_call_id")
            .and_then(Value::as_str)
            .map(str::to_string),
        name: wire.get("name").and_then(Value::as_str).map(str::to_string),
    }
}

/// Parse a chat-completions response body into the contract's reply.
pub fn parse_response(provider: &str, wire: &Value) -> Result<ChatResponse, ProviderError> {
    let transport = |message: &str| ProviderError::Transport {
        provider: provider.to_string(),
        message: message.to_string(),
    };
    let choice = wire
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .ok_or_else(|| transport("response has no choices"))?;
    let message = choice
        .get("message")
        .ok_or_else(|| transport("response choice has no message"))?;
    let usage = wire.get("usage").map(usage_from_wire);
    Ok(ChatResponse {
        message: message_from_wire(message),
        usage,
        finish_reason: choice
            .get("finish_reason")
            .and_then(Value::as_str)
            .map(finish_reason_from_wire),
    })
}

fn usage_from_wire(usage: &Value) -> Usage {
    Usage {
        prompt_tokens: usage
            .get("prompt_tokens")
            .and_then(Value::as_u64)
            .unwrap_or_default() as u32,
        completion_tokens: usage
            .get("completion_tokens")
            .and_then(Value::as_u64)
            .unwrap_or_default() as u32,
        total_tokens: usage
            .get("total_tokens")
            .and_then(Value::as_u64)
            .unwrap_or_default() as u32,
    }
}

/// Accumulated state of one streamed reply. Text and reasoning
/// deltas are emitted as they arrive; tool calls are assembled from
/// their streamed fragments and emitted whole at the end, the shape
/// the contract promises.
#[derive(Default)]
struct StreamState {
    tool_calls: BTreeMap<usize, ToolCall>,
    finish_reason: Option<FinishReason>,
    usage: Option<Usage>,
}

impl StreamState {
    fn push_chunk(
        &mut self,
        provider: &str,
        chunk: &Value,
        emit: &mut dyn FnMut(ChatEvent),
    ) -> Result<(), ProviderError> {
        if chunk.get("error").is_some() {
            // The error body is never copied into the error value: it
            // can carry request data the caller should not see echoed.
            return Err(ProviderError::Transport {
                provider: provider.into(),
                message: "provider reported an error in the stream".into(),
            });
        }
        if let Some(usage) = chunk.get("usage").filter(|usage| !usage.is_null()) {
            self.usage = Some(usage_from_wire(usage));
        }
        let Some(choice) = chunk
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|choices| choices.first())
        else {
            return Ok(());
        };
        if let Some(delta) = choice.get("delta") {
            if let Some(text) = delta.get("content").and_then(Value::as_str) {
                if !text.is_empty() {
                    emit(ChatEvent::TextDelta(text.to_string()));
                }
            }
            let reasoning = delta
                .get("reasoning_content")
                .or_else(|| delta.get("reasoning"));
            if let Some(text) = reasoning.and_then(Value::as_str) {
                if !text.is_empty() {
                    emit(ChatEvent::ReasoningDelta(text.to_string()));
                }
            }
            if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
                for call in calls {
                    let index = call.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                    let entry = self.tool_calls.entry(index).or_default();
                    if let Some(id) = call.get("id").and_then(Value::as_str) {
                        if !id.is_empty() {
                            entry.id = id.to_string();
                        }
                    }
                    if let Some(function) = call.get("function") {
                        if let Some(name) = function.get("name").and_then(Value::as_str) {
                            if !name.is_empty() {
                                entry.name = name.to_string();
                            }
                        }
                        if let Some(arguments) = function.get("arguments").and_then(Value::as_str) {
                            entry.arguments.push_str(arguments);
                        }
                    }
                }
            }
        }
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish_reason = Some(finish_reason_from_wire(reason));
        }
        Ok(())
    }

    fn finish(self, emit: &mut dyn FnMut(ChatEvent)) {
        for (_, call) in self.tool_calls {
            emit(ChatEvent::ToolCall(call));
        }
        if let Some(usage) = self.usage {
            emit(ChatEvent::Usage(usage));
        }
        emit(ChatEvent::Finish(
            self.finish_reason.unwrap_or(FinishReason::Stop),
        ));
    }
}

fn dispatch_payload(
    provider: &str,
    state: &mut StreamState,
    payload: &str,
    emit: &mut dyn FnMut(ChatEvent),
) -> Result<bool, ProviderError> {
    if payload == "[DONE]" {
        return Ok(true);
    }
    let chunk: Value = serde_json::from_str(payload).map_err(|error| ProviderError::Transport {
        provider: provider.into(),
        message: format!("invalid JSON in stream: {error}"),
    })?;
    state.push_chunk(provider, &chunk, emit)?;
    Ok(false)
}

/// Consume a chat-completions SSE stream, emitting one event per
/// delta in arrival order, then the assembled tool calls, the usage
/// when the provider sent it, and the finish event. Comment lines
/// (`: ...` heartbeats) are ignored. Returns `Err` on failure; the
/// same error is emitted as a final `ChatEvent::Error` first.
///
/// Cancellation is observed at frame boundaries: when `cancelled`
/// is set, consumption stops and the caller drops the reader, which
/// closes the connection. A frame already being read finishes first.
pub fn consume_sse_stream(
    provider: &str,
    reader: impl Read,
    cancelled: &AtomicBool,
    emit: &mut dyn FnMut(ChatEvent),
) -> Result<(), ProviderError> {
    match consume_frames(provider, reader, cancelled, emit) {
        Ok(()) => Ok(()),
        Err(error) => {
            emit(ChatEvent::Error(error.clone()));
            Err(error)
        }
    }
}

fn consume_frames(
    provider: &str,
    reader: impl Read,
    cancelled: &AtomicBool,
    emit: &mut dyn FnMut(ChatEvent),
) -> Result<(), ProviderError> {
    let transport = |message: String| ProviderError::Transport {
        provider: provider.into(),
        message,
    };
    let mut lines = BufReader::new(reader).lines();
    let mut state = StreamState::default();
    let mut data = String::new();
    loop {
        if cancelled.load(Ordering::SeqCst) {
            return Err(transport("stream cancelled".into()));
        }
        let line = match lines.next() {
            Some(Ok(line)) => line,
            Some(Err(error)) => return Err(transport(error.to_string())),
            None => break,
        };
        if line.is_empty() {
            if !data.is_empty() && dispatch_payload(provider, &mut state, &data, emit)? {
                state.finish(emit);
                return Ok(());
            }
            data.clear();
            continue;
        }
        if line.starts_with(':') {
            continue;
        }
        if let Some(value) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(value.strip_prefix(' ').unwrap_or(value));
        }
    }
    if !data.is_empty() {
        dispatch_payload(provider, &mut state, &data, emit)?;
    }
    if cancelled.load(Ordering::SeqCst) {
        return Err(transport("stream cancelled".into()));
    }
    state.finish(emit);
    Ok(())
}

/// A live chat-completions provider built from a profile.
pub struct ChatCompletionsProvider {
    profile: ProviderProfile,
    base_url: String,
    credential: Option<String>,
    headers: Vec<(String, String)>,
    reasoning_config: Option<Map<String, Value>>,
    retry_policy: RetryPolicy,
    client: Client,
    cancelled: Arc<AtomicBool>,
}

impl ChatCompletionsProvider {
    /// Resolve base URL, API key, headers, and auth from the profile
    /// and the environment. A caller that has configuration passes
    /// `base_url` / `api_key` explicitly; otherwise the base URL is
    /// the profile's and the key is the first non-empty environment
    /// variable the profile names. Auth is a Bearer header, the
    /// `api_key` auth scheme.
    pub fn from_profile(
        profile: ProviderProfile,
        base_url: Option<&str>,
        credential: Option<&str>,
    ) -> Result<Self, ProviderError> {
        let name = profile.name.clone();
        let transport = |message: &str| ProviderError::Transport {
            provider: name.clone(),
            message: message.to_string(),
        };
        let base_url = base_url
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| profile.base_url.clone());
        if base_url.is_empty() {
            return Err(transport("no base URL configured"));
        }
        let credential = credential
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .or_else(|| {
                profile
                    .env_vars
                    .iter()
                    .find_map(|var| std::env::var(var).ok().filter(|value| !value.is_empty()))
            });
        if credential.is_none() && !profile.env_vars.is_empty() {
            return Err(ProviderError::Auth { provider: name });
        }
        let mut headers: Vec<(String, String)> = profile
            .default_headers
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        headers.push(("User-Agent".into(), profile_user_agent()));
        let proxy = proxy_url_from_env(|var| std::env::var(var).ok());
        let ca_bundle = std::env::var("SSL_CERT_FILE")
            .ok()
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        let client = build_client(&name, proxy.as_deref(), ca_bundle.as_deref())?;
        Ok(Self {
            profile,
            base_url,
            credential,
            headers,
            reasoning_config: None,
            retry_policy: RetryPolicy::default(),
            client,
            cancelled: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Read this provider's model catalog with its own endpoint
    /// and credential: the live list, or the profile's documented
    /// fallback when the live read is unavailable (see the
    /// `catalog` module).
    pub fn model_catalog(&self) -> ModelCatalog {
        read_model_catalog(
            &self.profile,
            self.credential.as_deref(),
            Some(&self.base_url),
            CATALOG_TIMEOUT_SECS,
        )
    }

    /// Set the retry policy for transient failures. Callers that
    /// must not wait (tests, one-shot probes) pass a policy with
    /// `max_attempts: 1`.
    pub fn with_retry_policy(mut self, retry_policy: RetryPolicy) -> Self {
        self.retry_policy = retry_policy;
        self
    }

    /// Set the reasoning configuration the profile's hooks translate
    /// into wire shape (from configuration, when a caller has it).
    pub fn with_reasoning_config(mut self, reasoning_config: Map<String, Value>) -> Self {
        self.reasoning_config = Some(reasoning_config);
        self
    }

    /// POST a serialized body to the chat-completions endpoint with
    /// the profile headers and the Bearer credential, when one is set.
    /// Non-streaming sends carry the read bound; streaming sends do
    /// not (a stream's length is the caller's, via cancellation).
    fn send(&self, body: &Value, stream: bool) -> Result<Response, ProviderError> {
        let transport = |message: String| ProviderError::Transport {
            provider: self.profile.name.clone(),
            message,
        };
        let url = format!("{}/chat/completions", self.base_url.trim_end_matches('/'));
        // The workspace reqwest has no `json` feature; serialize here,
        // the same pattern as the catalog fetch in base.rs.
        let body_bytes = serde_json::to_vec(body)
            .map_err(|error| transport(format!("could not serialize request body: {error}")))?;
        let mut builder = self
            .client
            .post(&url)
            .header("Content-Type", "application/json")
            .body(body_bytes);
        if !stream {
            builder = builder.timeout(READ_TIMEOUT);
        }
        for (key, value) in &self.headers {
            builder = builder.header(key.as_str(), value.as_str());
        }
        if let Some(credential) = &self.credential {
            builder = builder.bearer_auth(credential);
        }
        // `without_url`: a reqwest error's text carries the full
        // request URL, which must never reach an error or a log.
        builder
            .send()
            .map_err(|error| transport(error.without_url().to_string()))
    }

    /// Classify a non-success response: status, `Retry-After`
    /// header, and error body into a typed error.
    fn classify_failure(&self, response: Response, model: &str) -> ProviderError {
        let status = response.status();
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(parse_retry_after);
        let text = response.text().unwrap_or_default();
        ProviderError::from_http_status(&self.profile.name, model, status.as_u16(), Some(&text))
            .with_retry_after(retry_after)
    }
}

impl fmt::Debug for ChatCompletionsProvider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The API key is never part of Debug output.
        write!(
            formatter,
            "ChatCompletionsProvider {{ provider: {}, base_url: {} }}",
            self.profile.name, self.base_url
        )
    }
}

impl Provider for ChatCompletionsProvider {
    fn name(&self) -> &str {
        &self.profile.name
    }

    fn profile(&self) -> &ProviderProfile {
        &self.profile
    }

    fn resolve(&self, model: &str) -> Result<String, ProviderError> {
        // shortcut: resolve does not validate against the model
        // catalog; the catalog is a live fetch (see the `catalog`
        // module) and resolve runs per request. Empty is the only
        // locally decidable failure.
        if model.trim().is_empty() {
            return Err(ProviderError::Model {
                provider: self.profile.name.clone(),
                model: String::new(),
            });
        }
        Ok(model.to_string())
    }

    fn request(&self, request: &ChatRequest) -> Result<ChatResponse, ProviderError> {
        self.resolve(&request.model)?;
        let body = build_request_body(
            &self.profile,
            request,
            self.reasoning_config.as_ref(),
            false,
        );
        run_with_retry(&self.retry_policy, || {
            let response = self.send(&body, false)?;
            if !response.status().is_success() {
                return Err(self.classify_failure(response, &request.model));
            }
            let text = response.text().map_err(|error| ProviderError::Transport {
                provider: self.profile.name.clone(),
                message: error.without_url().to_string(),
            })?;
            let wire: Value =
                serde_json::from_str(&text).map_err(|error| ProviderError::Transport {
                    provider: self.profile.name.clone(),
                    message: format!("invalid JSON response: {error}"),
                })?;
            parse_response(&self.profile.name, &wire)
        })
    }

    fn stream(
        &self,
        request: &ChatRequest,
        emit: &mut dyn FnMut(ChatEvent),
    ) -> Result<(), ProviderError> {
        if self.cancelled.load(Ordering::SeqCst) {
            let error = ProviderError::Transport {
                provider: self.profile.name.clone(),
                message: "stream cancelled".into(),
            };
            emit(ChatEvent::Error(error.clone()));
            return Err(error);
        }
        self.resolve(&request.model)?;
        let body = build_request_body(&self.profile, request, self.reasoning_config.as_ref(), true);
        // Retry covers the send only: once a successful response is
        // streaming, its events have reached the caller and the
        // stream is consumed exactly once.
        let response = match run_with_retry(&self.retry_policy, || {
            let response = self.send(&body, true)?;
            if response.status().is_success() {
                Ok(response)
            } else {
                Err(self.classify_failure(response, &request.model))
            }
        }) {
            Ok(response) => response,
            Err(error) => {
                emit(ChatEvent::Error(error.clone()));
                return Err(error);
            }
        };
        // Dropping the response at the end of consume_sse_stream (or
        // on cancellation) closes the connection.
        consume_sse_stream(&self.profile.name, response, &self.cancelled, emit)
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
}

fn chat_completions_factory(profile: &ProviderProfile) -> Result<Box<dyn Provider>, ProviderError> {
    Ok(Box::new(ChatCompletionsProvider::from_profile(
        profile.clone(),
        None,
        None,
    )?))
}

/// Register the chat-completions transport for every profile it can
/// serve (`chat_completions` + `api_key`). Call once before
/// `create_provider`; profiles with other wire formats or auth
/// schemes keep failing resolution until their transports land.
pub fn register_chat_completions_transport() {
    for profile in list_providers() {
        if profile.api_mode == "chat_completions" && profile.auth_type == "api_key" {
            register_provider_factory(&profile.name, chat_completions_factory);
        }
    }
}
