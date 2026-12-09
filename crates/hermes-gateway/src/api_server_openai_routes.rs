//! OpenAI-compatible API-server routes.
//!
//! PARITY: `gateway/platforms/api_server_openai_routes.py` @ a6d60ed (whole
//! module). Upstream also calls a handful of helpers from `api_server.py`,
//! `api_server_turn_boundary.py`, `api_server_response_identity.py` and
//! `agent/turn_context.py`; those exact behaviors are ported here so this
//! module stays self-contained.
//!
//! TRANSLATION NOTE: upstream is an aiohttp mixin with async queues and an
//! `AIAgent` turn. This crate owns neither an async runtime nor the agent, so
//! the seams are explicit: [`TurnRunner`] performs the real turn,
//! [`ResponseStore`] is the durable response/replay store, [`FrameSink`]
//! receives SSE frames, and [`RequestHeaders`]/[`HttpResponse`] are the
//! transport-neutral request/response shapes. An HTTP transport maps its
//! headers and body onto those shapes and writes the returned frames verbatim.
//! No default turn runner or store is supplied: a caller that has not bound a
//! real one cannot serve a request.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

/// PARITY: `api_server.CHAT_COMPLETIONS_SSE_KEEPALIVE_SECONDS` (upstream line
/// 189) — both SSE writers must beat the ~20s remote-client idle deadline.
pub const CHAT_COMPLETIONS_SSE_KEEPALIVE_SECONDS: f64 = 10.0;

/// The exact keepalive comment frame written by `_iter_stream_items`.
pub const KEEPALIVE_FRAME: &[u8] = b": keepalive\n\n";

/// English value of `t("platform.api_server.transformed_notice")` from
/// `locales/en.yaml`. This crate has no i18n layer; the wire text is fixed.
pub const TRANSFORMED_NOTICE: &str = "\n\n[Response transformed after streaming]\n";

/// PARITY: `_RESPONSES_FINGERPRINT_KEYS` (upstream line 94).
pub const RESPONSES_FINGERPRINT_KEYS: &[&str] = &[
    "input",
    "instructions",
    "previous_response_id",
    "conversation",
    "conversation_history",
    "model",
    "provider",
    "model_options",
    "tools",
];

static ID_SEQ: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------------------
// Wire primitives
// ---------------------------------------------------------------------------

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn sha256_hex(input: &str) -> String {
    let mut digest = Sha256::digest(input.as_bytes());
    let mut out = String::with_capacity(64);
    for byte in digest.iter_mut() {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Fresh hex id body. Upstream uses uuid4; this uses a process counter hashed
/// with the timestamp so the prefix lengths and uniqueness contract hold
/// without pulling a uuid crate into this crate.
fn fresh_hex(prefix: &str, chars: usize) -> String {
    let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seed = format!("{prefix}:{seq}:{nanos}");
    let digest = sha256_hex(&seed);
    format!("{prefix}_{}", &digest[..chars])
}

fn as_str(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        _ => value.to_string(),
    }
}

fn as_opt_str(value: Option<&Value>) -> Option<String> {
    value.filter(|v| !v.is_null()).map(as_str)
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn field_is_false(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool) == Some(false)
}

fn has_error(result: &Value) -> bool {
    result.get("error").is_some_and(|v| !v.is_null())
}

/// API-bound error text. The Rust port redacts bearer tokens; it does not
/// import the full upstream secret dictionary.
pub fn redact_api_error_text(value: &str, limit: Option<usize>) -> String {
    let chars: Vec<char> = value.chars().collect();
    let marker = ['B', 'e', 'a', 'r', 'e', 'r', ' '];
    let mut redacted = String::with_capacity(value.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i..].starts_with(&marker) {
            redacted.push_str("Bearer [REDACTED]");
            i += marker.len();
            while i < chars.len() && !chars[i].is_whitespace() {
                i += 1;
            }
            continue;
        }
        redacted.push(chars[i]);
        i += 1;
    }
    match limit {
        Some(limit) => redacted.chars().take(limit).collect(),
        None => redacted,
    }
}

/// `json.dumps(data, separators=(",", ":"), ensure_ascii=True)` — the exact
/// shape `_sse_frame` writes on upstream (newlines and leading prefix added by
/// [`sse_frame`]).
pub fn json_dumps_ascii(data: &Value) -> String {
    let raw = serde_json::to_string(data).unwrap_or_else(|_| "null".into());
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            let cp = ch as u32;
            if cp <= 0xffff {
                out.push_str(&format!("\\u{cp:04x}"));
            } else {
                let v = cp - 0x10000;
                out.push_str(&format!(
                    "\\u{:04x}\\u{:04x}",
                    0xd800 + (v >> 10),
                    0xdc00 + (v & 0x3ff)
                ));
            }
        }
    }
    out
}

/// PARITY: `api_server._sse_frame` (upstream lines 211-218).
pub fn sse_frame(data: &Value, event: Option<&str>, id: Option<u64>) -> Vec<u8> {
    let mut frame = String::new();
    if let Some(id) = id {
        frame.push_str(&format!("id: {id}\n"));
    }
    if let Some(event) = event {
        frame.push_str(&format!("event: {event}\n"));
    }
    frame.push_str("data: ");
    frame.push_str(&json_dumps_ascii(data));
    frame.push_str("\n\n");
    frame.into_bytes()
}

/// A sink for SSE frames. The transport owns the socket; this module only
/// produces bytes.
pub trait FrameSink {
    fn write(&mut self, frame: Vec<u8>);
}

impl FrameSink for Vec<Vec<u8>> {
    fn write(&mut self, frame: Vec<u8>) {
        self.push(frame);
    }
}

/// PARITY: `api_server._coerce_request_bool` (upstream lines 224-236).
pub fn coerce_request_bool(value: Option<&Value>, default: bool) -> bool {
    match value {
        None | Some(Value::Null) => default,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => true,
            "0" | "false" | "no" | "off" => false,
            _ => default,
        },
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
        _ => default,
    }
}

/// Transport-neutral error response (`web.json_response` in upstream).
#[derive(Debug, Clone, PartialEq)]
pub struct RouteError {
    pub status: u16,
    pub body: Value,
}

/// PARITY: `api_server._openai_error` (upstream lines 736-739).
pub fn openai_error(
    message: &str,
    err_type: &str,
    param: Option<&str>,
    code: Option<&str>,
) -> Value {
    json!({"error": {
        "message": redact_api_error_text(message, None),
        "type": err_type,
        "param": param,
        "code": code,
    }})
}

/// PARITY: `api_server._error_response` (upstream lines 742-747).
pub fn error_response(
    message: &str,
    status: u16,
    err_type: &str,
    param: Option<&str>,
    code: Option<&str>,
) -> RouteError {
    RouteError {
        status,
        body: openai_error(message, err_type, param, code),
    }
}

/// PARITY: `api_server._invalid_request` (upstream lines 750-752): note the
/// bare envelope (no `param`/`code` keys).
pub fn invalid_request(message: &str) -> RouteError {
    RouteError {
        status: 400,
        body: json!({"error": {"message": message, "type": "invalid_request_error"}}),
    }
}

/// Transport-neutral HTTP response.
#[derive(Debug, Clone, PartialEq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

// ---------------------------------------------------------------------------
// Result helpers
// ---------------------------------------------------------------------------

/// PARITY: `_result_flags` (upstream lines 65-70). A non-dict result is a
/// completed, empty turn.
#[derive(Debug, Clone, PartialEq)]
pub struct ResultFlags {
    pub completed: bool,
    pub partial: bool,
    pub failed: bool,
    pub error: Option<String>,
}

impl ResultFlags {
    pub fn from_result(result: &Value) -> Self {
        if !result.is_object() {
            return Self {
                completed: true,
                partial: false,
                failed: false,
                error: None,
            };
        }
        Self {
            completed: field_bool(result, "completed") && !field_bool(result, "interrupted"),
            partial: field_bool(result, "partial"),
            failed: field_bool(result, "failed"),
            error: as_opt_str(result.get("error")),
        }
    }
}

/// PARITY: `_budget_exhausted` (upstream lines 73-76).
pub fn budget_exhausted(result: &Value) -> bool {
    field_str(result, "turn_exit_reason").is_some_and(|reason| {
        reason.starts_with("budget_exhausted") || reason.starts_with("max_iterations_reached(")
    })
}

/// PARITY: `_finish_reason` (upstream lines 79-91).
pub fn finish_reason(
    flags: &ResultFlags,
    err_msg: Option<&str>,
    agent_error: Option<&str>,
    exhausted: bool,
) -> &'static str {
    if flags.partial && err_msg.is_some_and(|m| m.to_ascii_lowercase().contains("truncat")) {
        return "length";
    }
    if agent_error.is_some()
        || flags.failed
        || (!flags.completed && err_msg.is_some_and(|m| !m.is_empty()))
    {
        return "error";
    }
    if exhausted {
        return "length";
    }
    if flags.completed {
        "stop"
    } else {
        "cancelled"
    }
}

/// PARITY: `_response_status` (upstream lines 138-145).
pub fn response_status(result: &Value) -> &'static str {
    if field_bool(result, "interrupted") {
        "cancelled"
    } else if field_bool(result, "failed") || has_error(result) {
        "failed"
    } else if field_is_false(result, "completed") {
        "incomplete"
    } else {
        "completed"
    }
}

