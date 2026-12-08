//! Agent emoji reaction on a persisted conversation message.
//!
//! PARITY: `tools/react_to_message_tool.py` @ a6d60ed (125 LOC).
//!
//! The agent's tapback counterpart to the user's reaction: one reaction per
//! author on a stored row (`author="agent"`), living in the `desktop_ui`
//! toolset so it costs nothing elsewhere. Defaults to the latest user
//! message (`messages_back` steps to earlier user turns); an empty emoji
//! retracts the agent's reaction. The write is persisted, then painted live
//! via a `message.reaction` bridge emit — a missing bridge (non-desktop) is
//! not an error.
//!
//! PORT SEAMS (documented, each mirrors an unported Python import):
//! - `_open_session_db` (`persistence_assembly.open_persistence` +
//!   `profile_scope`) has no Rust equivalent until the gateway profile scope
//!   lands. The pure [`react_to_message`] takes `db: Option<&SessionDB>`: the
//!   registered handler passes `None` (the upstream `None` persistence arm:
//!   "Session storage is unavailable."), exactly like the `session_search`
//!   handler's deferred caller seam. Tests call the pure function with
//!   `Some(db)`.
//! - `get_session_env` (`gateway.session_context`) reads the per-session env
//!   chain; the thread-local [`set_session_id_provider`] /
//!   [`set_session_key_provider`] pair stands in for it (mirrors the
//!   callback-injection pattern in `clarify.rs` and the `SID_PROVIDER` seam
//!   in `desktop_ui.rs`). Until the gateway installs them both read `""`,
//!   exactly like upstream's default.
//! - `check_react_requirements` reads `display.message_reactions` through
//!   `hermes_cli.config.load_config_readonly` (P3 CLI crate, unported). The
//!   [`set_display_config_for_test`] override stands in for that read;
//!   without it the probe returns the upstream `default=False` (the same
//!   value the upstream `except Exception` path yields).
//! - `desktop_ui.emit` failure is swallowed upstream
//!   (`contextlib.suppress(Exception)`); here a panicking sink is caught
//!   with `catch_unwind` and dropped, matching `focus_pane_tool.rs`.
//! - `self_checked_args=("emoji",)` has no field on the Rust registry entry
//!   yet; the empty-emoji retract behavior itself is ported, only the
//!   approval fast-path hint is deferred.

use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, LazyLock};

use hermes_state::state::SessionDB;
use serde_json::{json, Value};

use crate::desktop_ui;
use crate::registry::{registry, tool_error, CheckFn, ToolHandler, ToolResult};

/// Toolset the GUI gateway enables for desktop-sourced sessions.
pub const REACT_TO_MESSAGE_TOOLSET: &str = "desktop_ui";
/// Registered tool name.
pub const REACT_TO_MESSAGE_NAME: &str = "react_to_message";
/// Registry emoji badge (upstream `emoji="💛"`).
pub const REACT_TO_MESSAGE_EMOJI: &str = "💛";
/// Renderer event carrying the painted reaction.
pub const REACTION_EVENT: &str = "message.reaction";

// ── session-env + display-config seams ───────────────────────────────────────

thread_local! {
    static SESSION_ID_PROVIDER: Cell<Option<fn() -> String>> = const { Cell::new(None) };
    static SESSION_KEY_PROVIDER: Cell<Option<fn() -> String>> = const { Cell::new(None) };
    static DISPLAY_CONFIG_OVERRIDE: RefCell<Option<Value>> = const { RefCell::new(None) };
}

/// Gateway seam: installs the `HERMES_SESSION_ID` reader for this thread.
pub fn set_session_id_provider(provider: Option<fn() -> String>) {
    SESSION_ID_PROVIDER.with(|slot| slot.set(provider));
}

/// Gateway seam: installs the `HERMES_SESSION_KEY` reader for this thread.
pub fn set_session_key_provider(provider: Option<fn() -> String>) {
    SESSION_KEY_PROVIDER.with(|slot| slot.set(provider));
}

/// Test seam: force the `load_config_readonly` output for the requirements
/// probe (stands in for monkeypatching `hermes_cli.config`).
#[doc(hidden)]
pub fn set_display_config_for_test(config: Option<Value>) {
    DISPLAY_CONFIG_OVERRIDE.with(|slot| *slot.borrow_mut() = config);
}

