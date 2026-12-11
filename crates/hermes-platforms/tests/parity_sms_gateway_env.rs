//! Rust parity tests for `plugins.platforms.sms.gateway_env` @ a6d60ed.
//!
//! // PARITY: plugins/platforms/sms/gateway_env.py @ a6d60ed
//! // PARITY: gateway/platform_env.py (`EnvCred.__call__`, `env_home_channel`) @ a6d60ed
//! // PARITY: tests/gateway/test_platform_env_overrides.py, test_platform_bundled_authz_fallback.py @ a6d60ed
//!
//! The pinned tree has no SMS-specific gateway_env test; cases are derived
//! from the declared rows and their application in the core bridge. Env is
//! injected as a lookup so each case owns its own values.

use hermes_platforms::platforms::sms::gateway_env::{
    apply_env_overrides, apply_process_env_overrides, Authz, GatewayConfig, PlatformConfig, AUTHZ,
    ENV_ENABLE_CREDENTIALS,
};
use hermes_platforms::platforms::sms::PLATFORM_NAME;

fn lookup<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        vars.iter()
            .find(|pair| pair.0 == name)
            .map(|pair| pair.1.to_string())
    }
}

// TIER: contract — the declarations core reads without importing the plugin.
#[test]
fn contract_declarations() {
    assert_eq!(ENV_ENABLE_CREDENTIALS, ["TWILIO_ACCOUNT_SID"]);
    assert_eq!(
        AUTHZ,
        Authz {
            allowed_users_env: "SMS_ALLOWED_USERS",
            allow_all_env: "SMS_ALLOW_ALL_USERS",
            allowlist_suppresses_pairing: true,
        }
    );
}

// TIER: unit — SID enables SMS and the auth token lands as api_key.
#[test]
fn unit_sid_enables_and_sets_api_key() {
    let vars = [
        ("TWILIO_ACCOUNT_SID", "AC123"),
        ("TWILIO_AUTH_TOKEN", "secret"),
    ];
    let mut config = GatewayConfig::default();
    apply_env_overrides(&mut config, &lookup(&vars));

    let sms = config.platforms.get(PLATFORM_NAME).expect("sms entry");
    assert!(sms.enabled);
    assert_eq!(sms.api_key.as_deref(), Some("secret"));
    assert!(sms.home_channel.is_none());
}

// TIER: unit — without the SID gate, no entry is created and no api_key is written.
#[test]
fn unit_missing_sid_does_not_enable() {
    let vars = [("TWILIO_AUTH_TOKEN", "secret")];
    let mut config = GatewayConfig::default();
    apply_env_overrides(&mut config, &lookup(&vars));

    assert!(config.platforms.get(PLATFORM_NAME).is_none());
}

// TIER: unit — explicit config.yaml disable beats env enable, but the token still lands.
#[test]
fn unit_explicit_disable_survives_env() {
    let vars = [
        ("TWILIO_ACCOUNT_SID", "AC123"),
        ("TWILIO_AUTH_TOKEN", "secret"),
    ];
    let mut config = GatewayConfig::default();
    config.platforms.insert(
        PLATFORM_NAME.to_string(),
        PlatformConfig {
            explicitly_disabled: true,
            ..PlatformConfig::default()
        },
    );
    apply_env_overrides(&mut config, &lookup(&vars));

    let sms = &config.platforms[PLATFORM_NAME];
    assert!(!sms.enabled);
    assert_eq!(sms.api_key.as_deref(), Some("secret"));
}

// TIER: unit — home_step writes all three env fields onto the configured platform.
#[test]
fn unit_home_channel_from_env() {
    let vars = [
        ("TWILIO_ACCOUNT_SID", "AC123"),
        ("SMS_HOME_CHANNEL", "+15551234567"),
        ("SMS_HOME_CHANNEL_NAME", "Ops"),
        ("SMS_HOME_CHANNEL_THREAD_ID", "thread-1"),
    ];
    let mut config = GatewayConfig::default();
    apply_env_overrides(&mut config, &lookup(&vars));

    let sms = &config.platforms[PLATFORM_NAME];
    let home = sms.home_channel.as_ref().unwrap();
    assert_eq!(home.platform, PLATFORM_NAME);
    assert_eq!(home.chat_id, "+15551234567");
    assert_eq!(home.name, "Ops");
    assert_eq!(home.thread_id.as_deref(), Some("thread-1"));
}

// TIER: edge — home needs an existing entry; empty optional env keeps name "" and no thread.
#[test]
fn edge_home_channel_needs_existing_entry() {
    let vars = [
        ("SMS_HOME_CHANNEL", "+15551234567"),
        ("SMS_HOME_CHANNEL_NAME", ""),
        ("SMS_HOME_CHANNEL_THREAD_ID", ""),
    ];

    let mut absent = GatewayConfig::default();
    apply_env_overrides(&mut absent, &lookup(&vars));
    assert!(absent.platforms.get(PLATFORM_NAME).is_none());

    let mut configured = GatewayConfig::default();
    configured
        .platforms
        .insert(PLATFORM_NAME.to_string(), PlatformConfig::default());
    apply_env_overrides(&mut configured, &lookup(&vars));
    let sms = &configured.platforms[PLATFORM_NAME];
    let home = sms.home_channel.as_ref().unwrap();
    assert_eq!(home.name, "");
    assert_eq!(home.thread_id, None);
}

// TIER: edge — a missing token still writes Some("") once the SID gate has passed.
#[test]
fn edge_empty_auth_token_is_written() {
    let vars = [("TWILIO_ACCOUNT_SID", "AC123")];
    let mut config = GatewayConfig::default();
    apply_env_overrides(&mut config, &lookup(&vars));

    assert_eq!(config.platforms[PLATFORM_NAME].api_key.as_deref(), Some(""));
}

// TIER: runtime — the production path reads the real process environment.
#[test]
fn runtime_process_env_path() {
    std::env::set_var("TWILIO_ACCOUNT_SID", "ACprocess");
    std::env::set_var("TWILIO_AUTH_TOKEN", "tokenprocess");
    std::env::remove_var("SMS_HOME_CHANNEL");

    let mut config = GatewayConfig::default();
    apply_process_env_overrides(&mut config);
    let sms = &config.platforms[PLATFORM_NAME];
    assert!(sms.enabled);
    assert_eq!(sms.api_key.as_deref(), Some("tokenprocess"));

    std::env::remove_var("TWILIO_ACCOUNT_SID");
    std::env::remove_var("TWILIO_AUTH_TOKEN");
}