/// PARITY: `_hermes_extras` (upstream lines 148-153).
pub fn hermes_extras(
    flags: &ResultFlags,
    err_msg: Option<&str>,
    reason: &str,
    exhausted: bool,
) -> Value {
    let error_code = if exhausted && reason == "length" {
        "iteration_budget_exhausted"
    } else if reason == "length" {
        "output_truncated"
    } else {
        "agent_error"
    };
    json!({
        "completed": flags.completed,
        "partial": flags.partial,
        "failed": flags.failed,
        "error": err_msg,
        "error_code": error_code,
    })
}

/// PARITY: `_post_stream_transform` (upstream lines 160-170).
pub fn post_stream_transform(result: &Value) -> (String, bool) {
    if !field_bool(result, "response_transformed") {
        return (String::new(), false);
    }
    let final_text = field_str(result, "final_response").unwrap_or_default();
    let original = field_str(result, "pre_transform_response").unwrap_or_default();
    if !original.is_empty() && final_text.starts_with(original) {
        return (final_text[original.len()..].to_string(), true);
    }
    (final_text.to_string(), false)
}

/// PARITY: `_message_item` (upstream lines 173-176).
pub fn message_item(text: Value) -> Value {
    json!({
        "type": "message",
        "role": "assistant",
        "content": [{"type": "output_text", "text": text}],
    })
}

/// PARITY: routes `_cap_text` (upstream lines 179-181).
pub fn cap_text(text: &str, keep: usize) -> String {
    let kept: String = text.chars().take(keep).collect();
    let cut = text.chars().count().saturating_sub(keep);
    format!("{kept}...[{cut} more chars]")
}

/// PARITY: `_cap_history_tool_outputs` (upstream lines 184-220). Input rows
/// are copied; the agent's transcript is never mutated.
pub fn cap_history_tool_outputs(history: &[Value], max_chars: usize) -> Vec<Value> {
    if max_chars == 0 {
        return history.to_vec();
    }
    history
        .iter()
        .map(|msg| {
            let mut msg = msg.clone();
            if field_str(&msg, "role") == Some("tool") {
                let replacement = msg
                    .get("content")
                    .and_then(Value::as_str)
                    .filter(|content| content.chars().count() > max_chars)
                    .map(|content| Value::String(cap_text(content, max_chars)));
                if let Some(replacement) = replacement {
                    msg["content"] = replacement;
                }
            }
            let tool_calls = if field_str(&msg, "role") == Some("assistant") {
                msg.get_mut("tool_calls").and_then(Value::as_array_mut)
            } else {
                None
            };
            if let Some(calls) = tool_calls {
                for call in calls.iter_mut() {
                    let Some(mut args) = call
                        .get("function")
                        .and_then(|f| f.get("arguments"))
                        .and_then(Value::as_str)
                        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                    else {
                        continue;
                    };
                    if let Some(map) = args.as_object_mut() {
                        for (_, value) in map.iter_mut() {
                            if let Some(replacement) = value
                                .as_str()
                                .filter(|s| s.chars().count() > max_chars)
                                .map(|s| Value::String(cap_text(s, max_chars)))
                            {
                                *value = replacement;
                            }
                        }
                    }
                    if let Some(function) = call.get_mut("function") {
                        function["arguments"] =
                            Value::String(serde_json::to_string(&args).unwrap_or_default());
                    }
                }
            }
            msg
        })
        .collect()
}

/// PARITY: `_reasoning_item` (upstream lines 223-226).
pub fn reasoning_item(text: &str) -> Value {
    json!({
        "id": fresh_hex("rs", 24),
        "type": "reasoning",
        "status": "completed",
        "summary": [{"type": "summary_text", "text": text}],
    })
}

/// PARITY: `_is_reasoning_input_item` (upstream lines 229-233).
pub fn is_reasoning_input_item(item: &Value) -> bool {
    item.is_object() && field_str(item, "type") == Some("reasoning")
}

