//! Parity tests for `gateway/slash_commands_model.py` @ a6d60ed.
//!
//! Assertions are taken from the pinned upstream tests that exercise this
//! module: `tests/gateway/{test_reasoning_command,test_fast_command,
//! test_model_listing_current_provider,test_usage_limit_offer,
//! test_model_command_reasoning_flag,test_model_reset_command}.py`,
//! `tests/hermes_cli/test_code_skew.py` and `test_model_persist_one_shape.py`.
//! The model resolver test double lives here, never in production code.

use std::path::PathBuf;

use hermes_gateway::slash_commands_model::*;
use serde_json::json;
use tempfile::TempDir;

fn home() -> (TempDir, PathBuf) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("config.yaml");
    (dir, path)
}

fn write_config(path: &PathBuf, text: &str) {
    std::fs::write(path, text).unwrap();
}

// ---------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------

#[test]
fn reasoning_args_accept_ascii_and_smart_global_flags() {
    // tests/gateway/test_reasoning_command.py::test_parse_reasoning_command_args...
    assert_eq!(
        parse_reasoning_command_args("high --global"),
        ("high".to_string(), true)
    );
    assert_eq!(
        parse_reasoning_command_args("—global xhigh"),
        ("xhigh".to_string(), true)
    );
    assert_eq!(parse_reasoning_command_args(""), (String::new(), false));
}

#[test]
fn fast_selection_maps_every_argument() {
    let fast = fast_selection("fast").unwrap();
    assert_eq!(fast.service_tier, Some("priority"));
    assert_eq!(fast.saved_value, "fast");
    assert_eq!(fast.label_key, Some("gateway.fast.label_fast"));
    let normal = fast_selection("off").unwrap();
    assert_eq!(normal.service_tier, None);
    assert_eq!(normal.saved_value, "normal");
    assert_eq!(auto_or_cold(fast_selection("auto")), ("auto", "auto"));
    assert_eq!(auto_or_cold(fast_selection("cold")), ("cold", "cold"));
    assert_eq!(
        fast_selection("ultra").unwrap().service_tier,
        Some("ultrafast")
    );
    assert!(fast_selection("bogus").is_none());
}

fn auto_or_cold(selection: Option<FastSelection>) -> (&'static str, &'static str) {
    let s = selection.unwrap();
    (s.service_tier.unwrap(), s.saved_value)
}

#[test]
fn reasoning_display_toggles_are_case_exact() {
    assert_eq!(reasoning_display_toggle("show"), Some(true));
    assert_eq!(reasoning_display_toggle("on"), Some(true));
    assert_eq!(reasoning_display_toggle("hide"), Some(false));
    assert_eq!(reasoning_display_toggle("off"), Some(false));
    assert_eq!(reasoning_display_toggle("high"), None);
}

#[test]
fn fast_gate_follows_the_session_route() {
    // tests/gateway/test_fast_command.py::test_fast_gate_follows_the_session_route
    let openai = RouteRuntime {
        provider: Some("openai".to_string()),
        base_url: "https://api.openai.com/v1".to_string(),
    };
    assert!(fast_route_supports("gpt-5.4", &openai, None));
    // Proxies never receive the param (#118761 converse case).
    let proxy = RouteRuntime {
        provider: Some("openrouter".to_string()),
        base_url: "https://openrouter.ai/api/v1".to_string(),
    };
    assert!(!fast_route_supports("openai/gpt-5.4", &proxy, Some("fast")));
    // Astra on Codex is a first-party route and advertises ultrafast.
    let codex = RouteRuntime {
        provider: Some("openai-codex".to_string()),
        base_url: "https://chatgpt.com/backend-api/codex".to_string(),
    };
    assert!(fast_route_supports(
        "gpt-6-astra",
        &codex,
        Some("ultrafast")
    ));
    assert!(!fast_route_supports("gpt-5.4", &codex, Some("ultrafast")));
    // Anthropic fast models only on api.anthropic.com.
    let anthropic = RouteRuntime {
        provider: Some("anthropic".to_string()),
        base_url: "https://api.anthropic.com".to_string(),
    };
    assert!(fast_route_supports("claude-opus-5-5", &anthropic, None));
    let anthropic_proxy = RouteRuntime {
        provider: Some("openrouter".to_string()),
        base_url: String::new(),
    };
    assert!(!fast_route_supports(
        "claude-opus-5-5",
        &anthropic_proxy,
        None
    ));
}

