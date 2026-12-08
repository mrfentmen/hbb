//! Behavior contract for the port of `plugins/platforms/telegram/telegram_live_gates.py`.
//! Real config.yaml files are written to a scratch home; the only env writes are scoped
//! to the test that owns them, so the executable check deferred to CI needs no services.

use hermes_platforms::telegram_live_gates::{
    env_allowlist_decision, platform_gate_env, refresh_telegram_gates, TelegramLiveGates,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

const ALLOWED_USERS_ENV: &str = "TELEGRAM_ALLOWED_USERS";

static ENV_LOCK: Mutex<()> = Mutex::new(());
static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

fn with_env(value: Option<&str>, run: impl FnOnce()) {
    let _guard = ENV_LOCK.lock().unwrap();
    let previous = env::var_os(ALLOWED_USERS_ENV);
    match value {
        Some(text) => env::set_var(ALLOWED_USERS_ENV, text),
        None => env::remove_var(ALLOWED_USERS_ENV),
    }
    run();
    match previous {
        Some(text) => env::set_var(ALLOWED_USERS_ENV, text),
        None => env::remove_var(ALLOWED_USERS_ENV),
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!(
            "hbb-telegram-gates-{}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn config(&self) -> PathBuf {
        self.0.join("config.yaml")
    }

    fn write(&self, text: &str) {
        fs::write(self.config(), text).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn no_allowlist_means_no_decision() {
    with_env(None, || {
        assert_eq!(platform_gate_env(ALLOWED_USERS_ENV), "");
        assert_eq!(env_allowlist_decision("111"), None);
    });
    with_env(Some("  \t  "), || {
        assert_eq!(env_allowlist_decision("111"), None);
    });
}

#[test]
fn csv_allowlist_decision_trims_entries_and_honors_star() {
    with_env(Some(" 111 , ,222 "), || {
        assert_eq!(platform_gate_env(ALLOWED_USERS_ENV), "111 , ,222");
        assert_eq!(env_allowlist_decision("111"), Some(true));
        assert_eq!(env_allowlist_decision("222"), Some(true));
        assert_eq!(env_allowlist_decision("333"), Some(false));
    });
    with_env(Some("*"), || {
        assert_eq!(env_allowlist_decision("anyone"), Some(true));
    });
}

#[test]
fn refresh_applies_edited_lists_and_costs_a_stat_when_unchanged() {
    let home = Scratch::new();
    home.write(
        "telegram:\n  allow_from:\n  - '111'\n  - '222'\n  allowed_topics: ['5']\n  allow_bots: all\n",
    );
    let mut gates = TelegramLiveGates::from_owner(home.config());
    assert_eq!(gates.extra.get("allow_from"), Some(&json!(["111", "222"])));
    assert_eq!(gates.extra.get("allow_bots"), Some(&json!("all")));
    assert!(!refresh_telegram_gates(&mut gates));

    home.write(
        "telegram:\n  allow_from: [\"111\"]\n  allowed_topics: [\"5\", \"6\"]\n  allow_bots: none\n",
    );
    assert!(refresh_telegram_gates(&mut gates));
    assert_eq!(gates.extra.get("allow_from"), Some(&json!(["111"])));
    assert_eq!(
        gates.extra.get("allowed_topics"),
        Some(&json!(["5", "6"]))
    );
    assert_eq!(gates.extra.get("allow_bots"), Some(&json!("none")));
    assert!(!refresh_telegram_gates(&mut gates));
}

#[test]
fn refresh_removes_keys_absent_from_the_edited_config() {
    let home = Scratch::new();
    home.write(
        "telegram:\n  extra:\n    group_allowed_chats: ['-100']\n    allowed_chats: ['-200']\n",
    );
    let mut gates = TelegramLiveGates::from_owner(home.config());
    assert_eq!(
        gates.extra.get("group_allowed_chats"),
        Some(&json!(["-100"]))
    );

    home.write("telegram:\n  allowed_topics: ['5']\n");
    assert!(refresh_telegram_gates(&mut gates));
    assert!(gates.extra.get("group_allowed_chats").is_none());
    assert!(gates.extra.get("allowed_chats").is_none());
    assert_eq!(gates.extra.get("allowed_topics"), Some(&json!(["5"])));
}

#[test]
fn failed_load_and_unknown_owner_keep_the_last_good_lists() {
    let home = Scratch::new();
    home.write("telegram:\n  allow_from: ['111']\n");
    let mut gates = TelegramLiveGates::from_owner(home.config());

    home.write("telegram: [unclosed\n");
    assert!(!refresh_telegram_gates(&mut gates));
    assert_eq!(gates.extra.get("allow_from"), Some(&json!(["111"])));

    home.write("telegram:\n  allow_from: ['222']\n");
    assert!(refresh_telegram_gates(&mut gates));
    assert_eq!(gates.extra.get("allow_from"), Some(&json!(["222"])));

    let mut unconnected = TelegramLiveGates::new(home.0.join("missing.yaml"), BTreeMap::new());
    assert!(!refresh_telegram_gates(&mut unconnected));
    assert!(unconnected.extra.is_empty());
}

#[test]
fn nested_platforms_block_and_json_list_literal_are_preserved() {
    let home = Scratch::new();
    home.write(
        r#"platforms:
  telegram:
    enabled: true
    allow_from: ['111', '222']
    allowed_chats: '["-100","-200"]'
"#,
    );
    let mut gates = TelegramLiveGates::from_owner(home.config());
    assert_eq!(gates.extra.get("allow_from"), Some(&json!(["111", "222"])));
    assert_eq!(
        gates.extra.get("allowed_chats"),
        Some(&json!("[\"-100\",\"-200\"]"))
    );

    home.write("platforms: {telegram: {allowed_topics: ['5'], allow_bots: none}}\n");
    assert!(refresh_telegram_gates(&mut gates));
    assert_eq!(gates.extra.get("allowed_topics"), Some(&json!(["5"])));
    assert_eq!(gates.extra.get("allow_bots"), Some(&json!("none")));
    assert!(gates.extra.get("allow_from").is_none());
}