/// PARITY: `_trim_tool_items` (upstream lines 254-278). Mutates the provided
/// items in place, like upstream.
pub fn trim_tool_items(items: &mut [Value]) {
    for item in items.iter_mut() {
        match field_str(item, "type") {
            Some("function_call") => {
                let Some(mut args) = item
                    .get("arguments")
                    .and_then(|a| a.as_str())
                    .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                else {
                    continue;
                };
                if let Some(map) = args.as_object_mut() {
                    for key in ["content", "query", "pattern", "old_string", "new_string"] {
                        let Some(value) = map.get_mut(key) else {
                            continue;
                        };
                        let replacement =
                            value.as_str().filter(|s| s.chars().count() > 500).map(|s| {
                                Value::String(format!(
                                    "[{} chars — truncated for response.completed]",
                                    s.chars().count()
                                ))
                            });
                        if let Some(replacement) = replacement {
                            *value = replacement;
                        }
                    }
                }
                item["arguments"] = Value::String(serde_json::to_string(&args).unwrap_or_default());
            }
            Some("function_call_output") => {
                let _ = item
                    .get_mut("output")
                    .and_then(Value::as_array_mut)
                    .and_then(|output| output.first_mut())
                    .and_then(|first| {
                        let text = if field_str(first, "type") == Some("input_text") {
                            first
                                .get("text")
                                .and_then(Value::as_str)
                                .filter(|text| text.chars().count() > 1000)
                        } else {
                            None
                        };
                        if let Some(text) = text {
                            first["text"] = Value::String(cap_text(text, 500));
                        }
                        Some(())
                    });
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Transcript boundary and output items
// ---------------------------------------------------------------------------

const TRANSCRIPT_IDENTITY_KEYS: &[&str] = &["role", "content", "tool_calls", "tool_call_id"];

fn same_transcript_prefix(messages: &[Value], prefix: &[Value]) -> bool {
    if messages.len() < prefix.len() {
        return false;
    }
    messages.iter().zip(prefix).all(|(got, want)| {
        if !got.is_object() || !want.is_object() {
            return got == want;
        }
        TRANSCRIPT_IDENTITY_KEYS
            .iter()
            .all(|key| got.get(*key) == want.get(*key))
    })
}

/// Port of `agent.turn_context.reanchor_current_turn_user_idx`: prefer the
/// LAST user row with the exact current text, else the last user-originated
/// row. Hidden compaction handoffs are never the fallback.
fn reanchor_current_turn_user_idx(messages: &[Value], user_message: &Value) -> isize {
    let mut fallback = -1;
    for (i, msg) in messages.iter().enumerate().rev() {
        if field_str(msg, "role") != Some("user") {
            continue;
        }
        if msg.get("content") == Some(user_message) {
            return i as isize;
        }
        if field_str(msg, "display_kind") == Some("hidden") {
            continue;
        }
        if fallback < 0 {
            fallback = i as isize;
        }
    }
    fallback
}

/// PARITY: `api_server_turn_boundary.response_turn_start_index` (upstream
/// lines 31-63).
pub fn response_messages_turn_start_index(
    conversation_history: &[Value],
    user_message: &Value,
    result: &Value,
) -> usize {
    let Some(messages) = result.get("messages").and_then(Value::as_array) else {
        return 0;
    };
    if messages.is_empty() || field_bool(result, "_messages_are_turn_suffix") {
        return 0;
    }
    let user_idx = reanchor_current_turn_user_idx(messages, user_message);
    if user_idx >= 0 {
        return (user_idx + 1) as usize;
    }
    let mut expected_prefix = conversation_history.to_vec();
    expected_prefix.push(json!({"role": "user", "content": user_message}));
    if same_transcript_prefix(messages, &expected_prefix) {
        return expected_prefix.len();
    }
    if !conversation_history.is_empty() && same_transcript_prefix(messages, conversation_history) {
        return conversation_history.len();
    }
    0
}

/// PARITY: `_build_response_conversation_history` (upstream lines 1536-1565).
pub fn build_response_conversation_history(
    conversation_history: &[Value],
    user_message: &Value,
    result: &Value,
    final_response: &Value,
    tool_output_max_chars: usize,
) -> Vec<Value> {
    let prior = conversation_history.to_vec();
    let mut current_user = json!({"role": "user", "content": user_message});
    if let Some(row) = result.get("_turn_user_row").filter(|v| v.is_object()) {
        current_user = row.clone();
    }
    let agent_messages = result.get("messages").and_then(Value::as_array);
    let history = match agent_messages {
        Some(messages) if !messages.is_empty() => {
            let start =
                response_messages_turn_start_index(conversation_history, user_message, result);
            if start > 0 || field_bool(result, "_compressed") {
                messages.clone()
            } else {
                let mut combined = prior.clone();
                combined.push(current_user);
                combined.extend(messages.clone());
                combined
            }
        }
        _ => {
            let mut combined = prior.clone();
            combined.push(current_user);
            combined.push(json!({"role": "assistant", "content": final_response}));
            combined
        }
    };
    cap_history_tool_outputs(&history, tool_output_max_chars)
}

/// PARITY: `_turn_reasoning_text` (upstream lines 236-251).
pub fn turn_reasoning_text(
    conversation_history: &[Value],
    user_message: &Value,
    result: &Value,
) -> String {
    let Some(messages) = result.get("messages").and_then(Value::as_array) else {
        return String::new();
    };
    let start = response_messages_turn_start_index(conversation_history, user_message, result);
    messages[start..]
        .iter()
        .filter_map(|m| {
            if field_str(m, "role") != Some("assistant") {
                return None;
            }
            field_str(m, "reasoning")
                .filter(|text| !text.trim().is_empty())
                .map(str::to_string)
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn next_item_id(
    response_id: &str,
    counters: &mut BTreeMap<(String, Option<String>, bool), usize>,
    kind: &str,
    call_id: Option<&str>,
    commentary: bool,
) -> String {
    let key = (kind.to_string(), call_id.map(str::to_string), commentary);
    let occurrence = counters.get(&key).copied().unwrap_or(0);
    counters.insert(key.clone(), occurrence + 1);
    let (kind, call_id, commentary) = key;
    let seed = json!([response_id, &kind, &call_id, commentary, occurrence]);
    let digest = sha256_hex(&serde_json::to_string(&seed).unwrap_or_default());
    let prefix = match kind.as_str() {
        "function_call" => "fc",
        "function_call_output" => "fco",
        "reasoning" => "rs",
        _ => "msg",
    };
    format!("{prefix}_{}", &digest[..24])
}

/// PARITY: `api_server_response_identity.identify_output` — deterministic item
/// ids for a durable Responses admission.
pub fn identify_output(items: &[Value], response_id: &str) -> Vec<Value> {
    let mut counters = BTreeMap::new();
    items
        .iter()
        .map(|item| {
            let mut item = (*item).clone();
            let id = next_item_id(
                response_id,
                &mut counters,
                field_str(&item, "type").unwrap_or("message"),
                field_str(&item, "call_id"),
                field_str(&item, "phase") == Some("commentary"),
            );
            item["id"] = Value::String(id);
            item
        })
        .collect()
}

/// PARITY: `_extract_output_items` (upstream lines 1601-1638). `response_id`
/// selects the durable, deterministic identity path.
pub fn extract_output_items(
    result: &Value,
    start_index: usize,
    response_id: Option<&str>,
) -> Vec<Value> {
    let empty: Vec<Value> = Vec::new();
    let all = result
        .get("messages")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let messages: &[Value] = if start_index > 0 && start_index < all.len() {
        &all[start_index..]
    } else if start_index >= all.len() {
        &[]
    } else {
        all
    };
    let mut items = Vec::new();
    for msg in messages {
        let role = field_str(msg, "role").unwrap_or_default();
        if role == "assistant" {
            let reasoning = field_str(msg, "reasoning").filter(|text| !text.trim().is_empty());
            if let Some(reasoning) = reasoning {
                items.push(reasoning_item(reasoning));
            }
            if let Some(calls) = msg.get("tool_calls").and_then(Value::as_array) {
                for call in calls {
                    let function = call.get("function");
                    items.push(json!({
                        "id": fresh_hex("fc", 24),
                        "type": "function_call",
                        "status": "completed",
                        "name": function.and_then(|f| field_str(f, "name")).unwrap_or_default(),
                        "arguments": function.and_then(|f| field_str(f, "arguments")).unwrap_or_default(),
                        "call_id": field_str(call, "id").unwrap_or_default(),
                    }));
                }
            }
        } else if role == "tool" {
            items.push(json!({
                "id": fresh_hex("fco", 24),
                "type": "function_call_output",
                "status": "completed",
                "call_id": field_str(msg, "tool_call_id").unwrap_or_default(),
                "output": msg.get("content").cloned().unwrap_or(Value::Null),
            }));
        }
    }
    let final_text = field_str(result, "final_response")
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            redact_api_error_text(
                &as_opt_str(result.get("error"))
                    .unwrap_or_else(|| "(No response generated)".into()),
                None,
            )
        });
    items.push(message_item(Value::String(final_text)));
    match response_id {
        Some(id) => identify_output(&items, id),
        None => items,
    }
}

/// PARITY: `_turn_transcript_messages` (upstream lines 1575-1599).
pub fn turn_transcript_messages(
    conversation_history: &[Value],
    user_message: &Value,
    result: &Value,
) -> Vec<Value> {
    let Some(messages) = result.get("messages").and_then(Value::as_array) else {
        return Vec::new();
    };
    let start = response_messages_turn_start_index(conversation_history, user_message, result);
    messages[start..]
        .iter()
        .filter(|m| matches!(field_str(m, "role"), Some("assistant" | "tool")))
        .filter(|m| field_str(m, "display_kind") != Some("hidden"))
        .cloned()
        .collect()
}

// ---------------------------------------------------------------------------
// Request parsing
// ---------------------------------------------------------------------------

/// PARITY: `api_server._normalize_multimodal_content` (upstream lines
/// 433-476), reduced to the text/image parts this endpoint accepts.
pub fn normalize_multimodal_content(content: &Value) -> Result<Value, String> {
    match content {
        Value::Null => Ok(Value::String(String::new())),
        Value::String(s) => Ok(Value::String(s.clone())),
        Value::Array(parts) => {
            let mut normalized = Vec::new();
            for part in parts {
                if let Some(s) = part.as_str() {
                    if !s.is_empty() {
                        normalized.push(json!({"type": "text", "text": s}));
                    }
                    continue;
                }
                let Some(map) = part.as_object() else {
                    continue;
                };
                let kind = field_str(part, "type")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                match kind.as_str() {
                    "text" | "input_text" | "output_text" => {
                        if let Some(text) = map.get("text").filter(|v| !v.is_null()) {
                            let text = as_str(text);
                            if !text.is_empty() {
                                normalized.push(json!({"type": "text", "text": text}));
                            }
                        }
                    }
                    "image_url" | "input_image" => normalized.push(part.clone()),
                    "file" => {
                        return Err("unsupported_content_type:Inline image inputs are supported, but uploaded files and document inputs are not supported on this endpoint.".into());
                    }
                    _ => {
                        return Err(format!(
                            "unsupported_content_type:Unsupported content part type {kind:?}. Only text and image_url/input_image parts are supported."
                        ));
                    }
                }
            }
            if normalized.is_empty() {
                return Ok(Value::String(String::new()));
            }
            if normalized
                .iter()
                .all(|p| field_str(p, "type") == Some("text"))
            {
                return Ok(Value::String(
                    normalized
                        .iter()
                        .filter_map(|p| field_str(p, "text"))
                        .collect::<Vec<_>>()
                        .join("\n"),
                ));
            }
            Ok(Value::Array(normalized))
        }
        _ => Ok(Value::String(as_str(content))),
    }
}

fn multimodal_error(err: String, param: &str) -> RouteError {
    let (code, message) = match err.split_once(':') {
        Some((code, message)) if !message.is_empty() => (code, message),
        _ => ("invalid_content_part", err.as_str()),
    };
    error_response(
        message,
        400,
        "invalid_request_error",
        Some(param),
        Some(code),
    )
}

/// Parsed Chat Completions `messages`.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatMessages {
    pub system_prompt: Option<String>,
    pub conversation: Vec<Value>,
}

/// PARITY: `_parse_chat_messages` (upstream lines 714-735).
pub fn parse_chat_messages(messages: &[Value]) -> Result<ChatMessages, RouteError> {
    let mut system_prompt: Option<String> = None;
    let mut conversation = Vec::new();
    for (idx, msg) in messages.iter().enumerate() {
        let role = field_str(msg, "role").unwrap_or_default();
        let raw = msg.get("content").cloned().unwrap_or(Value::Null);
        match role {
            "system" => {
                let content = normalize_multimodal_content(&raw)
                    .map_err(|e| multimodal_error(e, &format!("messages[{idx}].content")))?;
                let flattened = as_str(&content);
                system_prompt = Some(match system_prompt {
                    Some(existing) => format!("{existing}\n{flattened}"),
                    None => flattened,
                });
            }
            "user" | "assistant" => {
                let content = normalize_multimodal_content(&raw)
                    .map_err(|e| multimodal_error(e, &format!("messages[{idx}].content")))?;
                conversation.push(json!({"role": role, "content": content}));
            }
            _ => {}
        }
    }
    Ok(ChatMessages {
        system_prompt,
        conversation,
    })
}

/// PARITY: `_parse_responses_input` (upstream lines 738-759).
pub fn parse_responses_input(raw_input: &Value) -> Result<Vec<Value>, RouteError> {
    let mut messages = Vec::new();
    match raw_input {
        Value::String(s) => messages.push(json!({"role": "user", "content": s})),
        Value::Array(items) => {
            for (idx, item) in items.iter().enumerate() {
                if let Some(s) = item.as_str() {
                    messages.push(json!({"role": "user", "content": s}));
                } else if is_reasoning_input_item(item) {
                    continue;
                } else if item.is_object() {
                    let content =
                        normalize_multimodal_content(item.get("content").unwrap_or(&Value::Null))
                            .map_err(|e| multimodal_error(e, &format!("input[{idx}].content")))?;
                    messages.push(json!({
                        "role": field_str(item, "role").unwrap_or("user"),
                        "content": content,
                    }));
                }
            }
        }
        _ => return Err(invalid_request("'input' must be a string or array")),
    }
    Ok(messages)
}

/// PARITY: `_parse_conversation_history` (upstream lines 762-779).
pub fn parse_conversation_history(raw_history: &Value) -> Result<Vec<Value>, RouteError> {
    let Some(history) = raw_history.as_array() else {
        return Err(invalid_request(
            "'conversation_history' must be an array of message objects",
        ));
    };
    let mut out = Vec::new();
    for (i, entry) in history.iter().enumerate() {
        if is_reasoning_input_item(entry) {
            continue;
        }
        if !entry.is_object() || entry.get("role").is_none() || entry.get("content").is_none() {
            return Err(invalid_request(&format!(
                "conversation_history[{i}] must have 'role' and 'content' fields"
            )));
        }
        let content = normalize_multimodal_content(entry.get("content").unwrap_or(&Value::Null))
            .map_err(|e| multimodal_error(e, &format!("conversation_history[{i}].content")))?;
        out.push(json!({
            "role": as_str(entry.get("role").unwrap_or(&Value::Null)),
            "content": content,
        }));
    }
    Ok(out)
}

/// PARITY: `api_server._content_has_visible_payload` (upstream lines 479-490).
pub fn content_has_visible_payload(content: &Value) -> bool {
    match content {
        Value::String(s) => !s.trim().is_empty(),
        Value::Array(parts) => parts.iter().any(|part| {
            let Some(map) = part.as_object() else {
                return false;
            };
            let kind = field_str(part, "type")
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            matches!(kind.as_str(), "image_url" | "input_image")
                || (matches!(kind.as_str(), "text" | "input_text" | "output_text")
                    && map
                        .get("text")
                        .is_some_and(|v| !as_str(v).trim().is_empty()))
        }),
        _ => false,
    }
}

/// PARITY: `api_server._derive_chat_session_id` (upstream lines 875-886),
/// without the routed-profile namespace (this crate has no profile resolver).
pub fn derive_chat_session_id(system_prompt: Option<&str>, first_user_message: &str) -> String {
    let seed = format!(
        "{}\n{}",
        system_prompt.unwrap_or_default(),
        first_user_message
    );
    format!("api_session_{}", &sha256_hex(&seed)[..16])
}

/// PARITY: `api_server._make_request_fingerprint` (upstream lines 859-861).
/// Upstream hashes `repr(dict)`; this port hashes the equivalent compact JSON
/// projection of the same key order — equality and change detection are the
/// observable contract, not the digest bytes.
pub fn make_request_fingerprint(body: &Value, keys: &[&str]) -> String {
    let mut subset = Map::new();
    for key in keys {
        subset.insert(
            (*key).to_string(),
            body.get(key).cloned().unwrap_or(Value::Null),
        );
    }
    sha256_hex(&serde_json::to_string(&Value::Object(subset)).unwrap_or_default())
}

/// PARITY: `_responses_fingerprint_keys` (upstream lines 106-109).
pub fn responses_fingerprint_keys(body: &Value) -> Vec<&'static str> {
    let mut keys = RESPONSES_FINGERPRINT_KEYS.to_vec();
    if body.get("truncation").is_some_and(|v| !v.is_null()) {
        keys.push("truncation");
    }
    keys
}

// ---------------------------------------------------------------------------
// Turn seam, request headers, projections
// ---------------------------------------------------------------------------

/// The turn request assembled from either OpenAI route.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnRequest {
    pub user_message: Value,
    pub conversation_history: Vec<Value>,
    pub ephemeral_system_prompt: Option<String>,
    pub session_id: String,
    pub model: Option<String>,
    pub provider: Option<String>,
}

/// Real turn seam. There is deliberately no default: a caller without a real
/// provider cannot serve a request.
pub trait TurnRunner {
    fn run(&self, request: TurnRequest) -> (Value, Usage);
}

/// PARITY: `api_server._chat_usage_payload` / `_responses_usage_payload`
/// (upstream lines 590-601).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub total_tokens: i64,
}

impl Usage {
    pub fn from_value(value: &Value) -> Self {
        let token = |key: &str| value.get(key).and_then(Value::as_i64).unwrap_or(0);
        Self {
            input_tokens: token("input_tokens"),
            output_tokens: token("output_tokens"),
            total_tokens: token("total_tokens"),
        }
    }

    pub fn chat_payload(&self) -> Value {
        json!({
            "prompt_tokens": self.input_tokens,
            "completion_tokens": self.output_tokens,
            "total_tokens": self.total_tokens,
        })
    }

    pub fn responses_payload(&self) -> Value {
        json!({
            "input_tokens": self.input_tokens,
            "output_tokens": self.output_tokens,
            "total_tokens": self.total_tokens,
        })
    }
}

/// The headers the routes read. The transport is responsible for extracting
/// them verbatim (header names are case-insensitive in HTTP).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RequestHeaders {
    pub idempotency_key: Option<String>,
    pub session_id: Option<String>,
    pub session_key: Option<String>,
    pub authorization: Option<String>,
}

