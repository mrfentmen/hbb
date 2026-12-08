//! Rust parity tests for `plugins.platforms.matrix.gateway_env` @ a6d60ed.
//!
//! PARITY: tests/gateway/test_matrix.py::TestMatrixConfigLoading
//! PARITY: tests/gateway/test_matrix.py::TestMatrixDeviceIdConfig
//! PARITY: tests/gateway/test_platform_bundled_authz_fallback.py
//!
//! Env values are injected as upstream patches them with monkeypatch;
//! production uses the real process env reader. Checks deferred to CI.

use std::collections::{BTreeMap, HashMap};

use hermes_platforms::platforms::matrix::gateway_env as gw;

fn env_from(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let values: HashMap<String, String> = pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    move |name| values.get(name).cloned()
}

fn text(config: &gw::PlatformConfig, key: &str) -> &str {
    match config.extra.get(key) {
        Some(gw::ExtraValue::Text(value)) => value,
        _ => panic!("expected text extra {key}"),
    }
}

fn flag(config: &gw::PlatformConfig, key: &str) -> bool {
    match config.extra.get(key) {
        Some(gw::ExtraValue::Bool(value)) => *value,
        _ => panic!("expected bool extra {key}"),
    }
}

#[test]
fn declaration_matches_upstream() {
    assert_eq!(gw::PLATFORM_NAME, "matrix");
    assert_eq!(
        gw::ENV_ENABLE_CREDENTIALS,
        &["MATRIX_ACCESS_TOKEN", "MATRIX_PASSWORD"]
    );
    assert_eq!(
        gw::AUTHZ,
        gw::Authz {
            allowed_users_env: "MATRIX_ALLOWED_USERS",
            allow_all_env: "MATRIX_ALLOW_ALL_USERS",
            allowlist_suppresses_pairing: true,
        }
    );
    assert_eq!(
        gw::ENV_OVERRIDES,
        [
            gw::EnvStep::Credentials {
                platform: "matrix",
                creds: &["MATRIX_ACCESS_TOKEN", "MATRIX_PASSWORD"],
                token: "MATRIX_ACCESS_TOKEN",
            },
            gw::EnvStep::Home {
                platform: "matrix",
                chat_id_env: "MATRIX_HOME_ROOM",
            },
        ]
    );
}

#[test]
fn blank_env_leaves_platform_map_empty() {
    let env = env_from(&[]);
    let mut platforms = BTreeMap::new();

    let warnings = gw::apply_env_overrides(&mut platforms, &env);

    assert!(warnings.is_empty());
    assert!(platforms.is_empty());
}

#[test]
fn password_only_credentials_enable_and_store_optional_fields() {
    let env = env_from(&[
        ("MATRIX_PASSWORD", "pw-from-env"),
        ("MATRIX_HOMESERVER", "https://matrix.example.org"),
        ("MATRIX_USER_ID", "@bot:example.org"),
    ]);
    let mut platforms = BTreeMap::new();

    let warnings = gw::apply_env_overrides(&mut platforms, &env);

    assert!(warnings.is_empty());
    let config = &platforms["matrix"];
    assert!(config.enabled);
    assert_eq!(config.token, "");
    assert_eq!(text(config, "homeserver"), "https://matrix.example.org");
    assert_eq!(text(config, "user_id"), "@bot:example.org");
    assert_eq!(text(config, "password"), "pw-from-env");
    assert!(!flag(config, "encryption"));
    assert!(!config.extra.contains_key("e2ee_mode"));
    assert!(config.home_channel.is_none());
}

#[test]
fn missing_homeserver_warns_but_credentials_still_apply() {
    let env = env_from(&[("MATRIX_ACCESS_TOKEN", "syt_test")]);
    let mut platforms = BTreeMap::new();

    let warnings = gw::apply_env_overrides(&mut platforms, &env);

    assert_eq!(warnings, vec![gw::WARN_MISSING_HOMESERVER]);
    let config = &platforms["matrix"];
    assert!(config.enabled);
    assert_eq!(config.token, "syt_test");
    assert_eq!(text(config, "homeserver"), "");
}