/// Upstream `get_session_env("HERMES_SESSION_ID", "") or
/// get_session_env("HERMES_SESSION_KEY", "")`: the durable session id wins,
/// the routing key is the legacy fallback.
pub fn resolve_session_key() -> String {
    let id = SESSION_ID_PROVIDER.with(|slot| slot.get().map(|f| f()).unwrap_or_default());
    if !id.is_empty() {
        return id;
    }
    SESSION_KEY_PROVIDER.with(|slot| slot.get().map(|f| f()).unwrap_or_default())
}

/// Opt-in flag (Settings → Appearance); `desktop_ui` already restricts the
/// toolset to GUI sessions.
///
/// PARITY: `check_react_requirements` — `desktop_ui.user_enabled(
/// "message_reactions", default=False)`. Unreadable config answers the
/// default so a shipped-on feature does not vanish on a transient read
/// error.
pub fn check_react_requirements() -> bool {
    let config = DISPLAY_CONFIG_OVERRIDE.with(|slot| slot.borrow().clone());
    let Some(config) = config else {
        return false;
    };
    match config.get("display") {
        Some(Value::Object(display)) => match display.get("message_reactions") {
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_i64().is_some_and(|i| i != 0),
            Some(Value::String(s)) => matches!(s.trim().to_lowercase().as_str(), "1" | "true" | "yes" | "on"),
            _ => false,
        },
        _ => false,
    }
}

// ── reaction shape ───────────────────────────────────────────────────────────

/// A stored reaction as the row's metadata holds it: `seen` only once it was
/// announced.
///
/// PARITY: `_reaction_dict` — `{"emoji", "author", "at", **({"seen": True}
/// if seen else {})}`. Stored rows carry plain objects; missing fields fall
/// back to the dataclass defaults (`""` / `0.0` / `false`) rather than
/// failing the whole tool call.
pub fn reaction_dict(reaction: &Value) -> Value {
    let emoji = reaction.get("emoji").and_then(Value::as_str).unwrap_or("");
    let author = reaction.get("author").and_then(Value::as_str).unwrap_or("");
    let at = reaction.get("at").and_then(Value::as_f64).unwrap_or(0.0);
    let seen = reaction
        .get("seen")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut map = serde_json::Map::with_capacity(4);
    map.insert("emoji".to_string(), json!(emoji));
    map.insert("author".to_string(), json!(author));
    map.insert("at".to_string(), json!(at));
    if seen {
        map.insert("seen".to_string(), json!(true));
    }
    Value::Object(map)
}

// ── core ─────────────────────────────────────────────────────────────────────

/// Attach (or with an empty `emoji` retract) the agent's reaction.
///
/// PARITY: `react_to_message_tool(emoji, message_row_id=None,
/// messages_back=None)` (upstream lines 29-64). `session_key` arrives
/// resolved (durable id, else routing key); `db=None` is the unavailable
/// persistence arm. The `message_role` lookup failure falls back to `"user"`
/// — the role only lets the renderer match a live message, never the write.
pub fn react_to_message(
    db: Option<&SessionDB>,
    session_key: &str,
    emoji: &str,
    message_row_id: Option<i64>,
    messages_back: Option<i64>,
) -> String {
    let emoji = emoji.trim().to_string();
    if session_key.is_empty() {
        return tool_error(
            "No active session — reactions need a persisted conversation.",
            &[],
        );
    }
    let Some(db) = db else {
        return tool_error("Session storage is unavailable.", &[]);
    };

    let (row_id, target_role) = match message_row_id {
        Some(id) => {
            let role = db
                .get_message_role(session_key, id)
                .ok()
                .flatten()
                .unwrap_or_else(|| "user".to_string());
            (id, role)
        }
        None => {
            let back = messages_back.unwrap_or(0).max(0);
            let row_id = match db.latest_message_row_id(session_key, "user", back, true) {
                Err(e) => return tool_error(format!("Failed to read the conversation: {e}"), &[]),
                Ok(row_id) => row_id,
            };
            let Some(row_id) = row_id else {
                if back == 0 {
                    return tool_error("No user message to react to yet.", &[]);
                }
                return tool_error(format!("No user message found {back} back."), &[]);
            };
            (row_id, "user".to_string())
        }
    };

    let emoji_arg = if emoji.is_empty() { None } else { Some(emoji.as_str()) };
    let reactions = match db.set_message_reaction(session_key, row_id, emoji_arg, "agent") {
        Err(e) => return tool_error(format!("Failed to set the reaction: {e}"), &[]),
        Ok(None) => {
            return tool_error(
                format!("Message {row_id} is not part of this conversation."),
                &[],
            );
        }
        Ok(Some(reactions)) => reactions,
    };
    let reactions: Vec<Value> = reactions
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(reaction_dict)
        .collect();

    // Paint it live; a missing bridge (non-desktop) is not an error — the
    // reaction is persisted. `role` lets the renderer match a live message
    // without a durable row id.
    let payload = json!({"row_id": row_id, "reactions": reactions, "role": target_role});
    let _ = catch_unwind(AssertUnwindSafe(|| {
        desktop_ui::emit(REACTION_EVENT, payload);
    }));

    serde_json::to_string(&json!({"success": true, "row_id": row_id, "reactions": reactions}))
        .expect("json")
}

