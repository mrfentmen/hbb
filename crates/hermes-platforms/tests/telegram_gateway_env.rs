//! Parity tests for `plugins.platforms.telegram.gateway_env` at a6d60ed.
//! Env values are injected as a snapshot; no process env is mutated. Checks
//! deferred to CI (agent execution disabled, RULES §0.1).

use std::collections::BTreeMap;

use hermes_platforms::platforms::telegram_gateway_env as bridge;
use hermes_platforms::platforms::telegram_gateway_env::EnvOverride;

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

fn telegram(config: &bridge::GatewayConfig) -> Option<&bridge::PlatformConfig> {
    config.platforms.get(bridge::PLATFORM)
}

#[test]
fn declarations_match_upstream() {
    assert_eq!(bridge::PLATFORM, "telegram");
    assert_eq!(bridge::ENV_ENABLE_CREDENTIALS, [bridge::BOT_TOKEN_ENV]);
    assert_eq!(
        bridge::ENV_OVERRIDES,
        [
            EnvOverride::Credential,
            EnvOverride::ReplyMode,
            EnvOverride::FallbackIps,
            EnvOverride::HomeChannel,
        ]
    );
    assert_eq!(
        bridge::AUTHZ,
        bridge::Authz {
            allowed_users_env: "TELEGRAM_ALLOWED_USERS",
            allow_all_env: "TELEGRAM_ALLOW_ALL_USERS",
            allow_bots_env: "TELEGRAM_ALLOW_BOTS",
            group_allowed_chats_env: "TELEGRAM_GROUP_ALLOWED_CHATS",
            allowlist_suppresses_pairing: true,
        },
    );
}

#[test]
fn token_enables_platform_and_sets_token() {
    let mut config = bridge::GatewayConfig::default();
    bridge::apply_env_overrides(
        &mut config,
        &env(&[(bridge::BOT_TOKEN_ENV, "sample-token")]),
    );

    let entry = telegram(&config).expect("credential step creates the entry");
    assert!(entry.enabled);
    assert_eq!(entry.token.as_deref(), Some("sample-token"));
    assert_eq!(entry.reply_to_mode, "first");
    assert!(entry.home_channel.is_none());
    assert!(entry.fallback_ips.is_empty());
}

#[test]
fn absent_or_empty_token_creates_no_entry() {
    let mut config = bridge::GatewayConfig::default();
    bridge::apply_env_overrides(&mut config, &env(&[]));
    assert!(config.platforms.is_empty());

    let mut config = bridge::GatewayConfig::default();
    bridge::apply_env_overrides(&mut config, &env(&[(bridge::BOT_TOKEN_ENV, "")]));
    assert!(config.platforms.is_empty());
}

#[test]
fn explicit_disable_beats_env_but_token_is_still_stored() {
    let mut config = bridge::GatewayConfig::default();
    config.platforms.insert(
        bridge::PLATFORM.to_owned(),
        bridge::PlatformConfig {
            explicitly_disabled: true,
            ..bridge::PlatformConfig::default()
        },
    );
    bridge::apply_env_overrides(
        &mut config,
        &env(&[(bridge::BOT_TOKEN_ENV, "sample-token")]),
    );

    let entry = telegram(&config).expect("entry was already in config");
    assert!(!entry.enabled);
    assert_eq!(entry.token.as_deref(), Some("sample-token"));
}

#[test]
fn reply_mode_is_lowercased_and_validated() {
    for (raw, expected) in [("OFF", "off"), ("All", "all"), ("first", "first")] {
        let mut config = bridge::GatewayConfig::default();
        bridge::apply_env_overrides(&mut config, &env(&[(bridge::REPLY_MODE_ENV, raw)]));
        assert_eq!(telegram(&config).unwrap().reply_to_mode, expected);
    }

    let mut config = bridge::GatewayConfig::default();
    bridge::apply_env_overrides(&mut config, &env(&[(bridge::REPLY_MODE_ENV, "sometimes")]));
    assert!(config.platforms.is_empty());
}