/// A prepared non-streaming Chat Completions request.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequest {
    pub completion_id: String,
    pub created: i64,
    pub model: String,
    pub system_prompt: Option<String>,
    pub conversation_history: Vec<Value>,
    pub user_message: Value,
    pub session_id: String,
    pub gateway_session_key: Option<String>,
    pub body: Value,
}

/// PARITY: the validation/identity portion of `_handle_chat_completions`
/// (upstream lines 867-962). Session-history loading and authorization stay in
/// the adapter/transport; the fingerprint and wire projection are here.
pub fn prepare_chat_request(
    body: &Value,
    headers: &RequestHeaders,
    default_model: &str,
) -> Result<ChatRequest, RouteError> {
    let messages = body
        .get("messages")
        .and_then(Value::as_array)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| invalid_request("Missing or invalid 'messages' field"))?;
    let parsed = parse_chat_messages(messages)?;
    let user_message = parsed
        .conversation
        .last()
        .and_then(|m| m.get("content").cloned())
        .unwrap_or(Value::Null);
    if !content_has_visible_payload(&user_message) {
        return Err(invalid_request("No user message found in messages"));
    }
    let session_id = match headers
        .session_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(provided) => {
            if provided.chars().count() > 256 {
                return Err(invalid_request("Session ID too long"));
            }
            if provided
                .chars()
                .any(|c| c == '\r' || c == '\n' || c == '\0' || c == '/' || c == '\\' || c == '.')
            {
                return Err(invalid_request("Invalid session ID"));
            }
            provided.to_string()
        }
        None => {
            let first_user = parsed
                .conversation
                .iter()
                .find(|m| field_str(m, "role") == Some("user"))
                .and_then(|m| m.get("content").cloned())
                .map(|c| as_str(&c))
                .unwrap_or_default();
            derive_chat_session_id(parsed.system_prompt.as_deref(), &first_user)
        }
    };
    let mut history = parsed.conversation.clone();
    history.pop();
    Ok(ChatRequest {
        completion_id: format!("chatcmpl-{}", &fresh_hex("c", 29)[2..]),
        created: now_secs(),
        model: field_str(body, "model")
            .unwrap_or(default_model)
            .to_string(),
        system_prompt: parsed.system_prompt,
        conversation_history: history,
        user_message,
        session_id,
        gateway_session_key: headers.session_key.clone(),
        body: body.clone(),
    })
}

/// PARITY: `_handle_chat_completions` non-streaming response (upstream lines
/// 1020-1064).
pub fn chat_completion_response(
    request: &ChatRequest,
    result: &Value,
    usage: &Usage,
) -> HttpResponse {
    let final_response = field_str(result, "final_response")
        .unwrap_or_default()
        .to_string();
    let flags = ResultFlags::from_result(result);
    let err_msg = flags
        .error
        .as_deref()
        .map(|e| redact_api_error_text(e, None));
    let exhausted = budget_exhausted(result);
    let reason = finish_reason(&flags, err_msg.as_deref(), None, exhausted);
    let mut headers = vec![(
        "X-Hermes-Session-Id".to_string(),
        request.session_id.clone(),
    )];
    if let Some(key) = &request.gateway_session_key {
        headers.push(("X-Hermes-Session-Key".to_string(), key.clone()));
    }
    if final_response.is_empty() && (flags.failed || flags.partial) {
        let body = openai_error(
            &err_msg.unwrap_or_else(|| "Agent run did not produce a response.".into()),
            "server_error",
            None,
            Some("agent_incomplete"),
        );
        headers.push(("X-Hermes-Completed".to_string(), "false".into()));
        headers.push(("X-Hermes-Partial".to_string(), flags.partial.to_string()));
        let mut body = body;
        body["error"]["hermes"] = json!({
            "completed": flags.completed,
            "partial": flags.partial,
            "failed": flags.failed,
        });
        return HttpResponse {
            status: 502,
            headers,
            body,
        };
    }
    let mut message = json!({"role": "assistant", "content": final_response});
    let reasoning =
        turn_reasoning_text(&request.conversation_history, &request.user_message, result);
    if !reasoning.is_empty() {
        message["reasoning_content"] = Value::String(reasoning);
    }
    let mut body = json!({
        "id": request.completion_id,
        "object": "chat.completion",
        "created": request.created,
        "model": request.model,
        "choices": [{"index": 0, "message": message, "finish_reason": reason}],
        "usage": usage.chat_payload(),
    });
    if flags.partial || flags.failed || !flags.completed {
        body["hermes"] = hermes_extras(&flags, err_msg.as_deref(), reason, exhausted);
        headers.push(("X-Hermes-Completed".to_string(), "false".into()));
        headers.push(("X-Hermes-Partial".to_string(), flags.partial.to_string()));
        if let Some(err) = err_msg {
            headers.push((
                "X-Hermes-Error".to_string(),
                redact_api_error_text(&err, Some(200)),
            ));
        }
    }
    HttpResponse {
        status: 200,
        headers,
        body,
    }
}

/// One item delivered by the agent's stream. Tagged tuples upstream become
/// variants here; text is batched exactly like `_ResponsesStream.dispatch`.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamItem {
    Text(String),
    Reasoning(String),
    ToolStarted(Value),
    ToolCompleted(Value),
    Commentary(String),
    Status(Value),
    Approval(Value),
    End,
}

/// Options for the Chat Completions SSE writer.
#[derive(Debug, Clone, Copy)]
pub struct ChatStreamOptions {
    pub tool_progress_events: bool,
}

fn chat_chunk(
    request: &ChatRequest,
    delta: Value,
    finish_reason: Option<&str>,
    extra: Option<Value>,
) -> Value {
    let mut chunk = json!({
        "id": request.completion_id,
        "object": "chat.completion.chunk",
        "created": request.created,
        "model": request.model,
        "choices": [{"index": 0, "delta": delta, "finish_reason": finish_reason}],
    });
    if let Some(map) = extra.as_ref().and_then(Value::as_object) {
        for (key, value) in map {
            chunk[key.as_str()] = value.clone();
        }
    }
    chunk
}

