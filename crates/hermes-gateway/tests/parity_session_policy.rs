//! Parity tests for `gateway/session_policy.py` @ a6d60ed.
//!
//! Upstream-derived cases from `tests/gateway/test_restore_policy_field_diagnostics.py`,
//! `test_session_policy_receipt_schema.py`, `test_session_policy_restore_roundtrip.py`,
//! `test_session_policy_foreign_cwd.py`, `test_session_bypass_policy.py`, and
//! `test_session_policy_refusal_fields.py`. Checks deferred to CI (RULES §0.1).

use hermes_gateway::session_policy::{
    active_policy, build_policy, created_surface, pin_reasoning_effort, present_sections,
    profile_target, restore_policy, session_pinned, stored_cwd_is_absolute, terminal_uses_host_cwd,
    unpin_reasoning, validate_rebind_key, with_policy_scope, workspace_ready, AuthorityRefusal,
};
use serde_json::{json, Map, Value};
use tempfile::tempdir;

const CWD: &str = "/srv/restore-policy-field-diagnostics";

fn stored_policy() -> Value {
    json!({
        "source": "cli",
        "platform": "cli",
        "cwd": CWD,
        "model": "gemma-4",
        "toolsets": ["terminal"],
        "config_json": json!({"model": {"default": "gemma-4"}}).to_string(),
        "request_json": "{}",
        "terminal_json": json!({"TERMINAL_CWD": CWD}).to_string(),
    })
}

fn field_of(error: &AuthorityRefusal) -> &str {
    error.field.as_deref().unwrap_or("<none>")
}

#[test]
fn refused_receipt_names_the_failing_field() {
    let cases: Vec<(Value, &str)> = vec![
        (json!({"model": "   "}), "model"),
        (json!({"model": 42}), "model"),
        (json!({"cwd": "relative/path"}), "cwd"),
        (json!({"cwd": null}), "cwd"),
        (json!({"platform": "tui"}), "source"),
        (
            json!({"source": "nowhere", "platform": "nowhere"}),
            "source",
        ),
        (json!({"source": []}), "source"),
        (json!({"source": {}}), "source"),
        (json!({"source": "local", "platform": []}), "source"),
        (
            json!({"edit_approval_policy": ["ask"]}),
            "edit_approval_policy",
        ),
        (json!({"toolsets": [1, 2]}), "toolsets"),
        (json!({"safe_mode": "yes"}), "safe_mode"),
        (json!({"ignore_user_config": "yes"}), "ignore_user_config"),
        (json!({"safe_mode": true}), "safe_mode"),
        (json!({"skills_prompt": 5}), "skills_prompt"),
        (json!({"coding_posture": "yes"}), "coding_posture"),
        (json!({"client_env_json": "{"}), "client_env_json"),
        (json!({"client_env_remote": "yes"}), "client_env_remote"),
        (
            json!({"client_env_rules_json": "[]"}),
            "client_env_rules_json",
        ),
        (
            json!({"edit_approval_policy": "session"}),
            "edit_approval_policy",
        ),
        (json!({"config_json": "{"}), "config_json"),
        (json!({"request_json": "[]"}), "request_json"),
        (
            json!({"terminal_json": json!({"TERMINAL_CWD": "/somewhere/else"}).to_string()}),
            "terminal_json",
        ),
    ];
    for (overrides, expected) in cases {
        let mut receipt = stored_policy();
        if let (Value::Object(base), Value::Object(extra)) = (&mut receipt, &overrides) {
            for (key, value) in extra {
                base.insert(key.clone(), value.clone());
            }
        }
        let error = restore_policy(&receipt).expect_err("a corrupted receipt must refuse");
        assert_eq!(error.reason, "storage_unavailable", "receipt: {receipt}");
        assert_eq!(field_of(&error), expected, "receipt: {receipt}");
        assert!(error.detail.is_some(), "a named field needs a detail");
    }
}

