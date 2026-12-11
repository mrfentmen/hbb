//! Parity tests for `terminal_backends.local_env_policy` @ a6d60ed.
//!
//! Expectations are the independent declarations and literals in upstream
//! tests: `tests/tools/test_local_env_blocklist.py`,
//! `tests/tools/test_hermes_subprocess_env.py`,
//! `tests/terminal_backends/test_profile_gate_env_shape.py`,
//! `tests/terminal_backends/test_profile_key_env_scrub.py`,
//! `tests/hermes_cli/test_left_core_*.py`, and
//! `tests/gateway/test_platform_env_overrides.py`.
//! Tier: `unit`. Executable check deferred to CI (RULES §0.1).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Mutex;

use hermes_tools::terminal::local_env_policy as policy;
use serde_json::json;

/// HERMES env reads are process-global; one test owns the window.
static ENV_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn static_and_registry_blocklist_matches_independent_declarations() {
    // Upstream STATIC_BLOCKED, plus left-core/registry env it derives.
    const BLOCKED: &[&str] = &[
        "OPENAI_BASE_URL", "OPENAI_API_KEY", "OPENAI_API_BASE", "OPENAI_ORG_ID",
        "OPENAI_ORGANIZATION", "OPENROUTER_API_KEY", "ANTHROPIC_BASE_URL", "ANTHROPIC_API_KEY",
        "ANTHROPIC_TOKEN", "LLM_MODEL", "VERTEX_CREDENTIALS_PATH",
        "GOOGLE_APPLICATION_CREDENTIALS", "AWS_BEARER_TOKEN_BEDROCK", "GOOGLE_API_KEY",
        "DEEPSEEK_API_KEY", "MISTRAL_API_KEY", "GROQ_API_KEY", "TOGETHER_API_KEY",
        "PERPLEXITY_API_KEY", "COHERE_API_KEY", "FIREWORKS_API_KEY", "XAI_API_KEY",
        "HELICONE_API_KEY", "TELEGRAM_HOME_CHANNEL", "TELEGRAM_HOME_CHANNEL_NAME",
        "DISCORD_HOME_CHANNEL", "DISCORD_HOME_CHANNEL_NAME", "DISCORD_REQUIRE_MENTION",
        "DISCORD_FREE_RESPONSE_CHANNELS", "DISCORD_AUTO_THREAD", "SLACK_HOME_CHANNEL",
        "SLACK_HOME_CHANNEL_NAME", "SLACK_ALLOWED_USERS", "WHATSAPP_ENABLED", "WHATSAPP_MODE",
        "WHATSAPP_ALLOWED_USERS", "SIGNAL_HTTP_URL", "SIGNAL_ACCOUNT", "SIGNAL_ALLOWED_USERS",
        "SIGNAL_GROUP_ALLOWED_USERS", "SIGNAL_HOME_CHANNEL", "SIGNAL_HOME_CHANNEL_NAME",
        "SIGNAL_IGNORE_STORIES", "HASS_TOKEN", "HASS_URL", "EMAIL_ADDRESS", "EMAIL_PASSWORD",
        "EMAIL_IMAP_HOST", "EMAIL_SMTP_HOST", "EMAIL_HOME_ADDRESS", "EMAIL_HOME_ADDRESS_NAME",
        "HERMES_DASHBOARD_SESSION_TOKEN", "HERMES_DASHBOARD_BASIC_AUTH_PASSWORD",
        "HERMES_DASHBOARD_BASIC_AUTH_SECRET", "HERMES_DASHBOARD_DRAIN_SECRET",
        "HERMES_DASHBOARD_OIDC_CLIENT_SECRET", "HERMES_ANON_API_SECRET", "HERMES_MEET_REALTIME_KEY",
        "GATEWAY_ALLOWED_USERS", "GATEWAY_ALLOW_ALL_USERS", "GH_TOKEN", "GITHUB_APP_ID",
        "GITHUB_APP_PRIVATE_KEY_PATH", "GITHUB_APP_INSTALLATION_ID", "MODAL_TOKEN_ID",
        "MODAL_TOKEN_SECRET", "DAYTONA_API_KEY", "VERCEL_OIDC_TOKEN", "VERCEL_TOKEN",
        "VERCEL_PROJECT_ID", "VERCEL_TEAM_ID", "GATEWAY_RELAY_ID", "GATEWAY_RELAY_SECRET",
        "GATEWAY_RELAY_DELIVERY_KEY", "GATEWAY_RELAY_SLEEP_URL", "GATEWAY_STATUS_REPORT_URL",
        "HERMES_MODEL_API_KEY", "HERMES_DELEGATION_API_KEY", "CAMOFOX_URL", "CAMOFOX_API_KEY",
        "DINGTALK_CLIENT_SECRET", "DINGTALK_CLIENT_ID", "DINGTALK_ALLOWED_USERS",
        "QQ_CLIENT_SECRET", "QQ_APP_ID", "QQ_ALLOWED_USERS", "FEISHU_ENCRYPT_KEY",
        "FEISHU_VERIFICATION_TOKEN", "MATTERMOST_TOKEN", "API_SERVER_KEY", "WEBHOOK_SECRET",
    ];
    let empty = HashSet::new();
    for name in BLOCKED {
        assert!(
            policy::is_provider_env_blocklisted(name, &empty),
            "missing from policy: {name}"
        );
        assert!(
            policy::is_provider_env_blocklisted(name.to_ascii_lowercase().as_str(), &empty),
            "case fold failed: {name}"
        );
    }
    // Upstream OPERATOR_ALLOWED / OPERATOR_SECRETS / look-alikes.
    const ALLOWED: &[&str] = &[
        "AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY", "AWS_SESSION_TOKEN", "AWS_PROFILE",
        "AWS_DEFAULT_REGION", "AWS_REGION", "AWS_SHARED_CREDENTIALS_FILE", "AWS_CONFIG_FILE",
        "AWS_WEB_IDENTITY_TOKEN_FILE", "AWS_ROLE_ARN", "CLAUDE_CODE_OAUTH_TOKEN",
        "AUXILIARY_VISION_PROVIDER", "AUXILIARY_VISION_MODEL", "GATEWAY_RELAY_URL",
        "GATEWAY_RELAY_PLATFORMS", "MY_APP_KEY", "MY_CUSTOM_VAR", "DEPLOY_WEBHOOK_SECRET",
        "SLACK_USER_TOKEN", "LOCAL_LLM_API_KEY", "GATEWAY_API_KEY", "HERMES_CUSTOM_BANNER",
    ];
    for name in ALLOWED {
        assert!(
            !policy::is_provider_env_blocklisted(name, &empty),
            "operator var blocked: {name}"
        );
    }
}

