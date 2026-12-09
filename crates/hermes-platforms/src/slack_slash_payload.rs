//! Slack slash-command payload decoding (1:1 port of
//! `plugins/platforms/slack/adapter_slash_payload.py` @ a6d60ed).
//!
//! `slash_command_text` turns a Slack `slash_command` payload into gateway
//! text: native slashes keep Slack's raw argument payload verbatim, while
//! the legacy `/hermes` parent maps `<subcommand> [args]` through
//! `hermes_cli.commands_platforms.slack_subcommand_map()`. The map at the
//! pin is derived from `COMMAND_REGISTRY` names/aliases, plugin command
//! entries and `RETIRED_COMMANDS`; the names below are that pinned set.
//! `slash_thread_id` picks the thread anchor from top-level or nested
//! `message`/`container` payloads, preferring `thread_ts` over `message_ts`.

use serde_json::Value;

/// Pinned gateway subcommand names and aliases at a6d60ed (sorted for
/// binary search). `compact` is overridden to `/compress` by the caller.
const SUBCOMMANDS: &[&str] = &[
    "agents",
    "approvals",
    "approve",
    "autoprune",
    "backup",
    "battery",
    "bg",
    "billing",
    "blueprint",
    "bp",
    "branch",
    "browser",
    "btw",
    "bundles",
    "busy",
    "clear",
    "codex-runtime",
    "commands",
    "compact",
    "compose",
    "compress",
    "config",
    "context",
    "copy",
    "cron",
    "ctx",
    "curator",
    "debug",
    "deny",
    "diff",
    "discard",
    "egress",
    "exit",
    "export",
    "fast",
    "focus",
    "footer",
    "fork",
    "gateway",
    "generate-pet",
    "goal",
    "handoff",
    "hatch",
    "hb",
    "heartbeat",
    "help",
    "history",
    "image",
    "import",
    "indicator",
    "init",
    "insights",
    "journey",
    "kanban",
    "learn",
    "learning",
    "login",
    "loop",
    "memory",
    "memory-graph",
    "moa",
    "model",
    "mute",
    "new",
    "palette",
    "paste",
    "pause",
    "personality",
    "pet",
    "plan",
    "platform",
    "platforms",
    "plugins",
    "proactive",
    "profile",
    "prompt",
    "q",
    "queue",
    "quit",
    "reasoning",
    "redraw",
    "refine",
    "reload",
    "reload-mcp",
    "reload-skills",
    "reset",
    "restart",
    "resume",
    "retry",
    "review",
    "rewind",
    "rollback",
    "s",
    "save",
    "sb",
    "session",
    "sessions",
    "set-home",
    "sethome",
    "short",
    "skills",
    "skin",
    "snap",
    "snapshot",
    "start",
    "status",
    "statusbar",
    "steer",
    "stop",
    "subgoal",
    "subscription",
    "suggest",
    "suggestions",
    "switch",
    "tasks",
    "timestamps",
    "title",
    "tools",
    "toolsets",
    "topic",
    "topup",
    "ts",
    "undo",
    "update",
    "upgrade",
    "usage",
    "v",
    "verbose",
    "version",
    "voice",
    "wake",
    "whoami",
    "worktree",
    "yolo",
];

fn is_subcommand(name: &str) -> bool {
    SUBCOMMANDS.binary_search(&name).is_ok()
}

/// `str(command.get("text") or "")` — strings and scalars only; the oracle
/// payloads use strings.
fn scalar_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => {
            if *b {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Some(other) => serde_json::to_string(other).unwrap_or_default(),
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map_or(true, |f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// Gateway message text for a Slack slash payload.
pub fn slash_command_text(command: &Value) -> String {
    let slash_name = command
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim_start_matches('/')
        .trim();
    let raw_text = scalar_text(command.get("text"));
    if slash_name != "hermes" && !slash_name.is_empty() {
        return if raw_text.is_empty() {
            format!("/{slash_name}")
        } else {
            format!("/{slash_name} {raw_text}")
        };
    }

    let legacy_text = raw_text.trim();
    let first_word = legacy_text.split_whitespace().next().unwrap_or("");
    if is_subcommand(first_word) {
        let rest: String = legacy_text
            .chars()
            .skip(first_word.chars().count())
            .collect();
        let rest = rest.trim();
        let mapped = if first_word == "compact" {
            "/compress".to_string()
        } else {
            format!("/{first_word}")
        };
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

/// Thread anchor for a slash payload, or `None` when no timestamp is present.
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
        for payload in &candidates {
            if let Some(value) = payload.get(key) {
                if truthy(value) {
                    return Some(scalar_text(Some(value)));
                }
            }
        }
    }
    None
}
