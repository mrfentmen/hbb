//! Upstream-derived parity tests for the `gateway.run_adapters` policy layer
//! @ a6d60ed. Sources: `tests/gateway/test_startup_connect_parallel.py`,
//! `test_launch_profile_scope_fallback.py`, `test_multiplex_adapter_registry.py`,
//! `test_multiplex_unserved_shared_ingress.py`.
//! Executable check deferred to CI (RULES §0.1).

use std::collections::BTreeSet;
use std::path::PathBuf;

use hermes_gateway::run_adapters::{
    adapter_disconnect_timeout_secs, credential_claim, default_owns_platform,
    duplicate_claim_refusal, env_timeout_override, listener_claim, max_boot_timeout_platform,
    note_unserved_secondary_platform, platform_connect_timeout_secs, platform_token_env_name,
    routed_runtime_home, scope_choice, supervised_backoff, unserved_shared_ingress_warnings, Claim,
    ProfileHome, ScopeChoice, ADAPTER_DISCONNECT_TIMEOUT_SECS_DEFAULT,
    PLATFORM_CONNECT_TIMEOUT_SECS_DEFAULT, TELEGRAM_INITIAL_CONNECT_TIMEOUT_SECS_DEFAULT,
    UNRESOLVED_PROFILE_HOME,
};

#[test]
fn env_timeout_override_parses_non_negative_float() {
    let env = |_name: &str| Some("12.5".to_owned());
    assert_eq!(env_timeout_override("X", env), Some(12.5));

    let env = |_name: &str| Some("-3".to_owned());
    assert_eq!(env_timeout_override("X", env), Some(0.0));

    let env = |_name: &str| Some("  ".to_owned());
    assert_eq!(env_timeout_override("X", env), None);

    let env = |_name: &str| None;
    assert_eq!(env_timeout_override("X", env), None);

    let env = |_name: &str| Some("nonsense".to_owned());
    assert_eq!(env_timeout_override("X", env), None);
}

#[test]
fn telegram_cold_start_budget_is_capped_and_override_wins() {
    let telegram = "telegram";
    let initial = platform_connect_timeout_secs(Some(telegram), true, None);
    let full = platform_connect_timeout_secs(Some(telegram), false, None);
    assert!(initial < full);
    assert!(initial <= 60.0);
    assert_eq!(initial, TELEGRAM_INITIAL_CONNECT_TIMEOUT_SECS_DEFAULT);

    let discord_initial = platform_connect_timeout_secs(Some("discord"), true, None);
    assert_eq!(discord_initial, PLATFORM_CONNECT_TIMEOUT_SECS_DEFAULT);
    assert_eq!(
        discord_initial,
        platform_connect_timeout_secs(Some("discord"), false, None)
    );
    assert_eq!(
        platform_connect_timeout_secs(Some(telegram), true, Some(12.0)),
        12.0
    );
}

#[test]
fn disconnect_timeout_default_and_override() {
    assert_eq!(
        adapter_disconnect_timeout_secs(None),
        ADAPTER_DISCONNECT_TIMEOUT_SECS_DEFAULT
    );
    assert_eq!(adapter_disconnect_timeout_secs(Some(9.0)), 9.0);
}

#[test]
fn supervised_backoff_is_capped_exponential() {
    let expected = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 60.0];
    for (attempt, secs) in expected.iter().enumerate() {
        assert_eq!(supervised_backoff(attempt as i64), *secs);
    }
    assert_eq!(supervised_backoff(100), 60.0);
    assert_eq!(supervised_backoff(-1), 0.5);
}

#[test]
fn boot_deadline_uses_largest_initial_budget_and_first_wins_ties() {
    let budget = |platform: &str| platform_connect_timeout_secs(Some(platform), true, None);
    assert_eq!(
        max_boot_timeout_platform(["discord", "telegram"], budget),
        Some("telegram")
    );
    let empty: [&str; 0] = [];
    assert_eq!(max_boot_timeout_platform(empty, budget), None);
    let tie = |_platform: &str| 30.0;
    assert_eq!(
        max_boot_timeout_platform(["first", "second"], tie),
        Some("first")
    );
}

#[test]
fn default_owns_platform_from_live_or_failed_sets() {
    let live = BTreeSet::from(["relay".to_owned()]);
    let failed = BTreeSet::from(["photon".to_owned()]);
    assert!(default_owns_platform("relay", &live, &failed));
    assert!(default_owns_platform("photon", &live, &failed));
    assert!(!default_owns_platform("whatsapp", &live, &failed));
}

#[test]
fn unserved_warnings_skip_whatsapp_and_default_owned_platforms() {
    let noted = vec![
        ("work".to_owned(), "photon".to_owned()),
        ("review".to_owned(), "photon".to_owned()),
        ("work".to_owned(), "whatsapp".to_owned()),
        ("work".to_owned(), "relay".to_owned()),
    ];
    let warnings = unserved_shared_ingress_warnings(&noted, |platform| platform == "relay");
    assert_eq!(warnings.len(), 1);
    assert_eq!(
        warnings[0],
        "photon is enabled in profile(s) review, work but not on the default profile — the platform is not being served. Under multiplex photon is shared ingress: enable and configure it on the default profile, or disable it in those profiles."
    );
}