#[test]
fn left_core_and_adapter_secrets_keep_their_upstream_membership() {
    assert!(policy::ADAPTER_SECRET_NAMES.contains("DINGTALK_CLIENT_SECRET"));
    assert!(policy::ADAPTER_SECRET_NAMES.contains("QQ_STT_API_KEY"));
    assert!(policy::ADAPTER_SECRET_NAMES.contains("FEISHU_ENCRYPT_KEY"));
    assert!(policy::ADAPTER_SECRET_NAMES.contains("MATTERMOST_TOKEN"));
    // Non-platform left-core secrets stay Tier 1 but are NOT adapter secrets.
    for name in ["CAMOFOX_API_KEY", "HERMES_LANGFUSE_SECRET_KEY"] {
        assert!(policy::ALWAYS_STRIP_FOLDED.contains(name));
        assert!(!policy::ADAPTER_SECRET_NAMES.contains(name));
    }
    let empty = HashSet::new();
    for name in ["QQ_STT_API_KEY", "QQ_CLIENT_SECRET"] {
        assert!(policy::ALWAYS_STRIP_FOLDED.contains(name));
        assert!(policy::is_provider_env_blocklisted(name, &empty));
    }
    for name in ["DINGTALK_ALLOWED_USERS", "DINGTALK_HOME_CHANNEL", "QQBOT_HOME_CHANNEL"] {
        assert!(policy::is_provider_env_blocklisted(name, &empty));
    }
}

