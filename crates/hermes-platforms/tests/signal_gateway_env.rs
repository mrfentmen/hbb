//! Oracle: `plugins/platforms/signal/gateway_env.py` @ a6d60ed — the Signal
//! env -> gateway config bridge and its `AUTHZ` declarations. Env reads go
//! through the seam so the test needs no process env changes.

use hermes_platforms::platforms::signal::gateway_env::{
    apply_env_overrides, Authz, Env, GatewayPlatforms, SignalPlatformConfig, AUTHZ,
    CREDENTIAL_ENVS, ENV_ENABLE_CREDENTIALS,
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
    assert_eq!(ENV_ENABLE_CREDENTIALS, ["SIGNAL_HTTP_URL"]);
    assert_eq!(CREDENTIAL_ENVS, ["SIGNAL_HTTP_URL", "SIGNAL_ACCOUNT"]);
    assert_eq!(
        AUTHZ,
        Authz {
            allowed_users_env: "SIGNAL_ALLOWED_USERS",
            allow_all_env: "SIGNAL_ALLOW_ALL_USERS",
            allowlist_suppresses_pairing: true,
        }
    );
}

#[test]
fn both_credentials_are_required_before_extras_are_written() {
    let mut config = GatewayPlatforms::default();
    apply_env_overrides(
        &mut config,
        &TestEnv(vec![("SIGNAL_HTTP_URL", "http://127.0.0.1:8080")]),
    );
    assert!(config.signal.is_none());

    let mut config = GatewayPlatforms {
        signal: Some(SignalPlatformConfig::default()),
    };
    apply_env_overrides(&mut config, &TestEnv(vec![("SIGNAL_ACCOUNT", "+15550001")]));
    let platform = config.signal.as_ref().expect("entry survives");
    assert!(!platform.enabled);
    assert!(platform.http_url.is_empty());
    assert!(platform.account.is_empty());
}

#[test]
fn credentials_enable_the_entry_and_copy_extras() {
    let mut config = GatewayPlatforms::default();
    apply_env_overrides(
        &mut config,
        &TestEnv(vec![
            ("SIGNAL_HTTP_URL", "http://127.0.0.1:8080"),
            ("SIGNAL_ACCOUNT", "+15550001"),
        ]),
    );
    let platform = config.signal.as_ref().expect("EnvCred creates the entry");
    assert!(platform.enabled);
    assert_eq!(platform.http_url, "http://127.0.0.1:8080");
    assert_eq!(platform.account, "+15550001");
    assert!(platform.ignore_stories);
}

#[test]
fn explicit_config_disable_beats_env_credentials() {
    let mut config = GatewayPlatforms {
        signal: Some(SignalPlatformConfig {
            explicitly_disabled: true,
            ..SignalPlatformConfig::default()
        }),
    };
    apply_env_overrides(
        &mut config,
        &TestEnv(vec![
            ("SIGNAL_HTTP_URL", "http://127.0.0.1:8080"),
            ("SIGNAL_ACCOUNT", "+15550001"),
        ]),
    );
    let platform = config.signal.as_ref().expect("entry survives");
    assert!(!platform.enabled);
    assert_eq!(platform.http_url, "http://127.0.0.1:8080");
    assert_eq!(platform.account, "+15550001");
}

#[test]
fn ignore_stories_uses_upstream_truthy_strings_and_true_default() {
    for (raw, expected) in [
        (" YES ", true),
        ("1", true),
        ("on", true),
        ("false", false),
        ("0", false),
        ("off", false),
        ("", false),
    ] {
        let mut config = GatewayPlatforms::default();
        apply_env_overrides(
            &mut config,
            &TestEnv(vec![
                ("SIGNAL_HTTP_URL", "http://127.0.0.1:8080"),
                ("SIGNAL_ACCOUNT", "+15550001"),
                ("SIGNAL_IGNORE_STORIES", raw),
            ]),
        );
        let platform = config.signal.as_ref().expect("EnvCred creates the entry");
        assert_eq!(platform.ignore_stories, expected, "raw={raw:?}");
    }
}

#[test]
fn home_step_sets_channel_only_when_an_entry_exists_and_chat_id_is_set() {
    let mut config = GatewayPlatforms::default();
    apply_env_overrides(
        &mut config,
        &TestEnv(vec![("SIGNAL_HOME_CHANNEL", "+15550001")]),
    );
    assert!(config.signal.is_none(), "no credentials, no entry, no home");

    let mut config = GatewayPlatforms {
        signal: Some(SignalPlatformConfig::default()),
    };
    apply_env_overrides(
        &mut config,
        &TestEnv(vec![
            ("SIGNAL_HOME_CHANNEL", "+15550001"),
            ("SIGNAL_HOME_CHANNEL_NAME", "Phone"),
            ("SIGNAL_HOME_CHANNEL_THREAD_ID", "thread-9"),
        ]),
    );
    let platform = config.signal.as_ref().expect("entry survives");
    assert!(!platform.enabled);
    let home = platform.home_channel.as_ref().expect("home channel set");
    assert_eq!(home.chat_id, "+15550001");
    assert_eq!(home.name, "Phone");
    assert_eq!(home.thread_id.as_deref(), Some("thread-9"));
}

#[test]
fn home_channel_defaults_name_and_drops_empty_thread_id() {
    let mut config = GatewayPlatforms::default();
    apply_env_overrides(
        &mut config,
        &TestEnv(vec![
            ("SIGNAL_HTTP_URL", "http://127.0.0.1:8080"),
            ("SIGNAL_ACCOUNT", "+15550001"),
            ("SIGNAL_HOME_CHANNEL", "+15550002"),
            ("SIGNAL_HOME_CHANNEL_THREAD_ID", ""),
        ]),
    );
    let platform = config.signal.as_ref().expect("EnvCred creates the entry");
    let home = platform.home_channel.as_ref().expect("home channel set");
    assert_eq!(home.name, "Home");
    assert_eq!(home.thread_id, None);
}
