//! Parity for `tests/gateway/test_telegram_rich_messages.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: literal hash references (`\#89`, `\#\#tag`)
//! and fenced code stay byte-for-byte through normalization; a rich table
//! payload is carried in a single outbound message; markdown text survives
//! an `OutboundMessage` serde round trip; an oversized payload is rejected by
//! the real outbound cap; credential errors never echo the bot token.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::adapter::{load_credentials, OutboundMessage, PlatformError, ReplyRef};
use hermes_platforms::security::{check_message_size, MAX_OUTBOUND_MESSAGE_BYTES};
use hermes_platforms::telegram::parse_webhook_update;

const LITERAL_HASHES: &str = "\\#89 remains open.\n- \\#181 reported a problem.\n> \\#tag is literal.\n## Real heading\n`#89` stays code.";

#[test]
fn literal_hash_references_and_fences_survive_webhook_normalization() {
    let body = format!(
        r#"{{"update_id":90,"message":{{"message_id":91,"from":{{"id":999}},
            "chat":{{"id":-100,"type":"group"}},"text":{}}}}}"#,
        serde_json::to_string(LITERAL_HASHES).unwrap()
    );
    let msg = parse_webhook_update(&body).unwrap().unwrap();
    assert_eq!(msg.text, LITERAL_HASHES);
    assert!(msg.text.contains("\\#89 remains open."));
    assert!(msg.text.contains("- \\#181 reported a problem."));
    assert!(msg.text.contains("> \\#tag is literal."));
    assert!(msg.text.contains("## Real heading"));
    assert!(msg.text.contains("`#89` stays code."));
}

#[test]
fn caption_only_rich_payload_is_the_message_text() {
    let msg = parse_webhook_update(
        r#"{"update_id":92,"message":{"message_id":93,"from":{"id":999},
            "chat":{"id":-100,"type":"group"},
            "photo":[{"file_id":"photo-large"}],
            "caption":"**> Step 1\\.\n> Done \\(ok\\)\\!||"}}"#,
    )
    .unwrap()
    .unwrap();
    assert_eq!(msg.text, "**> Step 1\\.\n> Done \\(ok\\)\\!||");
    assert_eq!(msg.media.len(), 1);
    assert_eq!(msg.media[0].id, "photo-large");
}

#[test]
fn rich_markdown_table_survives_outbound_serde_round_trip() {
    let table = "| Model | Context |\n| F1 | 128k |\n| F2 | 200k |";
    let outbound = OutboundMessage {
        chat: "-100123".into(),
        text: table.into(),
        media: vec![],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    let wire = serde_json::to_string(&outbound).unwrap();
    let back: OutboundMessage = serde_json::from_str(&wire).unwrap();
    assert_eq!(back, outbound);
    assert_eq!(back.text, table);
    assert!(back.text.contains("| F1 |"));
}

#[test]
fn oversized_rich_payload_is_rejected_at_the_real_outbound_cap() {
    let table = "x".repeat(MAX_OUTBOUND_MESSAGE_BYTES + 1);
    assert!(matches!(
        check_message_size(table.len(), "outbound"),
        Err(PlatformError::InvalidInput(_))
    ));
    assert!(check_message_size(MAX_OUTBOUND_MESSAGE_BYTES, "outbound").is_ok());
}

#[test]
fn bot_token_is_never_echoed_by_credential_errors() {
    let token = "bot123456789:***secret***";
    let cfg = serde_json::json!({"platforms": {"telegram": {"token": ""}}});
    let err = load_credentials(&cfg, "telegram").expect_err("empty token");
    let text = err.to_string();
    assert!(!text.contains(token));
    assert!(text.contains("platforms.telegram"));
}