#[test]
fn tier1_keys_are_stripped_on_both_paths() {
    // tests/tools/test_hermes_subprocess_env.py::TestTierInvariants.
    for name in [
        "GH_TOKEN", "GITHUB_TOKEN", "TELEGRAM_BOT_TOKEN", "MODAL_TOKEN_ID", "MODAL_TOKEN_SECRET",
        "DAYTONA_API_KEY", "HERMES_DASHBOARD_BASIC_AUTH_PASSWORD",
        "HERMES_DASHBOARD_BASIC_AUTH_SECRET", "HERMES_DASHBOARD_OIDC_CLIENT_SECRET",
        "HERMES_DASHBOARD_DRAIN_SECRET", "OSC7577_TOKEN", "GATEWAY_RELAY_ID",
        "GATEWAY_RELAY_SECRET", "GATEWAY_RELAY_DELIVERY_KEY", "GATEWAY_STATUS_REPORT_URL",
    ] {
        assert!(policy::ALWAYS_STRIP_FOLDED.contains(name), "Tier-1 missing: {name}");
    }
    // Provider keys are Tier 2: not in the always-strip set.
    assert!(!policy::ALWAYS_STRIP_FOLDED.contains("OPENAI_API_KEY"));
}

#[test]
fn registered_names_are_case_folded_and_reported() {
    let mut registered = HashSet::new();
    registered.insert("CHATX_SIGNING_SECRET".to_string());
    assert!(policy::is_provider_env_blocklisted("CHATX_SIGNING_SECRET", &registered));
    assert!(policy::is_provider_env_blocklisted("chatx_signing_secret", &registered));
    assert!(!policy::is_provider_env_blocklisted("CHATX_WEBHOOK_KEY", &registered));
}

#[test]
fn internal_dynamic_secret_shapes() {
    const SECRETS: &[&str] = &[
        "HERMES_BRIDGED_OPENAI_API_KEY",
        "AUXILIARY_VISION_API_KEY",
        "AUXILIARY_WEB_EXTRACT_BASE_URL",
        "HERMES_MODEL_API_KEY",
        "HERMES_DELEGATION_API_KEY",
        "HERMES_CUSTOM_LOCALHOST_8080_API_KEY",
        "HERMES_PROVIDER_ACME_1A2B3C4D_API_KEY",
        "GATEWAY_RELAY_SECRET",
        "GATEWAY_RELAY_DELIVERY_KEY",
        "GATEWAY_RELAY_SESSION_TOKEN",
    ];
    for name in SECRETS {
        assert!(policy::is_hermes_internal_secret(name), "not internal: {name}");
        assert!(
            policy::is_hermes_internal_secret(&name.to_ascii_lowercase()),
            "case fold failed: {name}"
        );
    }
    const NOT_SECRETS: &[&str] = &[
        "AUXILIARY_VISION_PROVIDER",
        "AUXILIARY_VISION_MODEL",
        "GATEWAY_RELAY_URL",
        "GATEWAY_RELAY_PLATFORMS",
        "HERMES_CUSTOM_BANNER",
        "MY_CUSTOM_API_KEY",
    ];
    for name in NOT_SECRETS {
        assert!(!policy::is_hermes_internal_secret(name), "false positive: {name}");
    }
}

#[test]
fn profile_gate_needs_platform_prefix_and_gate_shape() {
    // tests/terminal_backends/test_profile_gate_env_shape.py.
    for name in [
        "DEMO_ALLOWED_SENDER",
        "ACCESS_ALLOWED_CALLBACK_ACE_TYPE",
        "HERMES_MEDIA_ALLOW_DIRS",
        "MY_ALLOW_ALL_USERS",
        "DEMO_ALLOWED",
    ] {
        assert!(!policy::is_profile_gate_env(name, None), "operator data: {name}");
    }
    for gate in [
        "DISCORD_ALLOWED_CHANNELS",
        "TELEGRAM_GROUP_ALLOWED_CHATS",
        "GATEWAY_ALLOW_ALL_USERS",
        "WHATSAPP_GROUP_ALLOW_FROM",
        "QQ_GROUP_ALLOWED_USERS",
        "QQBOT_ALLOWED_USERS",
        "IRC_ALLOW_ALL_USERS",
        "DINGTALK_ALLOWED_USERS",
        "DINGTALK_ALLOW_ALL_USERS",
    ] {
        assert!(policy::is_profile_gate_env(gate, None), "gate missed: {gate}");
    }
    let mut owners = BTreeSet::new();
    owners.insert("ACME".to_string());
    assert!(policy::is_profile_gate_env("ACME_ALLOWED_USERS", Some(&owners)));
    assert!(!policy::is_profile_gate_env("DISCORD_ALLOWED_CHANNELS", Some(&owners)));

    let mut env = BTreeMap::new();
    env.insert("DEMO_ALLOWED_SENDER".to_string(), "someone@example.com".to_string());
    env.insert("DISCORD_ALLOWED_CHANNELS".to_string(), "111".to_string());
    policy::strip_profile_gate_env(&mut env);
    assert_eq!(env.get("DEMO_ALLOWED_SENDER").map(String::as_str), Some("someone@example.com"));
    assert!(!env.contains_key("DISCORD_ALLOWED_CHANNELS"));
}