/// PARITY: `REACT_TO_MESSAGE_SCHEMA` (upstream lines 72-115). Kept 1:1 with
/// `tests/fixtures/prompt_surface/tools/react_to_message.json`.
pub static REACT_TO_MESSAGE_SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    json!({
        "name": "react_to_message",
        "description": (
            "React to a message with a single emoji, the way you'd tapback in iMessage. \
             Reach for it when a reaction is what a person would do: something funny gets \
             a 😂, warmth gets a ❤️, a plan you're on board with gets a 👍 — then just \
             carry on with whatever the message actually needs. If a reaction says it \
             all, it can BE the reply (skip the redundant 'sounds good!' turn). Use it \
             like a person would: occasionally, when felt — not on every message, and \
             never as a status signal. NEVER narrate or explain a reaction ('I reacted \
             with...', 'Reacting now') — the emoji appearing on the bubble is the whole \
             point, and commentary kills it. Defaults to the user's most recent message. \
             One reaction per message: a different emoji replaces yours, an empty string \
             retracts it."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "emoji": {
                    "type": "string",
                    "description": (
                        "The emoji to react with (e.g. '❤️', '😂', '👍'). Pass an empty "
                        "string to remove your reaction."
                    ),
                },
                "message_row_id": {
                    "type": "integer",
                    "description": (
                        "Optional. The specific message to react to. Omit to react to the "
                        "user's latest message, which is almost always what you want."
                    ),
                },
                "messages_back": {
                    "type": "integer",
                    "description": (
                        "Optional. React to an EARLIER user message: 1 = the one before "
                        "the latest, 2 = two before, and so on. For when something lands "
                        "late — the joke you only got after answering."
                    ),
                },
            },
            "required": ["emoji"],
        },
    })
});

pub struct ReactCheck;

impl CheckFn for ReactCheck {
    fn check(&self) -> bool {
        check_react_requirements()
    }
}

struct ReactToMessageHandler;

impl ToolHandler for ReactToMessageHandler {
    fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        // Upstream: `emoji=args.get("emoji", "")`,
        // `message_row_id=args.get("message_row_id")`,
        // `messages_back=args.get("messages_back")`.
        let emoji = args.get("emoji").and_then(Value::as_str).unwrap_or("");
        let message_row_id = args.get("message_row_id").and_then(Value::as_i64);
        let messages_back = args.get("messages_back").and_then(Value::as_i64);
        // The DB opens through the gateway profile scope (deferred seam);
        // the handler takes the unavailable-persistence arm until it lands.
        ToolResult::Text(react_to_message(
            None,
            &resolve_session_key(),
            emoji,
            message_row_id,
            messages_back,
        ))
    }
}

/// Register the `react_to_message` tool (`desktop_ui` toolset).
///
/// PARITY: module-level `registry.register` (upstream lines 118-125).
pub fn register_react_to_message() {
    registry()
        .register(
            REACT_TO_MESSAGE_NAME,
            REACT_TO_MESSAGE_TOOLSET,
            REACT_TO_MESSAGE_SCHEMA.clone(),
            Arc::new(ReactToMessageHandler),
            Some(Arc::new(ReactCheck)),
            Some("check_react_requirements"),
            vec![],
            None,
            Some(REACT_TO_MESSAGE_EMOJI.to_string()),
            None,
            None,
            None,
            false,
        )
        .expect("register react_to_message");
}
