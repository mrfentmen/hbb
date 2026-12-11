//! Rust parity tests for `plugins.platforms.slack.gateway_env` @ a6d60ed.
//!
//! PARITY: tests/gateway/test_config.py::TestHomeChannelEnvOverrides
//! PARITY: tests/gateway/test_platform_env_overrides.py
//! PARITY: tests/gateway/test_platform_bundled_authz_fallback.py
//!
//! Env values are injected as upstream patches them with monkeypatch;
//! production uses the real process env reader. Checks deferred to CI.

use std::collections::{BTreeMap, HashMap};

use hermes_platforms::platforms::slack::gateway_env as gw;

fn env_from(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let values: HashMap<String, String> = pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    move |name| values.get(name).cloned()
}

#[test]
fn declaration_matches_upstream() {
    assert_eq!(gw::PLATFORM_NAME, "slack");
    assert_eq!(gw::ENV_ENABLE_CREDENTIALS, &["SLACK_BOT_TOKEN"]);
    assert_eq!(
        gw::AUTHZ,
        gw::Authz {
            allowed_users_env: "SLACK_ALLOWED_USERS",
            allow_all_env: "SLACK_ALLOW_ALL_USERS",
            allow_bots_env: "SLACK_ALLOW_BOTS",
            allowlist_suppresses_pairing: true,
        }
    );
    assert_eq!(
        gw::ENV_OVERRIDES,
        [
            gw::EnvStep::Credentials {
                platform: "slack",
                creds: &["SLACK_BOT_TOKEN"],
                token: "SLACK_BOT_TOKEN",
            },
            gw::EnvStep::Home {
                platform: "slack",
                chat_id_env: "SLACK_HOME_CHANNEL",
            },
        ]
    );
}

#[test]
fn blank_env_leaves_platform_map_empty() {
    let env = env_from(&[]);
    let mut platforms = BTreeMap::new();

    gw::apply_env_overrides(&mut platforms, &env);

    assert!(platforms.is_empty());
}

#[test]
fn token_enables_and_is_stored_but_explicit_disable_wins() {
    let env = env_from(&[("SLACK_BOT_TOKEN", "xoxb-test")]);
    let mut platforms = BTreeMap::new();

    gw::apply_env_overrides(&mut platforms, &env);
    let config = &platforms["slack"];
    assert!(config.enabled);
    assert_eq!(config.token, "xoxb-test");
    assert!(config.home_channel.is_none());

    let mut disabled = BTreeMap::new();
    disabled.insert(
        "slack".to_owned(),
        gw::PlatformConfig {
            explicitly_disabled: true,
            ..Default::default()
        },
    );
    gw::apply_env_overrides(&mut disabled, &env);
    let config = &disabled["slack"];
    assert!(!config.enabled);
    assert_eq!(config.token, "xoxb-test");
}

#[test]
fn home_creates_disabled_entry_even_without_a_token() {
    let env = env_from(&[
        ("SLACK_BOT_TOKEN", ""),
        ("SLACK_HOME_CHANNEL", "C123"),
        ("SLACK_HOME_CHANNEL_NAME", "Ops"),
    ]);
    let mut platforms = BTreeMap::new();

    gw::apply_env_overrides(&mut platforms, &env);

    let config = &platforms["slack"];
    assert!(!config.enabled);
    assert!(config.token.is_empty());
    let home = config.home_channel.as_ref().expect("home channel set");
    assert_eq!(home.platform, "slack");
    assert_eq!(home.chat_id, "C123");
    assert_eq!(home.name, "Ops");
    assert_eq!(home.thread_id, None);
    assert_eq!(home.user_id, None);
    assert_eq!(home.scope_id, None);
}

#[test]
fn unchanged_chat_id_keeps_provenance_but_a_new_one_drops_it() {
    let env = env_from(&[("SLACK_HOME_CHANNEL", "C123")]);
    let mut platforms = BTreeMap::new();
    platforms.insert(
        "slack".to_owned(),
        gw::PlatformConfig {
            enabled: true,
            home_channel: Some(gw::HomeChannel {
                platform: "slack".to_owned(),
                chat_id: "C123".to_owned(),
                name: "Old name".to_owned(),
                thread_id: Some("t-1".to_owned()),
                user_id: Some("U123".to_owned()),
                scope_id: Some("T123".to_owned()),
            }),
            ..Default::default()
        },
    );

    gw::apply_env_overrides(&mut platforms, &env);
    let config = &platforms["slack"];
    assert!(config.enabled);
    let home = config.home_channel.as_ref().expect("home channel set");
    assert_eq!(home.chat_id, "C123");
    assert_eq!(home.user_id.as_deref(), Some("U123"));
    assert_eq!(home.scope_id.as_deref(), Some("T123"));
    // Upstream reads NAME with no default and maps blank THREAD_ID to None.
    assert_eq!(home.name, "");
    assert_eq!(home.thread_id, None);

    let changed = env_from(&[
        ("SLACK_HOME_CHANNEL", "C456"),
        ("SLACK_HOME_CHANNEL_NAME", "New"),
        ("SLACK_HOME_CHANNEL_THREAD_ID", "t-2"),
    ]);
    gw::apply_env_overrides(&mut platforms, &changed);
    let home = platforms["slack"]
        .home_channel
        .as_ref()
        .expect("home channel set");
    assert_eq!(home.chat_id, "C456");
    assert_eq!(home.name, "New");
    assert_eq!(home.thread_id.as_deref(), Some("t-2"));
    assert_eq!(home.user_id, None);
    assert_eq!(home.scope_id, None);
}
