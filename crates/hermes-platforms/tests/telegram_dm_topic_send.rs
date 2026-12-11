//! Parity tests for `plugins/platforms/telegram/telegram_dm_topic_send.py` @ a6d60ed.
//!
//! Oracles: upstream `tests/gateway/test_telegram_thread_fallback.py` — a dead
//! private-chat topic goes to the chat root without its reply anchor, is never
//! retried as `direct_messages_topic_id`, and a send that named a topic fails
//! closed instead of landing in the root. Group chats keep origin/main's
//! single "thread not found" marker and keep their reply anchor.

use hermes_platforms::telegram::telegram_dm_topic_send::{
    dead_topic_may_reroute, dead_topic_retry_kwargs, private_chat, topic_gone,
};
use serde_json::{json, Value};

fn kw(key: &str, value: Value) -> (String, Value) {
    (key.to_string(), value)
}

#[test]
fn private_chat_accepts_only_positive_integers_after_strip() {
    for id in ["123", "  +456  ", "007", "999999999999999999"] {
        assert!(private_chat(id), "{id}");
    }
    for id in ["-123", "0", "  -0 ", "12.0", "", "  ", "None", "chat"] {
        assert!(!private_chat(id), "{id}");
    }
}

#[test]
fn topic_gone_uses_private_only_markers_and_ignores_case() {
    for error in [
        "Bad Request: MESSAGE THREAD NOT FOUND",
        "Topic_Deleted",
        "TOPIC NOT FOUND",
        "direct_messages_topic_id is invalid",
    ] {
        assert!(topic_gone("123", error), "{error}");
        assert!(topic_gone(" +123 ", error), "{error}");
    }
    // A forum supergroup only reroutes on the original "thread not found".
    assert!(topic_gone("-100123", "Message thread not found"));
    for error in [
        "TOPIC_DELETED",
        "topic not found",
        "direct_messages_topic_id is invalid",
        "Flood control exceeded",
        "Forbidden: bot was kicked",
        "Bad Request: chat not found",
    ] {
        assert!(!topic_gone("-100123", error), "{error}");
    }
}

#[test]
fn named_topic_send_fails_closed_for_private_chat_only() {
    assert!(dead_topic_may_reroute("123", None));
    assert!(!dead_topic_may_reroute("-100123", None));

    // Python's `(metadata or {}).get(...)` truthiness on the flag value.
    for flag in [
        json!(false),
        json!(0),
        json!(""),
        json!([]),
        json!({}),
        json!(null),
    ] {
        let metadata = json!({"thread_id": "20197", "telegram_dm_topic_created_for_send": flag});
        assert!(dead_topic_may_reroute("123", Some(&metadata)), "{flag}");
    }
    for flag in [json!(true), json!(1), json!("yes"), json!([1]), json!({"k": 1})] {
        let metadata = json!({"thread_id": "20197", "telegram_dm_topic_created_for_send": flag});
        assert!(!dead_topic_may_reroute("123", Some(&metadata)), "{flag}");
    }

    // Other metadata never names a topic, so the dead route may be pruned.
    let plain = json!({"thread_id": "20197", "telegram_dm_topic_reply_fallback": true});
    assert!(dead_topic_may_reroute("123", Some(&plain)));
}

#[test]
fn dead_private_topic_retry_drops_both_routes_and_the_dead_anchor() {
    let kwargs = vec![
        kw("chat_id", json!(" 123 ")),
        kw("text", json!("control")),
        kw("parse_mode", json!(null)),
        kw("message_thread_id", json!(20197)),
        kw("direct_messages_topic_id", json!("20197")),
        kw("reply_to_message_id", json!(462)),
    ];

    assert_eq!(
        dead_topic_retry_kwargs(&kwargs),
        vec![
            kw("chat_id", json!(" 123 ")),
            kw("text", json!("control")),
            kw("parse_mode", json!(null)),
        ]
    );
    // The caller's kwargs are untouched: the retry is a new mapping.
    assert_eq!(kwargs.len(), 6);
    assert!(kwargs.iter().any(|(k, _)| k.as_str() == "message_thread_id"));
}

#[test]
fn group_retry_keeps_anchor_and_drops_only_the_dead_route() {
    let kwargs = vec![
        kw("chat_id", json!("-100123")),
        kw("reply_to_message_id", json!(462)),
        kw("message_thread_id", json!(77)),
        kw("direct_messages_topic_id", json!("55")),
    ];
    assert_eq!(
        dead_topic_retry_kwargs(&kwargs),
        vec![
            kw("chat_id", json!("-100123")),
            kw("reply_to_message_id", json!(462)),
        ]
    );
}

#[test]
fn numeric_chat_id_is_private_but_missing_or_bad_id_keeps_the_anchor() {
    let numeric = vec![
        kw("chat_id", json!(123)),
        kw("reply_to_message_id", json!(462)),
        kw("message_thread_id", json!(20197)),
    ];
    assert_eq!(
        dead_topic_retry_kwargs(&numeric),
        vec![kw("chat_id", json!(123))]
    );

    for bad in [json!(null), json!("0"), json!("abc"), json!(true), json!(-7)] {
        let kwargs = vec![
            kw("chat_id", bad.clone()),
            kw("reply_to_message_id", json!(462)),
            kw("message_thread_id", json!(20197)),
        ];
        assert_eq!(
            dead_topic_retry_kwargs(&kwargs),
            vec![kw("chat_id", bad), kw("reply_to_message_id", json!(462))]
        );
    }

    let absent = vec![
        kw("reply_to_message_id", json!(462)),
        kw("direct_messages_topic_id", json!("55")),
    ];
    assert_eq!(
        dead_topic_retry_kwargs(&absent),
        vec![kw("reply_to_message_id", json!(462))]
    );
}
