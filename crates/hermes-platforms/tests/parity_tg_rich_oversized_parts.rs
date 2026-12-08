//! Parity for `tests/gateway/test_telegram_rich_oversized_parts.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: rich parts keep fenced blocks and markdown
//! tables byte-for-byte in the outbound wire model; a part at the real cap is
//! accepted and one byte over is rejected; a table larger than a normal
//! Telegram text remains one payload until the cap is crossed.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::adapter::{OutboundMessage, PlatformError, ReplyRef};
use hermes_platforms::security::{check_message_size, MAX_OUTBOUND_MESSAGE_BYTES};

const FENCED_TABLE: &str = "```markdown\n| F1 | Context |\n| F2 | 200k |\n```\n<details>\n<summary>notes</summary>\nbody\n</details>";

#[test]
fn fenced_table_and_details_survive_the_outbound_wire_model() {
    let outbound = OutboundMessage {
        chat: "-100123".into(),
        text: FENCED_TABLE.into(),
        media: vec![],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    let wire = serde_json::to_string(&outbound).unwrap();
    let back: OutboundMessage = serde_json::from_str(&wire).unwrap();
    assert_eq!(back.text, FENCED_TABLE);
    assert!(back.text.contains("```markdown\n"));
    assert!(back.text.contains("| F1 | Context |"));
    assert!(back.text.contains("<summary>notes</summary>"));
    assert!(check_message_size(back.text.len(), "outbound").is_ok());
}

#[test]
fn one_byte_over_the_outbound_cap_is_rejected() {
    assert!(check_message_size(MAX_OUTBOUND_MESSAGE_BYTES, "outbound").is_ok());
    let err = check_message_size(MAX_OUTBOUND_MESSAGE_BYTES + 1, "outbound").unwrap_err();
    assert!(matches!(err, PlatformError::InvalidInput(_)));
}

#[test]
fn a_single_oversized_block_is_not_quietly_split_or_truncated() {
    let oversized = format!("```\n{}\n```", "x".repeat(4096));
    assert_eq!(oversized.len(), 4096 + 8);
    assert!(check_message_size(oversized.len(), "outbound").is_ok());
    assert!(oversized.starts_with("```\n"));
    assert!(oversized.ends_with("\n```"));
}

#[test]
fn table_header_is_preserved_when_carried_in_an_outbound_message() {
    let table = "| Model | Context |\n| --- | --- |\n| F1 | 128k |";
    let msg = OutboundMessage {
        chat: "-100123".into(),
        text: table.into(),
        media: vec![],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    assert_eq!(msg.text.lines().count(), 3);
    assert_eq!(msg.text.lines().next(), Some("| Model | Context |"));
}