#[test]
fn effort_display_label_reports_the_wire_clamp() {
    // #61634: `ultra` on a route without max must not be presented as distinct.
    let supported = ["none", "low", "medium", "high", "xhigh"];
    assert_eq!(
        effort_display_label("ultra", &supported),
        "ultra (sends xhigh on this route)"
    );
    assert_eq!(effort_display_label("high", &supported), "high");
    assert_eq!(effort_display_label("", &supported), "");
}

#[test]
fn model_provider_listing_caps_preview_and_marks_current() {
    let providers = vec![
        ProviderListing {
            name: "Nous".to_string(),
            slug: "nous".to_string(),
            is_current: true,
            models: (1..=7).map(|i| format!("m{i}")).collect(),
            total_models: 7,
            api_url: String::new(),
        },
        ProviderListing {
            name: "Custom".to_string(),
            slug: "custom".to_string(),
            is_current: false,
            models: Vec::new(),
            total_models: 0,
            api_url: "https://example.invalid/v1".to_string(),
        },
    ];
    let lines = model_provider_listing_lines(&providers);
    assert_eq!(lines[0], "**Nous** `--provider nous` (current):");
    assert_eq!(lines[1], "  `m1`, `m2`, `m3`, `m4`, `m5` (+2 more)");
    assert_eq!(lines[2], "");
    assert_eq!(lines[3], "**Custom** `--provider custom`:");
    assert_eq!(lines[4], "  `https://example.invalid/v1`");
    assert!(model_listing_header("rid:secret-model", "anthropic").contains("`secret-model`"));
    assert_eq!(model_listing_usage().len(), 4);
}

#[test]
fn model_args_flags_and_errors_match_canonical_copy() {
    let once_global = parse_model_switch_args("gpt-5 --once --global");
    assert_eq!(once_global.errors, vec!["once_with_global"]);
    assert_eq!(
        once_global.error_messages()[0],
        "/model --once cannot be combined with --global"
    );
    let once_empty = parse_model_switch_args("--once");
    assert_eq!(once_empty.errors, vec!["once_requires_target"]);
    let bad_reasoning = parse_model_switch_args("m1 --reasoning banana");
    assert_eq!(bad_reasoning.errors, vec!["bad_reasoning"]);
    let reset_flags = parse_model_switch_args("reset --global");
    assert_eq!(reset_flags.errors, vec!["reset_with_flags"]);
    assert!(parse_model_switch_args("reset").is_reset());
    let parsed = parse_model_switch_args("vendor/m1 —provider nous --session");
    assert_eq!(parsed.target, "vendor/m1");
    assert_eq!(parsed.explicit_provider, "nous");
    assert!(parsed.is_session);
    assert_eq!(parsed.scope, "session");
}

#[test]
fn persist_behavior_matches_resolve_persist_behavior() {
    let empty = serde_yaml::Value::Null;
    assert!(resolve_persist_behavior(&empty, false, false, false, ""));
    assert!(resolve_persist_behavior(&empty, true, false, false, ""));
    assert!(!resolve_persist_behavior(&empty, false, true, false, ""));
    let configured: serde_yaml::Value =
        serde_yaml::from_str("model:\n  default: m1\n  provider: openrouter\n").unwrap();
    assert!(!resolve_persist_behavior(
        &configured,
        false,
        false,
        false,
        ""
    ));
    let opted_in: serde_yaml::Value =
        serde_yaml::from_str("model:\n  default: m1\n  persist_switch_by_default: true\n").unwrap();
    assert!(resolve_persist_behavior(
        &opted_in, false, false, false, "nous"
    ));
}