#[test]
fn receipt_shape_and_missing_required_fields_are_refused_by_name() {
    for bad in [Value::Null, json!([]), json!("policy")] {
        let error = restore_policy(&bad).unwrap_err();
        assert_eq!(
            (error.reason, field_of(&error)),
            ("storage_unavailable", "policy")
        );
    }
    for missing in ["model", "cwd", "toolsets"] {
        let mut receipt = stored_policy();
        receipt.as_object_mut().unwrap().remove(missing);
        let error = restore_policy(&receipt).unwrap_err();
        assert_eq!(
            (error.reason, field_of(&error)),
            ("storage_unavailable", missing)
        );
    }
}

#[test]
fn dropped_receipt_keys_are_adopted_without_echoing_values() {
    let mut receipt = stored_policy();
    receipt["fallback_providers"] =
        json!([{"base_url": "https://secret-route.invalid", "api_key": "sk-x"}]);
    receipt["some_future_field"] = json!(1);
    let policy = restore_policy(&receipt).unwrap();
    assert_eq!(
        (
            policy.source.as_str(),
            policy.cwd.as_str(),
            policy.model.as_deref()
        ),
        ("cli", CWD, Some("gemma-4"))
    );
    let restored = policy.to_receipt();
    assert!(restored.get("fallback_providers").is_none());
    assert!(restored.get("some_future_field").is_none());
    let text = restored.to_string();
    assert!(!text.contains("secret-route") && !text.contains("sk-x"));
}

#[test]
fn writer_shaped_receipts_restore() {
    let dir = tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    for (source, platform, model) in [
        ("cli", "cli", None),
        ("cli", "cli", Some("")),
        ("tui", "tui", None),
        ("gui", "desktop", Some("")),
        ("acp", "acp", Some("fixture-model")),
    ] {
        let mut params = Map::new();
        params.insert("source".into(), json!(source));
        params.insert("cwd".into(), json!(cwd));
        params.insert("model".into(), json!("fixture-model"));
        let built = build_policy(&Value::Object(params), &json!({})).unwrap();
        assert_eq!(built.platform, platform);
        let mut receipt = built.to_receipt();
        receipt["model"] = match model {
            Some(value) => json!(value),
            None => Value::Null,
        };
        for label in [source, "local"] {
            let mut relabelled = receipt.clone();
            relabelled["source"] = json!(label);
            if source == "acp" {
                relabelled["edit_approval_policy"] = json!("workspace_session");
            }
            let restored = restore_policy(&relabelled).unwrap();
            assert_eq!(
                (restored.source.as_str(), restored.platform.as_str()),
                (source, platform)
            );
            assert_eq!(restored.model.as_deref(), model);
        }
    }
}

#[test]
fn foreign_cwd_receipt_restores_but_only_its_turn_refuses() {
    let windows = r"C:\Users\markl\AppData\Local\hermes";
    assert!(stored_cwd_is_absolute(windows));
    let mut receipt = stored_policy();
    receipt["source"] = json!("gui");
    receipt["platform"] = json!("desktop");
    receipt["cwd"] = json!(windows);
    receipt["terminal_json"] = Value::String(json!({"TERMINAL_CWD": windows}).to_string());
    let policy = restore_policy(&receipt).unwrap();
    assert_eq!(
        (policy.cwd.as_str(), policy.model.as_deref()),
        (windows, Some("gemma-4"))
    );
    assert!(!workspace_ready(&policy));
    let error = with_policy_scope(&policy, || 1).unwrap_err();
    assert_eq!(
        (error.reason, field_of(&error)),
        ("workspace_unavailable", "cwd")
    );

    for cwd in ["relative/path", "C:hermes", r"\Users\markl"] {
        assert!(!stored_cwd_is_absolute(cwd), "cwd: {cwd}");
        let mut receipt = stored_policy();
        receipt["cwd"] = json!(cwd);
        receipt["terminal_json"] = Value::String(json!({"TERMINAL_CWD": cwd}).to_string());
        let error = restore_policy(&receipt).unwrap_err();
        assert_eq!(field_of(&error), "cwd", "cwd: {cwd}");
    }
}