#[test]
fn duplicate_claim_refusal_names_env_sources_and_hides_listener_details() {
    let status = duplicate_claim_refusal(
        Some("default"),
        "telegram",
        "reviewer",
        "credential",
        Some("env TELEGRAM_BOT_TOKEN"),
        Some("profiles/reviewer/.env"),
    )
    .unwrap();
    assert_eq!(status.key, "reviewer:telegram");
    assert_eq!(status.error_code, "duplicate_credential");
    assert_eq!(status.platform_state, "fatal");
    assert!(status
        .error_message
        .contains("default (env TELEGRAM_BOT_TOKEN)"));
    assert!(status
        .error_message
        .contains("reviewer (profiles/reviewer/.env)"));

    let listener = duplicate_claim_refusal(
        Some("default"),
        "photon",
        "reviewer",
        "listener",
        None,
        None,
    )
    .unwrap();
    assert_eq!(listener.error_code, "duplicate_listener");
    assert!(!listener.error_message.contains("127.0.0.1"));
    assert!(!listener.error_message.contains("8789"));

    assert!(
        duplicate_claim_refusal(None, "telegram", "reviewer", "credential", None, None,).is_none()
    );
}

#[test]
fn unserved_platform_status_dedups_and_fails_closed() {
    let mut noted = BTreeSet::new();
    let status =
        note_unserved_secondary_platform(&mut noted, "work", "whatsapp", |_| false).unwrap();
    assert_eq!(status.key, "work:whatsapp");
    assert_eq!(status.error_code, "whatsapp_unpaired");
    assert!(note_unserved_secondary_platform(&mut noted, "work", "whatsapp", |_| false).is_none());

    let mut default_owned = BTreeSet::new();
    assert!(
        note_unserved_secondary_platform(&mut default_owned, "work", "relay", |_| true).is_none(),
        "default-owned shared ingress serves the secondary"
    );
    let mut unserved = BTreeSet::new();
    let status =
        note_unserved_secondary_platform(&mut unserved, "work", "relay", |_| false).unwrap();
    assert_eq!(status.error_code, "multiplex_shared_ingress");
    assert_eq!(status.platform_state, "disabled");
}

#[test]
fn listener_claim_is_photon_bind_and_port_only() {
    let claim = listener_claim("photon", Some(" 127.0.0.1 "), Some("8789")).unwrap();
    assert_eq!(
        claim,
        Claim::Listener {
            platform: "photon".to_owned(),
            bind: "127.0.0.1".to_owned(),
            port: 8789,
        }
    );
    assert!(listener_claim("telegram", Some("127.0.0.1"), Some("8789")).is_none());
    assert!(listener_claim("photon", Some("  "), Some("8789")).is_none());
    assert!(listener_claim("photon", Some("127.0.0.1"), Some("bad")).is_none());
}

#[test]
fn credential_claim_uses_injected_fingerprint() {
    assert_eq!(
        credential_claim("telegram", Some("abc123".to_owned())),
        Some(Claim::Credential {
            platform: "telegram".to_owned(),
            fingerprint: "abc123".to_owned(),
        })
    );
    assert_eq!(credential_claim("telegram", None), None);
}

#[test]
fn profile_home_sentinel_is_not_launch() {
    assert_ne!(UNRESOLVED_PROFILE_HOME, ProfileHome::Launch);
    assert_eq!(scope_choice(&UNRESOLVED_PROFILE_HOME), ScopeChoice::Null);
    assert_eq!(scope_choice(&ProfileHome::Launch), ScopeChoice::Launch);
    assert_eq!(
        scope_choice(&ProfileHome::Path(PathBuf::from("/profiles/work"))),
        ScopeChoice::Profile
    );
}

#[test]
fn routed_runtime_home_fails_closed_for_unresolved_home() {
    let home = ProfileHome::Path(PathBuf::from("/profiles/work"));
    assert_eq!(routed_runtime_home(None, home.clone()), home);
    assert_eq!(
        routed_runtime_home(
            Some(PathBuf::from("/runtime/other")),
            UNRESOLVED_PROFILE_HOME
        ),
        UNRESOLVED_PROFILE_HOME
    );
    assert_eq!(
        routed_runtime_home(Some(PathBuf::from("/runtime/work")), home),
        ProfileHome::Path(PathBuf::from("/runtime/work"))
    );
}

#[test]
fn token_env_names_match_config_map() {
    assert_eq!(
        platform_token_env_name("telegram"),
        Some("TELEGRAM_BOT_TOKEN")
    );
    assert_eq!(
        platform_token_env_name("discord"),
        Some("DISCORD_BOT_TOKEN")
    );
    assert_eq!(platform_token_env_name("slack"), Some("SLACK_BOT_TOKEN"));
    assert_eq!(
        platform_token_env_name("mattermost"),
        Some("MATTERMOST_TOKEN")
    );
    assert_eq!(
        platform_token_env_name("matrix"),
        Some("MATRIX_ACCESS_TOKEN")
    );
    assert_eq!(platform_token_env_name("photon"), None);
}
