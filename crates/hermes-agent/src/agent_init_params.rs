//! Names of the `AIAgent` constructor params that `init_agent` copies onto the agent.
//!
//! PARITY: `agent/agent_init_params.py` @ a6d60ed (whole module, 33 LOC).
//! Upstream keeps three tuples of names; `agent_init.py` uses them to copy
//! constructor locals onto the agent, and `agent_init_memory_provider.py` uses
//! the gateway identity names to read them back as provider kwargs. Rust
//! publishes the same three ordered lists and implements those two copy rules.
//!
//! Divergences:
//! - Upstream stores arbitrary Python objects; here param values are
//!   `serde_json::Value`, the wire-neutral value type already used by the crate.
//! - A name absent from the constructor locals becomes `Null`, matching a
//!   Python optional param's `None` default; upstream `locals()` would raise
//!   `KeyError` only for a name that is not a real constructor parameter.
//! - Gateway identity values are copied back only when truthy, with Python
//!   truthiness (`None`/`False`/`0`/`""`/empty container are false).

use std::collections::BTreeMap;

use serde_json::Value;

/// PARITY: `_PASSTHROUGH_PARAMS` (upstream lines 4-16). Stored verbatim under
/// the same name on the agent.
pub const PASSTHROUGH_PARAMS: &[&str] = &[
    "model",
    "max_iterations",
    "save_trajectories",
    "verbose_logging",
    "quiet_mode",
    "tool_progress_mode",
    "ephemeral_system_prompt",
    "platform",
    "skip_context_files",
    "load_soul_identity",
    "pass_session_id",
    "log_prefix_chars",
    // OpenRouter provider preferences
    "providers_allowed",
    "providers_ignored",
    "providers_order",
    "provider_sort",
    "provider_require_parameters",
    "provider_data_collection",
    "openrouter_min_coding_score",
    // Toolset filtering
    "enabled_toolsets",
    "disabled_toolsets",
    // Model response configuration (None = provider/model default)
    "max_tokens",
    "reasoning_config",
    "service_tier",
    "side_agent",
    "memory_agent_context",
];

/// PARITY: `_GATEWAY_IDENTITY_PARAMS` (upstream lines 19-22). Stored as
/// `agent._<name>`; `gateway_session_key` is the stable per-chat key
/// (e.g. `agent:main:telegram:dm:123`).
pub const GATEWAY_IDENTITY_PARAMS: &[&str] = &[
    "user_id",
    "user_id_alt",
    "user_name",
    "chat_id",
    "chat_name",
    "chat_type",
    "thread_id",
    "gateway_session_key",
];

/// PARITY: `_CALLBACK_PARAMS` (upstream lines 23-33). Stored verbatim under
/// the same name on the agent.
pub const CALLBACK_PARAMS: &[&str] = &[
    "tool_progress_callback",
    "tool_start_callback",
    "tool_complete_callback",
    "tool_result_metadata_callback",
    "thinking_callback",
    "reasoning_callback",
    "clarify_callback",
    "read_terminal_callback",
    "read_preview_callback",
    "drive_preview_callback",
    "read_window_below_callback",
    "connection_callback",
    "tour_callback",
    "theme_callback",
    "setup_beat_callback",
    "step_callback",
    "stream_delta_callback",
    "interim_assistant_callback",
    "status_callback",
    "notice_callback",
    "notice_clear_callback",
    "event_callback",
    "reaction_callback",
    "tool_gen_callback",
];

/// PARITY: `agent_init.py` lines 2071-2075 and 2110-2112. Copy constructor
/// locals onto the agent: passthrough and callback names keep their name,
/// gateway identity names gain a leading `_`.
pub fn apply_init_params(
    attrs: &mut BTreeMap<String, Value>,
    params: &BTreeMap<String, Value>,
) {
    for name in PASSTHROUGH_PARAMS.iter().chain(CALLBACK_PARAMS) {
        attrs.insert(
            (*name).to_owned(),
            params.get(*name).cloned().unwrap_or(Value::Null),
        );
    }
    for name in GATEWAY_IDENTITY_PARAMS {
        attrs.insert(
            format!("_{name}"),
            params.get(*name).cloned().unwrap_or(Value::Null),
        );
    }
}

/// PARITY: `agent_init_memory_provider.py` lines 147-152. Read the gateway
/// identity values back as plain provider kwargs, skipping falsy values.
pub fn gateway_identity_kwargs(attrs: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    let mut kwargs = BTreeMap::new();
    for name in GATEWAY_IDENTITY_PARAMS {
        if let Some(value) = attrs.get(&format!("_{name}")) {
            if is_truthy(value) {
                kwargs.insert((*name).to_owned(), value.clone());
            }
        }
    }
    kwargs
}

/// Python truthiness for the JSON values carried by the param map.
fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_none_or(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}