/// PARITY: `_write_sse_chat_completion` (upstream lines 1157-1252). Returns
/// the exact ordered frames; the transport writes them to the prepared SSE
/// response.
pub fn chat_sse_frames(
    request: &ChatRequest,
    items: &[StreamItem],
    result: &Value,
    usage: &Usage,
    options: ChatStreamOptions,
) -> Vec<Vec<u8>> {
    let mut frames: Vec<Vec<u8>> = Vec::new();
    frames.push(sse_frame(
        &chat_chunk(request, json!({"role": "assistant"}), None, None),
        None,
        None,
    ));
    let mut content_sent = false;
    for item in items {
        match item {
            StreamItem::End => break,
            StreamItem::Text(text) => {
                if !text.is_empty() {
                    content_sent = true;
                }
                frames.push(sse_frame(
                    &chat_chunk(request, json!({"content": text}), None, None),
                    None,
                    None,
                ));
            }
            StreamItem::Reasoning(text) => {
                frames.push(sse_frame(
                    &chat_chunk(request, json!({"reasoning_content": text}), None, None),
                    None,
                    None,
                ));
            }
            StreamItem::Status(payload) => {
                frames.push(sse_frame(payload, Some("hermes.status"), None))
            }
            StreamItem::Approval(payload) => {
                frames.push(sse_frame(payload, Some("approval.request"), None))
            }
            StreamItem::ToolStarted(_) | StreamItem::ToolCompleted(_) => {
                if !options.tool_progress_events {
                    continue;
                }
                let progress = match item {
                    StreamItem::ToolStarted(payload) => json!({
                        "tool": field_str(payload, "name").unwrap_or_default(),
                        "toolCallId": field_str(payload, "tool_call_id").unwrap_or_default(),
                        "status": "running",
                    }),
                    StreamItem::ToolCompleted(payload) => json!({
                        "tool": field_str(payload, "name").unwrap_or_default(),
                        "toolCallId": field_str(payload, "tool_call_id").unwrap_or_default(),
                        "status": "completed",
                    }),
                    _ => unreachable!(),
                };
                frames.push(sse_frame(&progress, Some("hermes.tool.progress"), None));
            }
            StreamItem::Commentary(_) => {}
        }
    }
    let flags = ResultFlags::from_result(result);
    let err_msg = flags
        .error
        .as_deref()
        .map(|e| redact_api_error_text(e, None));
    let exhausted = budget_exhausted(result);
    let reason = finish_reason(&flags, err_msg.as_deref(), None, exhausted);
    let mut finish = chat_chunk(
        request,
        json!({}),
        Some(reason),
        Some(json!({"usage": usage.chat_payload()})),
    );
    if !content_sent {
        let fallback = field_str(result, "final_response").unwrap_or_default();
        if !fallback.is_empty() {
            frames.push(sse_frame(
                &chat_chunk(request, json!({"content": fallback}), None, None),
                None,
                None,
            ));
        }
    } else {
        let (tail, appended) = post_stream_transform(result);
        if !tail.is_empty() {
            let text = if appended {
                tail
            } else {
                format!("{TRANSFORMED_NOTICE}{tail}")
            };
            frames.push(sse_frame(
                &chat_chunk(request, json!({"content": text}), None, None),
                None,
                None,
            ));
        }
    }
    if reason != "stop" {
        if let Some(err) = &err_msg {
            finish["error"] = json!({"message": err, "type": "agent_error"});
        }
        finish["hermes"] = hermes_extras(&flags, err_msg.as_deref(), reason, exhausted);
    }
    frames.push(sse_frame(&finish, None, None));
    frames.push(b"data: [DONE]\n\n".to_vec());
    frames
}

// ---------------------------------------------------------------------------
// Response store, identity and replay
// ---------------------------------------------------------------------------

/// Durable response/replay store seam. Upstream persists these units in
/// SQLite; any storage that preserves the same get/put/delete semantics works.
pub trait ResponseStore {
    fn get(&self, id: &str) -> Option<Value>;
    fn put(&mut self, id: &str, data: Value);
    fn delete(&mut self, id: &str) -> bool;
    fn get_conversation(&self, conversation: &str) -> Option<String>;
    fn set_conversation(&mut self, conversation: &str, response_id: &str);
    fn request_created_at(&self, _request_key: &str) -> i64 {
        now_secs()
    }
    fn request_model(&self, _request_key: &str, default: &str) -> String {
        default.to_string()
    }
    fn output_index(&self, _request_key: &str, _item_id: &str) -> usize {
        0
    }
    fn order_output(&self, _request_key: &str, output: Vec<Value>) -> Vec<Value> {
        output
    }
}

/// PARITY: `_settled` (upstream lines 100-103). A claim without an answer is
/// unknown execution and never replays.
pub fn settled(record: Option<&Value>) -> bool {
    record.is_some_and(|r| r.get("response").is_some_and(|v| !v.is_null()))
}

/// PARITY: `_matching_replay` (upstream lines 119-123).
pub fn matching_replay(
    store: &impl ResponseStore,
    key: &str,
    binding: &str,
) -> (bool, Option<Value>) {
    let matches = store
        .get(key)
        .and_then(|record| field_str(&record, "binding").map(str::to_string))
        .is_some_and(|stored| stored == binding);
    if !matches {
        return (false, None);
    }
    (true, store.get(key))
}

/// PARITY: `_response_identity` (upstream lines 112-116) plus
/// `api_server_response_identity.durable_response_id`.
pub fn response_identity(store: &impl ResponseStore, durable_key: Option<&str>) -> (String, i64) {
    match durable_key {
        Some(key) => (
            format!("resp_{}", &sha256_hex(key)[..28]),
            store.request_created_at(key),
        ),
        None => (format!("resp_{}", &fresh_hex("r", 28)[2..]), now_secs()),
    }
}