#[test]
fn e2ee_mode_is_normalized_and_enables_encryption() {
    let env = env_from(&[
        ("MATRIX_ACCESS_TOKEN", "syt_test"),
        ("MATRIX_HOMESERVER", "https://matrix.example.org"),
        ("MATRIX_E2EE_MODE", "  OPTIONAL "),
        ("MATRIX_DEVICE_ID", "HERMES_BOT"),
    ]);
    let mut platforms = BTreeMap::new();

    gw::apply_env_overrides(&mut platforms, &env);

    let config = &platforms["matrix"];
    assert!(flag(config, "encryption"));
    assert_eq!(text(config, "e2ee_mode"), "optional");
    assert_eq!(text(config, "device_id"), "HERMES_BOT");
}

#[test]
fn every_encryption_mode_token_enables_encryption() {
    for mode in ["required", "require", "optional", "prefer", "preferred"] {
        let env = env_from(&[("MATRIX_PASSWORD", "pw"), ("MATRIX_E2EE_MODE", mode)]);
        let mut platforms = BTreeMap::new();

        gw::apply_env_overrides(&mut platforms, &env);

        let config = &platforms["matrix"];
        assert!(flag(config, "encryption"), "mode {mode}");
        assert_eq!(text(config, "e2ee_mode"), mode);
    }
}

#[test]
fn truthy_encryption_flag_wins_with_unrecognized_mode() {
    let env = env_from(&[
        ("MATRIX_ACCESS_TOKEN", "syt_test"),
        ("MATRIX_E2EE_MODE", "OFF"),
        ("MATRIX_ENCRYPTION", " YeS "),
    ]);
    let mut platforms = BTreeMap::new();

    gw::apply_env_overrides(&mut platforms, &env);

    let config = &platforms["matrix"];
    assert!(flag(config, "encryption"));
    assert_eq!(text(config, "e2ee_mode"), "off");
}

#[test]
fn home_room_sets_channel_with_default_name_and_no_blank_thread() {
    let env = env_from(&[
        ("MATRIX_ACCESS_TOKEN", "syt_test"),
        ("MATRIX_HOMESERVER", "https://matrix.example.org"),
        ("MATRIX_HOME_ROOM", "!room123:example.org"),
        ("MATRIX_HOME_ROOM_THREAD_ID", "   "),
    ]);
    let mut platforms = BTreeMap::new();

    gw::apply_env_overrides(&mut platforms, &env);

    let home = platforms["matrix"].home_channel.as_ref().unwrap();
    assert_eq!(home.platform, "matrix");
    assert_eq!(home.chat_id, "!room123:example.org");
    assert_eq!(home.name, "Home");
    assert_eq!(home.thread_id, None);
}

#[test]
fn home_step_never_creates_a_platform_entry() {
    let env = env_from(&[
        ("MATRIX_HOME_ROOM", "!room123:example.org"),
        ("MATRIX_HOME_ROOM_NAME", "Bot Room"),
    ]);
    let mut platforms = BTreeMap::new();

    gw::apply_env_overrides(&mut platforms, &env);

    assert!(platforms.is_empty());
}

#[test]
fn explicit_disable_keeps_platform_off_but_still_writes_env_fields() {
    let env = env_from(&[
        ("MATRIX_ACCESS_TOKEN", "syt_test"),
        ("MATRIX_HOMESERVER", "https://matrix.example.org"),
        ("MATRIX_HOME_ROOM", "!room123:example.org"),
        ("MATRIX_HOME_ROOM_NAME", "Bot Room"),
    ]);
    let mut platforms = BTreeMap::new();
    platforms.insert(
        "matrix".to_owned(),
        gw::PlatformConfig {
            explicitly_disabled: true,
            ..Default::default()
        },
    );

    let warnings = gw::apply_env_overrides(&mut platforms, &env);

    assert!(warnings.is_empty());
    let config = &platforms["matrix"];
    assert!(!config.enabled);
    assert_eq!(config.token, "syt_test");
    assert_eq!(text(config, "homeserver"), "https://matrix.example.org");
    let home = config.home_channel.as_ref().unwrap();
    assert_eq!(home.name, "Bot Room");
}
