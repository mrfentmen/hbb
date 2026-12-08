//! Parity tests for `gateway/handoff_target.py` @ a6d60ed, exercised through
//! the real config.yaml reader and the real relay env source.
//! Env-var tests are serialized behind a mutex to avoid cross-test races.

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use hermes_gateway::handoff_target::{
    resolve_handoff_home, HandoffTargetError, NO_HOME_CHANNEL, PLATFORM_NOT_ENABLED,
    UNKNOWN_PLATFORM,
};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn with_home<F: FnOnce(&Path)>(f: F) {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let td = tempfile::TempDir::new().unwrap();
    let home = td.path().join(".hermes");
    fs::create_dir_all(&home).unwrap();
    // SAFETY: single-threaded with respect to env mutation (ENV_LOCK held).
    unsafe {
        std::env::set_var("HERMES_HOME", &home);
        std::env::remove_var("GATEWAY_RELAY_PLATFORMS");
    }
    f(&home);
    unsafe {
        std::env::remove_var("HERMES_HOME");
        std::env::remove_var("GATEWAY_RELAY_PLATFORMS");
    }
}

fn config(home: &Path, body: &str) {
    fs::write(home.join("config.yaml"), body).unwrap();
}

fn error(result: Result<(), HandoffTargetError>) -> HandoffTargetError {
    result.expect_err("handoff must be refused")
}

#[test]
fn unknown_platform_keeps_the_callers_spelling() {
    with_home(|_home| {
        let err = error(resolve_handoff_home(" NoSuchPlatform ").map(|_| ()));
        assert_eq!(err.reason, UNKNOWN_PLATFORM);
        assert_eq!(err.platform, " NoSuchPlatform ");
        assert_eq!(err.to_string(), UNKNOWN_PLATFORM);
    });
}

#[test]
fn disabled_platform_with_no_relay_is_refused() {
    with_home(|home| {
        config(
            home,
            "platforms:\n  telegram:\n    enabled: false\n    home_channel:\n      platform: telegram\n      chat_id: '1'\n",
        );
        let err = error(resolve_handoff_home("telegram").map(|_| ()));
        assert_eq!(err.reason, PLATFORM_NOT_ENABLED);
        assert_eq!(err.platform, "telegram");
    });
}

#[test]
fn missing_config_defaults_to_a_disabled_platform() {
    with_home(|_home| {
        let err = error(resolve_handoff_home("discord").map(|_| ()));
        assert_eq!(err.reason, PLATFORM_NOT_ENABLED);
    });
}

#[test]
fn enabled_platform_returns_its_home_channel() {
    with_home(|home| {
        config(
            home,
            "platforms:\n  telegram:\n    enabled: true\n    home_channel:\n      platform: telegram\n      chat_id: '123456'\n      name: Ops\n      thread_id: '7'\n      user_id: '42'\n      scope_id: 'main'\n",
        );
        let home = resolve_handoff_home("telegram").unwrap();
        assert_eq!(home.platform, "telegram");
        assert_eq!(home.chat_id, "123456");
        assert_eq!(home.name, "Ops");
        assert_eq!(home.thread_id.as_deref(), Some("7"));
        assert_eq!(home.user_id.as_deref(), Some("42"));
        assert_eq!(home.scope_id.as_deref(), Some("main"));
    });
}

#[test]
fn whitespace_and_manifest_aliases_resolve_to_the_canonical_platform() {
    with_home(|home| {
        config(
            home,
            "platforms:\n  telegram:\n    enabled: 'yes'\n    home_channel:\n      platform: telegram\n      chat_id: '9'\n",
        );
        assert_eq!(resolve_handoff_home("  TELEGRAM  ").unwrap().chat_id, "9");
        assert_eq!(
            resolve_handoff_home("telegram-platform").unwrap().chat_id,
            "9"
        );
    });
}

#[test]
fn nested_gateway_blocks_are_merged_under_the_top_level_block() {
    with_home(|home| {
        config(
            home,
            "gateway:\n  platforms:\n    slack:\n      home_channel:\n        platform: slack\n        chat_id: 'C1'\n        name: FromNested\n  slack:\n    enabled: true\n",
        );
        let home = resolve_handoff_home("slack").unwrap();
        assert_eq!(home.chat_id, "C1");
        assert_eq!(home.name, "FromNested");
    });
}

#[test]
fn enabled_platform_without_a_home_is_refused() {
    with_home(|home| {
        config(home, "platforms:\n  slack:\n    enabled: true\n");
        let err = error(resolve_handoff_home("slack").map(|_| ()));
        assert_eq!(err.reason, NO_HOME_CHANNEL);

        config(
            home,
            "platforms:\n  slack:\n    enabled: true\n    home_channel:\n      platform: slack\n      chat_id: ''\n",
        );
        let err = error(resolve_handoff_home("slack").map(|_| ()));
        assert_eq!(err.reason, NO_HOME_CHANNEL);
    });
}

#[test]
fn enabled_relay_fronts_the_named_platform() {
    with_home(|home| {
        config(
            home,
            "platforms:\n  relay:\n    enabled: true\n  telegram:\n    enabled: false\n    home_channel:\n      platform: telegram\n      chat_id: 'relayed'\n",
        );
        // SAFETY: single-threaded with respect to env mutation (ENV_LOCK held).
        unsafe { std::env::set_var("GATEWAY_RELAY_PLATFORMS", "discord, telegram") };
        assert_eq!(resolve_handoff_home("telegram").unwrap().chat_id, "relayed");
        // A platform not in the identity list still fails the native check.
        let err = error(resolve_handoff_home("slack").map(|_| ()));
        assert_eq!(err.reason, PLATFORM_NOT_ENABLED);
    });
}

#[test]
fn disabled_relay_does_not_front_anything() {
    with_home(|home| {
        config(
            home,
            "platforms:\n  relay:\n    enabled: false\n  telegram:\n    enabled: false\n    home_channel:\n      platform: telegram\n      chat_id: 'relayed'\n",
        );
        // SAFETY: single-threaded with respect to env mutation (ENV_LOCK held).
        unsafe { std::env::set_var("GATEWAY_RELAY_PLATFORMS", "telegram") };
        let err = error(resolve_handoff_home("telegram").map(|_| ()));
        assert_eq!(err.reason, PLATFORM_NOT_ENABLED);
    });
}

#[test]
fn relay_with_no_named_platforms_fronts_itself() {
    with_home(|home| {
        config(
            home,
            "platforms:\n  relay:\n    enabled: true\n    home_channel:\n      platform: relay\n      chat_id: 'relay-home'\n",
        );
        assert_eq!(resolve_handoff_home("relay").unwrap().chat_id, "relay-home");
    });
}
