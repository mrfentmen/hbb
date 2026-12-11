//! Oracle: `plugins/platforms/whatsapp/gateway_env.py` @ a6d60ed — the flag
//! and home-channel env overrides plus the `AUTHZ` declarations. Env reads go
//! through the seam so the test needs no process env changes.

use hermes_platforms::platforms::whatsapp::gateway_env::{
    apply_env_overrides, Authz, Env, GatewayPlatforms, WhatsAppPlatformConfig, AUTHZ,
    ENV_ENABLE_CREDENTIALS,
};

struct TestEnv(Vec<(&'static str, &'static str)>);

impl Env for TestEnv {
    fn get(&self, name: &str) -> Option<String> {
        self.0
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_string())
    }
}

#[test]
fn declarations_match_upstream() {
    assert_eq!(ENV_ENABLE_CREDENTIALS, ["WHATSAPP_ENABLED"]);
    assert_eq!(
        AUTHZ,
        Authz {
            allowed_users_env: "WHATSAPP_ALLOWED_USERS",
            allow_all_env: "WHATSAPP_ALLOW_ALL_USERS",
            own_policy_env: ["WHATSAPP_DM_POLICY", "WHATSAPP_GROUP_POLICY"],
            allowlist_suppresses_pairing: true,
        }
    );
}

#[test]
fn explicit_false_flag_overrides_yaml_enabled() {
    for raw in ["false", "FALSE", "0", "no"] {
        let mut config = GatewayPlatforms {
            whatsapp: Some(WhatsAppPlatformConfig {
                enabled: true,
                ..WhatsAppPlatformConfig::default()
            }),
        };
        apply_env_overrides(&mut config, &TestEnv(vec![("WHATSAPP_ENABLED", raw)]));
        let platform = config.whatsapp.as_ref().expect("entry survives");
        assert!(!platform.enabled, "raw={raw:?}");
        assert!(platform.home_channel.is_none());
    }
}

#[test]
fn false_flag_never_creates_an_entry() {
    for raw in ["false", "0", "no"] {
        let mut config = GatewayPlatforms::default();
        apply_env_overrides(&mut config, &TestEnv(vec![("WHATSAPP_ENABLED", raw)]));
        assert!(config.whatsapp.is_none(), "raw={raw:?}");
    }
}

#[test]
fn truthy_flag_enables_and_creates_the_entry() {
    for raw in ["true", " TRUE ", "1", "yes", "on"] {
        let mut config = GatewayPlatforms::default();
        apply_env_overrides(&mut config, &TestEnv(vec![("WHATSAPP_ENABLED", raw)]));
        let platform = config.whatsapp.as_ref().expect("flag creates the entry");
        assert!(platform.enabled, "raw={raw:?}");
    }
}

#[test]
fn explicit_yaml_disable_beats_truthy_flag() {
    let mut config = GatewayPlatforms {
        whatsapp: Some(WhatsAppPlatformConfig {
            explicitly_disabled: true,
            ..WhatsAppPlatformConfig::default()
        }),
    };
    apply_env_overrides(&mut config, &TestEnv(vec![("WHATSAPP_ENABLED", "true")]));
    let platform = config.whatsapp.as_ref().expect("entry survives");
    assert!(!platform.enabled);
}

#[test]
fn falsey_or_unset_flag_leaves_existing_entry_alone() {
    for raw in ["", "off", "random"] {
        let mut config = GatewayPlatforms {
            whatsapp: Some(WhatsAppPlatformConfig {
                enabled: true,
                ..WhatsAppPlatformConfig::default()
            }),
        };
        apply_env_overrides(&mut config, &TestEnv(vec![("WHATSAPP_ENABLED", raw)]));
        let platform = config.whatsapp.as_ref().expect("entry survives");
        assert!(platform.enabled, "raw={raw:?}");
    }
}