/// Outcome of the canonical Idempotency-Key replay check.
#[derive(Debug, Clone, PartialEq)]
pub enum ReplayOutcome {
    Continue,
    Conflict(&'static str),
    Http {
        body: Value,
        headers: Vec<(String, String)>,
    },
    Frames {
        events: Vec<Value>,
    },
}

/// PARITY: `_responses_durable_replay` (upstream lines 1334-1370). Binding
/// mismatch and fingerprint mismatch are `admission_conflict`; a claim with no
/// answer is `unknown_execution` — neither re-runs the turn.
pub fn durable_replay(
    record: Option<&Value>,
    fingerprint: &str,
    binding: &str,
    stream: bool,
) -> ReplayOutcome {
    let Some(record) = record else {
        return ReplayOutcome::Continue;
    };
    if field_str(record, "binding") != Some(binding) {
        return ReplayOutcome::Conflict("admission_conflict");
    }
    if field_str(record, "fingerprint") != Some(fingerprint) {
        return ReplayOutcome::Conflict("admission_conflict");
    }
    if !settled(Some(record)) {
        return ReplayOutcome::Conflict("unknown_execution");
    }
    let headers: Vec<(String, String)> = record
        .get("headers")
        .and_then(Value::as_object)
        .map(|map| map.iter().map(|(k, v)| (k.clone(), as_str(v))).collect())
        .unwrap_or_default();
    if stream {
        let events = record
            .get("events")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_else(|| {
                let env = record.get("response").cloned().unwrap_or(Value::Null);
                let created = json!({
                    "id": env.get("id").cloned().unwrap_or(Value::Null),
                    "object": env.get("object").cloned().unwrap_or(Value::Null),
                    "created_at": env.get("created_at").cloned().unwrap_or(Value::Null),
                    "model": env.get("model").cloned().unwrap_or(Value::Null),
                    "status": "in_progress",
                    "output": [],
                });
                let status = format!(
                    "response.{}",
                    field_str(&env, "status").unwrap_or("completed")
                );
                vec![
                    json!(["response.created", {
                        "type": "response.created", "response": created, "sequence_number": 0
                    }]),
                    json!([status.clone(), {
                        "type": status,
                        "response": env,
                        "sequence_number": 1,
                    }]),
                ]
            });
        ReplayOutcome::Frames { events }
    } else {
        ReplayOutcome::Http {
            body: record.get("response").cloned().unwrap_or(Value::Null),
            headers,
        }
    }
}

/// PARITY: `api_server._replay_sse_responses` frame rendering: each stored
/// event is `[event_type, data]`.
pub fn replay_frames(events: &[Value]) -> Vec<Vec<u8>> {
    events
        .iter()
        .filter_map(|event| {
            let pair = event.as_array()?;
            let event_type = pair.first()?.as_str()?;
            Some(sse_frame(
                pair.get(1).unwrap_or(&Value::Null),
                Some(event_type),
                None,
            ))
        })
        .collect()
}

/// PARITY: `_store_nonstream_response` (upstream lines 126-136).
pub fn store_nonstream_response(
    store: &mut impl ResponseStore,
    snapshot: Option<(String, Value)>,
    replay_record: Option<(String, Value)>,
    conversation: Option<&str>,
    terminal_replay: bool,
) {
    if let Some((id, data)) = snapshot {
        let advance = conversation.is_some()
            && (!terminal_replay
                || store
                    .get_conversation(conversation.unwrap())
                    .is_none_or(|stored| stored == id));
        store.put(&id, data);
        if advance {
            store.set_conversation(conversation.unwrap(), &id);
        }
    }
    if let Some((key, value)) = replay_record {
        store.put(&key, value);
    }
}

/// PARITY: `_handle_get_response` / `_handle_delete_response` (upstream lines
/// 1511-1534). Authentication is the transport's job.
pub fn get_response(store: &impl ResponseStore, response_id: &str) -> Result<Value, RouteError> {
    match store
        .get(response_id)
        .and_then(|r| r.get("response").cloned())
    {
        Some(body) => Ok(body),
        None => Err(error_response(
            &format!("Response not found: {response_id}"),
            404,
            "invalid_request_error",
            None,
            None,
        )),
    }
}

pub fn delete_response(
    store: &mut impl ResponseStore,
    response_id: &str,
) -> Result<Value, RouteError> {
    if store.delete(response_id) {
        Ok(json!({"id": response_id, "object": "response", "deleted": true}))
    } else {
        Err(error_response(
            &format!("Response not found: {response_id}"),
            404,
            "invalid_request_error",
            None,
            None,
        ))
    }
}

// ---------------------------------------------------------------------------
// Responses SSE state machine
// ---------------------------------------------------------------------------

/// Constructor inputs for [`ResponsesStream`] (kept in a struct so no call
/// site exceeds the Rust argument limit).
#[derive(Debug, Clone, PartialEq)]
pub struct StreamConfig {
    pub response_id: String,
    pub model: String,
    pub created_at: i64,
    pub conversation_history: Vec<Value>,
    pub user_message: Value,
    pub instructions: Option<String>,
    pub conversation: Option<String>,
    pub store: bool,
    pub session_id: String,
    pub durable_key: Option<(String, String)>,
    pub terminal_replay: bool,
    pub output_index_offset: usize,
}

struct ReasoningState {
    item: Value,
    index: usize,
    parts: Vec<String>,
}

struct PendingCall {
    call_id: String,
    name: String,
    arguments: String,
    item_id: String,
    output_index: usize,
}

/// PARITY: `_ResponsesStream` (upstream lines 281-711). The 50ms batch timer
/// is represented by an explicit [`ResponsesStream::flush`] at the writer's
/// flush points; frame order and identity gating are the observable contract.
pub struct ResponsesStream {
    pub config: StreamConfig,
    pub final_text_parts: Vec<String>,
    pub emitted_items: Vec<Value>,
    pub final_response_text: String,
    pub transformed_final: String,
    pub agent_error: Option<String>,
    pub usage: Usage,
    pub terminal_snapshot_persisted: bool,
    pub recorded_events: Vec<(String, Value)>,
    pub result: Option<Value>,
    identity_counts: BTreeMap<(String, Option<String>, bool), usize>,
    published_output_ids: Vec<String>,
    suppress_incremental: bool,
    message_item_id: String,
    message_output_index: Option<usize>,
    message_opened: bool,
    reasoning_item: Option<ReasoningState>,
    pending_tool_calls: Vec<PendingCall>,
    output_index: usize,
    call_counter: usize,
    sequence_number: u64,
    batch_buf: Vec<String>,
}

impl ResponsesStream {
    pub fn new(config: StreamConfig) -> Self {
        let mut stream = Self {
            config,
            final_text_parts: Vec::new(),
            emitted_items: Vec::new(),
            final_response_text: String::new(),
            transformed_final: String::new(),
            agent_error: None,
            usage: Usage::default(),
            terminal_snapshot_persisted: false,
            recorded_events: Vec::new(),
            result: None,
            identity_counts: BTreeMap::new(),
            published_output_ids: Vec::new(),
            suppress_incremental: false,
            message_item_id: String::new(),
            message_output_index: None,
            message_opened: false,
            reasoning_item: None,
            pending_tool_calls: Vec::new(),
            output_index: 0,
            call_counter: 0,
            sequence_number: 0,
            batch_buf: Vec::new(),
        };
        stream.message_item_id = stream.item_id("message", None, false);
        stream.output_index = stream.config.output_index_offset;
        stream
    }

    fn item_id(&mut self, kind: &str, call_id: Option<&str>, commentary: bool) -> String {
        next_item_id(
            &self.config.response_id,
            &mut self.identity_counts,
            kind,
            call_id,
            commentary,
        )
    }

    fn allocate_output_index(&mut self) -> usize {
        let index = self.config.output_index_offset + self.output_index;
        self.output_index += 1;
        index
    }

    pub fn envelope(&self, status: &str) -> Value {
        json!({
            "id": self.config.response_id,
            "object": "response",
            "status": status,
            "created_at": self.config.created_at,
            "model": self.config.model,
        })
    }

    pub fn terminal_envelope(
        &self,
        status: &str,
        output: Vec<Value>,
        error: Option<&str>,
    ) -> Value {
        let mut env = self.envelope(status);
        env["output"] = Value::Array(output);
        if let Some(error) = error {
            env["error"] = if self.config.durable_key.is_some() {
                json!({"code": "agent_error", "message": error})
            } else {
                json!({"message": error, "type": "server_error"})
            };
        }
        env["usage"] = self.usage.responses_payload();
        env
    }

    fn history_with_user(&self) -> Vec<Value> {
        let mut history = self.config.conversation_history.clone();
        history.push(json!({"role": "user", "content": self.config.user_message}));
        history
    }

    /// PARITY: `write_event` (upstream lines 326-350). Durable streams suppress
    /// later incremental frames whose output identity no longer matches the
    /// prefix already published.
    pub fn write_event<S: FrameSink>(&mut self, sink: &mut S, event_type: &str, mut data: Value) {
        let output_index = if self.config.durable_key.is_some() {
            data.get("output_index").and_then(Value::as_u64)
        } else {
            None
        };
        if let Some(index) = output_index {
            if self.suppress_incremental {
                return;
            }
            let valid = if event_type == "response.output_item.added" {
                if index as usize == self.published_output_ids.len() {
                    self.published_output_ids.push(
                        field_str(data.get("item").unwrap_or(&Value::Null), "id")
                            .unwrap_or_default()
                            .to_string(),
                    );
                    true
                } else {
                    false
                }
            } else {
                let identity = data
                    .get("item_id")
                    .and_then(Value::as_str)
                    .or_else(|| data.get("item").and_then(|item| field_str(item, "id")));
                index > 0
                    && (index as usize) <= self.published_output_ids.len()
                    && (identity.is_none()
                        || self
                            .published_output_ids
                            .get(index as usize - 1)
                            .map(String::as_str)
                            == identity)
            };
            if !valid {
                self.suppress_incremental = true;
                return;
            }
        }
        if data.get("sequence_number").is_none() {
            data["sequence_number"] = json!(self.sequence_number);
        }
        self.sequence_number += 1;
        if self.config.durable_key.is_some() {
            self.recorded_events
                .push((event_type.to_string(), data.clone()));
        }
        sink.write(sse_frame(&data, Some(event_type), None));
    }

    /// PARITY: `emit_created` (upstream lines 418-424): the in-progress
    /// envelope is stored before its id goes out, so an immediate GET finds it.
    pub fn emit_created<S: FrameSink, T: ResponseStore>(&mut self, sink: &mut S, store: &mut T) {
        let mut env = self.envelope("in_progress");
        env["output"] = json!([]);
        if !self.config.terminal_replay {
            let history = self.history_with_user();
            self.persist_snapshot(store, &env, history, None);
        }
        self.write_event(
            sink,
            "response.created",
            json!({"type": "response.created", "response": env}),
        );
    }

    fn open_message_item<S: FrameSink>(&mut self, sink: &mut S) {
        if self.message_opened {
            return;
        }
        self.message_opened = true;
        self.message_output_index = Some(self.allocate_output_index());
        let index = self.message_output_index.unwrap_or_default();
        self.write_event(
            sink,
            "response.output_item.added",
            json!({
                "type": "response.output_item.added",
                "output_index": index,
                "item": {
                    "id": self.message_item_id,
                    "type": "message",
                    "status": "in_progress",
                    "role": "assistant",
                    "content": [],
                },
            }),
        );
    }

    pub fn emit_text_delta<S: FrameSink>(&mut self, sink: &mut S, delta_text: &str) {
        if self.config.terminal_replay {
            self.final_text_parts.push(delta_text.to_string());
            return;
        }
        self.close_reasoning_item(sink);
        self.open_message_item(sink);
        self.final_text_parts.push(delta_text.to_string());
        let index = self.message_output_index.unwrap_or_default();
        self.write_event(
            sink,
            "response.output_text.delta",
            json!({
                "type": "response.output_text.delta",
                "item_id": self.message_item_id,
                "output_index": index,
                "content_index": 0,
                "delta": delta_text,
                "logprobs": [],
            }),
        );
    }

    pub fn emit_reasoning_delta<S: FrameSink>(&mut self, sink: &mut S, delta_text: &str) {
        if self.reasoning_item.is_none() {
            let id = self.item_id("reasoning", None, false);
            let index = self.allocate_output_index();
            let item = json!({
                "id": id,
                "type": "reasoning",
                "status": "in_progress",
                "summary": [],
            });
            self.write_event(
                sink,
                "response.output_item.added",
                json!({
                    "type": "response.output_item.added",
                    "output_index": index,
                    "item": item,
                }),
            );
            self.write_event(
                sink,
                "response.reasoning_summary_part.added",
                json!({
                    "type": "response.reasoning_summary_part.added",
                    "item_id": item["id"],
                    "output_index": index,
                    "summary_index": 0,
                    "part": {"type": "summary_text", "text": ""},
                }),
            );
            self.reasoning_item = Some(ReasoningState {
                item,
                index,
                parts: Vec::new(),
            });
        }
        let state = self.reasoning_item.as_mut().expect("just created");
        state.parts.push(delta_text.to_string());
        let item_id = state.item["id"].clone();
        let index = state.index;
        self.write_event(
            sink,
            "response.reasoning_summary_text.delta",
            json!({
                "type": "response.reasoning_summary_text.delta",
                "item_id": item_id,
                "output_index": index,
                "summary_index": 0,
                "delta": delta_text,
            }),
        );
    }