#[test]
fn base_url_host_and_runtime_flag_helpers() {
    assert_eq!(
        base_url_hostname("https://user@api.openai.com:443/v1"),
        "api.openai.com"
    );
    assert!(base_url_host_matches(
        "https://openrouter.ai/api/v1",
        "openrouter.ai"
    ));
    assert_eq!(runtime_flag_args("--runtime"), Some(String::new()));
    assert_eq!(
        runtime_flag_args("--runtime codex_app_server"),
        Some("codex_app_server".to_string())
    );
    assert_eq!(runtime_flag_args("m1 --runtime"), None);
}

// ---------------------------------------------------------------------------
// Config and switch context
// ---------------------------------------------------------------------------

#[test]
fn config_key_write_is_atomic_and_preserves_unknown_keys() {
    let (_dir, path) = home();
    write_config(&path, "model:\n  default: old\ncustom:\n  keep: yes\n");
    assert!(write_config_key(
        &path,
        "model.default",
        serde_yaml::Value::String("new".to_string())
    ));
    assert!(write_config_key(
        &path,
        "agent.reasoning_effort",
        serde_yaml::Value::String("high".to_string())
    ));
    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(raw.contains("keep: yes"), "unknown keys survive: {raw}");
    let parsed: serde_yaml::Value = serde_yaml::from_str(&raw).unwrap();
    assert_eq!(scalar_value(&parsed, &["model", "default"]), "new");
    assert_eq!(
        scalar_value(&parsed, &["agent", "reasoning_effort"]),
        "high"
    );
    assert!(!path.with_file_name(".config.yaml.hbb-tmp-0").exists());
}

