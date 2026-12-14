//! Parity tests for `plugins/platforms/discord/gateway_env.py` @ a6d60ed.
//!
//! Oracle: the declaration module plus the `gateway.platform_env` steps it
//! names. Values are independent literals from the pinned upstream file.

use std::collections::HashMap;

use hermes_platforms::discord_gateway_env::{
    apply_env_overrides, Authz, Env, GatewayConfig, OverrideStep, PlatformConfig, AUTHZ,
    ENV_ENABLE_CREDENTIALS, ENV_OVERRIDES, PLATFORM_NAME,
};

/// Test double for the upstream `gateway.config._getenv_str` reader.
struct TestEnv(HashMap<&'static str, &'static str>);

impl Env for TestEnv {
    fn get(&self, name: &str, default: &str) -> String {
        self.0
            .get(name)
            .map(|value| (*value).to_string())
            .unwrap_or_else(|| default.to_string())
    }
}

fn test_env(rows: &[(&'static str, &'static str)]) -> TestEnv {
    TestEnv(rows.iter().copied().collect())
}

fn apply(rows: &[(&'static str, &'static str)]) -> GatewayConfig {
    let mut config = GatewayConfig::default();
    apply_env_overrides(&mut config, &test_env(rows));
    config
}

fn discord(config: &GatewayConfig) -> &PlatformConfig {
    config
        .platforms
        .get(PLATFORM_NAME)
        .expect("discord platform entry")
}

/// The declaration itself is the contract consumed by `PlatformEntry`.
#[test]
fn declarations_match_upstream() {
    assert_eq!(ENV_ENABLE_CREDENTIALS, ["DISCORD_BOT_TOKEN"]);
    assert_eq!(
        ENV_OVERRIDES,
        [
            OverrideStep::EnvCred,
            OverrideStep::HomeChannel,
            OverrideStep::ReplyMode,
        ]
    );
    assert_eq!(
        AUTHZ,
        Authz {
            allowed_users_env: "DISCORD_ALLOWED_USERS",
            allow_all_env: "DISCORD_ALLOW_ALL_USERS",
            allow_bots_env: "DISCORD_ALLOW_BOTS",
            allowlist_suppresses_pairing: true,
        }
    );
}

/// `EnvCred` enables on a truthy token and stores it on the platform config.
#[test]
fn bot_token_enables_and_stores_token() {
    let config = apply(&[("DISCORD_BOT_TOKEN", "dummy-token")]);
    let platform = discord(&config);
    assert!(platform.enabled);
    assert_eq!(platform.token, "dummy-token");
    assert_eq!(platform.reply_to_mode, "first");
    assert!(platform.home_channel.is_none());
}

/// A blank token never enables; home needs an existing entry; reply mode can create one.
#[test]
fn blank_token_and_step_order() {
    let config = apply(&[
        ("DISCORD_BOT_TOKEN", ""),
        ("DISCORD_HOME_CHANNEL", "123"),
        ("DISCORD_HOME_CHANNEL_NAME", "Lobby"),
    ]);
    assert!(!config.platforms.contains_key(PLATFORM_NAME));

    let config = apply(&[("DISCORD_REPLY_TO_MODE", "off")]);
    let platform = discord(&config);
    assert_eq!(platform.reply_to_mode, "off");
    assert!(!platform.enabled);
    // Reply mode ran after the home step, so the new entry has no home channel.
    assert!(platform.home_channel.is_none());
}

/// `env_home_channel` default name, raw chat id (no strip) and thread id.
#[test]
fn home_channel_uses_defaults_and_keeps_raw_chat_id() {
    let config = apply(&[
        ("DISCORD_BOT_TOKEN", "dummy-token"),
        ("DISCORD_HOME_CHANNEL", "  987  "),
        ("DISCORD_HOME_CHANNEL_THREAD_ID", "555"),
    ]);
    let home = discord(&config).home_channel.as_ref().expect("home channel");
    assert_eq!(home.platform, "discord");
    assert_eq!(home.chat_id, "  987  ");
    assert_eq!(home.name, "Home");
    assert_eq!(home.thread_id.as_deref(), Some("555"));
}

/// `HomeChannel.__post_init__` normalizes pasted channel links, not message links.
#[test]
fn home_channel_normalizes_channel_links_only() {
    for (link, id) in [
        ("https://discord.com/channels/1/42/", "42"),
        ("https://discordapp.com/channels/@me/42", "42"),
        ("https://ptb.discord.com/channels/1/42", "42"),
        ("https://canary.discord.com/channels/1/42", "42"),
    ] {
        let config = apply(&[
            ("DISCORD_BOT_TOKEN", "dummy-token"),
            ("DISCORD_HOME_CHANNEL", link),
        ]);
        assert_eq!(
            discord(&config)
                .home_channel
                .as_ref()
                .expect("home channel")
                .chat_id,
            id,
            "{link}"
        );
    }

    let message_link = "https://discord.com/channels/1/42/99";
    let config = apply(&[
        ("DISCORD_BOT_TOKEN", "dummy-token"),
        ("DISCORD_HOME_CHANNEL", message_link),
    ]);
    assert_eq!(
        discord(&config)
            .home_channel
            .as_ref()
            .expect("home channel")
            .chat_id,
        message_link
    );
}

/// `env_reply_mode` lowercases and accepts only the three upstream modes.
#[test]
fn reply_mode_is_case_insensitive_and_validated() {
    for (raw, expected) in [("OFF", "off"), ("All", "all"), ("FIRST", "first")] {
        let config = apply(&[
            ("DISCORD_BOT_TOKEN", "dummy-token"),
            ("DISCORD_REPLY_TO_MODE", raw),
        ]);
        assert_eq!(discord(&config).reply_to_mode, expected);
    }

    let config = apply(&[
        ("DISCORD_BOT_TOKEN", "dummy-token"),
        ("DISCORD_REPLY_TO_MODE", " sometimes "),
    ]);
    assert_eq!(discord(&config).reply_to_mode, "first");
}

/// Explicit disable beats env credentials, but the token is still recorded.
#[test]
fn explicit_disable_blocks_enable_only() {
    let mut config = GatewayConfig::default();
    config.platforms.insert(
        PLATFORM_NAME.to_string(),
        PlatformConfig {
            explicitly_disabled: true,
            ..PlatformConfig::default()
        },
    );
    apply_env_overrides(
        &mut config,
        &test_env(&[
            ("DISCORD_BOT_TOKEN", "dummy-token"),
            ("DISCORD_HOME_CHANNEL", "123"),
            ("DISCORD_REPLY_TO_MODE", "off"),
        ]),
    );
    let platform = discord(&config);
    assert!(!platform.enabled);
    assert_eq!(platform.token, "dummy-token");
    assert_eq!(platform.reply_to_mode, "off");
    assert_eq!(
        platform
            .home_channel
            .as_ref()
            .expect("home channel")
            .chat_id,
        "123"
    );
}

/// `_getenv_str` distinguishes a missing name (default) from a set-but-empty one.
#[test]
fn set_but_empty_name_and_thread_id() {
    let config = apply(&[
        ("DISCORD_BOT_TOKEN", "dummy-token"),
        ("DISCORD_HOME_CHANNEL", "123"),
        ("DISCORD_HOME_CHANNEL_NAME", ""),
        ("DISCORD_HOME_CHANNEL_THREAD_ID", ""),
    ]);
    let home = discord(&config).home_channel.as_ref().expect("home channel");
    assert_eq!(home.name, "");
    assert_eq!(home.thread_id, None);
}