    pub fn close_reasoning_item<S: FrameSink>(&mut self, sink: &mut S) {
        let Some(state) = self.reasoning_item.take() else {
            return;
        };
        let text = state.parts.concat();
        let mut item = state.item;
        item["status"] = Value::String("completed".into());
        item["summary"] = json!([{"type": "summary_text", "text": text}]);
        let base = json!({
            "item_id": item["id"],
            "output_index": state.index,
            "summary_index": 0,
        });
        let mut done = base.clone();
        done["type"] = Value::String("response.reasoning_summary_text.done".into());
        done["text"] = Value::String(text.clone());
        self.write_event(sink, "response.reasoning_summary_text.done", done);
        let mut part_done = base;
        part_done["type"] = Value::String("response.reasoning_summary_part.done".into());
        part_done["part"] = json!({"type": "summary_text", "text": text});
        self.write_event(sink, "response.reasoning_summary_part.done", part_done);
        self.emitted_items.push(item.clone());
        self.write_event(
            sink,
            "response.output_item.done",
            json!({
                "type": "response.output_item.done",
                "output_index": state.index,
                "item": item,
            }),
        );
    }

    pub fn emit_commentary<S: FrameSink>(&mut self, sink: &mut S, text: &str) {
        self.close_reasoning_item(sink);
        let id = self.item_id("message", None, true);
        let item = json!({
            "id": id,
            "status": "completed",
            "phase": "commentary",
            "type": "message",
            "role": "assistant",
            "content": [{"type": "output_text", "text": text}],
        });
        let index = self.allocate_output_index();
        self.emitted_items.push(json!({
            "phase": "commentary",
            "type": "message",
            "role": "assistant",
            "content": [{"type": "output_text", "text": text}],
        }));
        for event in ["response.output_item.added", "response.output_item.done"] {
            self.write_event(
                sink,
                event,
                json!({
                    "type": event,
                    "output_index": index,
                    "item": item,
                }),
            );
        }
    }

    pub fn emit_tool_started<S: FrameSink>(&mut self, sink: &mut S, payload: &Value) {
        self.close_reasoning_item(sink);
        self.call_counter += 1;
        let call_id = field_str(payload, "tool_call_id")
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                let tail = self
                    .config
                    .response_id
                    .strip_prefix("resp_")
                    .unwrap_or(&self.config.response_id);
                format!("call_{tail}_{}", self.call_counter)
            });
        let arguments = match payload.get("arguments") {
            Some(Value::String(s)) => s.clone(),
            Some(args) => serde_json::to_string(args).unwrap_or_default(),
            None => "{}".into(),
        };
        let name = field_str(payload, "name").unwrap_or_default().to_string();
        let id = self.item_id("function_call", Some(&call_id), false);
        let item = json!({
            "id": id,
            "type": "function_call",
            "status": "in_progress",
            "name": name,
            "call_id": call_id,
            "arguments": arguments,
        });
        let index = self.allocate_output_index();
        self.pending_tool_calls.push(PendingCall {
            call_id: call_id.clone(),
            name: name.clone(),
            arguments: arguments.clone(),
            item_id: id.clone(),
            output_index: index,
        });
        self.emitted_items.push(json!({
            "type": "function_call",
            "name": name,
            "arguments": arguments,
            "call_id": call_id,
        }));
        self.write_event(
            sink,
            "response.output_item.added",
            json!({
                "type": "response.output_item.added",
                "output_index": index,
                "item": item,
            }),
        );
    }

    pub fn emit_tool_completed<S: FrameSink>(&mut self, sink: &mut S, payload: &Value) {
        let Some(call_id) = field_str(payload, "tool_call_id") else {
            return;
        };
        let Some(pos) = self
            .pending_tool_calls
            .iter()
            .position(|pending| pending.call_id == call_id)
        else {
            return;
        };
        let pending = self.pending_tool_calls.remove(pos);
        let done_item = json!({
            "id": pending.item_id,
            "type": "function_call",
            "status": "completed",
            "name": pending.name,
            "call_id": pending.call_id,
            "arguments": pending.arguments,
        });
        self.write_event(
            sink,
            "response.output_item.done",
            json!({
                "type": "response.output_item.done",
                "output_index": pending.output_index,
                "item": done_item,
            }),
        );
        let result = payload.get("result").cloned().unwrap_or(Value::Null);
        let result_str = match result {
            Value::String(s) => s,
            other => serde_json::to_string(&other).unwrap_or_default(),
        };
        let output_parts = json!([{"type": "input_text", "text": result_str}]);
        let output_id = self.item_id("function_call_output", Some(call_id), false);
        let output_index = self.allocate_output_index();
        let output_item = json!({
            "id": output_id,
            "type": "function_call_output",
            "call_id": call_id,
            "output": output_parts,
            "status": "completed",
        });
        self.emitted_items.push(json!({
            "type": "function_call_output",
            "call_id": call_id,
            "output": output_parts,
        }));
        for event in ["response.output_item.added", "response.output_item.done"] {
            self.write_event(
                sink,
                event,
                json!({
                    "type": event,
                    "output_index": output_index,
                    "item": output_item,
                }),
            );
        }
    }

    pub fn emit_status<S: FrameSink>(&mut self, sink: &mut S, payload: &Value) {
        sink.write(sse_frame(payload, Some("hermes.status"), None));
    }

    /// PARITY: `dispatch` (upstream lines 555-569). Tagged events flush the
    /// text batch first; text is buffered until [`ResponsesStream::flush`].
    pub fn dispatch<S: FrameSink>(&mut self, sink: &mut S, item: StreamItem) {
        if self.config.terminal_replay {
            return;
        }
        match item {
            StreamItem::Text(text) => self.batch_buf.push(text),
            StreamItem::Reasoning(text) => {
                self.flush(sink);
                self.emit_reasoning_delta(sink, &text);
            }
            StreamItem::ToolStarted(payload) => {
                self.flush(sink);
                self.emit_tool_started(sink, &payload);
            }
            StreamItem::ToolCompleted(payload) => {
                self.flush(sink);
                self.emit_tool_completed(sink, &payload);
            }
            StreamItem::Commentary(text) => {
                self.flush(sink);
                self.emit_commentary(sink, &text);
            }
            StreamItem::Status(payload) => {
                self.flush(sink);
                self.emit_status(sink, &payload);
            }
            StreamItem::Approval(_) => {}
            StreamItem::End => self.flush(sink),
        }
    }

    /// PARITY: `flush_batch` (upstream lines 585-594): one delta for the whole
    /// buffer, always through the same write path.
    pub fn flush<S: FrameSink>(&mut self, sink: &mut S) {
        if !self.batch_buf.is_empty() {
            let combined = self.batch_buf.concat();
            self.batch_buf.clear();
            self.emit_text_delta(sink, &combined);
        }
    }

    pub fn is_batching(&self) -> bool {
        !self.batch_buf.is_empty()
    }

    /// PARITY: `collect_result` (upstream lines 595-625).
    pub fn collect_result<S: FrameSink>(&mut self, sink: &mut S, result: &Value, usage: &Usage) {
        self.result = Some(result.clone());
        self.usage = *usage;
        let agent_final = field_str(result, "final_response")
            .unwrap_or_default()
            .to_string();
        if self.config.terminal_replay {
            self.final_response_text = if agent_final.is_empty() {
                redact_api_error_text(
                    &field_str(result, "error").unwrap_or("(No response generated)"),
                    None,
                )
            } else {
                agent_final
            };
            self.final_text_parts = vec![self.final_response_text.clone()];
            return;
        }
        let (tail, appended) = post_stream_transform(result);
        if !tail.is_empty() && !self.final_text_parts.is_empty() {
            if appended {
                self.emit_text_delta(sink, &tail);
            } else {
                self.transformed_final = agent_final.clone();
            }
        }
        if !agent_final.is_empty() && self.final_text_parts.is_empty() {
            self.emit_text_delta(sink, &agent_final);
        }
        if !agent_final.is_empty() && self.final_response_text.is_empty() {
            self.final_response_text = agent_final;
        }
        if field_str(result, "error").is_some()
            && self.final_response_text.is_empty()
            && self.agent_error.is_none()
        {
            self.agent_error = Some(redact_api_error_text(
                field_str(result, "error").unwrap_or_default(),
                None,
            ));
        }
    }

    pub fn close_message_item<S: FrameSink>(&mut self, sink: &mut S) {
        self.flush(sink);
        self.close_reasoning_item(sink);
        self.final_response_text = if !self.transformed_final.is_empty() {
            self.transformed_final.clone()
        } else if !self.final_text_parts.is_empty() {
            self.final_text_parts.concat()
        } else {
            self.final_response_text.clone()
        };
        if !self.message_opened {
            return;
        }
        let index = self.message_output_index.unwrap_or_default();
        self.write_event(
            sink,
            "response.output_text.done",
            json!({
                "type": "response.output_text.done",
                "item_id": self.message_item_id,
                "output_index": index,
                "content_index": 0,
                "text": self.final_response_text,
                "logprobs": [],
            }),
        );
        self.write_event(
            sink,
            "response.output_item.done",
            json!({
                "type": "response.output_item.done",
                "output_index": index,
                "item": {
                    "id": self.message_item_id,
                    "type": "message",
                    "status": "completed",
                    "role": "assistant",
                    "content": [{"type": "output_text", "text": self.final_response_text}],
                },
            }),
        );
    }

    /// PARITY: `_final_items` (upstream lines 642-649).
    pub fn final_items(&self) -> Vec<Value> {
        let mut items = self.emitted_items.clone();
        trim_tool_items(&mut items);
        let text = if self.final_response_text.is_empty() {
            self.agent_error
                .as_deref()
                .map(|e| redact_api_error_text(e, None))
                .unwrap_or_default()
        } else {
            self.final_response_text.clone()
        };
        items.push(message_item(Value::String(text)));
        items
    }

    fn snapshot_data(
        &self,
        response_env: &Value,
        history: Vec<Value>,
        session_id: Option<&str>,
    ) -> Value {
        json!({
            "response": response_env,
            "conversation_history": history,
            "instructions": self.config.instructions,
            "session_id": session_id.unwrap_or(&self.config.session_id),
        })
    }

    fn persist_snapshot(
        &mut self,
        store: &mut impl ResponseStore,
        env: &Value,
        history: Vec<Value>,
        session_id: Option<&str>,
    ) {
        if !self.config.store {
            return;
        }
        let already_settled = match &self.config.durable_key {
            Some((key, _)) => settled(store.get(key).as_ref()),
            None => false,
        };
        if already_settled {
            return;
        }
        if field_str(env, "status") == Some("incomplete") && self.terminal_snapshot_persisted {
            return;
        }
        let conversation = self.config.conversation.as_deref();
        let response_id = self.config.response_id.clone();
        let advance = conversation.is_some_and(|conv| {
            !self.config.terminal_replay
                || store
                    .get_conversation(conv)
                    .is_none_or(|stored| stored == response_id)
        });
        store.put(&response_id, self.snapshot_data(env, history, session_id));
        if advance {
            store.set_conversation(conversation.unwrap_or_default(), &response_id);
        }
        if field_str(env, "status") != Some("in_progress") {
            self.terminal_snapshot_persisted = true;
        }
    }

    pub fn persist_incomplete_if_needed(&mut self, store: &mut impl ResponseStore) {
        if !self.config.store || self.terminal_snapshot_persisted {
            return;
        }
        let text = if self.final_text_parts.is_empty() {
            self.final_response_text.clone()
        } else {
            self.final_text_parts.concat()
        };
        let mut items = self.emitted_items.clone();
        let mut history = self.history_with_user();
        if !text.is_empty() {
            items.push(message_item(Value::String(text.clone())));
            history.push(json!({"role": "assistant", "content": text}));
        }
        let env = self.terminal_envelope("incomplete", items, None);
        self.persist_snapshot(store, &env, history, None);
    }

    pub fn emit_failed<S: FrameSink, T: ResponseStore>(&mut self, sink: &mut S, store: &mut T) {
        let error = redact_api_error_text(self.agent_error.as_deref().unwrap_or_default(), None);
        let env = self.terminal_envelope("failed", self.final_items(), Some(&error));
        let mut history = self.history_with_user();
        let text = if self.final_response_text.is_empty() {
            error.clone()
        } else {
            self.final_response_text.clone()
        };
        history.push(json!({"role": "assistant", "content": text}));
        self.persist_snapshot(store, &env, history, None);
        self.write_event(
            sink,
            "response.failed",
            json!({"type": "response.failed", "response": env}),
        );
    }

    /// PARITY: `emit_completed` + `_commit_terminal` (upstream lines 660-706).
    pub fn emit_completed<S: FrameSink, T: ResponseStore>(
        &mut self,
        sink: &mut S,
        store: &mut T,
        tool_output_max_chars: usize,
    ) -> Value {
        let result = self.result.clone().unwrap_or(Value::Null);
        let status = response_status(&result);
        let start = response_messages_turn_start_index(
            &self.config.conversation_history,
            &self.config.user_message,
            &result,
        );
        let mut output = extract_output_items(
            &result,
            start,
            self.config
                .durable_key
                .as_ref()
                .map(|(key, _)| key.as_str()),
        );
        if let Some((key, _)) = &self.config.durable_key {
            output = store.order_output(key, output);
        }
        let error = if status == "failed" {
            Some(redact_api_error_text(
                &field_str(&result, "error")
                    .filter(|s| !s.is_empty())
                    .unwrap_or("The admitted turn failed."),
                None,
            ))
        } else {
            None
        };
        let mut env = self.terminal_envelope(status, output, error.as_deref());
        let final_value = Value::String(self.final_response_text.clone());
        let full_history = build_response_conversation_history(
            &self.config.conversation_history,
            &self.config.user_message,
            &result,
            &final_value,
            tool_output_max_chars,
        );
        let session_id = field_str(&result, "session_id")
            .filter(|sid| !sid.is_empty())
            .map(str::to_string);
        let mut record = None;
        let keyed_publisher = match &self.config.durable_key {
            Some((key, fingerprint)) if !self.config.terminal_replay => Some((key, fingerprint)),
            _ => None,
        };
        if let Some((key, fingerprint)) = keyed_publisher {
            record = Some((
                key.clone(),
                json!({
                    "fingerprint": fingerprint,
                    "binding": key,
                    "response": env.clone(),
                    "headers": {},
                    "events": self.recorded_events.clone().into_iter()
                        .map(|(kind, data)| json!([kind, data]))
                        .chain(std::iter::once(json!([
                            format!("response.{status}"),
                            {"type": format!("response.{status}"), "response": env.clone(),
                             "sequence_number": self.sequence_number},
                        ])))
                        .collect::<Vec<_>>(),
                }),
            ));
        }
        let stored = self.commit_terminal(store, &env, full_history, session_id, record);
        let settled_stored = if self.config.durable_key.is_some() {
            stored.filter(|s| settled(Some(s)))
        } else {
            None
        };
        if let Some(stored) = settled_stored {
            env = stored.get("response").cloned().unwrap_or(env);
        }
        let status = field_str(&env, "status").unwrap_or(status).to_string();
        self.write_event(
            sink,
            &format!("response.{status}"),
            json!({
                "type": format!("response.{status}"),
                "response": env.clone(),
            }),
        );
        env
    }

    fn commit_terminal<T: ResponseStore>(
        &mut self,
        store: &mut T,
        env: &Value,
        full_history: Vec<Value>,
        session_id: Option<String>,
        record: Option<(String, Value)>,
    ) -> Option<Value> {
        self.persist_snapshot(store, env, full_history, session_id.as_deref());
        if let Some((key, value)) = record {
            store.put(&key, value);
        }
        self.config
            .durable_key
            .as_ref()
            .and_then(|(key, _)| store.get(key))
    }

    pub fn emit_crash<S: FrameSink>(&mut self, sink: &mut S, error: &str) {
        let redacted = redact_api_error_text(error, Some(500));
        let env = self.terminal_envelope("failed", self.emitted_items.clone(), Some(&redacted));
        self.write_event(
            sink,
            "response.failed",
            json!({"type": "response.failed", "response": env}),
        );
    }

    pub fn sequence_number(&self) -> u64 {
        self.sequence_number
    }
}