fn scalar_value(root: &serde_yaml::Value, path: &[&str]) -> String {
    let mut node = root;
    for key in path {
        node = node
            .as_mapping()
            .and_then(|m| m.get(serde_yaml::Value::String((*key).to_string())))
            .unwrap();
    }
    match node {
        serde_yaml::Value::String(s) => s.clone(),
        serde_yaml::Value::Bool(b) => b.to_string(),
        serde_yaml::Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

#[test]
fn switch_context_reads_config_then_session_override_wins() {
    let (_dir, path) = home();
    write_config(
        &path,
        "model:\n  provider: anthropic\n  default: claude-x\n  base_url: https://api.anthropic.com\nmodel_catalog:\n  excluded_providers: [bedrock, xai]\n",
    );
    let mut ctx = ModelSwitchContext::new("chat:1", path, false);
    ctx.read_config();
    assert_eq!(ctx.current_model, "claude-x");
    assert_eq!(ctx.current_provider, "anthropic");
    assert_eq!(ctx.route_provider.as_deref(), Some("anthropic"));
    assert_eq!(ctx.excluded_provs, vec!["bedrock", "xai"]);

    let mut session = SessionOverride::new("gpt-6-astra", "openai-codex");
    session.base_url = "https://chatgpt.com/backend-api/codex".to_string();
    session.api_key = "super-secret".to_string();
    ctx.apply_override(&session);
    assert_eq!(ctx.current_model, "gpt-6-astra");
    assert_eq!(ctx.current_provider, "openai-codex");
    assert_eq!(ctx.route_provider.as_deref(), Some("openai-codex"));
    assert!(!format!("{ctx:?}").contains("super-secret"));
    assert!(!format!("{session:?}").contains("super-secret"));
}

#[test]
fn codex_runtime_parsing_and_persistence() {
    assert_eq!(parse_codex_runtime_args("").unwrap(), None);
    assert_eq!(
        parse_codex_runtime_args("on").unwrap(),
        Some("codex_app_server".to_string())
    );
    assert_eq!(
        parse_codex_runtime_args("hermes").unwrap(),
        Some("auto".to_string())
    );
    assert!(parse_codex_runtime_args("banana").is_err());
    let mut config: serde_yaml::Value =
        serde_yaml::from_str("model:\n  openai_runtime: auto\n").unwrap();
    assert_eq!(get_current_runtime(&config), "auto");
    assert_eq!(
        set_runtime(&mut config, "codex_app_server").unwrap(),
        "auto"
    );
    assert_eq!(get_current_runtime(&config), "codex_app_server");
    assert_eq!(
        get_configured_codex_binary(
            &serde_yaml::from_str("model:\n  codex_bin: /opt/codex\n").unwrap()
        ),
        "/opt/codex"
    );
}

// ---------------------------------------------------------------------------
// Command handlers
// ---------------------------------------------------------------------------

#[test]
fn reasoning_status_scope_follows_this_sessions_override() {
    // tests/gateway/test_reasoning_command.py::test_reasoning_status_scope...
    let (_dir, path) = home();
    write_config(&path, "agent:\n  reasoning_effort: low\n");
    let mut commands = ModelCommands::new(&path);
    let route = ReasoningRoute::default();
    let status = commands.handle_reasoning("", "chat:1", "telegram", &route);
    assert!(status.contains(REASONING_SCOPE_GLOBAL_TEST));
    assert!(commands.model_override("chat:1").is_none());
    let session = SessionOverride::new("m", "nous");
    commands.set_session_override("chat:1", Some(session));
    commands.handle_reasoning("high", "chat:1", "telegram", &route);
    assert!(commands
        .handle_reasoning("", "chat:1", "telegram", &route)
        .contains(REASONING_SCOPE_SESSION_TEST));
    commands.handle_reasoning("reset", "chat:1", "telegram", &route);
    assert!(commands
        .handle_reasoning("", "chat:1", "telegram", &route)
        .contains(REASONING_SCOPE_GLOBAL_TEST));
}

const REASONING_SCOPE_GLOBAL_TEST: &str = "global config";
const REASONING_SCOPE_SESSION_TEST: &str = "session override";

#[test]
fn reasoning_accepts_extended_efforts_and_display_toggles() {
    let (_dir, path) = home();
    write_config(&path, "agent:\n  reasoning_effort: medium\n");
    let mut commands = ModelCommands::new(&path);
    let route = ReasoningRoute::default();
    assert!(commands
        .handle_reasoning("max", "chat:1", "telegram", &route)
        .contains("max"));
    assert_eq!(
        commands
            .reasoning_config()
            .and_then(|c| c.effort.as_deref()),
        Some("max")
    );
    assert!(commands
        .handle_reasoning("ultra", "chat:1", "telegram", &route)
        .contains("ultra"));
    assert!(commands
        .handle_reasoning("show", "chat:1", "telegram", &route)
        .contains("ON"));
    assert!(commands.show_reasoning());
    let parsed: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        scalar_value(
            &parsed,
            &["display", "platforms", "telegram", "show_reasoning"]
        ),
        "true"
    );
    assert!(commands
        .handle_reasoning("reset --global", "chat:1", "telegram", &route)
        .contains("not supported"));
    assert!(commands
        .handle_reasoning("banana", "chat:1", "telegram", &route)
        .contains("Unknown argument"));
}

#[test]
fn fast_global_flag_persists_and_session_override_beats_config() {
    // tests/gateway/test_fast_command.py (both persistence tests).
    let (_dir, path) = home();
    write_config(&path, "agent:\n  service_tier: fast\n");
    let mut commands = ModelCommands::new(&path);
    let runtime = RouteRuntime {
        provider: Some("openai".to_string()),
        base_url: "https://api.openai.com/v1".to_string(),
    };
    let reply = commands.handle_fast("fast --global", "chat:1", &runtime, "gpt-5.4");
    assert!(reply.contains("FAST"));
    assert_eq!(commands.service_tier(), Some("priority"));
    let parsed: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(scalar_value(&parsed, &["agent", "service_tier"]), "fast");
    assert_eq!(commands.session_service_tier("chat:1"), None); // global write clears it

    let mut commands = ModelCommands::new(&path);
    let reply = commands.handle_fast("normal", "chat:1", &runtime, "gpt-5.4");
    assert!(reply.contains("NORMAL"));
    assert_eq!(commands.session_service_tier("chat:1"), Some(None));
    assert_eq!(commands.service_tier(), None);
}

#[test]
fn fast_ultrafast_gate_is_model_specific() {
    let (_dir, path) = home();
    let mut commands = ModelCommands::new(&path);
    let codex = RouteRuntime {
        provider: Some("openai-codex".to_string()),
        base_url: "https://chatgpt.com/backend-api/codex".to_string(),
    };
    assert!(commands
        .handle_fast("ultrafast", "chat:1", &codex, "gpt-6-astra")
        .contains("ULTRAFAST"));
    let reply = commands.handle_fast("ultrafast", "chat:1", &codex, "gpt-5.4");
    assert!(reply.contains("Ultrafast isn't available"));
    let proxy = RouteRuntime {
        provider: Some("openrouter".to_string()),
        base_url: "https://openrouter.ai/api/v1".to_string(),
    };
    assert_eq!(
        commands.handle_fast("fast", "chat:1", &proxy, "gpt-5.4"),
        "⚡ /fast is only available for OpenAI models that support Priority Processing."
    );
}

#[test]
fn codex_runtime_command_reports_state_and_errors() {
    let (_dir, path) = home();
    write_config(&path, "model:\n  openai_runtime: auto\n");
    let mut commands = ModelCommands::new(&path);
    let status = commands.handle_codex_runtime("", Some("codex version 1.2"));
    assert!(status.contains("openai_runtime: auto"));
    assert!(status.contains("OK codex version 1.2"));
    assert!(commands
        .handle_codex_runtime("banana", None)
        .starts_with("❌ Unknown runtime"));
    assert!(commands
        .handle_codex_runtime("codex", None)
        .contains("Cannot enable codex_app_server runtime"));
    let changed = commands.handle_codex_runtime("codex", Some("codex version 1.2"));
    assert!(changed.starts_with("✓"));
    assert!(changed.contains("Effective on next session"));
    let parsed: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        scalar_value(&parsed, &["model", "openai_runtime"]),
        "codex_app_server"
    );
}

