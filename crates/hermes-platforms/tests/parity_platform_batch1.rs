//! Rust parity coverage for batch-1 platform rows.
//!
//! Mirrors:
//! - `tests/gateway/test_matrix_socks_fallback_proxy_secret.py` @ a6d60ed
//! - `tests/gateway/test_telegram_dice.py` @ a6d60ed
//! - `tests/plugins/platforms/test_live_allowlist_edits.py` @ a6d60ed
//!   (the Telegram allow_from / allowed_chats / topics / env-precedence /
//!   per-profile / unchanged-file / failed-read cases)
//!
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use hermes_platforms::platforms::matrix_session_proxy::{
    describe_proxy_error, env_proxy_for_redaction, matrix_redaction_proxy, matrix_session_config,
    whoami_failure_log,
};
use hermes_platforms::platforms::telegram_dice::{
    handle_dice_message, Dice, DiceGate, DiceOutcome, DiceUpdate,
};
use hermes_platforms::platforms::telegram_live_gates::{env_allowlist_decision, LiveGates};

// ---- row 4: Matrix SOCKS fallback + whoami secret ------------------------

const PASSWORD: &str = "MatrixQzxPassword";

#[test]
fn whoami_failure_through_env_proxy_after_socks_fallback_hides_its_secret() {
    let socks_proxy = "socks5://127.0.0.1:1080";
    let env_proxy = format!("http://127.0.0.1:{PASSWORD}#x@127.0.0.1:1");
    let get = |key: &str| -> Option<String> {
        match key.to_ascii_lowercase().as_str() {
            "matrix_proxy" => Some(socks_proxy.to_string()),
            "https_proxy" => Some(env_proxy.clone()),
            _ => None,
        }
    };

    // aiohttp_socks missing: the session ignores the SOCKS MATRIX_PROXY but
    // trusts the environment and dials HTTPS_PROXY.
    let session = matrix_session_config(Some(socks_proxy), false, true);
    assert!(session.trust_env);
    assert_eq!(session.explicit_proxy, None);

    let redaction_proxy = matrix_redaction_proxy(
        Some(socks_proxy),
        Some("https://127.0.0.1:1"),
        false,
        true,
        &get,
    );
    assert_eq!(redaction_proxy.as_deref(), Some(env_proxy.as_str()));

    // The real adapter passes describe_proxy_error's output to the logger;
    // the transport's raw error text is not used when the proxy hides parts.
    let raw_error = format!("ClientConnectorError: cannot connect to {env_proxy}");
    let log = whoami_failure_log(
        "ClientConnectorError",
        &raw_error,
        redaction_proxy.as_deref(),
    );
    assert!(log.contains("whoami failed"), "{log}");
    assert!(!log.contains("Qzx"), "{log}");
    assert!(describe_proxy_error("ClientConnectorError", redaction_proxy.as_deref()).is_some());
}

#[test]
fn configured_proxy_is_used_when_its_connector_is_available() {
    let get = |_key: &str| -> Option<String> { None };
    let socks = "socks5://127.0.0.1:1080";
    assert_eq!(
        matrix_redaction_proxy(Some(socks), None, true, true, &get).as_deref(),
        Some(socks)
    );
    let session = matrix_session_config(Some(socks), true, false);
    assert_eq!(session.explicit_proxy.as_deref(), Some(socks));
    assert!(!session.trust_env);
}

#[test]
fn no_trust_env_never_redacts_against_the_environment() {
    let get = |key: &str| -> Option<String> {
        match key.to_ascii_lowercase().as_str() {
            "https_proxy" => Some("http://127.0.0.1:secret@127.0.0.1:1".to_string()),
            _ => None,
        }
    };
    assert_eq!(env_proxy_for_redaction(&[], false, &get), None);
    assert_eq!(matrix_redaction_proxy(None, None, false, false, &get), None);
}