#[test]
fn unpadded_falsey_spelling_is_not_an_explicit_false() {
    // Upstream checks `raw.lower()` without stripping for the false branch,
    // then `is_truthy_value` strips for the truthy branch. " false " hits neither.
    let mut config = GatewayPlatforms {
        whatsapp: Some(WhatsAppPlatformConfig {
            enabled: true,
            ..WhatsAppPlatformConfig::default()
        }),
    };
    apply_env_overrides(&mut config, &TestEnv(vec![("WHATSAPP_ENABLED", " false ")]));
    assert!(config.whatsapp.as_ref().expect("entry survives").enabled);
}

#[test]
fn home_step_requires_an_entry_and_a_chat_id() {
    let mut config = GatewayPlatforms::default();
    apply_env_overrides(
        &mut config,
        &TestEnv(vec![("WHATSAPP_HOME_CHANNEL", "123@group.net")]),
    );
    assert!(config.whatsapp.is_none(), "home never creates an entry");

    let mut config = GatewayPlatforms {
        whatsapp: Some(WhatsAppPlatformConfig::default()),
    };
    apply_env_overrides(&mut config, &TestEnv(vec![("WHATSAPP_HOME_CHANNEL", "")]));
    assert!(config
        .whatsapp
        .as_ref()
        .expect("entry survives")
        .home_channel
        .is_none());
}

#[test]
fn home_step_sets_channel_with_upstream_defaults() {
    let mut config = GatewayPlatforms {
        whatsapp: Some(WhatsAppPlatformConfig::default()),
    };
    apply_env_overrides(
        &mut config,
        &TestEnv(vec![
            ("WHATSAPP_HOME_CHANNEL", "123@group.net"),
            ("WHATSAPP_HOME_CHANNEL_NAME", "Family"),
            ("WHATSAPP_HOME_CHANNEL_THREAD_ID", "thread-4"),
        ]),
    );
    let platform = config.whatsapp.as_ref().expect("entry survives");
    assert!(!platform.enabled);
    let home = platform.home_channel.as_ref().expect("home channel set");
    assert_eq!(home.chat_id, "123@group.net");
    assert_eq!(home.name, "Family");
    assert_eq!(home.thread_id.as_deref(), Some("thread-4"));
}

#[test]
fn home_channel_defaults_name_and_drops_empty_thread_id() {
    let mut config = GatewayPlatforms::default();
    apply_env_overrides(
        &mut config,
        &TestEnv(vec![
            ("WHATSAPP_ENABLED", "true"),
            ("WHATSAPP_HOME_CHANNEL", "123@group.net"),
            ("WHATSAPP_HOME_CHANNEL_THREAD_ID", ""),
        ]),
    );
    let platform = config.whatsapp.as_ref().expect("flag creates the entry");
    let home = platform.home_channel.as_ref().expect("home channel set");
    assert_eq!(home.name, "Home");
    assert_eq!(home.thread_id, None);

    // A present-but-empty `_NAME` is not replaced by the default.
    let mut config = GatewayPlatforms::default();
    apply_env_overrides(
        &mut config,
        &TestEnv(vec![
            ("WHATSAPP_ENABLED", "true"),
            ("WHATSAPP_HOME_CHANNEL", "123@group.net"),
            ("WHATSAPP_HOME_CHANNEL_NAME", ""),
        ]),
    );
    let platform = config.whatsapp.as_ref().expect("flag creates the entry");
    assert_eq!(
        platform
            .home_channel
            .as_ref()
            .expect("home channel set")
            .name,
        ""
    );
}

#[test]
fn flag_step_creates_entry_before_home_step_runs() {
    let mut config = GatewayPlatforms::default();
    apply_env_overrides(
        &mut config,
        &TestEnv(vec![
            ("WHATSAPP_ENABLED", "true"),
            ("WHATSAPP_HOME_CHANNEL", "123@group.net"),
        ]),
    );
    let platform = config.whatsapp.as_ref().expect("flag creates the entry");
    assert!(platform.enabled);
    assert_eq!(
        platform
            .home_channel
            .as_ref()
            .expect("home step follows flag step")
            .chat_id,
        "123@group.net"
    );
}