#[test]
fn personality_lists_sets_and_clears() {
    let (_dir, path) = home();
    let mut commands = ModelCommands::new(&path);
    let listing = commands.handle_personality("");
    assert!(listing.contains("Available Personalities"));
    assert!(listing.contains("`helpful`"));
    assert!(listing.contains("(no personality overlay)"));
    assert_eq!(
        commands.handle_personality("technical"),
        "🎭 Personality set to **technical**\n_(takes effect on next message)_"
    );
    let parsed: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        scalar_value(&parsed, &["display", "personality"]),
        "technical"
    );
    assert!(commands
        .handle_personality("bogus")
        .starts_with("Unknown personality: `bogus`"));
    assert!(commands
        .handle_personality("none")
        .contains("Personality cleared"));
}

#[test]
fn model_switch_commit_records_notes_and_globals() {
    let (_dir, path) = home();
    write_config(
        &path,
        "model:\n  default: old-model\n  provider: openrouter\n",
    );
    let mut commands = ModelCommands::new(&path);
    let mut ctx = ModelSwitchContext::new("chat:1", path.clone(), false);
    ctx.read_config();
    let result = ResolvedModel {
        new_model: "new-model".to_string(),
        target_provider: "nous".to_string(),
        provider_label: "Nous".to_string(),
        api_key: "secret".to_string(),
        model_info: Some(ModelInfo {
            context_length: Some(200_000),
            max_output: Some(32_000),
            capabilities: vec!["tools".to_string()],
        }),
        ..ResolvedModel::default()
    };
    let reply = commands.commit_model_switch(&result, &ctx, false, false, false);
    assert!(reply.contains("Model switched to `new-model`"));
    assert!(reply.contains("Provider: Nous"));
    assert!(reply.contains("Context: 200,000 tokens"));
    assert!(reply.contains("Max output: 32,000 tokens"));
    assert!(reply.contains("session only"));
    assert!(!reply.contains("secret"));
    assert_eq!(
        commands.model_override("chat:1").unwrap().model,
        "new-model"
    );
    let note = commands.pending_note("chat:1").unwrap();
    assert!(note.contains("switched from old-model to new-model"));
    assert!(!note.contains("next turn only"));

    // A --global switch writes config.yaml and drops the session override.
    let mut global_ctx = ModelSwitchContext::new("chat:2", path.clone(), true);
    global_ctx.read_config();
    let reply = commands.commit_model_switch(&result, &global_ctx, false, false, false);
    assert!(reply.contains("Saved to config.yaml"));
    assert!(commands.model_override("chat:2").is_none());
    let parsed: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(scalar_value(&parsed, &["model", "default"]), "new-model");
    assert_eq!(scalar_value(&parsed, &["model", "provider"]), "nous");
}

