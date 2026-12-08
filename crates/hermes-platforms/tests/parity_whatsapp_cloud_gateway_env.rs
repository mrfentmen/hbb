//! Rust parity tests for `plugins.platforms.whatsapp_cloud.gateway_env` @ a6d60ed.
//!
//! PARITY: tests/gateway/test_platform_env_overrides.py @ a6d60ed
//! PARITY: tests/gateway/test_env_override_explicit_disable.py @ a6d60ed
//! PARITY: tests/gateway/test_platform_bundled_authz_fallback.py @ a6d60ed
//!
//! Env values are injected exactly as upstream patches them with monkeypatch;
//! production uses the real process env reader. Checks deferred to CI.

use std::collections::{BTreeMap, HashMap};

use hermes_platforms::platforms::whatsapp_cloud_gateway_env as wa;

fn env_from(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let values: HashMap<String, String> = pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    move |name| values.get(name).cloned()
}

fn credentials() -> Vec<(&'static str, &'static str)> {
    vec![
        ("WHATSAPP_CLOUD_PHONE_NUMBER_ID", "1234567890"),
        ("WHATSAPP_CLOUD_ACCESS_TOKEN", "EAAB-dummy-access-token"),
    ]
}

// TIER: unit — the declaration is the upstream file's observable surface.
// PARITY: plugins/platforms/whatsapp_cloud/gateway_env.py @ a6d60ed
#[test]
fn declaration_matches_upstream() {
    assert_eq!(wa::PLATFORM_NAME, "whatsapp_cloud");
    assert_eq!(
        wa::ENV_ENABLE_CREDENTIALS,
        &[
            "WHATSAPP_CLOUD_PHONE_NUMBER_ID",
            "WHATSAPP_CLOUD_ACCESS_TOKEN",
        ]
    );
    assert_eq!(
        wa::AUTHZ,
        wa::Authz {
            allowed_users_env: "WHATSAPP_CLOUD_ALLOWED_USERS",
            allow_all_env: "WHATSAPP_CLOUD_ALLOW_ALL_USERS",
            allowlist_suppresses_pairing: true,
        }
    );

    assert_eq!(wa::ENV_OVERRIDES.len(), 2);
    let wa::EnvStep::Credentials(step) = &wa::ENV_OVERRIDES[0] else {
        panic!("first env override must be EnvCred");
    };
    assert_eq!(step.platform, "whatsapp_cloud");
    assert_eq!(step.creds, wa::ENV_ENABLE_CREDENTIALS);
    assert_eq!(
        step.fixed,
        &[
            ("phone_number_id", "WHATSAPP_CLOUD_PHONE_NUMBER_ID"),
            ("access_token", "WHATSAPP_CLOUD_ACCESS_TOKEN"),
        ]
    );
    assert_eq!(
        step.optional,
        &[
            ("app_id", "WHATSAPP_CLOUD_APP_ID", wa::EnvValue::Text),
            ("app_secret", "WHATSAPP_CLOUD_APP_SECRET", wa::EnvValue::Text),
            ("waba_id", "WHATSAPP_CLOUD_WABA_ID", wa::EnvValue::Text),
            (
                "verify_token",
                "WHATSAPP_CLOUD_VERIFY_TOKEN",
                wa::EnvValue::Text
            ),
            (
                "webhook_host",
                "WHATSAPP_CLOUD_WEBHOOK_HOST",
                wa::EnvValue::Text
            ),
            (
                "webhook_port",
                "WHATSAPP_CLOUD_WEBHOOK_PORT",
                wa::EnvValue::Int
            ),
            (
                "webhook_path",
                "WHATSAPP_CLOUD_WEBHOOK_PATH",
                wa::EnvValue::Text
            ),
            (
                "api_version",
                "WHATSAPP_CLOUD_API_VERSION",
                wa::EnvValue::Text
            ),
        ]
    );
    let wa::EnvStep::Home(step) = &wa::ENV_OVERRIDES[1] else {
        panic!("second env override must be home_step");
    };
    assert_eq!(step.platform, "whatsapp_cloud");
    assert_eq!(step.env_base, "WHATSAPP_CLOUD_HOME_CHANNEL");
}

// TIER: mock — one missing credential gates the whole bridge, including home.
// PARITY: gateway/platform_env.py::EnvCred.__call__ @ a6d60ed
#[test]
fn missing_credential_leaves_config_and_home_untouched() {
    let pairs = vec![
        ("WHATSAPP_CLOUD_PHONE_NUMBER_ID", "1234567890"),
        (
            "WHATSAPP_CLOUD_HOME_CHANNEL",
            "15550000000@s.whatsapp.net",
        ),
    ];
    let env = env_from(&pairs);
    let mut platforms = BTreeMap::new();

    wa::apply_env_overrides(&mut platforms, &env);

    assert!(platforms.is_empty());
}

