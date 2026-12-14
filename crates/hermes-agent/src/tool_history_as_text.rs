//! Tool history as assistant text, for requests that declare no tools.
//!
//! PARITY: `agent/tool_history_as_text.py` @ a6d60ed (whole module, lines 1-52).
//!
//! Anthropic Messages and Bedrock Converse reject tool blocks in a request
//! with no tool definitions. A tools-free request (the compaction summarizer's
//! role-typed input, `tool_choice="none"`) sends its tool history as text
//! instead. Results go in the ASSISTANT role, never user: text a tool printed
//! must not read as a user turn (#146750).

use crate::config::json_truthy;
use serde_json::Value;

/// Python's `value or default` for a JSON leaf. Falsy leaves collapse to
/// `default`; a non-string leaf renders as `str()` would (objects and arrays
/// use JSON rather than Python repr, which no upstream wire shape depends on).
fn or_string(value: Option<&Value>, default: &str) -> String {
    if !json_truthy(value) {
        return default.to_string();
    }
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(other) => other.to_string(),
    }
}

/// PARITY: `part.get("type") in (None, "text")` (upstream line 22).
fn is_text_part(part: &Value) -> bool {
    part.as_object().is_some_and(|map| match map.get("type") {
        None | Some(Value::Null) => true,
        Some(Value::String(kind)) => kind == "text",
        _ => false,
    })
}

/// PARITY: `_text_of` (upstream lines 16-26).
fn text_of(content: Option<&Value>) -> String {
    let Some(content) = content else {
        return String::new();
    };
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .map(|part| match part {
                Value::String(text) => text.clone(),
                Value::Object(_) if is_text_part(part) => or_string(part.get("text"), ""),
                _ => "[non-text content]".to_string(),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        other => or_string(Some(other), ""),
    }
}

/// PARITY: the inner generator of the call list (upstream lines 42-45).
fn tool_call_line(call: &Value) -> Option<String> {
    let function = call.as_object()?.get("function")?.as_object();
    let name = or_string(function.and_then(|f| f.get("name")), "tool");
    let arguments = or_string(function.and_then(|f| f.get("arguments")), "");
    Some(format!("  {name}({arguments})"))
}

/// Rewrite tool history as assistant text when a request declares no tools.
///
/// PARITY: `tool_history_for_request` (upstream lines 29-52). Returns the
/// messages unchanged when `tools` is truthy and `tool_choice` is not
/// `"none"`, or when no message carries a tool result or tool calls.
/// `tools` is the raw declared-tools payload (`None` is Python `None`);
/// `tool_choice` is the optional request-level choice.
pub fn tool_history_for_request(
    messages: &[Value],
    tools: Option<&Value>,
    tool_choice: Option<&str>,
) -> Vec<Value> {
    if json_truthy(tools) && tool_choice != Some("none") {
        return messages.to_vec();
    }
    let has_tool_history = messages.iter().any(|message| {
        let Some(map) = message.as_object() else {
            return false;
        };
        matches!(map.get("role").and_then(Value::as_str), Some("tool"))
            || json_truthy(map.get("tool_calls"))
    });
    if !has_tool_history {
        return messages.to_vec();
    }

    let mut out = Vec::with_capacity(messages.len());
    for message in messages {
        let Some(map) = message.as_object() else {
            out.push(message.clone());
            continue;
        };
        let role = map.get("role").and_then(Value::as_str);
        if role == Some("tool") {
            out.push(serde_json::json!({
                "role": "assistant",
                "content": format!(
                    "[Tool result {}]: {}",
                    or_string(map.get("tool_call_id"), ""),
                    text_of(map.get("content"))
                ),
            }));
        } else if role == Some("assistant") && json_truthy(map.get("tool_calls")) {
            let calls = match map.get("tool_calls") {
                Some(Value::Array(items)) => items
                    .iter()
                    .filter_map(tool_call_line)
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => String::new(),
            };
            let text = text_of(map.get("content"));
            let prefix = if text.is_empty() {
                String::new()
            } else {
                format!("{text}\n")
            };
            let mut rewritten = map.clone();
            rewritten.remove("tool_calls");
            rewritten.insert(
                "content".to_string(),
                Value::String(format!("{prefix}[Tool calls:\n{calls}\n]")),
            );
            out.push(Value::Object(rewritten));
        } else {
            out.push(message.clone());
        }
    }
    out
}