#[test]
fn create_refusals_name_the_field_they_read() {
    let dir = tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let cfg = json!({"platform_toolsets": {"cli": ["terminal"]}});
    let cases: Vec<(Value, &str)> = vec![
        (json!({"bogus": 1}), "params.bogus"),
        (json!({"source": "nope"}), "source"),
        (json!({"safe_mode": "yes"}), "safe_mode"),
        (json!({"ignore_user_config": 1}), "ignore_user_config"),
        (json!({"api_key": "   "}), "api_key"),
        (json!({"model": "  "}), "model"),
        (json!({"cwd": "relative/place"}), "cwd"),
        (json!({"row_cwd": "relative/place"}), "row_cwd"),
        (json!({"provider": ""}), "provider"),
        (json!({"base_url": "ftp://example.invalid"}), "base_url"),
        (json!({"yolo": "yes"}), "yolo"),
        (json!({"verbose": "yes"}), "verbose"),
        (json!({"service_tier": "instant"}), "service_tier"),
        (json!({"run_budget": -1}), "run_budget"),
        (json!({"max_turns": "soon"}), "max_turns"),
        (json!({"reasoning": "galaxy"}), "reasoning"),
        (json!({"toolsets": "terminal"}), "toolsets"),
        (json!({"toolsets": ["terminal", "gone_plugin"]}), "toolsets"),
        (json!({"toolsets": ["desktop_ui"]}), "toolsets"),
        (json!({"skills": []}), "skills"),
        (json!({"skills": ["porting"], "safe_mode": true}), "skills"),
        (json!({"editor": {}}), "editor"),
        (
            json!({"source": "acp", "editor": {"bogus": 1}}),
            "editor.bogus",
        ),
        (
            json!({"source": "acp", "editor": {"edit_approval_policy": "always"}}),
            "editor.edit_approval_policy",
        ),
        (
            json!({"source": "acp", "editor": {"mcp_servers": "terminal"}}),
            "editor.mcp_servers",
        ),
        (json!({"toolsets": [null]}), "toolsets"),
    ];
    for (extra, expected) in cases {
        let mut params = Map::new();
        params.insert("cwd".into(), json!(cwd));
        if let Value::Object(entries) = &extra {
            for (key, value) in entries {
                params.insert(key.clone(), value.clone());
            }
        }
        let error = build_policy(&Value::Object(params), &cfg).unwrap_err();
        assert_eq!(error.reason, "invalid_params", "params: {extra}");
        assert_eq!(field_of(&error), expected, "params: {extra}");
        assert!(error.detail.is_some());
    }
}

#[test]
fn bypass_launch_freezes_flags_and_request() {
    let dir = tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let cfg = json!({});
    let build = |extra: Value| {
        let mut params = Map::new();
        params.insert("cwd".into(), json!(cwd));
        params.insert("model".into(), json!("m"));
        if let Value::Object(entries) = extra {
            for (key, value) in entries {
                params.insert(key.clone(), value.clone());
            }
        }
        build_policy(&Value::Object(params), &cfg)
    };
    let safe = build(json!({"safe_mode": true})).unwrap();
    assert!(safe.safe_mode && safe.ignore_user_config && safe.ignore_rules());
    assert_eq!(
        safe.request(),
        json!({"cwd": cwd, "model": "m", "safe_mode": true, "source": "cli"})
    );
    assert_eq!(restore_policy(&safe.to_receipt()).unwrap(), safe);
    let config_only = build(json!({"ignore_user_config": true})).unwrap();
    assert!(!config_only.safe_mode && config_only.ignore_user_config);
    for bad in [
        json!({"safe_mode": 1}),
        json!({"safe_mode": "true"}),
        json!({"ignore_user_config": null}),
    ] {
        assert_eq!(build(bad).unwrap_err().reason, "invalid_params");
    }
}