#[test]
fn model_switch_one_turn_and_channel_override_precedence() {
    let (_dir, path) = home();
    let mut commands = ModelCommands::new(&path);
    let mut ctx = ModelSwitchContext::new("chat:1", path, false);
    ctx.one_turn = true;
    ctx.current_model = "standing".to_string();
    ctx.restore_snapshot = Some(SessionOverride::new("standing", "nous"));
    let result = ResolvedModel {
        new_model: "temp".to_string(),
        target_provider: "nous".to_string(),
        ..ResolvedModel::default()
    };
    // Local sessions refuse --once; this is the normal gateway path with a
    // channel override present.
    let reply = commands.commit_model_switch(&result, &ctx, true, false, false);
    assert!(reply.contains("next turn only"));
    assert!(commands
        .pending_note("chat:1")
        .unwrap()
        .contains("next turn only"));
    assert_eq!(commands.model_override("chat:1").unwrap().model, "temp");
}

#[test]
fn model_reset_clears_override_and_keeps_history() {
    let (_dir, path) = home();
    let mut commands = ModelCommands::new(&path);
    commands.set_session_override("chat:1", Some(SessionOverride::new("old", "nous")));
    let reply = commands.model_reset_reply("chat:1", "default-model", "openrouter");
    assert!(reply.contains("Session model override cleared"));
    assert!(reply.contains("default-model"));
    assert!(commands.model_override("chat:1").is_none());
    assert!(commands
        .pending_note("chat:1")
        .unwrap()
        .contains("override was cleared"));
    let none = commands.model_reset_reply("chat:1", "default-model", "openrouter");
    assert!(none.starts_with("No session model override is active"));
}

struct TestResolver;

impl ModelSwitchResolver for TestResolver {
    fn resolve(
        &self,
        _ctx: &ModelSwitchContext,
        raw_input: &str,
        explicit_provider: Option<&str>,
    ) -> Result<ResolvedModel, String> {
        if raw_input == "missing" {
            return Err("model not available".to_string());
        }
        Ok(ResolvedModel {
            new_model: raw_input.to_string(),
            target_provider: explicit_provider.unwrap_or("nous").to_string(),
            ..ResolvedModel::default()
        })
    }
}

