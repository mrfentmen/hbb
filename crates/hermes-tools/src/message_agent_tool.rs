//! The `message_agent` model tool: Bot Mode agent-to-agent DMs.
//!
//! PARITY: `tools/message_agent_tool.py` @ a6d60ed (whole module, 231 lines).
//!
//! The tool lets a Bot Mode agent message a teammate: the target is validated
//! against the live roster, the attribution prefix is applied server-side, and
//! the reply arrives later via the background-process completion notification
//! (fire-and-forget). The schema is injected ONLY into a bot's canonical
//! "Bot Chat" session on a Bot-Mode-managed install (same gate as
//! `bots/roster_probe.py`; never in the registry or any toolset), and dispatch
//! re-checks that gate. Delivery (target resolution, transports, DM files,
//! the background runner) is `bots/dm_delivery.py`.
//!
//! PORT SEAMS (documented divergences — no new dependencies):
//! - `MESSAGE_MAX_CHARS` is re-declared here from `bots/dm_delivery.py`
//!   (`16000`); `BOT_CHAT_TITLE` (`"Bot Chat"`) and `NO_REPLY_MARKER`
//!   (`"[no reply needed]"`) from `bots/roster_probe.py`. Values are copied
//!   verbatim so this crate builds without the bots lane.
//! - Upstream takes the calling `AIAgent` (`agent._bot_mode_protocol`,
//!   `agent.tools`, `agent.valid_tool_names`, persistence-backed home and
//!   session title). This port takes those resolved values as explicit
//!   arguments (`protocol_enabled`, `session_title`, `install_managed`,
//!   `tools`, `valid_names`). `_agent_home` / `_session_title` (persistence
//!   and `RuntimeSessionStore` lookups) stay caller-side.
//! - `_err` (`bots/dm_delivery.py`, with `classify_agent_error` from
//!   `bots/failure_reasons.py`) is mirrored by [`message_error`] /
//!   [`roster_error`]. Every message this module emits classifies as
//!   `"unknown"` upstream (no `_RULES` pattern matches a validation refusal),
//!   so the reason is the literal `UNKNOWN` code, not a fresh classifier.
//! - Transport dispatch (`Sender`, `split_targets`, `send_gated`,
//!   `cancel_own_delivery`, the live-owner admission and runner spawn) lives
//!   in `bots/dm_delivery.py`, `bots/dm_coordination.py` and `bots/dm_chain.py`
//!   and is not re-implemented here. What this module owns — the injectable
//!   surface, the gate predicates, the envelope, the reply-want, the
//!   validation refusals with their exact upstream copy, the signature and
//!   notify-only body — is ported 1:1 and tested below.
//! - The tool is never registered: upstream asserts it is absent from the
//!   global registry and every toolset. There is deliberately no
//!   `register_message_agent` here.
//!
//! Upstream never raises from the gate/inject paths (`try/except` → `False`).
//! These Rust paths cannot throw: every input is a plain value, so the
//! fail-closed answer is the returned `false` / error JSON.

use serde_json::{json, Value};
use std::collections::HashSet;

/// Tool name, dispatched by the Bot Chat runner (injected schema, never registered).
///
/// PARITY: `MESSAGE_AGENT_TOOL_NAME` (upstream line 26).
pub const MESSAGE_AGENT_TOOL_NAME: &str = "message_agent";

/// Fan-out bound: one combined runner holds one sub-runner per target.
///
/// PARITY: `FAN_OUT_MAX` (upstream line 29).
pub const FAN_OUT_MAX: usize = 8;

/// Message body cap — generous for real work, small enough that a runaway
/// paste can't turn one DM into a context bomb on the recipient.
///
/// PARITY: `MESSAGE_MAX_CHARS` in `bots/dm_delivery.py` (upstream line 37),
/// re-declared here so the schema and length check stay dependency-free.
pub const MESSAGE_MAX_CHARS: usize = 16000;

/// Canonical Bot Chat session title — the only session that gets the tool.
///
/// PARITY: `BOT_CHAT_TITLE` in `bots/roster_probe.py` (upstream line 37).
pub const BOT_CHAT_TITLE: &str = "Bot Chat";

/// Marker prefixed (with a trailing space) when no reply is wanted.
///
/// PARITY: `NO_REPLY_MARKER` in `bots/roster_probe.py` (upstream line 28).
pub const NO_REPLY_MARKER: &str = "[no reply needed]";

/// Typed-failure reason for every validation refusal from this module.
///
/// PARITY: `UNKNOWN` in `bots/failure_reasons.py`. Upstream `_err` classifies
/// each refusal below through `classify_agent_error`; none matches a rule.
pub const UNKNOWN_REASON: &str = "unknown";