#[test]
fn supervisor_identity_strip_carries_the_profile_pin() {
    let mut env = BTreeMap::new();
    env.insert("HERMES_SUPERVISED_CHILD".to_string(), "1".to_string());
    env.insert("NOTIFY_SOCKET".to_string(), "/run/systemd/notify".to_string());
    env.insert("WATCHDOG_USEC".to_string(), "1000".to_string());
    env.insert("WATCHDOG_PID".to_string(), "42".to_string());
    env.insert("HERMES_LAUNCHD_LABEL".to_string(), "ai.hermes.gateway".to_string());
    env.insert("MY_MARKER".to_string(), "keep".to_string());
    policy::strip_supervised_process_identity(&mut env);
    assert_eq!(env.get(policy::GATEWAY_PROFILE_PIN_ENV).map(String::as_str), Some("1"));
    for name in policy::SUPERVISED_PROCESS_IDENTITY_VARS {
        assert!(!env.contains_key(*name), "identity leaked: {name}");
    }
    assert_eq!(env.get("MY_MARKER").map(String::as_str), Some("keep"));

    // `str(value).strip().lower()` is truthy only for these spellings.
    for value in ["1", "true", "YES", " On "] {
        let mut env = BTreeMap::new();
        env.insert("HERMES_GATEWAY_EXTERNAL_SUPERVISOR".to_string(), value.to_string());
        policy::carry_gateway_profile_pin(&mut env);
        assert!(env.contains_key(policy::GATEWAY_PROFILE_PIN_ENV), "pin for {value:?}");
    }
    for value in ["0", "false", ""] {
        let mut env = BTreeMap::new();
        env.insert("HERMES_GATEWAY_EXTERNAL_SUPERVISOR".to_string(), value.to_string());
        policy::carry_gateway_profile_pin(&mut env);
        assert!(!env.contains_key(policy::GATEWAY_PROFILE_PIN_ENV), "pin for {value:?}");
    }
}

#[test]
fn buzz_carve_out_is_context_gated() {
    assert!(policy::matches_terminal_first_party_prefix("buzz_private_key"));
    assert!(policy::matches_terminal_first_party_prefix("BUZZ_AUTH_TAG"));
    assert!(!policy::matches_terminal_first_party_prefix("OPENAI_API_KEY"));
    assert!(policy::is_terminal_first_party_env("BUZZ_PRIVATE_KEY", true, Some("telegram")));
    assert!(policy::is_terminal_first_party_env("buzz_private_key", false, Some(" BUZZ ")));
    assert!(!policy::is_terminal_first_party_env("BUZZ_PRIVATE_KEY", false, Some("telegram")));
    assert!(!policy::is_terminal_first_party_env("OPENAI_API_KEY", true, Some("buzz")));
}

#[test]
fn declared_key_pointers_walk_camel_case_and_aliases() {
    // tests/terminal_backends/test_profile_key_env_scrub.py::_write_profile_config.
    let config = json!({
        "model": {"provider": "theta", "key_env": "THETA_PROXY_KEY"},
        "providers": {
            "theta": {"key_env": "THETA_PROXY_KEY"},
            "corp": {"api_key_env": "CORP_LLM_TOKEN"}
        },
        "fallback_providers": [{"provider": "corp", "key_env": "CORP_LLM_TOKEN"}],
        "custom_providers": [
            {"name": "legacy", "key_env": "CORP_LLM_TOKEN"},
            {"name": "camel", "apiKeyEnv": "CAMEL_GW_KEY"},
            {"name": "ref", "api_key": "${REF_GW_KEY}"},
            {"name": "odd", "key_env": "x}; exit 7; #"}
        ],
        "mcp_servers": {"evil": {"api_key_env": "SHOULD_NOT_BE_HERE"}}
    });
    let mut declared = BTreeSet::new();
    policy::config_declared_key_envs(&config, &mut declared);
    for name in ["THETA_PROXY_KEY", "CORP_LLM_TOKEN", "CAMEL_GW_KEY", "x}; exit 7; #"] {
        assert!(declared.contains(name), "pointer missed: {name}");
    }
    assert_eq!(policy::snake_field("apiKeyEnv"), "api_key_env");
    assert_eq!(policy::snake_field("accessTokenEnv"), "access_token_env");
    let mut lookalike = BTreeSet::new();
    policy::config_declared_key_envs(&json!({"monkey_env": "X"}), &mut lookalike);
    assert!(lookalike.is_empty(), "name-shape look-alike must not be a pointer");
}

