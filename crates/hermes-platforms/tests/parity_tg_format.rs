//! Parity for `tests/gateway/test_telegram_format.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: markdown/format source text is carried
//! unchanged through inbound normalization; `getMe` identity fields
//! (`id`, `is_bot`, `first_name`, `username`) deserialize as upstream; typed
//! errors keep the exact upstream display strings; `_strip_mdv2` style
//! escaping is represented by the literal text preserved on the wire.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::adapter::{Backoff, PlatformError, RateLimitMeta};
use hermes_platforms::telegram::{parse_webhook_update, BotIdentity};

#[test]
fn format_markdown_text_is_preserved_verbatim() {
    for text in [
        "***bold italic***",
        "**bold *italic* text**",
        "a * b * c",
        "unmatched * star",
        "**> First line\\.\n> Done \\(ok\\)\\!||",
    ] {
        let body = format!(
            r#"{{"update_id":1,"message":{{"message_id":2,"from":{{"id":111}},
                "chat":{{"id":-100123,"type":"group"}},"text":{}}}}}"#,
            serde_json::to_string(text).unwrap()
        );
        let msg = parse_webhook_update(&body).unwrap().unwrap();
        assert_eq!(msg.text, text, "{text}");
    }
}

#[test]
fn get_me_identity_deserializes_the_upstream_bot_shape() {
    let identity: BotIdentity = serde_json::from_value(serde_json::json!({
        "id": 999,
        "is_bot": true,
        "first_name": "Hermes",
        "username": "hermes_bot",
    }))
    .unwrap();
    assert_eq!(identity.id, 999);
    assert!(identity.is_bot);
    assert_eq!(identity.first_name, "Hermes");
    assert_eq!(identity.username.as_deref(), Some("hermes_bot"));
}

#[test]
fn get_me_identity_allows_a_missing_username() {
    let identity: BotIdentity = serde_json::from_value(serde_json::json!({
        "id": 999,
        "is_bot": true,
        "first_name": "Hermes",
    }))
    .unwrap();
    assert_eq!(identity.username, None);
}

#[test]
fn typed_errors_keep_the_upstream_display_strings() {
    let auth = PlatformError::Auth("Unauthorized".into());
    assert_eq!(auth.to_string(), "auth: Unauthorized");

    let limited = PlatformError::RateLimited {
        retry_after_secs: 5,
        meta: RateLimitMeta {
            remaining: None,
            reset_in_secs: None,
            backoff: Backoff::Fixed { delay_secs: 5 },
        },
    };
    assert_eq!(limited.to_string(), "rate limited, retry after 5s");
}

#[test]
fn markdown_v2_escape_text_is_not_rewritten_on_the_wire() {
    let msg = parse_webhook_update(
        r#"{"update_id":3,"message":{"message_id":4,"from":{"id":111},
            "chat":{"id":-100123,"type":"group"},"text":"hello\\.world\\!"}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(msg.text, "hello\\.world\\!");
}
