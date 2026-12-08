//! Rust parity tests for `plugins.platforms.bluebubbles.gateway_env` @ a6d60ed.
//!
//! // PARITY: plugins/platforms/bluebubbles/gateway_env.py @ a6d60ed
//! // PARITY: tests/gateway/test_bluebubbles_plugin.py @ a6d60ed
//! // PARITY: gateway/platform_env.py @ a6d60ed
//!
//! Env values are injected like upstream's `monkeypatch.setenv`; production
//! reads the process environment through `apply_env_overrides`.

use hermes_platforms::platforms::bluebubbles::{
    apply_env_overrides_with, Authz, PlatformConfig, AUTHZ, ENV_ENABLE_CREDENTIALS, PLATFORM_NAME,
};
use serde_json::json;

fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_string())
    }
}

fn credentials() -> Vec<(&'static str, &'static str)> {
    vec![
        ("BLUEBUBBLES_SERVER_URL", "http://localhost:1234"),
        ("BLUEBUBBLES_PASSWORD", "secret"),
    ]
}

// TIER: oracle — upstream `test_apply_env_overrides_bluebubbles` pins these six fields.
// PARITY: tests/gateway/test_bluebubbles_plugin.py::TestBlueBubblesConfigLoading @ a6d60ed
#[test]
fn oracle_env_overrides_write_exact_extra_fields() {
    let mut pairs = credentials();
    pairs.extend([
        ("BLUEBUBBLES_WEBHOOK_PORT", "9999"),
        ("BLUEBUBBLES_REQUIRE_MENTION", "true"),
        ("BLUEBUBBLES_MENTION_PATTERNS", r#"["(?i)^amos\\b"]"#),
    ]);
    let mut config = PlatformConfig::default();

    apply_env_overrides_with(&env(&pairs), &mut config);

    assert!(config.enabled);
    assert_eq!(config.extra["server_url"], json!("http://localhost:1234"));
    assert_eq!(config.extra["password"], json!("secret"));
    assert_eq!(config.extra["webhook_port"], json!(9999));
    assert_eq!(config.extra["require_mention"], json!(true));
    assert_eq!(config.extra["mention_patterns"], json!(["(?i)^amos\\b"]));
}

// TIER: derived — both credential env names must be non-empty before any step runs.
// PARITY: gateway/platform_env.py::EnvCred.__call__ @ a6d60ed
#[test]
fn blank_credential_skips_all_overrides() {
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&env(&[]), &mut config);
    assert_eq!(config, PlatformConfig::default());

    let pairs = [
        ("BLUEBUBBLES_SERVER_URL", "http://localhost:1234"),
        ("BLUEBUBBLES_PASSWORD", ""),
    ];
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&env(&pairs), &mut config);
    assert_eq!(config, PlatformConfig::default());
}

// TIER: derived — defaults appear only when a variable is UNSET; empty is a value.
// PARITY: gateway/config.py::_getenv_str @ a6d60ed
#[test]
fn defaults_apply_only_to_unset_variables() {
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&env(&credentials()), &mut config);
    assert_eq!(config.extra["server_url"], json!("http://localhost:1234"));
    assert_eq!(config.extra["webhook_host"], json!("127.0.0.1"));
    assert_eq!(config.extra["webhook_port"], json!(8645));
    assert_eq!(config.extra["webhook_path"], json!("/bluebubbles-webhook"));
    assert_eq!(config.extra["send_read_receipts"], json!(true));
    assert_eq!(config.extra["require_mention"], json!(false));
    assert!(!config.extra.contains_key("mention_patterns"));

    let mut pairs = credentials();
    pairs.extend([
        ("BLUEBUBBLES_SERVER_URL", "http://localhost:1234///"),
        ("BLUEBUBBLES_WEBHOOK_PORT", "not-a-port"),
        ("BLUEBUBBLES_WEBHOOK_HOST", ""),
        ("BLUEBUBBLES_SEND_READ_RECEIPTS", " YES "),
        ("BLUEBUBBLES_REQUIRE_MENTION", " TRUE "),
    ]);
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&env(&pairs), &mut config);
    assert_eq!(config.extra["server_url"], json!("http://localhost:1234"));
    assert_eq!(config.extra["webhook_host"], json!(""));
    assert_eq!(config.extra["webhook_port"], json!(8645));
    assert_eq!(config.extra["send_read_receipts"], json!(true));
    assert_eq!(config.extra["require_mention"], json!(false));
}

// TIER: derived — JSON wins, otherwise comma/newline CSV; an empty list is not written.
// PARITY: gateway/platform_env.py::mention_patterns @ a6d60ed
#[test]
fn mention_patterns_accept_json_or_csv() {
    let mut pairs = credentials();
    pairs.push(("BLUEBUBBLES_MENTION_PATTERNS", "amos,\n hermes ,, "));
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&env(&pairs), &mut config);
    assert_eq!(config.extra["mention_patterns"], json!(["amos", "hermes"]));

    let mut pairs = credentials();
    pairs.push(("BLUEBUBBLES_MENTION_PATTERNS", ""));
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&env(&pairs), &mut config);
    assert!(!config.extra.contains_key("mention_patterns"));
}

// TIER: derived — home_step runs after the credential gate and reads its own env names.
// PARITY: gateway/platform_env.py::env_home_channel @ a6d60ed
#[test]
fn home_channel_follows_its_own_env_names() {
    let mut pairs = credentials();
    pairs.extend([
        ("BLUEBUBBLES_HOME_CHANNEL", "chat-1"),
        ("BLUEBUBBLES_HOME_CHANNEL_NAME", "Family"),
        ("BLUEBUBBLES_HOME_CHANNEL_THREAD_ID", "thread-9"),
    ]);
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&env(&pairs), &mut config);
    let home = config.home_channel.as_ref().expect("home channel");
    assert_eq!(home.platform, "bluebubbles");
    assert_eq!(home.chat_id, "chat-1");
    assert_eq!(home.name, "Family");
    assert_eq!(home.thread_id.as_deref(), Some("thread-9"));

    let mut pairs = credentials();
    pairs.extend([
        ("BLUEBUBBLES_HOME_CHANNEL", "chat-2"),
        ("BLUEBUBBLES_HOME_CHANNEL_THREAD_ID", ""),
    ]);
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&env(&pairs), &mut config);
    let home = config.home_channel.as_ref().expect("home channel");
    assert_eq!(home.name, "Home");
    assert_eq!(home.thread_id, None);

    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&env(&credentials()), &mut config);
    assert_eq!(config.home_channel, None);
}

// TIER: unit — declaration names consumed by the gateway when the plugin is parked.
// PARITY: plugins/platforms/bluebubbles/gateway_env.py::ENV_ENABLE_CREDENTIALS / AUTHZ @ a6d60ed
#[test]
fn declarations_match_upstream_names() {
    assert_eq!(PLATFORM_NAME, "bluebubbles");
    assert_eq!(
        ENV_ENABLE_CREDENTIALS,
        ["BLUEBUBBLES_SERVER_URL", "BLUEBUBBLES_PASSWORD"]
    );
    assert_eq!(
        AUTHZ,
        Authz {
            allowed_users_env: "BLUEBUBBLES_ALLOWED_USERS",
            allow_all_env: "BLUEBUBBLES_ALLOW_ALL_USERS",
            allowlist_suppresses_pairing: true,
        }
    );
}
