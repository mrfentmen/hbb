//! Viewer payload limits for session tool events.
//!
//! PARITY: `gateway/session_tool_events.py` @ a6d60ed (whole module).
//!
//! The full tool input/output stays in canonical history; these helpers only
//! cap what a viewer receives. Callers: `agent.managed_worker.tool_frame` and
//! `gateway.run_turn_progress._tool_lifecycle_payload` /
//! `_tool_complete_payload`.

use serde_json::{Map, Value};

/// Python `MAX_TOOL_EVENT_CHARS = 64 * 1024`.
pub const MAX_TOOL_EVENT_CHARS: usize = 64 * 1024;

/// Python `ensure_ascii=True` string escaping: `"`/`\`/control characters are
/// escaped literally; every other non-ASCII code point becomes `\uXXXX` (or a
/// surrogate pair). `0x7f` is escaped too — Python's `ESCAPE_ASCII` only passes
/// through `0x20..=0x7e`.
fn py_escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if (c as u32) <= 0x7e => out.push(c),
            c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => {
                let v = (c as u32) - 0x10000;
                let hi = 0xD800 + (v >> 10);
                let lo = 0xDC00 + (v & 0x3FF);
                out.push_str(&format!("\\u{hi:04x}\\u{lo:04x}"));
            }
        }
    }
}

/// Python `json.dumps(value, ensure_ascii=True, default=str)` with the default
/// separators (`, ` and `: `), preserving insertion order. `serde_json::Value`
/// holds only JSON-serializable data, so `default=str` is a no-op here.
fn py_json(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => {
            out.push('"');
            py_escape(s, out);
            out.push('"');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                py_json(item, out);
            }
            out.push(']');
        }
        Value::Object(items) => {
            out.push('{');
            for (i, (key, value)) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push('"');
                py_escape(key, out);
                out.push_str("\": ");
                py_json(value, out);
            }
            out.push('}');
        }
    }
}

fn py_json_string(value: &Value) -> String {
    let mut out = String::new();
    py_json(value, &mut out);
    out
}

/// PARITY: `bounded_args` (upstream lines 7-22).
///
/// A small mapping passes through unchanged. A large one is reduced to at
/// most 64 string values: ordinary scalar paths/commands keep their original
/// position for editor locations, keys are capped at 256 chars, values at
/// 4096 chars, and the running budget is charged the JSON-encoded length of
/// each `[name, text]` pair (with `ensure_ascii=True` escaping).
pub fn bounded_args(args: &Value) -> Value {
    if py_json_string(args).chars().count() <= MAX_TOOL_EVENT_CHARS {
        return args.clone();
    }
    // Callers normalize non-dict inputs to `{}` before calling this.
    let Some(items) = args.as_object() else {
        return Value::Object(Map::new());
    };

    let mut result = Map::new();
    let mut remaining = MAX_TOOL_EVENT_CHARS / 2;
    for (key, value) in items {
        if remaining == 0 || result.len() >= 64 {
            break;
        }
        let name: String = key.chars().take(256).collect();
        let raw = match value {
            Value::String(s) => s.clone(),
            other => py_json_string(other),
        };
        let take = raw.chars().count().min(4096).min(remaining);
        let text: String = raw.chars().take(take).collect();
        let pair = Value::Array(vec![Value::String(name.clone()), Value::String(text.clone())]);
        remaining = remaining.saturating_sub(py_json_string(&pair).len());
        let _ = result.insert(name, Value::String(text));
    }
    Value::Object(result)
}

/// PARITY: `bounded_result` (upstream lines 25-30).
///
/// Returns the original text (or the JSON encoding of a non-string result)
/// when it fits. A large result becomes `{"error": <prefix>, "truncated": true}`
/// or `{"output": <prefix>, "truncated": true}`: ACP reads errors from the
/// result as well as the event flag, so the truncated form stays valid JSON.
pub fn bounded_result(result: &Value, is_error: bool) -> String {
    let text = match result {
        Value::String(s) => s.clone(),
        other => py_json_string(other),
    };
    if text.chars().count() <= MAX_TOOL_EVENT_CHARS {
        return text;
    }
    let prefix: String = text.chars().take(MAX_TOOL_EVENT_CHARS / 2).collect();
    let key = if is_error { "error" } else { "output" };
    let payload = Map::from_iter([
        (key.to_string(), Value::String(prefix)),
        ("truncated".to_string(), Value::Bool(true)),
    ]);
    py_json_string(&Value::Object(payload))
}
