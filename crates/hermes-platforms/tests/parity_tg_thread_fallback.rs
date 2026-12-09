//! Parity for `tests/gateway/test_telegram_thread_fallback.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: a private chat id (`123`) is distinguished
//! from a supergroup id (`-100123`); a dead private DM topic is detected only
//! by topic-gone errors (`thread not found`, `topic_deleted`,
//! `topic not found`, `direct_messages_topic`); retry kwargs drop both topic
//! routes and, for private chats, the stale reply anchor `462` while keeping
//! `message_thread_id` `20197`; group replies keep their anchor.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::adapter::MediaKind;
use hermes_platforms::telegram::parse_webhook_update;
use hermes_platforms::telegram::telegram_dm_topic_send::{
    dead_topic_may_reroute, dead_topic_retry_kwargs, private_chat, topic_gone,
};
use serde_json::{json, Value};

fn kwargs(pairs: &[(&str, Value)]) -> Vec<(String, Value)> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_string(), value.clone()))
        .collect()
}

fn value<'a>(items: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    items.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

#[test]
fn private_chat_detection_uses_positive_numeric_ids_only() {
    assert!(private_chat("123"));
    assert!(!private_chat("-100123"));
    assert!(!private_chat("hermes_bot"));
    assert!(!private_chat(""));
}

#[test]
fn topic_gone_errors_are_scoped_to_private_chats_except_thread_not_found() {
    for error in [
        "Bad Request: thread not found",
        "topic_deleted",
        "topic not found",
        "direct_messages_topic_id is invalid",
    ] {
        assert!(topic_gone("123", error), "{error}");
    }
    assert!(topic_gone("-100123", "Bad Request: THREAD NOT FOUND"));
    assert!(!topic_gone("-100123", "topic_deleted"));
    assert!(!topic_gone("123", "Flood control exceeded"));
    assert!(!topic_gone("123", "Bad Request: message not found"));
}

#[test]
fn dead_private_topic_reroutes_unless_it_was_created_for_a_send() {
    assert!(dead_topic_may_reroute("123", None));
    assert!(dead_topic_may_reroute("123", Some(&json!({}))));
    assert!(dead_topic_may_reroute(
        "123",
        Some(&json!({"telegram_dm_topic_created_for_send": false}))
    ));
    assert!(!dead_topic_may_reroute(
        "123",
        Some(&json!({"telegram_dm_topic_created_for_send": true}))
    ));
    assert!(!dead_topic_may_reroute("-100123", None));
}

#[test]
fn private_topic_retry_drops_both_topic_routes_and_the_stale_reply_anchor() {
    let retry = dead_topic_retry_kwargs(&kwargs(&[
        ("chat_id", json!("123")),
        ("text", json!("Done")),
        ("reply_to_message_id", json!(462)),
        ("message_thread_id", json!(20197)),
        ("direct_messages_topic_id", json!(270453)),
    ]));
    assert_eq!(retry.len(), 2);
    assert_eq!(value(&retry, "chat_id"), Some(&json!("123")));
    assert_eq!(value(&retry, "text"), Some(&json!("Done")));
    assert!(value(&retry, "reply_to_message_id").is_none());
    assert!(value(&retry, "message_thread_id").is_none());
    assert!(value(&retry, "direct_messages_topic_id").is_none());
}

#[test]
fn group_topic_retry_keeps_the_reply_anchor_but_drops_topic_routes() {
    let retry = dead_topic_retry_kwargs(&kwargs(&[
        ("chat_id", json!("-100123")),
        ("reply_to_message_id", json!(462)),
        ("message_thread_id", json!(20197)),
        ("direct_messages_topic_id", json!(270453)),
    ]));
    assert_eq!(value(&retry, "chat_id"), Some(&json!("-100123")));
    assert_eq!(value(&retry, "reply_to_message_id"), Some(&json!(462)));
    assert!(value(&retry, "message_thread_id").is_none());
    assert!(value(&retry, "direct_messages_topic_id").is_none());
}

#[test]
fn forum_topic_message_keeps_its_text_and_sender_when_normalized() {
    let msg = parse_webhook_update(
        r#"{"update_id":10,"message":{"message_id":10,
            "from":{"id":456,"is_bot":false,"first_name":"Alice"},
            "chat":{"id":-100123,"type":"supergroup","is_forum":true},
            "message_thread_id":17585,"text":"hello from topic"}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(msg.chat, "-100123");
    assert_eq!(msg.from, "456");
    assert_eq!(msg.text, "hello from topic");
    assert!(msg.media.is_empty());
}

#[test]
fn voice_media_is_normalized_as_audio_from_the_last_file_id() {
    let msg = parse_webhook_update(
        r#"{"update_id":11,"message":{"message_id":11,
            "from":{"id":456,"is_bot":false},"chat":{"id":-100123,"type":"supergroup"},
            "voice":{"file_id":"voice-file-20197","duration":3},"caption":"voice note"}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(msg.text, "voice note");
    assert_eq!(msg.media.len(), 1);
    assert_eq!(msg.media[0].kind, MediaKind::Audio);
    assert_eq!(msg.media[0].id, "voice-file-20197");
}