#[test]
fn launch_overrides_are_frozen_into_config() {
    let dir = tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let base = json!({"agent": {"service_tier": "fast"}, "model": {"default": "m"}});
    let build = |extra: Value| {
        let mut params = Map::new();
        params.insert("cwd".into(), json!(cwd));
        if let Value::Object(entries) = extra {
            for (key, value) in entries {
                params.insert(key.clone(), value.clone());
            }
        }
        build_policy(&Value::Object(params), &base).unwrap()
    };
    assert_eq!(
        build(json!({"service_tier": "fast"})).config()["agent"]["service_tier"],
        json!("priority")
    );
    assert_eq!(
        build(json!({"service_tier": "normal"})).config()["agent"]["service_tier"],
        json!("")
    );
    assert_eq!(
        build(json!({"service_tier": "ultrafast"})).config()["agent"]["service_tier"],
        json!("ultrafast")
    );
    assert_eq!(
        build(json!({"run_budget": 120})).config()["agent"]["run_budget_seconds"],
        json!(120.0)
    );
    assert_eq!(
        build(json!({"max_turns": 5})).config()["agent"]["max_turns"],
        json!(5)
    );
    let reasoning = build(json!({"reasoning": "low"}));
    assert_eq!(
        reasoning.config()["agent"]["reasoning_effort"],
        json!("low")
    );
    assert!(reasoning.config()["agent"]
        .get("reasoning_overrides")
        .is_none());
    let routed = build(json!({"provider": "custom", "base_url": "http://127.0.0.1:9/v1"}));
    assert_eq!(routed.provider().as_deref(), Some("custom"));
    assert_eq!(routed.base_url().as_deref(), Some("http://127.0.0.1:9/v1"));
}

#[test]
fn pure_helpers_match_the_upstream_rules() {
    assert_eq!(created_surface(None), None);
    assert_eq!(created_surface(Some("local")), None);
    assert_eq!(created_surface(Some("unknown")), None);
    assert_eq!(created_surface(Some("gui")).as_deref(), Some("desktop"));
    assert_eq!(created_surface(Some("tool")).as_deref(), Some("tool"));
    assert_eq!(created_surface(Some("oneshot")).as_deref(), Some("oneshot"));

    let mut config = json!({});
    assert!(!session_pinned(&config, "reasoning", false));
    pin_reasoning_effort(&mut config, "high", true);
    assert!(session_pinned(&config, "reasoning", false));
    assert_eq!(config["agent"]["reasoning_effort"], json!("high"));
    unpin_reasoning(
        &mut config,
        &json!({"agent": {"reasoning_effort": "low"}}),
        "reasoning_effort",
    );
    assert!(!session_pinned(&config, "reasoning", true));
    assert_eq!(config["agent"]["reasoning_effort"], json!("low"));

    let sections = present_sections(&json!({"gateway": null, "model": "scalar-model"}));
    assert_eq!(sections, json!({"model": {"default": "scalar-model"}}));
    assert_eq!(
        profile_target(&sections),
        ("scalar-model".into(), String::new())
    );
    assert_eq!(
        profile_target(&json!({"model": {"default": "m", "provider": "auto"}})),
        ("m".into(), String::new())
    );
    assert!(terminal_uses_host_cwd(&json!({"TERMINAL_ENV": "local"})));
    assert!(!terminal_uses_host_cwd(&json!({"TERMINAL_ENV": "docker"})));
    assert!(terminal_uses_host_cwd(&json!({
        "TERMINAL_ENV": "docker",
        "TERMINAL_DOCKER_MOUNT_CWD_TO_WORKSPACE": "true"
    })));
    assert!(validate_rebind_key(Some("key")).is_ok());
    let error = validate_rebind_key(Some("  ")).unwrap_err();
    assert_eq!(
        (error.reason, field_of(&error)),
        ("invalid_params", "api_key")
    );
}

#[test]
fn policy_scope_binds_active_policy_only_inside() {
    let dir = tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let policy = build_policy(
        &json!({"cwd": cwd, "model": "m", "toolsets": []}),
        &json!({}),
    )
    .unwrap();
    assert!(active_policy().is_none());
    let seen = with_policy_scope(&policy, || active_policy().map(|p| p.cwd)).unwrap();
    assert_eq!(seen.as_deref(), Some(cwd));
    assert!(active_policy().is_none());
}
