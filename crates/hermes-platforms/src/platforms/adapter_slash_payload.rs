//! Slack slash-command payload decoding.
//!
//! PARITY: `plugins/platforms/slack/adapter_slash_payload.py` @ a6d60ed.
//! A native Slack slash keeps its raw argument text; `/hermes <subcommand>`
//! maps the first word through the slash registry, where retired names stay
//! retired so the gateway answers their rename notice instead of handing
//! the arguments to the model as chat. `slash_thread_id` pins a
//! session-scoped command to the slash's thread.

use serde_json::Value;

/// Retired names from `hermes_cli.commands.RETIRED_COMMANDS` that reach the
/// gateway through `/hermes`. They resolve to no command and get a rename
/// notice. The full registry is owned by the CLI; this table carries only
/// the names this adapter must keep retired on input.
const RETIRED: [(&str, &str); 3] = [
    ("heartbeat", "loop … --later --forever"),
    ("hb", "loop … --later --forever"),
    ("proactive", "loop"),
];

fn normalize(name: &str) -> String {
    name.trim()
        .trim_start_matches('/')
        .to_ascii_lowercase()
        .replace('_', "-")
}

fn mapped_subcommand(first: &str) -> Option<String> {
    let name = normalize(first);
    if name == "compact" {
        return Some("/compress".to_string());
    }
    RETIRED
        .iter()
        .find(|(retired, _)| *retired == name)
        .map(|(retired, _)| format!("/{retired}"))
}

/// Gateway message text for one slash payload. Native slashes keep the
/// raw argument text; `/hermes` maps its first word through the registry
/// and leaves free-form text as a regular question.
pub fn slash_command_text(command: &Value) -> String {
    let slash_name = command
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_start_matches('/')
        .trim();
    let raw_text = command.get("text").and_then(Value::as_str).unwrap_or("");
    if !slash_name.is_empty() && slash_name != "hermes" {
        return if raw_text.is_empty() {
            format!("/{slash_name}")
        } else {
            format!("/{slash_name} {raw_text}")
        };
    }
    let legacy_text = raw_text.trim();
    let first = legacy_text.split_whitespace().next().unwrap_or("");
    if let Some(mapped) = mapped_subcommand(first) {
        let rest = legacy_text[first.len()..].trim();
        return if rest.is_empty() {
            mapped
        } else {
            format!("{mapped} {rest}")
        };
    }
    if legacy_text.is_empty() {
        "/help".to_string()
    } else {
        legacy_text.to_string()
    }
}

/// Thread anchor for a slash payload: `thread_ts` before `message_ts`,
/// at the top level or in a nested `message`/`container` object.
pub fn slash_thread_id(command: &Value) -> Option<String> {
    let mut candidates: Vec<&Value> = vec![command];
    for key in ["message", "container"] {
        if let Some(nested) = command.get(key) {
            if nested.is_object() {
                candidates.push(nested);
            }
        }
    }
    for key in ["thread_ts", "message_ts"] {
        for candidate in &candidates {
            let Some(value) = candidate.get(key) else {
                continue;
            };
            let text = match value {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                _ => continue,
            };
            if !text.is_empty() {
                return Some(text);
            }
        }
    }
    None
}

/// The one notice an unresolved retired name gets on every surface.
pub fn retired_command_notice(name: &str) -> Option<String> {
    let name = normalize(name);
    RETIRED
        .iter()
        .find(|(retired, _)| *retired == name)
        .map(|(_, replacement)| format!("`/{name}` is now `/{replacement}`."))
}