// ---------------------------------------------------------------------------
// Responses stream writer and idle keepalive
// ---------------------------------------------------------------------------

/// PARITY: `_write_sse_responses` (upstream lines 1254-1313). The connection
/// close/cancel branches persist an incomplete snapshot and stop emitting;
/// there is no async task to abandon in this transport-neutral port.
pub fn write_sse_responses<S: FrameSink, T: ResponseStore>(
    sink: &mut S,
    store: &mut T,
    config: StreamConfig,
    items: &[StreamItem],
    result: &Value,
    usage: &Usage,
    tool_output_max_chars: usize,
) -> Value {
    let mut stream = ResponsesStream::new(config);
    stream.emit_created(sink, store);
    for item in items {
        if *item == StreamItem::End {
            break;
        }
        stream.dispatch(sink, item.clone());
    }
    stream.flush(sink);
    stream.collect_result(sink, result, usage);
    stream.close_message_item(sink);
    if stream.agent_error.is_some() && !(stream.config.durable_key.is_some() && result.is_object())
    {
        stream.emit_failed(sink, store);
    } else {
        stream.emit_completed(sink, store, tool_output_max_chars);
    }
    stream.terminal_envelope(response_status(result), stream.final_items(), None)
}

/// What the idle poll loop should do next.
#[derive(Debug, Clone, PartialEq)]
pub enum IdleAction {
    Item(StreamItem),
    Keepalive,
    Wait,
    End,
}

/// PARITY: `_iter_stream_items` (upstream lines 31-62). `now` is the injected
/// monotonic clock (seconds), so the keepalive cadence is testable without a
/// real 10s wait.
pub struct IdleStream {
    pub keepalive_seconds: f64,
    last_activity: f64,
}

impl IdleStream {
    pub fn new(keepalive_seconds: f64, started_at: f64) -> Self {
        Self {
            keepalive_seconds,
            last_activity: started_at,
        }
    }

    pub fn observe(&mut self, now: f64) {
        self.last_activity = now;
    }

    pub fn next(
        &mut self,
        now: f64,
        agent_done: bool,
        queue: &mut VecDeque<Option<StreamItem>>,
    ) -> IdleAction {
        match queue.pop_front() {
            Some(Some(item)) => {
                self.observe(now);
                return IdleAction::Item(item);
            }
            Some(None) => return IdleAction::End,
            None => {}
        }
        if agent_done {
            return IdleAction::End;
        }
        if now - self.last_activity >= self.keepalive_seconds {
            self.observe(now);
            return IdleAction::Keepalive;
        }
        IdleAction::Wait
    }
}
