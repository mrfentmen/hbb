//! Parity tests for `gateway/run_turn_prepare.py` @ a6d60ed.
//!
//! Upstream sources: `tests/gateway/test_turn_request_overrides.py`,
//! `test_fast_command.py`, `test_pre_agent_primary_auth_failure.py`,
//! `test_session_policy.py`, and the turn-prepare helper contracts in
//! `test_session_mutation_model.py` / `test_bare_custom_route_identity.py`.
//!
//! The async gateway runtime stays in its owning lane. These tests pin the
//! module's pure decisions: route resolution, request-override merging,
//! managed-OAuth guards, model recovery, session-open flags, and turn owner
//! identity. Provider/config lookups are injected seams.

use serde_json::{json, Value};

use hermes_gateway::run_turn_prepare::{
    deep_merge_request_overrides, default_model_if_unset, recover_model, resolve_channel_runtime,
    resolve_session_override_runtime, resolve_turn_agent_config, session_open_flags,
    session_override_snapshot, session_override_uses_managed_oauth, turn_owner, ChannelOverride,
    RecoveryState, RuntimeMap,
};

fn runtime_map(value: Value) -> RuntimeMap {
    value.as_object().unwrap().clone()
}

#[test]
fn default_model_fills_only_an_unset_provider_model() {
    let provider = runtime_map(json!({"provider": "openrouter"}));
    assert_eq!(
        default_model_if_unset(Some("mine"), &provider, Some("fallback")).as_deref(),
        Some("mine")
    );
    assert_eq!(
        default_model_if_unset(None, &provider, Some("fallback")).as_deref(),
        Some("fallback")
    );
    let no_provider = runtime_map(json!({}));
    assert_eq!(
        default_model_if_unset(None, &no_provider, Some("fallback")),
        None
    );
    assert_eq!(default_model_if_unset(None, &provider, None), None);
}

#[test]
fn session_override_snapshot_copies_only_runtime_keys() {
    let over = runtime_map(json!({
        "model": "m",
        "provider": "custom",
        "requested_provider": "custom:entry",
        "api_key": "secret",
        "base_url": "http://x/v1",
        "api_mode": "chat_completions",
        "max_tokens": 200,
        "credential_pool": null,
        "request_overrides": {"extra_body": {"thinking": true}},
        "capabilities": {"vision": true},
        "title": "not a runtime key",
    }));
    let snapshot = session_override_snapshot(&over);
    assert_eq!(snapshot.len(), 9);
    assert_eq!(snapshot["provider"], json!("custom"));
    assert_eq!(snapshot["api_key"], json!("secret"));
    assert_eq!(snapshot["capabilities"], json!({"vision": true}));
    assert!(!snapshot.contains_key("title"));
    assert!(!snapshot.contains_key("model"));
    let mut changed = snapshot.clone();
    changed["capabilities"]["vision"] = json!(false);
    assert_eq!(over["capabilities"]["vision"], json!(true));
}

#[test]
fn managed_oauth_requires_an_official_route_host() {
    let managed = runtime_map(json!({
        "provider": "openai-codex",
        "base_url": "https://api.openai.com/v1/",
    }));
    assert!(session_override_uses_managed_oauth(
        Some(&managed),
        &["https://api.openai.com/v1"]
    ));
    let direct = runtime_map(json!({
        "provider": "openai-codex",
        "base_url": "https://proxy.example/v1",
    }));
    assert!(!session_override_uses_managed_oauth(
        Some(&direct),
        &["https://api.openai.com/v1"]
    ));
    let owned = runtime_map(json!({
        "provider": "openai-codex",
        "base_url": "https://api.openai.com/v1",
        "owns_credentials": true,
    }));
    assert!(!session_override_uses_managed_oauth(
        Some(&owned),
        &["https://api.openai.com/v1"]
    ));
    assert!(!session_override_uses_managed_oauth(None, &[]));
}

