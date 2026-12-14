//! Rust parity tests for `plugins.platforms.mattermost.gateway_env` @ a6d60ed.
//!
//! // PARITY: plugins/platforms/mattermost/gateway_env.py @ a6d60ed
//! // PARITY: gateway/platform_env.py @ a6d60ed
//! // PARITY: tests/gateway/test_config.py @ a6d60ed
//!
//! Env values are injected like upstream's `monkeypatch.setenv`; production
//! reads the process environment through `apply_env_overrides`.

use hermes_platforms::platforms::mattermost::{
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
        ("MATTERMOST_TOKEN", "mm-token"),
        ("MATTERMOST_URL", "https://mm.example.com"),
    ]
}

// TIER: oracle — upstream test_config pins Mattermost home chat id + name.
// PARITY: tests/gateway/test_config.py::test_env_overrides_home_channel @ a6d60ed
#[test]
fn oracle_home_channel_uses_env_chat_id_and_name() {
    let mut pairs = credentials();
    pairs.extend([
        ("MATTERMOST_HOME_CHANNEL", "ch_abc123"),
        ("MATTERMOST_HOME_CHANNEL_NAME", "General"),
    ]);
    let mut config = PlatformConfig::default();

    apply_env_overrides_with(&env(&pairs), &mut config);

    let home = config.home_channel.as_ref().expect("home channel");
    assert_eq!(home.platform, "mattermost");
    assert_eq!(home.chat_id, "ch_abc123");
    assert_eq!(home.name, "General");
    assert_eq!(home.thread_id, None);
    assert!(config.enabled);
    assert_eq!(config.token, "mm-token");
    assert_eq!(config.extra["url"], json!("https://mm.example.com"));
    assert_eq!(config.warning, None);
}

// TIER: derived — the token gate must pass before any step writes a value.
// PARITY: gateway/platform_env.py::EnvCred.__call__ @ a6d60ed
#[test]
fn blank_token_skips_all_overrides() {
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&env(&[]), &mut config);
    assert_eq!(config, PlatformConfig::default());

    let pairs = [
        ("MATTERMOST_TOKEN", ""),
        ("MATTERMOST_URL", "https://mm.example.com"),
        ("MATTERMOST_HOME_CHANNEL", "ch_abc123"),
    ];
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&env(&pairs), &mut config);
    assert_eq!(config, PlatformConfig::default());
}

// TIER: derived — warn when the token is set but the URL is blank; still enable
// and wire the credential, with an empty fixed URL.
// PARITY: plugins/platforms/mattermost/gateway_env.py::warn_missing @ a6d60ed
#[test]
fn missing_url_warns_but_still_enables_and_wires_token() {
    let pairs = [
        ("MATTERMOST_TOKEN", "mm-token"),
        ("MATTERMOST_URL", ""),
        ("MATTERMOST_HOME_CHANNEL", "ch_abc123"),
    ];
    let mut config = PlatformConfig::default();

    apply_env_overrides_with(&env(&pairs), &mut config);

    assert_eq!(
        config.warning.as_deref(),
        Some("MATTERMOST_TOKEN set but MATTERMOST_URL is missing")
    );
    assert!(config.enabled);
    assert_eq!(config.token, "mm-token");
    assert_eq!(config.extra["url"], json!(""));
    assert_eq!(
        config.home_channel.as_ref().map(|home| home.chat_id.as_str()),
        Some("ch_abc123")
    );
}

// TIER: derived — home channel name defaults to "Home"; empty thread id is None.
// PARITY: gateway/platform_env.py::env_home_channel @ a6d60ed
#[test]
fn home_channel_defaults_and_thread_id() {
    let mut pairs = credentials();
    pairs.extend([
        ("MATTERMOST_HOME_CHANNEL", "ch_abc123"),
        ("MATTERMOST_HOME_CHANNEL_THREAD_ID", "thread-1"),
    ]);
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&env(&pairs), &mut config);
    let home = config.home_channel.as_ref().expect("home channel");
    assert_eq!(home.name, "Home");
    assert_eq!(home.thread_id.as_deref(), Some("thread-1"));

    let mut pairs = credentials();
    pairs.extend([
        ("MATTERMOST_HOME_CHANNEL", "ch_abc123"),
        ("MATTERMOST_HOME_CHANNEL_THREAD_ID", ""),
    ]);
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&env(&pairs), &mut config);
    assert_eq!(config.home_channel.expect("home channel").thread_id, None);

    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&env(&credentials()), &mut config);
    assert_eq!(config.home_channel, None);
}

// TIER: derived — declaration values are read by the gateway without the plugin.
// PARITY: plugins/platforms/mattermost/gateway_env.py @ a6d60ed
#[test]
fn declarations_match_upstream_names() {
    assert_eq!(PLATFORM_NAME, "mattermost");
    assert_eq!(ENV_ENABLE_CREDENTIALS, ["MATTERMOST_TOKEN"]);
    assert_eq!(
        AUTHZ,
        Authz {
            allowed_users_env: "MATTERMOST_ALLOWED_USERS",
            allow_all_env: "MATTERMOST_ALLOW_ALL_USERS",
            allow_bots_env: "MATTERMOST_ALLOW_BOTS",
            allowlist_suppresses_pairing: true,
        }
    );
}