#[test]
fn no_proxy_bypass_keeps_the_transport_error_text() {
    let get = |key: &str| -> Option<String> {
        match key {
            "https_proxy" => Some("http://127.0.0.1:8080".to_string()),
            "NO_PROXY" => Some("*".to_string()),
            _ => None,
        }
    };
    assert_eq!(
        env_proxy_for_redaction(&["https://127.0.0.1:1"], true, &get),
        None
    );
}

// ---- row 8: Telegram dice ------------------------------------------------

fn dice_update() -> DiceUpdate {
    DiceUpdate {
        update_id: 3003,
        dice: Some(Dice {
            face: "🎲".to_string(),
            value: 4,
        }),
    }
}

#[test]
fn dice_follows_group_gate() {
    for (require_mention, delivered) in [(false, true), (true, false)] {
        let gate = DiceGate {
            authorized: true,
            proceed: !require_mention,
            observe_unmentioned: false,
        };
        match handle_dice_message(&dice_update(), gate) {
            DiceOutcome::Delivered { update_id, text } => {
                assert!(delivered, "require_mention={require_mention}");
                assert_eq!(update_id, 3003);
                assert!(text.contains("🎲 rolled 4"), "{text}");
            }
            DiceOutcome::Dropped => assert!(!delivered, "require_mention={require_mention}"),
            other => panic!("unexpected dice outcome: {other:?}"),
        }
    }
}

#[test]
fn observed_dice_keeps_its_roll_without_a_turn() {
    let gate = DiceGate {
        authorized: true,
        proceed: false,
        observe_unmentioned: true,
    };
    match handle_dice_message(&dice_update(), gate) {
        DiceOutcome::Observed { update_id, text } => {
            assert_eq!(update_id, 3003);
            assert_eq!(text, "[The user sent a Telegram dice: 🎲 rolled 4.]");
        }
        other => panic!("observed dice must not start a turn: {other:?}"),
    }
}

#[test]
fn blocked_and_empty_updates_have_no_outcome() {
    let blocked = DiceGate {
        authorized: false,
        proceed: true,
        observe_unmentioned: true,
    };
    assert_eq!(
        handle_dice_message(&dice_update(), blocked),
        DiceOutcome::Blocked
    );
    let empty = DiceUpdate {
        update_id: 3004,
        dice: None,
    };
    assert_eq!(
        handle_dice_message(
            &empty,
            DiceGate {
                authorized: true,
                proceed: true,
                observe_unmentioned: true,
            }
        ),
        DiceOutcome::NoDice
    );
}

// ---- row 10: Telegram live allowlist edits -------------------------------

static NEXT_HOME: AtomicU64 = AtomicU64::new(0);