#[test]
fn managed_oauth_resolution_must_match_the_session_route() {
    let mut over = runtime_map(json!({
        "provider": "openai-codex",
        "base_url": "https://api.openai.com/v1",
        "api_key": "snapshot",
    }));
    let wrong = runtime_map(json!({
        "provider": "openai-codex",
        "base_url": "https://other.example/v1",
        "api_key": "fresh",
    }));
    assert_eq!(
        resolve_session_override_runtime(&mut over, true, wrong).unwrap_err(),
        "Managed OAuth resolution no longer matches the session route"
    );

    let right = runtime_map(json!({
        "provider": "openai-codex",
        "base_url": "https://api.openai.com/v1",
        "api_key": "fresh",
        "credential_pool": "pool-1",
    }));
    let resolved = resolve_session_override_runtime(&mut over, true, right).unwrap();
    assert_eq!(resolved["api_key"], json!("fresh"));
    assert_eq!(over["api_key"], json!("fresh"));
    assert_eq!(over["credential_pool"], json!("pool-1"));
}

#[test]
fn channel_provider_adopts_its_bundled_model_only_when_none_was_chosen() {
    let base = runtime_map(json!({"provider": "openrouter", "api_key": "k"}));
    let bundled = (
        runtime_map(json!({"provider": "custom", "model": "bundled"})),
        Some("bundled".to_owned()),
    );
    let (model, runtime) = resolve_channel_runtime(
        Some(&ChannelOverride {
            model: None,
            provider: Some("custom".to_owned()),
        }),
        Some("global".to_owned()),
        base.clone(),
        |_, _| bundled.clone(),
    );
    assert_eq!(model.as_deref(), Some("bundled"));
    assert_eq!(runtime["provider"], json!("custom"));
    assert!(!runtime.contains_key("model"));

    let explicit = (
        runtime_map(json!({"provider": "custom", "model": "bundled"})),
        Some("bundled".to_owned()),
    );
    let (model, runtime) = resolve_channel_runtime(
        Some(&ChannelOverride {
            model: Some("chosen".to_owned()),
            provider: Some("custom".to_owned()),
        }),
        Some("global".to_owned()),
        base.clone(),
        |_, _| explicit.clone(),
    );
    assert_eq!(model.as_deref(), Some("chosen"));
    assert!(!runtime.contains_key("model"));

    let unchanged =
        resolve_channel_runtime(None, Some("global".to_owned()), base.clone(), |_, _| {
            panic!("no provider resolution without a channel")
        });
    assert_eq!(unchanged.0.as_deref(), Some("global"));
    assert_eq!(unchanged.1, base);
}

#[test]
fn provider_request_overrides_survive_without_a_service_tier() {
    let runtime = runtime_map(json!({
        "api_key": "k",
        "base_url": "http://10.0.0.1:8000/v1",
        "provider": "custom",
        "api_mode": "chat_completions",
        "request_overrides": {"extra_body": {"chat_template_kwargs": {"enable_thinking": true}}},
    }));
    let route = resolve_turn_agent_config("main", &runtime, None, |_, _, _, _| None);
    assert_eq!(
        route["request_overrides"]["extra_body"]["chat_template_kwargs"]["enable_thinking"],
        json!(true)
    );
    assert_eq!(route["service_tier"], Value::Null);
    assert_eq!(route["model"], json!("main"));
    assert_eq!(route["signature"][0], json!("main"));
    assert_eq!(route["signature"][2], Value::Null);
    assert_eq!(route["runtime"]["args"], json!([]));
    assert_eq!(route["runtime"]["capabilities"], json!({}));
}

#[test]
fn fast_mode_overrides_merge_under_provider_overrides() {
    let runtime = runtime_map(json!({
        "provider": "custom",
        "request_overrides": {"extra_body": {"enable_thinking": true}},
    }));
    let route = resolve_turn_agent_config("main", &runtime, Some("priority"), |_, _, _, tier| {
        assert_eq!(tier, Some("priority"));
        Some(runtime_map(json!({"service_tier": "priority"})))
    });
    assert_eq!(
        route["request_overrides"]["extra_body"]["enable_thinking"],
        json!(true)
    );
    assert_eq!(
        route["request_overrides"]["service_tier"],
        json!("priority")
    );
    assert_eq!(route["service_tier"], json!("priority"));
}

