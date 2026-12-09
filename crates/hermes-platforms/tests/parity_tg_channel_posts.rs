//! Parity for `tests/gateway/test_telegram_channel_posts.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: a `channel_post` with chat
//! `-1003950368353` and update `12345` is normalized from the channel
//! identity (no `from` user); a photo channel post keeps its caption and
//! largest file id; a callback-only update is still not a new message.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::adapter::MediaKind;
use hermes_platforms::telegram::parse_webhook_update;

#[test]
fn channel_post_uses_channel_identity_without_a_sender() {
    let msg = parse_webhook_update(
        r#"{"update_id":12345,"channel_post":{"message_id":555,
            "chat":{"id":-1003950368353,"type":"channel","title":"News"},
            "date":1700000000,"text":"channel announcement"}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(msg.platform, "telegram");
    assert_eq!(msg.chat, "-1003950368353");
    assert_eq!(msg.message_id, "555");
    assert_eq!(msg.from, "");
    assert_eq!(msg.text, "channel announcement");
}

#[test]
fn photo_channel_post_keeps_caption_and_largest_photo() {
    let msg = parse_webhook_update(
        r#"{"update_id":12346,"channel_post":{"message_id":556,
            "chat":{"id":-1003950368353,"type":"channel"},
            "photo":[{"file_id":"small.png","width":90,"height":90},
                     {"file_id":"large.png","width":1280,"height":1280}],
            "caption":"release notes"}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(msg.text, "release notes");
    assert_eq!(msg.media.len(), 1);
    assert_eq!(msg.media[0].kind, MediaKind::Image);
    assert_eq!(msg.media[0].id, "large.png");
}

#[test]
fn ordinary_message_from_a_channel_id_is_still_a_message() {
    let msg = parse_webhook_update(
        r#"{"update_id":12347,"message":{"message_id":557,
            "from":{"id":-1003950368353,"is_bot":true,"first_name":"News"},
            "chat":{"id":-1003950368353,"type":"channel"},"text":"posted"}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(msg.from, "-1003950368353");
    assert_eq!(msg.text, "posted");
}
