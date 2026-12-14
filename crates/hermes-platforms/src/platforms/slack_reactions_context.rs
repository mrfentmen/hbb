//! PARITY: `plugins/platforms/slack/adapter_reactions_context.py` @ a6d60ed.
//!
//! Compact emoji-reaction markers for Slack thread context. `count` is
//! authoritative because Slack truncates each reaction's `users` array.
//! Emoji names are reduced to safe characters so a crafted name cannot forge
//! thread-context structure.

use serde_json::Value;

/// Upstream `REACTION_MARKER_MAX`: markers shown before the tail collapses.
pub const REACTION_MARKER_MAX: usize = 8;

/// Upstream `slack_reactions_marker(msg)`: `[reactions: :name:×count ...]`.
///
/// Returns an empty string when the message carries no usable reactions.
pub fn slack_reactions_marker(msg: &Value) -> String {
    let Some(reactions) = msg.get("reactions").and_then(Value::as_array) else {
        return String::new();
    };

    let mut parts: Vec<String> = Vec::new();
    for reaction in reactions {
        let Some(reaction) = reaction.as_object() else {
            continue;
        };
        let name = clean_name(reaction.get("name"));
        if name.is_empty() {
            continue;
        }
        match reaction.get("count") {
            Some(Value::Number(n)) if n.as_u64().is_some_and(|count| count > 1) => {
                parts.push(format!(":{name}:×{n}"));
            }
            _ => parts.push(format!(":{name}:")),
        }
    }

    if parts.is_empty() {
        return String::new();
    }
    if parts.len() > REACTION_MARKER_MAX {
        let extra = parts.len() - REACTION_MARKER_MAX;
        parts.truncate(REACTION_MARKER_MAX);
        parts.push(format!("+{extra} more"));
    }
    format!("[reactions: {}]", parts.join(" "))
}

/// Drop unsafe name characters and surrounding colons, as upstream's regex
/// substitution plus `strip(":")` does.
fn clean_name(value: Option<&Value>) -> String {
    let raw = match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => String::new(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) if n.as_f64() == Some(0.0) => String::new(),
        Some(value) => value.to_string(),
    };
    raw.chars()
        .filter(|c| c.is_alphanumeric() || matches!(*c, '_' | '+' | '\'' | '-' | ':'))
        .collect::<String>()
        .trim_matches(':')
        .to_string()
}