#[test]
fn handle_model_lists_switches_and_reports_errors() {
    let (_dir, path) = home();
    write_config(
        &path,
        "model:\n  provider: anthropic\n  default: claude-x\n",
    );
    let mut commands = ModelCommands::new(&path);
    let providers = vec![ProviderListing {
        name: "Anthropic".to_string(),
        slug: "anthropic".to_string(),
        is_current: true,
        models: vec!["claude-x".to_string()],
        total_models: 1,
        api_url: String::new(),
    }];
    let listing = commands.handle_model("", "chat:1", None, &providers, "Anthropic", &TestResolver);
    assert!(listing.starts_with("Current: `claude-x` on Anthropic"));
    assert!(listing.contains("**Anthropic** `--provider anthropic` (current):"));
    assert!(listing.contains("`/model reset`"));

    let reply = commands.handle_model("m2", "chat:1", None, &providers, "Anthropic", &TestResolver);
    assert!(reply.contains("Model switched to `m2`"));
    let error = commands.handle_model(
        "missing",
        "chat:1",
        None,
        &providers,
        "Anthropic",
        &TestResolver,
    );
    assert_eq!(error, "Error: model not available");
}

// ---------------------------------------------------------------------------
// Usage-limit offer and skew guard
// ---------------------------------------------------------------------------

#[test]
fn usage_limit_offer_is_stale_fails_open() {
    // tests/gateway/test_usage_limit_offer.py::test_a_tap_after_a_newer_turn...
    assert!(usage_limit_offer_is_stale(Some(8), Some(7)));
    assert!(!usage_limit_offer_is_stale(Some(8), Some(8)));
    assert!(!usage_limit_offer_is_stale(None, Some(8)));
    assert_eq!(
        ModelCommands::usage_limit_expired_reply(),
        "⏱ Selection expired — no change made."
    );
}

#[test]
fn usage_limit_choices_and_next_steps() {
    let limit = json!({
        "suggestions": [
            {"model": "example/model-free:free", "label": "Model Free", "note": "included"}
        ],
        "credits": {"action": "use_credits"}
    });
    let choices = usage_limit_choices(limit["suggestions"].as_array().unwrap());
    assert_eq!(choices[0].value, "example/model-free:free");
    assert_eq!(choices[0].label, "Switch to Model Free (included)");
    assert_eq!(
        usage_limit_next_steps(&limit, "/model"),
        "Switch to Model Free (included) with /model, or turn on Keep going in the Portal to use credits."
    );
    let empty = json!({});
    assert_eq!(
        usage_limit_next_steps(&empty, "!model"),
        "Pick another model with !model."
    );
}

#[test]
fn usage_limit_switch_landed_requires_a_provider_change() {
    let before = SessionOverride::new("old", "nous");
    let after = SessionOverride::new("example/model-free:free", "nous");
    assert!(usage_limit_switch_landed(
        Some(&before),
        Some(&after),
        "nous"
    ));
    assert!(!usage_limit_switch_landed(
        Some(&after),
        Some(&after),
        "nous"
    ));
    assert!(!usage_limit_switch_landed(
        Some(&before),
        Some(&after),
        "openrouter"
    ));
    assert!(usage_limit_switch_landed(None, Some(&after), "nous"));
}

#[test]
fn skew_guard_and_cancel_copy_are_exact() {
    // tests/hermes_cli/test_code_skew.py::test_model_switch_skew_guard
    let reply =
        model_switch_skew_guard(|| Some(("abc1234567".to_string(), "def1234567".to_string())))
            .unwrap();
    assert!(reply.starts_with("Error: This gateway is running code from abc1234567"));
    assert!(reply.contains("hermes gateway restart"));
    assert!(model_switch_skew_guard(|| None).is_none());
    assert_eq!(
        ModelCommands::model_switch_cancelled("rid:old"),
        "🟡 Model switch cancelled. Current model unchanged (old)."
    );
    assert!(ModelCommands::model_guard_confirm("!", "cost", "warning").contains("`!approve`"));
    assert_eq!(
        codex_runtime_config_load_failed("boom"),
        "❌ Could not load config: boom"
    );
}

#[test]
fn override_wire_shape_has_no_credentials() {
    let mut value = SessionOverride::new("m", "nous");
    value.api_key = "do-not-export".to_string();
    let wire = override_to_wire(&value).to_string();
    assert!(wire.contains("\"model\":\"m\""));
    assert!(!wire.contains("do-not-export"));
}
