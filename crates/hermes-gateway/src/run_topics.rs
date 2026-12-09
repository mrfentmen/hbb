//! Pure topic contracts from `gateway/run_topics.py` @ a6d60ed.
//!
//! The upstream mixin's adapter calls, session-store reads and async topic
//! switches need runtime seams this crate does not own. This module ports the
//! side-effect-free decisions those flows use: DM/lane predicates, cooldown
//! keys and debounce, publication tokens, and title sanitization. Localized
//! strings and the storage/adapter paths remain with the gateway runtime.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// `GatewayRunner._TELEGRAM_GENERAL_TOPIC_IDS` (`gateway/run.py:3437`).
pub const TELEGRAM_GENERAL_TOPIC_IDS: [&str; 2] = ["", "1"];
/// `GatewayRunner._TELEGRAM_LOBBY_REMINDER_COOLDOWN_S` (`run.py:3438`).
pub const TELEGRAM_LOBBY_REMINDER_COOLDOWN_S: Duration = Duration::from_secs(30);
/// `GatewayRunner._TELEGRAM_CAPABILITY_HINT_COOLDOWN_S` (`run.py:3534`).
pub const TELEGRAM_CAPABILITY_HINT_COOLDOWN_S: Duration = Duration::from_secs(300);
/// Telegram topic-name cap from `_sanitize_telegram_topic_title` (run_topics.py:438).
pub const TELEGRAM_TITLE_LIMIT: usize = 120;
/// Discord thread-title UTF-16 cap from `_sanitize_discord_thread_title` (run_topics.py:443).
pub const DISCORD_TITLE_UTF16_LIMIT: usize = 80;

/// The source fields the topic predicates read. Callers fill this from the
/// live event; no field is defaulted or guessed here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicSource {
    pub platform: String,
    pub chat_type: String,
    pub chat_id: String,
    pub thread_id: String,
    pub user_id: String,
    pub profile: String,
    pub topic_mode_enabled: bool,
    /// `detached_route_of(source) is None` — conversations the chat moved past
    /// never heal or rename a topic binding.
    pub detached_route: bool,
    pub auto_thread_created: bool,
    pub auto_thread_initial_name: String,
    pub delivered_via_upstream_relay: bool,
    pub prospective_thread_id: String,
}

/// `_collapse_title` (run_topics.py:46). The caller supplies the localized
/// default title; this crate has no i18n catalog.
pub fn collapse_title(title: &str, default_title: &str) -> String {
    let collapsed = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        default_title.to_owned()
    } else {
        collapsed
    }
}

/// `utf16_len` (`gateway/platforms/base.py:230`).
pub fn utf16_len(value: &str) -> usize {
    value.encode_utf16().count()
}

/// `_prefix_within_utf16_limit` (`gateway/platforms/base.py:259`).
pub fn prefix_within_utf16_limit(value: &str, limit: usize) -> &str {
    let mut units = 0;
    let mut end = 0;
    for (index, ch) in value.char_indices() {
        let cost = ch.len_utf16();
        if units + cost > limit {
            break;
        }
        units += cost;
        end = index + ch.len_utf8();
    }
    &value[..end]
}

/// `_sanitize_telegram_topic_title` (run_topics.py:438).
pub fn sanitize_telegram_topic_title(title: &str, default_title: &str) -> String {
    let cleaned = collapse_title(title, default_title);
    if cleaned.chars().count() <= TELEGRAM_TITLE_LIMIT {
        return cleaned;
    }
    let head: String = cleaned.chars().take(TELEGRAM_TITLE_LIMIT - 3).collect();
    format!("{}...", head.trim_end())
}

/// `_sanitize_discord_thread_title` (run_topics.py:443).
pub fn sanitize_discord_thread_title(title: &str, default_title: &str) -> String {
    let cleaned = collapse_title(title, default_title);
    if utf16_len(&cleaned) <= DISCORD_TITLE_UTF16_LIMIT {
        return cleaned;
    }
    let head = prefix_within_utf16_limit(&cleaned, DISCORD_TITLE_UTF16_LIMIT - 3);
    format!("{}...", head.trim_end())
}

/// `_telegram_topic_profile_name` (run_topics.py:56).
pub fn telegram_topic_profile_name(source: &TopicSource) -> &str {
    let profile = source.profile.trim();
    if profile.is_empty() {
        "default"
    } else {
        profile
    }
}