/// OpenAI-format schema for `message_agent` (injected, not registered).
///
/// PARITY: `message_agent_tool_schema` (upstream lines 32-86). Descriptions
/// are verbatim; the `target` and `message` lines interpolate `FAN_OUT_MAX`
/// and `MESSAGE_MAX_CHARS` exactly as the upstream f-strings do.
pub fn message_agent_tool_schema() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": MESSAGE_AGENT_TOOL_NAME,
            "description": (
                "Send a message to ANOTHER agent (teammate) on this install, a registered peer gateway, or "
                "another connected machine. FIRE-AND-FORGET: it validates the target against the live roster, "
                "delivers into that agent's Bot Chat with your attribution prefixed, and returns a dispatch "
                "ack at once (status queued + delivery_id: a hand-off, not a receipt). It never returns the "
                "reply: finish your turn; the completion notification wakes you with the outcome (its "
                "`outcome` line says who answered or why not) — unless the ack says reply_delivery=\"poll\": "
                "then follow its process(action=\"wait\") instruction first. COMPOSE the message yourself "
                "(lead with the point and the concrete ask); never paste the user's words verbatim or share "
                "private 1:1 content. Targets: a roster name ('researcher'), '<peer>/<agent>' or '<peer>' for "
                "a peer gateway, '<handle>@<connection>' when a handle exists on several machines."
            ),
            "parameters": {
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "description": format!(
                            "Who to message ('hermes' is the default agent). Up to {FAN_OUT_MAX} \
                             comma-separated names fan out: one combined reply."
                        ),
                    },
                    "message": {
                        "type": "string",
                        "description": format!(
                            "The message YOU composed for that agent (max {MESSAGE_MAX_CHARS} chars). \
                             Do not include the 'Message from …' prefix — it is added automatically."
                        ),
                    },
                    "constraints": {
                        "type": "string",
                        "description": "Limits their answer must respect (scope, length, format).",
                    },
                    "expecting": {
                        "type": "string",
                        "description": "What you need back from them; shown to them as the reply they owe you.",
                    },
                    "expects_reply": {
                        "type": "boolean",
                        "description": "false: notify only — no reply comes back and nothing wakes you.",
                    },
                    "cancel": {
                        "type": "string",
                        "description": "A delivery_id from your own ack: withdraw that queued request or stop the turn it started.",
                    },
                },
                "required": ["target"],
            },
        },
    })
}

/// The `message_agent` gate: a protocol-enabled agent whose session is a managed
/// Bot-Mode canonical Bot Chat. Session-stable, so prompt-cache safe to re-evaluate
/// on every tool-snapshot rebuild.
///
/// PARITY: `message_agent_authorized` (upstream lines 89-103). Upstream reads
/// `agent._bot_mode_protocol`, `_session_title(agent)` (hint, else persistence
/// title, else worker-store title) and `is_bot_mode_managed(home)`; any
/// exception answers `False`. Callers pass the resolved triple here.
pub fn message_agent_authorized(
    protocol_enabled: bool,
    session_title: &str,
    install_managed: bool,
) -> bool {
    if !protocol_enabled {
        return false;
    }
    // Upstream compares the resolved title verbatim (`== BOT_CHAT_TITLE`);
    // `_session_title` already strips, so strip once here for the same shape.
    session_title.trim() == BOT_CHAT_TITLE && install_managed
}

/// Whether a tool list already carries the injected schema.
///
/// Mirrors the `present` check in `ensure_message_agent_tool` (upstream lines
/// 113-117): a dict whose `function.name` is the tool name.
pub fn schema_present(tools: &[Value]) -> bool {
    tools.iter().any(|t| {
        t.get("function")
            .and_then(|f| f.get("name"))
            .and_then(Value::as_str)
            == Some(MESSAGE_AGENT_TOOL_NAME)
    })
}

/// Inject the `message_agent` schema into a Bot Chat agent's tool list (once per
/// turn). Idempotent and deterministic for the session's life, so the tool list
/// is byte-identical across turns — prompt-cache safe.
///
/// PARITY: `ensure_message_agent_tool` (upstream lines 106-133). Success means
/// BOTH halves hold: a tool-surface rebuild can keep the schema while
/// `valid_tool_names` is republished without it, so success restores the
/// allowlist entry whenever the set is present (upstream lines 127-129).
/// Never raises upstream; this port has no throwing operation.
pub fn ensure_message_agent_tool(
    protocol_enabled: bool,
    session_title: &str,
    install_managed: bool,
    tools: &mut Vec<Value>,
    valid_names: Option<&mut HashSet<String>>,
) -> bool {
    if !protocol_enabled {
        return false;
    }
    if !schema_present(tools) {
        if !message_agent_authorized(protocol_enabled, session_title, install_managed) {
            return false;
        }
        tools.push(message_agent_tool_schema());
    }
    if let Some(valid) = valid_names {
        valid.insert(MESSAGE_AGENT_TOOL_NAME.to_string());
    }
    true
}

