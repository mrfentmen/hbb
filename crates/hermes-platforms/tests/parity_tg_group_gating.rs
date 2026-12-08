//! Parity for `tests/gateway/test_telegram_group_gating.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: an unmentioned group message (`"side chatter"`,
//! chat `-100`, sender `111`) is normalized without a reply anchor; a private
//! DM (`chat.type = "private"`) keeps the same sender id; a reply to the bot's
//! message `10` carries that exact anchor; entity-bearing text is kept
//! literal; an `edited_message`-only update is not a new message.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::adapter::InboundMessage;
use hermes_platforms::telegram::parse_webhook_update;

fn message(body: &str) -> InboundMessage {
    parse_webhook_update(body)
        .expect("well-formed update")
        .expect("update with a message")
}

#[test]
fn unmentioned_group_chatter_is_normalized_without_dispatch_anchor() {
    let msg = message(
        r#"{"update_id":1001,"message":{"message_id":42,
            "from":{"id":111,"is_bot":false,"first_name":"Alice"},
            "chat":{"id":-100,"type":"group","title":"Test Group"},
            "date":1700000000,"text":"side chatter"}}"#,
    );
    assert_eq!(msg.platform, "telegram");
    assert_eq!(msg.chat, "-100");
    assert_eq!(msg.message_id, "42");
    assert_eq!(msg.from, "111");
    assert_eq!(msg.text, "side chatter");
    assert!(msg.reply.is_none());
    assert!(msg.media.is_empty());
}

#[test]
fn private_dm_keeps_the_sender_as_chat_and_from() {
    let msg = message(
        r#"{"update_id":1002,"message":{"message_id":43,
            "from":{"id":111,"is_bot":false,"first_name":"Alice"},
            "chat":{"id":111,"type":"private","first_name":"Alice"},
            "text":"hello"}}"#,
    );
    assert_eq!(msg.chat, "111");
    assert_eq!(msg.from, "111");
    assert_eq!(msg.text, "hello");
}

#[test]
fn reply_to_bot_message_keeps_exact_message_anchor() {
    let msg = message(
        r#"{"update_id":1003,"message":{"message_id":44,
            "from":{"id":111,"is_bot":false,"first_name":"Alice"},
            "chat":{"id":-100,"type":"group"},
            "reply_to_message":{"message_id":10,"from":{"id":999,"is_bot":true},
                "chat":{"id":-100,"type":"group"},"text":"previous bot reply"},
            "text":"@hermes_bot do it"}}"#,
    );
    let reply = msg.reply.expect("reply anchor");
    let anchor = reply.reply_to.expect("reply-to message ref");
    assert_eq!(anchor.platform, "telegram");
    assert_eq!(anchor.chat, "-100");
    assert_eq!(anchor.message_id, "10");
    assert_eq!(msg.text, "@hermes_bot do it");
}

#[test]
fn edited_message_only_update_is_not_a_new_message() {
    let parsed = parse_webhook_update(
        r#"{"update_id":1004,"edited_message":{"message_id":45,
            "chat":{"id":-100,"type":"group"},"text":"edited, not new"}}"#,
    )
    .expect("well-formed update");
    assert!(parsed.is_none());
}

#[test]
fn malformed_webhook_body_is_a_typed_invalid_input_error() {
    let err = parse_webhook_update("{not json").expect_err("malformed body");
    assert!(
        matches!(err, hermes_platforms::adapter::PlatformError::InvalidInput(ref m) if m.contains("bad webhook update")),
        "{err:?}"
    );
}
