//! Parity tests for `plugins/platforms/email/gateway_env.py` @ a6d60ed.
//!
//! Oracle: the declaration module plus the `gateway.platform_env` steps it
//! names. Values are independent literals from the pinned upstream file.

use std::collections::HashMap;

use hermes_platforms::platforms::email::gateway_env::{
    apply_env_overrides, Authz, EmailPlatformConfig, Env, GatewayPlatforms, OverrideStep, AUTHZ,
    CREDENTIAL_ENVS, ENV_ENABLE_CREDENTIALS, ENV_OVERRIDES, PLATFORM_NAME,
};

/// Test double for upstream `gateway.config._getenv_str`.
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

fn credentials() -> Vec<(&'static str, &'static str)> {
    vec![
        ("EMAIL_ADDRESS", "bot@example.test"),
        ("EMAIL_PASSWORD", "app-password"),
        ("EMAIL_IMAP_HOST", "imap.example.test"),
        ("EMAIL_SMTP_HOST", "smtp.example.test"),
    ]
}

fn apply(rows: &[(&'static str, &'static str)]) -> GatewayPlatforms {
    let mut config = GatewayPlatforms::default();
    apply_env_overrides(&mut config, &test_env(rows));
    config
}

/// The declaration itself is the contract consumed by `PlatformEntry`.
#[test]
fn declarations_match_upstream() {
    assert_eq!(
        ENV_ENABLE_CREDENTIALS,
        [
            "EMAIL_ADDRESS",
            "EMAIL_PASSWORD",
            "EMAIL_IMAP_HOST",
            "EMAIL_SMTP_HOST",
        ]
    );
    assert_eq!(
        CREDENTIAL_ENVS,
        [
            "EMAIL_ADDRESS",
            "EMAIL_PASSWORD",
            "EMAIL_IMAP_HOST",
            "EMAIL_SMTP_HOST",
        ]
    );
    assert_eq!(
        ENV_OVERRIDES,
        [OverrideStep::EnvCred, OverrideStep::HomeChannel]
    );
    assert_eq!(
        AUTHZ,
        Authz {
            allowed_users_env: "EMAIL_ALLOWED_USERS",
            allow_all_env: "EMAIL_ALLOW_ALL_USERS",
            allowlist_suppresses_pairing: true,
        }
    );
}

/// `EnvCred` needs all four credentials; a missing one writes nothing.
#[test]
fn every_credential_is_required() {
    let all = credentials();
    for missing in 0..all.len() {
        let rows: Vec<_> = all
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != missing)
            .map(|(_, row)| *row)
            .collect();
        let config = apply(&rows);
        assert!(config.email.is_none(), "missing row {}", all[missing].0);
    }
}

/// Credentials enable the entry, copy the three `fixed` extras, and the home
/// step writes the default destination on that entry.
#[test]
fn credentials_enable_extras_and_home_channel() {
    let mut rows = credentials();
    rows.extend([
        ("EMAIL_HOME_ADDRESS", " user@example.test "),
        ("EMAIL_HOME_ADDRESS_THREAD_ID", "thread-9"),
    ]);
    let config = apply(&rows);
    let platform = config.email.as_ref().expect("EnvCred creates the entry");
    assert!(platform.enabled);
    assert_eq!(platform.address, "bot@example.test");
    assert_eq!(platform.imap_host, "imap.example.test");
    assert_eq!(platform.smtp_host, "smtp.example.test");
    let home = platform.home_channel.as_ref().expect("home channel");
    assert_eq!(home.platform, PLATFORM_NAME);
    // `home_step` is not stripped for email: the address is copied verbatim.
    assert_eq!(home.chat_id, " user@example.test ");
    assert_eq!(home.name, "Home");
    assert_eq!(home.thread_id.as_deref(), Some("thread-9"));
}

/// Explicit config.yaml disable keeps the entry off; extras and home still land.
#[test]
fn explicit_disable_beats_env_credentials_only() {
    let mut config = GatewayPlatforms {
        email: Some(EmailPlatformConfig {
            explicitly_disabled: true,
            ..Default::default()
        }),
    };
    let mut rows = credentials();
    rows.extend([
        ("EMAIL_HOME_ADDRESS", "owner@example.test"),
        ("EMAIL_HOME_ADDRESS_NAME", "Inbox"),
    ]);
    apply_env_overrides(&mut config, &test_env(&rows));
    let platform = config.email.as_ref().expect("entry survives");
    assert!(!platform.enabled);
    assert_eq!(platform.address, "bot@example.test");
    let home = platform.home_channel.as_ref().expect("home channel");
    assert_eq!(home.chat_id, "owner@example.test");
    assert_eq!(home.name, "Inbox");
}

/// `home_step` runs after `EnvCred` and ignores a chat id without an entry.
#[test]
fn home_step_needs_an_existing_entry() {
    let config = apply(&[("EMAIL_HOME_ADDRESS", "owner@example.test")]);
    assert!(config.email.is_none(), "no credentials, no entry, no home");

    let mut config = GatewayPlatforms {
        email: Some(Default::default()),
    };
    apply_env_overrides(
        &mut config,
        &test_env(&[("EMAIL_HOME_ADDRESS", "owner@example.test")]),
    );
    let platform = config.email.as_ref().expect("entry survives");
    assert!(!platform.enabled);
    assert!(platform.home_channel.is_some());
}

/// A set-but-empty name overrides the default; an empty thread id is `None`.
#[test]
fn set_but_empty_home_fields_keep_upstream_semantics() {
    let mut rows = credentials();
    rows.extend([
        ("EMAIL_HOME_ADDRESS", "owner@example.test"),
        ("EMAIL_HOME_ADDRESS_NAME", ""),
        ("EMAIL_HOME_ADDRESS_THREAD_ID", ""),
    ]);
    let config = apply(&rows);
    let platform = config.email.as_ref().expect("EnvCred creates the entry");
    let home = platform.home_channel.as_ref().expect("home channel");
    assert_eq!(home.name, "");
    assert_eq!(home.thread_id, None);
}