// TIER: mock — full bridge: enable, fixed keys, optional values, typed port, home.
// PARITY: tests/gateway/test_env_override_explicit_disable.py::test_env_credentials_still_enable_without_yaml_opinion @ a6d60ed
#[test]
fn credentials_enable_and_copy_fixed_optional_and_home_values() {
    let mut pairs = credentials();
    pairs.extend([
        ("WHATSAPP_CLOUD_APP_ID", "app-1"),
        ("WHATSAPP_CLOUD_APP_SECRET", "app-secret-1"),
        ("WHATSAPP_CLOUD_WABA_ID", "waba-1"),
        ("WHATSAPP_CLOUD_VERIFY_TOKEN", "verify-1"),
        ("WHATSAPP_CLOUD_WEBHOOK_HOST", "https://hooks.example"),
        ("WHATSAPP_CLOUD_WEBHOOK_PORT", " 443 "),
        ("WHATSAPP_CLOUD_WEBHOOK_PATH", "/wa/cloud"),
        ("WHATSAPP_CLOUD_API_VERSION", "v21.0"),
        (
            "WHATSAPP_CLOUD_HOME_CHANNEL",
            "15550000000@s.whatsapp.net",
        ),
        ("WHATSAPP_CLOUD_HOME_CHANNEL_NAME", "Ops"),
        ("WHATSAPP_CLOUD_HOME_CHANNEL_THREAD_ID", "thread-9"),
    ]);
    let env = env_from(&pairs);
    let mut platforms = BTreeMap::new();

    wa::apply_env_overrides(&mut platforms, &env);

    let config = platforms.get("whatsapp_cloud").expect("platform enabled");
    assert!(config.enabled);
    // Upstream EnvCred has no `token=` field; access_token rides in `extra`.
    assert!(config.token.is_empty());
    assert_eq!(config.extra.len(), 10);
    assert!(matches!(
        config.extra.get("phone_number_id"),
        Some(wa::ExtraValue::Text(value)) if value == "1234567890"
    ));
    assert!(matches!(
        config.extra.get("access_token"),
        Some(wa::ExtraValue::Text(value)) if value == "EAAB-dummy-access-token"
    ));
    assert!(matches!(
        config.extra.get("app_id"),
        Some(wa::ExtraValue::Text(value)) if value == "app-1"
    ));
    assert!(matches!(
        config.extra.get("app_secret"),
        Some(wa::ExtraValue::Text(value)) if value == "app-secret-1"
    ));
    assert!(matches!(
        config.extra.get("waba_id"),
        Some(wa::ExtraValue::Text(value)) if value == "waba-1"
    ));
    assert!(matches!(
        config.extra.get("verify_token"),
        Some(wa::ExtraValue::Text(value)) if value == "verify-1"
    ));
    assert!(matches!(
        config.extra.get("webhook_host"),
        Some(wa::ExtraValue::Text(value)) if value == "https://hooks.example"
    ));
    assert!(matches!(
        config.extra.get("webhook_port"),
        Some(wa::ExtraValue::Int(443))
    ));
    assert!(matches!(
        config.extra.get("webhook_path"),
        Some(wa::ExtraValue::Text(value)) if value == "/wa/cloud"
    ));
    assert!(matches!(
        config.extra.get("api_version"),
        Some(wa::ExtraValue::Text(value)) if value == "v21.0"
    ));
    let home = config.home_channel.as_ref().expect("home channel set");
    assert_eq!(home.chat_id, "15550000000@s.whatsapp.net");
    assert_eq!(home.name, "Ops");
    assert_eq!(home.thread_id.as_deref(), Some("thread-9"));
}

// TIER: mock — `INT` optional values skip malformed input; blank optionals are absent.
// PARITY: gateway/platform_env.py::env_extras @ a6d60ed
#[test]
fn malformed_port_and_blank_optionals_are_skipped() {
    let mut pairs = credentials();
    pairs.extend([
        ("WHATSAPP_CLOUD_WEBHOOK_PORT", "not-a-port"),
        ("WHATSAPP_CLOUD_APP_ID", ""),
        ("WHATSAPP_CLOUD_API_VERSION", "v21.0"),
    ]);
    let env = env_from(&pairs);
    let mut platforms = BTreeMap::new();

    wa::apply_env_overrides(&mut platforms, &env);

    let config = &platforms["whatsapp_cloud"];
    assert!(!config.extra.contains_key("webhook_port"));
    assert!(!config.extra.contains_key("app_id"));
    assert!(matches!(
        config.extra.get("api_version"),
        Some(wa::ExtraValue::Text(value)) if value == "v21.0"
    ));
    assert!(config.home_channel.is_none());
}

// TIER: mock — YAML explicit disable survives credentials; extras still wired.
// PARITY: tests/gateway/test_env_override_explicit_disable.py::test_yaml_explicit_disable_survives_env_credentials @ a6d60ed
#[test]
fn explicit_disable_survives_but_extra_still_populated() {
    let pairs = credentials();
    let env = env_from(&pairs);

    let mut disabled = BTreeMap::new();
    disabled.insert(
        "whatsapp_cloud".to_owned(),
        wa::PlatformConfig {
            enabled: false,
            explicitly_disabled: true,
            ..Default::default()
        },
    );
    wa::apply_env_overrides(&mut disabled, &env);
    let config = &disabled["whatsapp_cloud"];
    assert!(!config.enabled);
    assert!(matches!(
        config.extra.get("access_token"),
        Some(wa::ExtraValue::Text(value)) if value == "EAAB-dummy-access-token"
    ));

    let mut unmarked = BTreeMap::new();
    unmarked.insert(
        "whatsapp_cloud".to_owned(),
        wa::PlatformConfig {
            enabled: false,
            ..Default::default()
        },
    );
    wa::apply_env_overrides(&mut unmarked, &env);
    assert!(unmarked["whatsapp_cloud"].enabled);
}