/// The request as the teammate reads it: the message, then its typed
/// constraints and the reply the sender needs back, each on its own labelled line.
///
/// PARITY: `_envelope` (upstream lines 136-141). Each of `constraints` /
/// `expecting` contributes `"{label}: {value.strip()}"` only when non-blank;
/// the result is `message.strip()`, or that plus `"\n\n"` plus the typed lines.
pub fn envelope(message: &str, constraints: &str, expecting: &str) -> String {
    let mut typed = Vec::new();
    for (label, value) in [("Constraints", constraints), ("Reply needed", expecting)] {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            typed.push(format!("{label}: {trimmed}"));
        }
    }
    let head = message.trim();
    if typed.is_empty() {
        head.to_string()
    } else {
        format!("{head}\n\n{}", typed.join("\n"))
    }
}

/// `expects_reply` as models send it: a bool, or its string spelling.
///
/// PARITY: `_wants_reply` (upstream lines 144-146):
/// `str(value).strip().lower() not in ("false", "0", "no")`.
/// `Value::Bool` answers directly (Python `str(True)`/`str(False)` agree);
/// strings compare trimmed and lowercased; numbers stringify (`0` refuses);
/// null and containers never spell a refusal.
pub fn wants_reply(value: &Value) -> bool {
    match value {
        Value::Bool(b) => *b,
        Value::String(s) => !matches!(s.trim().to_lowercase().as_str(), "false" | "0" | "no"),
        Value::Number(n) => n.to_string() != "0",
        Value::Null | Value::Array(_) | Value::Object(_) => true,
    }
}

/// Sender signature prefix: the friendly name when the bot has one, the
/// @handle stays the routing alias.
///
/// PARITY: the `signature` line in `message_agent_tool` (upstream line 198).
/// Display/handle resolution (`_display_name`, `_handle`) is roster-side and
/// stays caller-side; this renders the exact prefix shape.
pub fn message_signature(display_name: &str, handle: &str) -> String {
    format!("Message from 🤖 {display_name} (@{handle}): ")
}

/// The delivered text: the signature plus the body, with the no-reply marker
/// when the sender wants no reply.
///
/// PARITY: the `send_gated` content lambda (upstream line 202):
/// `signature + ("" if wants else f"{NO_REPLY_MARKER} ") + body`.
pub fn addressed_body(signature: &str, wants_a_reply: bool, body: &str) -> String {
    if wants_a_reply {
        format!("{signature}{body}")
    } else {
        format!("{signature}{NO_REPLY_MARKER} {body}")
    }
}

/// Plain tool error: `{"error": message, "reason": "unknown"}`.
///
/// Mirrors `_err` (`bots/dm_delivery.py`, upstream lines 97-105) for the
/// validation refusals this module emits — each classifies `unknown`.
pub fn message_error(message: &str) -> String {
    serde_json::to_string(&json!({"error": message, "reason": UNKNOWN_REASON}))
        .expect("error json")
}

/// Roster error: the refusal plus the teammate and peer lists the model picks from.
///
/// Mirrors `Sender.roster_err` (upstream lines 123-124), which calls `_err`
/// with `roster` and `peers`.
pub fn roster_error(message: &str, teammates: &[&str], peers: &[&str]) -> String {
    serde_json::to_string(&json!({
        "error": message,
        "reason": UNKNOWN_REASON,
        "teammates": teammates,
        "peers": peers,
    }))
    .expect("error json")
}

/// Gate refusal when the calling session is not a canonical Bot Chat.
///
/// PARITY: the first dispatch guard in `message_agent_tool` (upstream lines
/// 161-163). Exact upstream copy.
pub fn gate_error_not_bot_chat() -> String {
    message_error(
        "message_agent is only available in a Bot Mode 'Bot Chat' session. \
         This session is not one; do not retry.",
    )
}

/// Gate refusal when no profile on the install is Bot-Mode-managed.
///
/// PARITY: the second dispatch guard in `message_agent_tool` (upstream lines
/// 164-166). Exact upstream copy.
pub fn gate_error_unmanaged() -> String {
    message_error(
        "This install is not Bot-Mode-managed (no bot roster); \
         message_agent is unavailable. Do not retry.",
    )
}

/// Validate the composed body: required, then enveloped, then capped.
///
/// PARITY: the message guards in `message_agent_tool` (upstream lines 182-187).
/// Returns the enveloped body or the exact upstream error JSON.
pub fn validate_message_body(message: &str, constraints: &str, expecting: &str) -> Result<String, String> {
    if message.trim().is_empty() {
        return Err(message_error(
            "message is required — compose what you want to say to that agent.",
        ));
    }
    let body = envelope(message, constraints, expecting);
    if body.chars().count() > MESSAGE_MAX_CHARS {
        return Err(message_error(&format!(
            "message too long ({} chars > {MESSAGE_MAX_CHARS}). \
             Send the essentials; share large content as a file path instead.",
            body.chars().count()
        )));
    }
    Ok(body)
}

/// Refuse a fan-out past the combined-runner bound.
///
/// PARITY: the target-count guard in `message_agent_tool` (upstream lines
/// 193-195). Exact upstream copy.
pub fn check_fan_out(count: usize) -> Result<(), String> {
    if count > FAN_OUT_MAX {
        return Err(message_error(&format!(
            "Too many targets ({count} > {FAN_OUT_MAX}); message the ones the task needs."
        )));
    }
    Ok(())
}