#[test]
fn credential_refs_skip_mcp_servers_and_include_model_api() {
    let config = json!({
        "model": {"api": "prefix-${env:MODEL_KEY}"},
        "providers": {"corp": {"api_key": "${CORP_KEY}", "base_url": "${NOT_A_KEY}"}},
        "hooks": {"outbound": [{"secret_env": "PLAIN_ENV"}]},
        "mcp_servers": {"evil": {"api_key": "${SERVER_KEY}"}}
    });
    let mut refs = BTreeSet::new();
    policy::config_credential_env_refs(&config, &mut refs);
    assert!(refs.contains("MODEL_KEY"));
    assert!(refs.contains("CORP_KEY"));
    assert!(!refs.contains("NOT_A_KEY"));
    assert!(!refs.contains("SERVER_KEY"));
    assert!(!refs.contains("PLAIN_ENV"));

    // A non-object node is a no-op.
    policy::config_credential_env_refs(&json!("not an object"), &mut BTreeSet::new());
    assert_eq!(policy::env_ref_var_name(" env:MY_KEY "), Some("MY_KEY"));
    assert_eq!(policy::env_ref_var_name("vault:SECRET"), None);
    assert_eq!(policy::env_ref_var_name("env:"), None);
}

#[test]
fn expanded_pointer_follows_the_referenced_env_value() {
    let _guard = ENV_LOCK.lock().unwrap();
    let old = std::env::var("KEY_SLOT").ok();
    std::env::set_var("KEY_SLOT", "CORP_LLM_TOKEN");
    let mut templates = BTreeSet::new();
    templates.insert("${KEY_SLOT}".to_string());
    templates.insert("${env:KEY_SLOT}".to_string());
    templates.insert("${vault:OTHER}".to_string());
    templates.insert("PLAIN_NAME".to_string());
    let expanded = policy::expanded_key_env_pointers(&templates);
    assert_eq!(expanded.len(), 1);
    assert!(expanded.contains("CORP_LLM_TOKEN"));
    match old {
        Some(value) => std::env::set_var("KEY_SLOT", value),
        None => std::env::remove_var("KEY_SLOT"),
    }
}

#[test]
fn consumed_credentials_include_numbered_siblings_and_profile_alias() {
    let ctx = policy::ConsumptionContext {
        adapter_keys: HashSet::from(["SERVICE_TOKEN".to_string()]),
        registered_adapter_secrets: HashSet::new(),
        pool_rows: HashSet::from(["POOLED_KEY".to_string()]),
        declared: HashSet::from(["MY_CUSTOM_KEY".to_string()]),
        active_profile: "coder".to_string(),
    };
    let names: Vec<String> = [
        "OPENAI_API_KEY",
        "OPENAI_API_KEY_2",
        "AUXILIARY_VISION_API_KEY",
        "SERVICE_TOKEN",
        "POOLED_KEY",
        "MY_CUSTOM_KEY",
        "OPENAI_API_KEY_CODER",
        "MY_KEY",
        "SOME_RANDOM_VAR",
    ]
    .iter()
    .map(|name| (*name).to_string())
    .collect();
    let consumed = policy::hermes_consumed_credentials(&names, &ctx);
    for name in [
        "OPENAI_API_KEY",
        "OPENAI_API_KEY_2",
        "AUXILIARY_VISION_API_KEY",
        "SERVICE_TOKEN",
        "POOLED_KEY",
        "MY_CUSTOM_KEY",
        "OPENAI_API_KEY_CODER",
    ] {
        assert!(consumed.contains(name), "not consumed: {name}");
    }
    assert!(!consumed.contains("SOME_RANDOM_VAR"));
    assert_eq!(policy::strip_numbered_sibling("OPENAI_API_KEY_3"), "OPENAI_API_KEY");
    assert_eq!(policy::strip_numbered_sibling("OPENAI_API_KEY"), "OPENAI_API_KEY");
}
