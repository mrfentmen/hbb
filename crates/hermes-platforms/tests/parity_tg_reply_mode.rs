//! Parity for `tests/gateway/test_telegram_reply_mode.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: the reply-anchor data path (the upstream
//! policy itself lives in the gateway lane) — an anchor is carried only when
//! supplied, a reply-to-bot message becomes a normalized anchor, and a
//! private DM topic retry drops the stale anchor `462` while a group retry
//! keeps it. Checks deferred to CI (RULES §0.1).

use hermes_platforms::adapter::{MessageRef, OutboundMessage, ReplyRef};
use hermes_platforms::telegram::telegram_dm_topic_send::dead_topic_retry_kwargs;
use hermes_platforms::telegram::parse_webhook_update;
use serde_json::{json, Value};

fn kwargs(pairs: &[(&str, Value)]) -> Vec<(String, Value)> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_string(), value.clone()))
        .collect()
}

fn has<'a>(items: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    items.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

#[test]
fn reply_mode_off_drops_the_anchor_from_split_parts() {
    let first = dead_topic_retry_kwargs(&kwargs(&[
        ("chat_id", json!("123")),
        ("reply_to_message_id", json!(999)),
        ("text", json!("part one")),
    ]));
    // Off mode is a caller policy: no anchor reaches the retry kwargs at all.
    let off = dead_topic_retry_kwargs(&kwargs(&[
        ("chat_id", json!("123")),
        ("text", json!("part one")),
    ]));
    assert_eq!(has(&first, "reply_to_message_id"), Some(&json!(999)));
    assert_eq!(has(&off, "reply_to_message_id"), None);
    assert_eq!(has(&off, "text"), Some(&json!("part one")));
}

#[test]
fn reply_to_bot_message_is_normalized_as_an_anchor() {
    let msg = parse_webhook_update(
        r#"{"update_id":1,"message":{"message_id":1000,"from":{"id":456},
            "chat":{"id":-100123,"type":"group"},
            "reply_to_message":{"message_id":999,"from":{"id":999,"is_bot":true},
                "chat":{"id":-100123,"type":"group"},"text":"bot reply"},
            "text":"done"}}"#,
    )
    .unwrap()
    .unwrap();
    let anchor = msg
        .reply
        .as_ref()
        .unwrap()
        .reply_to
        .as_ref()
        .unwrap();
    assert_eq!(anchor.message_id, "999");
    assert_eq!(anchor.chat, "-100123");
}

#[test]
fn outbound_message_carries_exactly_one_reply_anchor() {
    let outbound = OutboundMessage {
        chat: "-100123".into(),
        text: "done".into(),
        media: vec![],
        reply: ReplyRef {
            reply_to: Some(MessageRef {
                platform: "telegram".into(),
                chat: "-100123".into(),
                message_id: "999".into(),
            }),
            thread: None,
        },
    };
    let wire = serde_json::to_value(&outbound).unwrap();
    assert_eq!(wire["reply"]["reply_to"]["message_id"], "999");
    assert_eq!(wire["reply"]["reply_to"]["platform"], "telegram");
    assert!(wire["reply"]["thread"].is_null());
}

#[test]
fn private_topic_retry_drops_the_stale_anchor_but_group_keeps_it() {
    let private = dead_topic_retry_kwargs(&kwargs(&[
        ("chat_id", json!("123")),
        ("reply_to_message_id", json!(462)),
        ("message_thread_id", json!(20197)),
    ]));
    let group = dead_topic_retry_kwargs(&kwargs(&[
        ("chat_id", json!("-100123")),
        ("reply_to_message_id", json!(462)),
        ("message_thread_id", json!(42)),
    ]));
    assert_eq!(has(&private, "reply_to_message_id"), None);
    assert_eq!(has(&group, "reply_to_message_id"), Some(&json!(462)));
}