/// `_is_telegram_dm` (run_topics.py:69).
pub fn is_telegram_dm(source: &TopicSource) -> bool {
    source.platform == "telegram" && source.chat_type == "dm"
}

/// `_is_telegram_topic_root_lobby` (run_topics.py:89).
pub fn is_telegram_topic_root_lobby(source: &TopicSource) -> bool {
    is_telegram_dm(source)
        && source.topic_mode_enabled
        && TELEGRAM_GENERAL_TOPIC_IDS.contains(&source.thread_id.as_str())
}

/// `_is_telegram_topic_lane` (run_topics.py:96).
pub fn is_telegram_topic_lane(source: &TopicSource) -> bool {
    !source.detached_route
        && is_telegram_dm(source)
        && source.topic_mode_enabled
        && !source.thread_id.is_empty()
        && !TELEGRAM_GENERAL_TOPIC_IDS.contains(&source.thread_id.as_str())
}

/// `_telegram_topic_cooldown_key` (run_topics.py:108).
pub fn telegram_topic_cooldown_key(source: &TopicSource) -> Option<String> {
    if source.chat_id.is_empty() {
        None
    } else {
        Some(format!(
            "{}:{}",
            telegram_topic_profile_name(source),
            source.chat_id
        ))
    }
}

/// `_telegram_topic_key` (run_topics.py:186).
pub fn telegram_topic_key(source: &TopicSource) -> (String, String) {
    (source.chat_id.clone(), source.thread_id.clone())
}

/// `_is_discord_auto_thread_lane` (run_topics.py:451).
pub fn is_discord_auto_thread_lane(source: &TopicSource) -> bool {
    source.platform == "discord"
        && source.chat_type == "thread"
        && source.auto_thread_created
        && !source.thread_id.is_empty()
        && !source.auto_thread_initial_name.is_empty()
}

/// `_is_relay_discord_channel_lane` (run_topics.py:498).
pub fn is_relay_discord_channel_lane(source: &TopicSource) -> bool {
    source.platform == "discord"
        && !source.chat_id.is_empty()
        && source.thread_id.is_empty()
        && matches!(source.chat_type.as_str(), "group" | "channel")
        && source.delivered_via_upstream_relay
}

/// Connector-stamped half of `_relay_auto_thread_info` (run_topics.py:508).
/// The send-result-cache fallback needs a delivery adapter and stays in the
/// runtime.
pub fn relay_auto_thread_info(source: &TopicSource) -> Option<(String, String)> {
    if source.platform != "discord"
        || source.chat_id.is_empty()
        || !source.delivered_via_upstream_relay
        || source.prospective_thread_id.is_empty()
    {
        return None;
    }
    Some((source.prospective_thread_id.clone(), String::new()))
}

/// `_telegram_cooldown_elapsed` (run_topics.py:117) with an injected monotonic
/// clock. An absent key (empty chat id) is always allowed and never stamped.
#[derive(Debug, Default)]
pub struct CooldownTracker(HashMap<String, Instant>);

impl CooldownTracker {
    pub fn elapsed_at(&mut self, key: Option<&str>, cooldown: Duration, now: Instant) -> bool {
        let Some(key) = key else {
            return true;
        };
        match self.0.get(key) {
            Some(stamp) if now.duration_since(*stamp) < cooldown => false,
            _ => {
                self.0.insert(key.to_owned(), now);
                true
            }
        }
    }
}

/// Publication fence from `_telegram_topic_publication` (run_topics.py:189-211).
/// Counts (in flight, begun) are kept per topic so a finished publication is
/// still visible to the binding heal.
#[derive(Debug, Default)]
pub struct TopicPublications(HashMap<(String, String), (usize, usize)>);

impl TopicPublications {
    pub fn begin(&mut self, key: &(String, String)) {
        let entry = self.0.entry(key.clone()).or_insert((0, 0));
        entry.0 += 1;
        entry.1 += 1;
    }

    pub fn end(&mut self, key: &(String, String)) {
        if let Some(entry) = self.0.get_mut(key) {
            entry.0 = entry.0.saturating_sub(1);
        }
    }

    pub fn token(&self, key: &(String, String)) -> (usize, usize) {
        self.0.get(key).copied().unwrap_or((0, 0))
    }

    /// `_telegram_topic_publication_moved` (run_topics.py:208).
    pub fn moved(&self, key: &(String, String), token: (usize, usize)) -> bool {
        token.0 > 0 || self.token(key) != token
    }
}
