//! Parity for `plugins/platforms/telegram/telegram_flood_cooldown.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_telegram_flood_cooldown_restart.py`: a 429 window
//! survives a restart into a new adapter on the same profile home, is scoped to
//! its bot, and expires (or is clamped) on load. No network and no sleeping:
//! both clocks are supplied as data.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use hermes_platforms::telegram_flood_cooldown::{
    bot_id, normalize_chat_id, store_path, Now, TelegramFloodCooldown, MAX_WINDOW_SECONDS,
};

static NEXT_HOME: AtomicU64 = AtomicU64::new(0);

const START: Now = Now {
    loop_secs: 0.0,
    wall_secs: 1_700_000_000.0,
};

fn home() -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "hbb-flood-cooldown-{}-{}",
        std::process::id(),
        NEXT_HOME.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn restart_inside_a_flood_window_keeps_the_chat_quiet() {
    let home = home();
    let mut old = TelegramFloodCooldown::new(Some(home.clone()), "7001:AAA-test");

    let refused = old.record_send_flood_cooldown("4242", 200.0, START);
    assert!(!refused.success);
    assert_eq!(refused.error.as_deref(), Some("flood_control:200.0"));
    assert_eq!(refused.retry_after, Some(200.0));
    let second = old.record_send_flood_cooldown("4243", 200.0, START);
    assert!(!second.success);
    old.flush(START).unwrap();

    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join("telegram_flood_cooldown_7001.json")).unwrap())
            .unwrap();
    assert!(saved["until"]["4242"].as_f64().unwrap() > START.wall_secs);
    assert!(saved["until"]["4243"].as_f64().unwrap() > START.wall_secs);

    // The next process, same home and bot: both windows carry over, other chats do not.
    let mut fresh = TelegramFloodCooldown::new(Some(home.clone()), "7001:AAA-test");
    for chat in ["4242", "4243"] {
        let left = fresh.send_flood_cooldown_remaining(chat, START).unwrap();
        assert!(left > 0.0 && left <= MAX_WINDOW_SECONDS, "{chat}: {left}");
    }
    assert_eq!(fresh.send_flood_cooldown_remaining("999", START), None);
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn persisted_windows_are_scoped_to_their_bot_and_expire() {
    let home = home();
    let mut old = TelegramFloodCooldown::new(Some(home.clone()), "7001:AAA-test");
    old.record_send_flood_cooldown("4242", 200.0, START);
    old.flush(START).unwrap();

    let mut other_bot = TelegramFloodCooldown::new(Some(home.clone()), "7002:BBB-test");
    assert_eq!(other_bot.send_flood_cooldown_remaining("4242", START), None);

    // An expired deadline is not re-armed; a far-future one (wall-clock jump or
    // a restored copy) is clamped to the window cap.
    let store = home.join("telegram_flood_cooldown_7001.json");
    fs::write(
        &store,
        serde_json::json!({"until": {"4242": 1.0, "555": 4.0e12}}).to_string(),
    )
    .unwrap();
    let mut fresh = TelegramFloodCooldown::new(Some(home.clone()), "7001:AAA-test");
    assert_eq!(fresh.send_flood_cooldown_remaining("4242", START), None);
    let left = fresh.send_flood_cooldown_remaining("555", START).unwrap();
    assert!(left > 0.0 && left <= MAX_WINDOW_SECONDS);
    assert!((left - MAX_WINDOW_SECONDS).abs() < 1e-9);
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn wait_is_clamped_and_chat_ids_are_normalized() {
    assert_eq!(bot_id("7001:AAA-test"), Some("7001"));
    assert_eq!(bot_id("not-a-token"), None);
    assert_eq!(
        store_path(Some(Path::new("/home")), "7001:AAA-test"),
        Some(PathBuf::from("/home/telegram_flood_cooldown_7001.json"))
    );
    assert_eq!(store_path(Some(Path::new("/home")), "bad"), None);
    assert_eq!(normalize_chat_id(" 0042 "), "42");
    assert_eq!(normalize_chat_id("@channel"), "@channel");

    let mut cooldown = TelegramFloodCooldown::new(None, "7001:AAA-test");
    let low = cooldown.record_send_flood_cooldown(" 0042 ", 0.0, START);
    assert_eq!(low.error.as_deref(), Some("flood_control:0.0"));
    assert_eq!(low.retry_after, Some(0.0));
    let left = cooldown.send_flood_cooldown_remaining("42", START).unwrap();
    assert!((left - 1.0).abs() < 1e-9);

    cooldown.record_send_flood_cooldown("@channel", 9_999.0, START);
    let left = cooldown
        .send_flood_cooldown_remaining("@channel", START)
        .unwrap();
    assert!((left - MAX_WINDOW_SECONDS).abs() < 1e-9);

    let later = Now {
        loop_secs: 301.0,
        wall_secs: START.wall_secs + 301.0,
    };
    assert_eq!(cooldown.send_flood_cooldown_remaining("42", later), None);
}
