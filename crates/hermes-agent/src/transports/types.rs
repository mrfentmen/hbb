//! Shared types for normalized provider responses.
//!
//! PARITY: `agent/transports/types.py` @ a6d60ed (whole module, lines 1-99).
//! Only fields every downstream consumer reads are top-level; protocol-
//! specific state lives in `provider_data` (response-level and per-tool-call)
//! so protocol-aware code can reach it without widening the shared type.
//!
//! Divergences: the dataclasses become serde structs; the Python back-compat
//! properties (`tc.function.name` / `tc.function.arguments`, read by 45+
//! run_agent sites) are methods here — Rust callers use the fields directly;
//! the provider-data accessors (`call_id`, `response_item_id`,
//! `extra_content`, the Anthropic/Bedrock/Codex block lists) become named
//! methods over `provider_data`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A normalized tool call from any provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    /// The protocol's canonical identifier (`tool_call_id` / `tool_use_id`);
    /// may be None when the provider omits it — the agent fills it via its
    /// deterministic-call-id step before storing history.
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    /// JSON string.
    pub arguments: String,
    /// Codex `{"call_id", "response_item_id"}`, Gemini
    /// `{"extra_content": {"google": {"thought_signature": ...}}}`, else None.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_data: Option<Value>,
}

impl ToolCall {
    /// Codex `call_id` from `provider_data`.
    pub fn call_id(&self) -> Option<&str> {
        self.pd_str("call_id")
    }

    /// Codex `response_item_id` from `provider_data`.
    pub fn response_item_id(&self) -> Option<&str> {
        self.pd_str("response_item_id")
    }

    /// Gemini thought signature; must be replayed on later calls or the API
    /// returns HTTP 400.
    pub fn extra_content(&self) -> Option<&Value> {
        self.provider_data.as_ref()?.get("extra_content")
    }

    fn pd_str(&self, key: &str) -> Option<&str> {
        self.provider_data
            .as_ref()?
            .get(key)
            .and_then(|value| value.as_str())
    }
}

/// Token usage from an API response.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub prompt_tokens: u64,
    #[serde(default)]
    pub completion_tokens: u64,
    #[serde(default)]
    pub total_tokens: u64,
    #[serde(default)]
    pub cached_tokens: u64,
}

impl Usage {
    /// Build from an OpenAI-shaped usage object, treating missing/None counts
    /// as 0.
    ///
    /// PARITY: `Usage.from_openai` (upstream lines 56-58).
    pub fn from_openai(value: &Value) -> Self {
        let count = |key: &str| {
            value
                .get(key)
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
        };
        Self {
            prompt_tokens: count("prompt_tokens"),
            completion_tokens: count("completion_tokens"),
            total_tokens: count("total_tokens"),
            cached_tokens: 0,
        }
    }
}

/// Normalized API response from any provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NormalizedResponse {
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCall>>,
    /// `stop`, `tool_calls`, `length`, `content_filter`.
    pub finish_reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    /// Anthropic `{"reasoning_details": [...]}`, Codex
    /// `{"codex_reasoning_items": [...], "codex_message_items": [...]}`, else
    /// None.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_data: Option<Value>,
}

impl NormalizedResponse {
    /// `reasoning_content` from `provider_data` (the old shim's mapping).
    pub fn reasoning_content(&self) -> Option<&Value> {
        self.provider_data.as_ref()?.get("reasoning_content")
    }

    /// `reasoning_details` from `provider_data`.
    pub fn reasoning_details(&self) -> Option<&Value> {
        self.provider_data.as_ref()?.get("reasoning_details")
    }

    /// Order-preserving Anthropic blocks, present only when a turn
    /// interleaves signed thinking with tool_use (replay order invalidates
    /// signatures otherwise).
    pub fn anthropic_content_blocks(&self) -> Option<&Value> {
        self.provider_data.as_ref()?.get("anthropic_content_blocks")
    }

    /// Order-preserving Converse blocks.
    pub fn bedrock_content_blocks(&self) -> Option<&Value> {
        self.provider_data.as_ref()?.get("bedrock_content_blocks")
    }

    pub fn codex_reasoning_items(&self) -> Option<&Value> {
        self.provider_data.as_ref()?.get("codex_reasoning_items")
    }

    pub fn codex_message_items(&self) -> Option<&Value> {
        self.provider_data.as_ref()?.get("codex_message_items")
    }
}

/// Build a `ToolCall`; object *arguments* are JSON-serialised, a string passes
/// through, and the provider fields become `provider_data`.
///
/// PARITY: `build_tool_call` (upstream lines 87-89).
pub fn build_tool_call(
    id: Option<&str>,
    name: &str,
    arguments: &Value,
    provider_data: Option<Value>,
) -> ToolCall {
    let args_str = match arguments {
        Value::Object(_) => serde_json::to_string(arguments).unwrap_or_default(),
        Value::String(text) => text.clone(),
        other => serde_json::to_string(other).unwrap_or_default(),
    };
    ToolCall {
        id: id.map(str::to_owned),
        name: name.to_owned(),
        arguments: args_str,
        provider_data,
    }
}

/// Translate a provider stop reason via *mapping*; unknown or None ->
/// `stop`.
///
/// PARITY: `map_finish_reason` (upstream lines 92-93).
pub fn map_finish_reason(reason: Option<&str>, mapping: &[(String, String)]) -> String {
    match reason {
        None => "stop".to_owned(),
        Some(reason) => mapping
            .iter()
            .find(|(raw, _)| raw == reason)
            .map(|(_, finish)| finish.clone())
            .unwrap_or_else(|| "stop".to_owned()),
    }
}