fn profile_home(tag: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "hbb-live-gates-{}-{tag}-{}",
        std::process::id(),
        NEXT_HOME.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn write_config(home: &Path, telegram_block: &str) {
    let body = format!("platforms:\n  telegram:\n    enabled: true\ntelegram:\n{telegram_block}");
    std::fs::write(home.join("config.yaml"), body).unwrap();
}

fn no_env(_key: &str) -> Option<String> {
    None
}

#[test]
fn telegram_allow_from_edit_applies_to_the_next_message() {
    let home = profile_home("allow-from");
    write_config(&home, "  allow_from:\n  - '222'\n  - '111'\n");
    let mut gates = LiveGates::at_connect(&home).unwrap();
    assert!(gates.is_user_authorized("222", &no_env));

    write_config(&home, "  allow_from:\n  - '111'\n");
    assert!(gates.refresh().unwrap());
    assert!(!gates.is_user_authorized("222", &no_env));
    assert!(gates.is_user_authorized("111", &no_env));
    assert_eq!(
        gates
            .sets()
            .allow_from
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["111"]
    );

    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn operator_env_still_beats_the_edited_yaml() {
    let home = profile_home("env-precedence");
    write_config(&home, "  allow_from: ['222', '111']\n");
    let mut gates = LiveGates::at_connect(&home).unwrap();
    write_config(&home, "  allow_from: ['111']\n");
    assert!(gates.refresh().unwrap());

    let get = |key: &str| -> Option<String> {
        if key == "TELEGRAM_ALLOWED_USERS" {
            Some("222".to_string())
        } else {
            None
        }
    };
    assert!(gates.is_user_authorized("222", &get));
    assert!(!gates.is_user_authorized("111", &get));
    assert_eq!(env_allowlist_decision("222", &get), Some(true));
    assert_eq!(env_allowlist_decision("111", &get), Some(false));
    assert_eq!(env_allowlist_decision("111", &no_env), None);

    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn a_command_in_a_newly_allowed_chat_is_processed() {
    let home = profile_home("allowed-chats");
    write_config(
        &home,
        "  allowed_chats: ['-100']\n  require_mention: false\n",
    );
    let mut gates = LiveGates::at_connect(&home).unwrap();
    assert!(!gates.sets().allowed_chats.contains("-200"));

    write_config(
        &home,
        "  allowed_chats: ['-100', '-200']\n  require_mention: false\n",
    );
    assert!(gates.refresh().unwrap());
    assert!(gates.sets().allowed_chats.contains("-200"));

    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn topic_and_bot_gates_follow_an_edit() {
    let home = profile_home("topics");
    write_config(&home, "  allowed_topics: ['5']\n  allow_bots: all\n");
    let mut gates = LiveGates::at_connect(&home).unwrap();
    assert_eq!(
        gates
            .sets()
            .allowed_topics
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["5"]
    );
    assert_eq!(gates.sets().allow_bots.as_deref(), Some("all"));

    write_config(&home, "  allowed_topics: ['5', '6']\n  allow_bots: none\n");
    assert!(gates.refresh().unwrap());
    assert_eq!(
        gates
            .sets()
            .allowed_topics
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["5", "6"]
    );
    assert_eq!(gates.sets().allow_bots.as_deref(), Some("none"));

    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn multiplexed_profiles_refresh_only_their_own_lists() {
    let home_a = profile_home("multi-a");
    let home_b = profile_home("multi-b");
    write_config(&home_a, "  allow_from: ['111']\n");
    write_config(&home_b, "  allow_from: ['222']\n");
    let mut a = LiveGates::at_connect(&home_a).unwrap();
    let mut b = LiveGates::at_connect(&home_b).unwrap();

    write_config(&home_a, "  allow_from: ['333']\n");
    assert!(a.refresh().unwrap());
    assert!(!b.refresh().unwrap());
    assert!(a.is_user_authorized("333", &no_env));
    assert!(!a.is_user_authorized("111", &no_env));
    assert!(b.is_user_authorized("222", &no_env));

    std::fs::remove_dir_all(&home_a).unwrap();
    std::fs::remove_dir_all(&home_b).unwrap();
}

#[test]
fn unchanged_config_costs_no_reload() {
    let home = profile_home("unchanged");
    write_config(&home, "  allow_from: ['111']\n");
    let mut gates = LiveGates::at_connect(&home).unwrap();
    assert_eq!(gates.reloads(), 1);
    for _ in 0..50 {
        assert!(!gates.refresh().unwrap());
    }
    assert_eq!(gates.reloads(), 1);

    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn unreadable_edit_keeps_the_last_good_lists() {
    let home = profile_home("unreadable");
    write_config(&home, "  allow_from: ['111']\n");
    let mut gates = LiveGates::at_connect(&home).unwrap();
    std::fs::remove_file(home.join("config.yaml")).unwrap();
    assert!(gates.refresh().is_err());
    assert!(gates.is_user_authorized("111", &no_env));
    assert!(!gates.is_user_authorized("999", &no_env));
    assert_eq!(gates.reloads(), 1);

    std::fs::remove_dir_all(&home).unwrap();
}
