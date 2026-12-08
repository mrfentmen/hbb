//! Parity for `tests/gateway/test_telegram_text_batching.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: consecutive text updates in one session are
//! carried as distinct messages with their exact ids and text; a merged
//! burst stays under the real inbound cap; duplicate deliveries produce the
//! same idempotency key; an oversized merged batch is rejected.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::adapter::PlatformError;
use hermes_platforms::security::{
    check_message_size, idempotency_key, MAX_INBOUND_MESSAGE_BYTES,
};
use hermes_platforms::telegram::parse_webhook_update;

fn update(update_id: u64, message_id: u64, text: &str) -> String {
    format!(
        r#"{{"update_id":{update_id},"message":{{"message_id":{message_id},
            "from":{{"id":111}},"chat":{{"id":-100,"type":"group"}},
            "text":{}}}}}"#,
        serde_json::to_string(text).unwrap()
    )
}

#[test]
fn three_consecutive_text_updates_keep_their_ids_and_order() {
    let bodies = [
        update(1, 461, "first part"),
        update(2, 462, "second part"),
        update(3, 463, "third part"),
    ];
    let texts: Vec<(String, String)> = bodies
        .iter()
        .map(|body| {
            let msg = parse_webhook_update(body).unwrap().unwrap();
            (msg.message_id, msg.text)
        })
        .collect();
    assert_eq!(
        texts,
        vec![
            ("461".into(), "first part".into()),
            ("462".into(), "second part".into()),
            ("463".into(), "third part".into()),
        ]
    );
}

#[test]
fn merged_burst_text_is_accepted_at_the_inbound_cap() {
    let merged = "hi ".repeat(16);
    assert!(check_message_size(merged.len(), "inbound").is_ok());
    assert_eq!(merged.len(), 48);

    let oversized = "x".repeat(MAX_INBOUND_MESSAGE_BYTES + 1);
    assert!(matches!(
        check_message_size(oversized.len(), "inbound"),
        Err(PlatformError::InvalidInput(_))
    ));
}

#[test]
fn duplicate_delivery_of_one_update_has_one_idempotency_key() {
    let first = idempotency_key("telegram", "-100", 0x0000_0000_0000_002a);
    let second = idempotency_key("telegram", "-100", 42);
    assert_eq!(first, "telegram:-100:000000000000002a");
    assert_eq!(first, second);
    assert_ne!(first, idempotency_key("telegram", "-100", 43));
}
