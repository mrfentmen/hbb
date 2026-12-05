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

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use reqwest::blocking::Client;
use serde_json::{json, Map, Value};

use crate::base::{profile_user_agent, FixedTemperature, ProviderProfile};
use crate::contract::{
    ChatEvent, ChatMessage, ChatRequest, ChatResponse, FinishReason, Provider, ProviderError, Role,
    ToolCall, ToolSpec, Usage,
};
use crate::registry::{list_providers, register_provider_factory};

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
    let usage = wire.get("usage").map(|usage| Usage {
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
    });
    Ok(ChatResponse {
        message: message_from_wire(message),
        usage,
        finish_reason: choice
            .get("finish_reason")
            .and_then(Value::as_str)
            .map(finish_reason_from_wire),
    })
}

/// A live chat-completions provider built from a profile.
pub struct ChatCompletionsProvider {
    profile: ProviderProfile,
    base_url: String,
    credential: Option<String>,
    headers: Vec<(String, String)>,
    reasoning_config: Option<Map<String, Value>>,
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
        let client = Client::builder()
            .build()
            .map_err(|error| transport(&error.to_string()))?;
        Ok(Self {
            profile,
            base_url,
            credential,
            headers,
            reasoning_config: None,
            client,
            cancelled: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Set the reasoning configuration the profile's hooks translate
    /// into wire shape (from configuration, when a caller has it).
    pub fn with_reasoning_config(mut self, reasoning_config: Map<String, Value>) -> Self {
        self.reasoning_config = Some(reasoning_config);
        self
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
        // shortcut: profiles carry no local catalog to validate
        // against; the catalog is a live fetch (LA4). Empty is the
        // only locally decidable failure.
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
        let url = format!("{}/chat/completions", self.base_url.trim_end_matches('/'));
        // The workspace reqwest has no `json` feature; serialize here,
        // the same pattern as the catalog fetch in base.rs.
        let body_bytes = serde_json::to_vec(&body).map_err(|error| ProviderError::Transport {
            provider: self.profile.name.clone(),
            message: format!("could not serialize request body: {error}"),
        })?;
        let mut builder = self
            .client
            .post(&url)
            .header("Content-Type", "application/json")
            .body(body_bytes);
        for (key, value) in &self.headers {
            builder = builder.header(key.as_str(), value.as_str());
        }
        if let Some(credential) = &self.credential {
            builder = builder.bearer_auth(credential);
        }
        let response = builder.send().map_err(|error| ProviderError::Transport {
            provider: self.profile.name.clone(),
            message: error.to_string(),
        })?;
        let status = response.status();
        let text = response.text().map_err(|error| ProviderError::Transport {
            provider: self.profile.name.clone(),
            message: error.to_string(),
        })?;
        if !status.is_success() {
            return Err(ProviderError::from_http_status(
                &self.profile.name,
                &request.model,
                status.as_u16(),
                Some(&text),
            ));
        }
        let wire: Value =
            serde_json::from_str(&text).map_err(|error| ProviderError::Transport {
                provider: self.profile.name.clone(),
                message: format!("invalid JSON response: {error}"),
            })?;
        parse_response(&self.profile.name, &wire)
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
        // shortcut: delivers the completed reply as one text delta;
        // true SSE parsing replaces this in LA2.
        let response = match self.request(request) {
            Ok(response) => response,
            Err(error) => {
                emit(ChatEvent::Error(error.clone()));
                return Err(error);
            }
        };
        if !response.message.content.is_empty() {
            emit(ChatEvent::TextDelta(response.message.content.clone()));
        }
        for call in &response.message.tool_calls {
            emit(ChatEvent::ToolCall(call.clone()));
        }
        if let Some(usage) = response.usage {
            emit(ChatEvent::Usage(usage));
        }
        emit(ChatEvent::Finish(
            response.finish_reason.unwrap_or(FinishReason::Stop),
        ));
        Ok(())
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