#[test]
fn fallback_ips_trim_and_drop_empty_parts() {
    let mut config = bridge::GatewayConfig::default();
    bridge::apply_env_overrides(
        &mut config,
        &env(&[(
            bridge::FALLBACK_IPS_ENV,
            " 149.154.167.220 , ,149.154.167.221 , ",
        )]),
    );

    assert_eq!(
        telegram(&config).unwrap().fallback_ips,
        ["149.154.167.220", "149.154.167.221"]
    );
}

#[test]
fn blank_fallback_ips_still_creates_an_empty_list() {
    let mut config = bridge::GatewayConfig::default();
    bridge::apply_env_overrides(&mut config, &env(&[(bridge::FALLBACK_IPS_ENV, " , ")]));

    let entry = telegram(&config).expect("a truthy CSV string creates the entry");
    assert!(entry.fallback_ips.is_empty());
}

#[test]
fn home_channel_uses_upstream_defaults_and_explicit_values() {
    let mut config = bridge::GatewayConfig::default();
    config.platforms.insert(
        bridge::PLATFORM.to_owned(),
        bridge::PlatformConfig::default(),
    );
    bridge::apply_env_overrides(&mut config, &env(&[(bridge::HOME_CHANNEL_ENV, "11111")]));
    let home = telegram(&config).unwrap().home_channel.as_ref().unwrap();
    assert_eq!(home.platform, bridge::PLATFORM);
    assert_eq!(home.chat_id, "11111");
    assert_eq!(home.name, "Home");
    assert_eq!(home.thread_id, None);

    let mut config = bridge::GatewayConfig::default();
    config.platforms.insert(
        bridge::PLATFORM.to_owned(),
        bridge::PlatformConfig::default(),
    );
    bridge::apply_env_overrides(
        &mut config,
        &env(&[
            (bridge::HOME_CHANNEL_ENV, " 22222 "),
            (bridge::HOME_NAME_ENV, "Main TG"),
            (bridge::HOME_THREAD_ID_ENV, "42"),
        ]),
    );
    let home = telegram(&config).unwrap().home_channel.as_ref().unwrap();
    assert_eq!(home.chat_id, " 22222 ");
    assert_eq!(home.name, "Main TG");
    assert_eq!(home.thread_id.as_deref(), Some("42"));
}

#[test]
fn home_channel_needs_an_entry_and_empty_thread_is_none() {
    let mut config = bridge::GatewayConfig::default();
    bridge::apply_env_overrides(&mut config, &env(&[(bridge::HOME_CHANNEL_ENV, "11111")]));
    assert!(config.platforms.is_empty());

    let mut config = bridge::GatewayConfig::default();
    config.platforms.insert(
        bridge::PLATFORM.to_owned(),
        bridge::PlatformConfig::default(),
    );
    bridge::apply_env_overrides(
        &mut config,
        &env(&[
            (bridge::HOME_CHANNEL_ENV, "11111"),
            (bridge::HOME_NAME_ENV, ""),
            (bridge::HOME_THREAD_ID_ENV, ""),
        ]),
    );
    let home = telegram(&config).unwrap().home_channel.as_ref().unwrap();
    assert_eq!(home.name, "");
    assert_eq!(home.thread_id, None);
}

#[test]
fn earlier_steps_create_the_entry_home_attaches_to() {
    let mut config = bridge::GatewayConfig::default();
    bridge::apply_env_overrides(
        &mut config,
        &env(&[
            (bridge::REPLY_MODE_ENV, "all"),
            (bridge::HOME_CHANNEL_ENV, "home-1"),
        ]),
    );

    let entry = telegram(&config).expect("reply mode creates the entry");
    assert_eq!(entry.reply_to_mode, "all");
    assert_eq!(
        entry
            .home_channel
            .as_ref()
            .expect("home runs after reply mode")
            .chat_id,
        "home-1"
    );
}
