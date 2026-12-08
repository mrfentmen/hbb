//! Rust parity tests for `agent/agent_init_params.py` @ a6d60ed.
//!
//! Upstream has no dedicated test module for the name tuples. Their acceptance
//! is in their consumers: `tests/agent/test_setup_beat_card_round.py` iterates
//! `_CALLBACK_PARAMS` to give the agent every callback attribute, and
//! `tests/agent/test_memory_agent_context.py` iterates `_GATEWAY_IDENTITY_PARAMS`
//! to give it every `_<name>` identity attribute. These tests pin the three
//! lists and the two copy rules those consumers rely on.

use std::collections::BTreeMap;

use hermes_agent::agent_init_params::{
    apply_init_params, gateway_identity_kwargs, CALLBACK_PARAMS, GATEWAY_IDENTITY_PARAMS,
    PASSTHROUGH_PARAMS,
};
use serde_json::{json, Value};

// TIER: unit — the three name lists are the contract between init_agent and its consumers.
// PARITY: agent/agent_init_params.py @ a6d60ed (lines 4-33)
#[test]
fn name_lists_match_upstream_and_do_not_overlap() {
    assert_eq!(
        PASSTHROUGH_PARAMS,
        &[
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
            "providers_allowed",
            "providers_ignored",
            "providers_order",
            "provider_sort",
            "provider_require_parameters",
            "provider_data_collection",
            "openrouter_min_coding_score",
            "enabled_toolsets",
            "disabled_toolsets",
            "max_tokens",
            "reasoning_config",
            "service_tier",
            "side_agent",
            "memory_agent_context",
        ]
    );
    assert_eq!(
        GATEWAY_IDENTITY_PARAMS,
        &[
            "user_id",
            "user_id_alt",
            "user_name",
            "chat_id",
            "chat_name",
            "chat_type",
            "thread_id",
            "gateway_session_key",
        ]
    );
    assert_eq!(
        CALLBACK_PARAMS,
        &[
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
        ]
    );

    // A name in two groups would be copied twice, once with a `_` prefix and
    // once without; that is the failure this relationship guards against.
    for name in PASSTHROUGH_PARAMS {
        assert!(!GATEWAY_IDENTITY_PARAMS.contains(name), "{name}");
        assert!(!CALLBACK_PARAMS.contains(name), "{name}");
    }
    for name in GATEWAY_IDENTITY_PARAMS {
        assert!(!CALLBACK_PARAMS.contains(name), "{name}");
        assert!(!name.starts_with('_'), "{name}");
    }
}

// TIER: unit — init_agent's copy semantics for every listed name.
// PARITY: agent/agent_init.py @ a6d60ed (lines 2071-2075, 2110-2112)
#[test]
fn apply_init_params_copies_each_group_to_its_agent_attribute() {
    let mut params = BTreeMap::new();
    for (i, name) in PASSTHROUGH_PARAMS
        .iter()
        .chain(GATEWAY_IDENTITY_PARAMS)
        .chain(CALLBACK_PARAMS)
        .enumerate()
    {
        params.insert((*name).to_owned(), Value::from(i as i64 + 1));
    }
    params.insert("unused_constructor_param".to_owned(), json!("ignored"));

    let mut attrs = BTreeMap::new();
    apply_init_params(&mut attrs, &params);

    for name in PASSTHROUGH_PARAMS.iter().chain(CALLBACK_PARAMS) {
        assert_eq!(
            attrs.get(*name),
            params.get(*name),
            "{name} must be stored verbatim"
        );
    }
    for name in GATEWAY_IDENTITY_PARAMS {
        let prefixed = format!("_{name}");
        assert_eq!(
            attrs.get(&prefixed),
            params.get(*name),
            "{name} must be stored as {prefixed}"
        );
        assert!(!attrs.contains_key(*name), "{name} must not be unprefixed");
    }
    // Only the listed constructor params are copied; unrelated locals are not.
    assert!(!attrs.contains_key("unused_constructor_param"));
    assert_eq!(
        attrs.len(),
        PASSTHROUGH_PARAMS.len() + GATEWAY_IDENTITY_PARAMS.len() + CALLBACK_PARAMS.len()
    );

    // An omitted optional param becomes Null, like a Python None default.
    let mut attrs = BTreeMap::new();
    apply_init_params(&mut attrs, &BTreeMap::new());
    assert_eq!(attrs.get("model"), Some(&Value::Null));
    assert_eq!(attrs.get("_gateway_session_key"), Some(&Value::Null));
    assert_eq!(attrs.get("status_callback"), Some(&Value::Null));
}

// TIER: unit — memory provider identity kwargs read back from the agent.
// PARITY: agent/agent_init_memory_provider.py @ a6d60ed (lines 147-152)
#[test]
fn gateway_identity_kwargs_copies_only_truthy_values_under_plain_names() {
    let mut attrs = BTreeMap::new();
    attrs.insert("_user_id".to_owned(), json!("u-7"));
    attrs.insert("_gateway_session_key".to_owned(), json!("agent:main:telegram:dm:123"));
    attrs.insert("_thread_id".to_owned(), json!("0")); // truthy string
    attrs.insert("_chat_type".to_owned(), json!("")); // falsy string
    attrs.insert("_chat_id".to_owned(), json!(0)); // falsy number
    attrs.insert("_chat_name".to_owned(), json!(1)); // truthy number
    attrs.insert("_user_name".to_owned(), Value::Array(vec![])); // falsy container
    attrs.insert("_user_id_alt".to_owned(), json!({})); // falsy container
    attrs.insert("_other_attr".to_owned(), json!("not an identity"));

    let kwargs = gateway_identity_kwargs(&attrs);

    assert_eq!(kwargs.get("user_id"), Some(&json!("u-7")));
    assert_eq!(
        kwargs.get("gateway_session_key"),
        Some(&json!("agent:main:telegram:dm:123"))
    );
    assert_eq!(kwargs.get("thread_id"), Some(&json!("0")));
    assert_eq!(kwargs.get("chat_name"), Some(&json!(1)));
    for name in ["chat_type", "chat_id", "user_name", "user_id_alt"] {
        assert!(!kwargs.contains_key(name), "{name} is falsy");
    }
    assert!(!kwargs.contains_key("_user_id"), "keys must lose the `_` prefix");
    assert!(!kwargs.contains_key("other_attr"));
    assert_eq!(kwargs.len(), 4);

    // Falsy booleans and nulls are skipped too.
    let mut attrs = BTreeMap::new();
    attrs.insert("_user_id".to_owned(), Value::Bool(false));
    attrs.insert("_user_name".to_owned(), Value::Null);
    attrs.insert("_chat_name".to_owned(), Value::Bool(true));
    let kwargs = gateway_identity_kwargs(&attrs);
    assert!(!kwargs.contains_key("user_id"));
    assert!(!kwargs.contains_key("user_name"));
    assert_eq!(kwargs.get("chat_name"), Some(&Value::Bool(true)));
}
