//! Parity tests for `gateway/webhook_targets.py` @ a6d60ed.
//!
//! Upstream sources: `tests/hermes_cli/test_left_core_qqbot.py` (a saved
//! `qqbot` route stays loaded before the plugin registers) and
//! `tests/cron/test_cron_left_core_platform_route.py` (every left-core
//! platform is dispatchable before registration). The non-string cases mirror
//! the `isinstance(target, str)` guard used by route load and
//! `hermes webhook` subscribe.

use hermes_gateway::webhook_targets::{
    is_dispatchable_target, is_known_platform, is_registered, register_platform,
    unregister_platform, BUILTIN_DELIVER_PLATFORMS, LEFT_CORE_PLATFORMS,
};
use serde_json::json;

#[test]
fn qqbot_route_is_dispatchable_before_the_plugin_registers() {
    assert!(!is_registered("qqbot"));
    assert!(is_known_platform("qqbot"));
    assert!(is_dispatchable_target("qqbot"));
    assert!(is_dispatchable_target(json!("qqbot")));
}

#[test]
fn every_left_core_platform_is_dispatchable_before_registration() {
    for platform in LEFT_CORE_PLATFORMS {
        assert!(
            !is_registered(platform),
            "{platform} registered by another test"
        );
        assert!(is_dispatchable_target(*platform), "{platform}");
    }
}

#[test]
fn builtin_and_non_platform_targets_are_dispatchable() {
    for platform in BUILTIN_DELIVER_PLATFORMS {
        assert!(is_dispatchable_target(*platform), "{platform}");
    }
    assert!(is_dispatchable_target("log"));
    assert!(is_dispatchable_target("github_comment"));
}

#[test]
fn non_string_targets_are_rejected() {
    for value in [
        json!(42),
        json!(true),
        json!(null),
        json!(["qqbot"]),
        json!({}),
    ] {
        assert!(!is_dispatchable_target(&value), "{value}");
    }
}

#[test]
fn unknown_and_misspelled_targets_are_rejected() {
    assert!(!is_dispatchable_target("not-a-platform"));
    assert!(!is_dispatchable_target(""));
    assert!(!is_dispatchable_target("QQBot"));
}

#[test]
fn plugin_registration_adds_a_dispatchable_target_until_unregistered() {
    let name = "webhook-targets-test-plugin";
    assert!(!is_registered(name));
    assert!(!is_dispatchable_target(name));

    register_platform(name);
    assert!(is_registered(name));
    assert!(is_dispatchable_target(name));

    unregister_platform(name);
    assert!(!is_registered(name));
    assert!(!is_dispatchable_target(name));
}