#[test]
fn a_non_static_tier_skips_fast_mode_and_resolver_failure_falls_back() {
    let runtime = runtime_map(json!({"request_overrides": {"a": 1}}));
    let route = resolve_turn_agent_config("main", &runtime, Some("auto"), |_, _, _, _| {
        panic!("auto is not a static tier")
    });
    assert_eq!(route["request_overrides"], json!({"a": 1}));

    let route = resolve_turn_agent_config("main", &runtime, Some("ultrafast"), |_, _, _, _| None);
    assert_eq!(route["request_overrides"], json!({"a": 1}));
}

#[test]
fn deep_merge_keeps_base_values_override_wins_and_nested_dicts_merge() {
    let base = runtime_map(json!({"extra_body": {"a": 1, "b": 2}, "keep": true}));
    let over = runtime_map(json!({"extra_body": {"b": 3, "c": 4}, "keep": false}));
    assert_eq!(
        deep_merge_request_overrides(Some(&base), Some(&over)),
        runtime_map(json!({"extra_body": {"a": 1, "b": 3, "c": 4}, "keep": false}))
    );
}

#[test]
fn model_recovery_reuses_last_known_good_or_remembers_a_new_one() {
    let state = RecoveryState {
        session_last: Some("session-model".to_owned()),
        star_last: Some("global-model".to_owned()),
    };
    let result = recover_model(None, &state, true);
    assert_eq!(result.model.as_deref(), Some("session-model"));
    assert!(!result.remember_session && !result.remember_star);

    let star_only = RecoveryState {
        session_last: None,
        star_last: Some("global-model".to_owned()),
    };
    assert_eq!(
        recover_model(None, &star_only, true).model.as_deref(),
        Some("global-model")
    );
    // Python truthiness: a non-empty (even whitespace) model is remembered,
    // not replaced by the last-known-good value.
    let whitespace = recover_model(Some("  ".to_owned()), &star_only, true);
    assert_eq!(whitespace.model.as_deref(), Some("  "));
    assert!(whitespace.remember_session && whitespace.remember_star);

    let good = recover_model(Some("fresh".to_owned()), &state, true);
    assert_eq!(good.model.as_deref(), Some("fresh"));
    assert!(good.remember_session && good.remember_star);
    let keyless = recover_model(Some("fresh".to_owned()), &state, false);
    assert!(!keyless.remember_session && keyless.remember_star);
}

#[test]
fn session_open_flags_consume_both_reset_markers() {
    let flags = session_open_flags(false, false, "2026-01-01T00:00:00Z", "2026-01-02T00:00:00Z");
    assert!(!flags.is_new_session);
    let fresh = session_open_flags(false, true, "2026-01-01T00:00:00Z", "2026-01-02T00:00:00Z");
    assert!(fresh.is_new_session && fresh.is_fresh_reset);
    let auto = session_open_flags(true, false, "2026-01-01T00:00:00Z", "2026-01-02T00:00:00Z");
    assert!(auto.is_new_session && auto.was_auto_reset);
    let same_timestamp =
        session_open_flags(false, false, "2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z");
    assert!(same_timestamp.is_new_session);
}

#[test]
fn turn_owner_is_a_stable_uuid5_of_the_transport_namespace() {
    let owner = turn_owner(
        "telegram",
        Some("default"),
        None,
        "-100",
        Some("42"),
        Some("msg-1"),
    );
    assert_eq!(owner.len(), 36);
    assert!(owner.chars().all(|c| c.is_ascii_hexdigit() || c == '-'));
    assert_eq!(&owner[14..15], "5");
    assert_eq!(
        owner,
        turn_owner(
            "telegram",
            Some("default"),
            None,
            "-100",
            Some("42"),
            Some("msg-1"),
        )
    );
    assert_ne!(
        owner,
        turn_owner(
            "telegram",
            Some("default"),
            None,
            "-100",
            Some("42"),
            Some("msg-2"),
        )
    );
    let keyless = turn_owner("telegram", Some("default"), None, "-100", None, None);
    assert_eq!(&keyless[14..15], "4");
    assert_ne!(
        keyless,
        turn_owner("telegram", Some("default"), None, "-100", None, None)
    );
}
