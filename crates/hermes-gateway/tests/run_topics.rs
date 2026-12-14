//! Parity tests for `gateway/run_topics.py` @ a6d60ed.
//! Cover the side-effect-free contracts: title sanitization, topic predicates,
//! profile-scoped cooldown keys/debounce, publication fence, and Discord lane
//! detection. Adapter-bound async flows stay with the gateway runtime.

use std::time::{Duration, Instant};

use hermes_gateway::run_topics::{
    collapse_title, is_discord_auto_thread_lane, is_relay_discord_channel_lane,
    is_telegram_dm, is_telegram_topic_lane, is_telegram_topic_root_lobby,
    relay_auto_thread_info, sanitize_discord_thread_title, sanitize_telegram_topic_title,
    telegram_topic_cooldown_key, telegram_topic_key, telegram_topic_profile_name, CooldownTracker,
    TopicPublications, TopicSource,
};

fn source() -> TopicSource {
    TopicSource {
        platform: "telegram".to_owned(),
        chat_type: "dm".to_owned(),
        chat_id: "-1001".to_owned(),
        thread_id: "17585".to_owned(),
        user_id: "42".to_owned(),
        profile: String::new(),
        topic_mode_enabled: true,
        detached_route: false,
        auto_thread_created: false,
        auto_thread_initial_name: String::new(),
        delivered_via_upstream_relay: false,
        prospective_thread_id: String::new(),
    }
}

#[test]
fn collapse_title_normalizes_whitespace_and_falls_back() {
    assert_eq!(collapse_title("  hello\t\nworld  ", "Untitled"), "hello world");
    assert_eq!(collapse_title("   ", "Untitled"), "Untitled");
}

#[test]
fn telegram_title_keeps_120_codepoints_and_truncates_past_it() {
    let within = "x".repeat(120);
    assert_eq!(sanitize_telegram_topic_title(&within, "Untitled"), within);
    let over = "x".repeat(121);
    let result = sanitize_telegram_topic_title(&over, "Untitled");
    assert_eq!(result.chars().count(), 120);
    assert_eq!(&result[117..], "...");
}

#[test]
fn discord_title_counts_utf16_units_and_never_splits_an_emoji() {
    let within = "🎉".repeat(40);
    assert_eq!(utf16_len(&within), 80);
    assert_eq!(sanitize_discord_thread_title(&within, "Untitled"), within);

    let over = "🎉".repeat(41);
    let result = sanitize_discord_thread_title(&over, "Untitled");
    assert_eq!(result, format!("{}...", "🎉".repeat(38)));
    assert_eq!(utf16_len(&result), 79);
}

fn utf16_len(value: &str) -> usize {
    value.encode_utf16().count()
}

#[test]
fn telegram_topic_shape_predicates() {
    let mut src = source();
    assert!(is_telegram_dm(&src));
    assert!(is_telegram_topic_lane(&src));
    assert!(!is_telegram_topic_root_lobby(&src));

    src.thread_id = "1".to_owned();
    assert!(is_telegram_topic_root_lobby(&src));
    assert!(!is_telegram_topic_lane(&src));

    src.thread_id = "17585".to_owned();
    src.topic_mode_enabled = false;
    assert!(!is_telegram_topic_lane(&src));
    assert!(!is_telegram_topic_root_lobby(&src));

    src.topic_mode_enabled = true;
    src.detached_route = true;
    assert!(!is_telegram_topic_lane(&src));
}

#[test]
fn profile_name_and_cooldown_key_use_the_routed_profile() {
    let mut src = source();
    assert_eq!(telegram_topic_profile_name(&src), "default");
    assert_eq!(
        telegram_topic_cooldown_key(&src).as_deref(),
        Some("default:-1001")
    );

    src.profile = "  work ".to_owned();
    assert_eq!(telegram_topic_profile_name(&src), "work");
    assert_eq!(telegram_topic_cooldown_key(&src).as_deref(), Some("work:-1001"));

    src.chat_id.clear();
    assert_eq!(telegram_topic_cooldown_key(&src), None);
}

#[test]
fn cooldown_debounces_per_key_and_window() {
    let base = Instant::now();
    let key = Some("work:-1001");
    let mut tracker = CooldownTracker::default();
    assert!(tracker.elapsed_at(key, Duration::from_secs(30), base));
    assert!(!tracker.elapsed_at(key, Duration::from_secs(30), base));
    assert!(!tracker.elapsed_at(key, Duration::from_secs(30), base + Duration::from_secs(29)));
    assert!(tracker.elapsed_at(key, Duration::from_secs(30), base + Duration::from_secs(30)));
    // An empty chat id has no key and is never debounced.
    assert!(tracker.elapsed_at(None, Duration::from_secs(30), base));
}

#[test]
fn publication_token_sees_in_flight_and_finished_switches() {
    let mut publications = TopicPublications::default();
    let topic = telegram_topic_key(&source());
    assert_eq!(publications.token(&topic), (0, 0));
    assert!(!publications.moved(&topic, (0, 0)));

    publications.begin(&topic);
    assert_eq!(publications.token(&topic), (1, 1));
    assert!(publications.moved(&topic, (0, 0)));

    publications.end(&topic);
    assert_eq!(publications.token(&topic), (0, 1));
    assert!(publications.moved(&topic, (1, 0)));
    assert!(!publications.moved(&topic, (0, 1)));
}

#[test]
fn discord_auto_thread_and_relay_channel_lanes() {
    let mut src = source();
    src.platform = "discord".to_owned();
    src.chat_type = "thread".to_owned();
    src.thread_id = "999".to_owned();
    assert!(!is_discord_auto_thread_lane(&src));
    src.auto_thread_created = true;
    src.auto_thread_initial_name = "Initial words".to_owned();
    assert!(is_discord_auto_thread_lane(&src));

    let mut channel = source();
    channel.platform = "discord".to_owned();
    channel.chat_type = "group".to_owned();
    channel.thread_id.clear();
    assert!(!is_relay_discord_channel_lane(&channel));
    channel.delivered_via_upstream_relay = true;
    assert!(is_relay_discord_channel_lane(&channel));
}

#[test]
fn relay_prospective_thread_id_is_reported_with_empty_initial_name() {
    let mut src = source();
    src.platform = "discord".to_owned();
    src.delivered_via_upstream_relay = true;
    assert_eq!(relay_auto_thread_info(&src), None);
    src.prospective_thread_id = "thread-123".to_owned();
    assert_eq!(
        relay_auto_thread_info(&src),
        Some(("thread-123".to_owned(), String::new()))
    );
}
