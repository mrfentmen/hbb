//! Parity for `tests/gateway/test_telegram_approval_buttons.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: a resolved approval appends the decision to
//! the original request without re-anchoring the reply; a callback-query-only
//! update is not a new text message; callback metadata does not become a
//! topic-creation marker; repeated callbacks share one idempotency key.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::security::idempotency_key;
use hermes_platforms::telegram::parse_webhook_update;
use hermes_platforms::telegram::telegram_dm_topic_send::{
    dead_topic_may_reroute, dead_topic_retry_kwargs,
};
use serde_json::{json, Value};

fn kwargs(pairs: &[(&str, Value)]) -> Vec<(String, Value)> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_string(), value.clone()))
        .collect()
}

#[test]
fn callback_query_only_update_is_not_a_new_message() {
    let parsed = parse_webhook_update(
        r#"{"update_id":1,"callback_query":{"id":"approval-yes",
            "from":{"id":111},"data":"approve:req-9",
            "message":{"message_id":42,"chat":{"id":111,"type":"private"},"text":"Approve?"}}}"#,
    )
    .unwrap();
    assert!(parsed.is_none());
}

#[test]
fn resolved_approval_keeps_the_original_reply_anchor() {
    let retry = dead_topic_retry_kwargs(&kwargs(&[
        ("chat_id", json!("-100123")),
        ("text", json!("Approved by Alice")),
        ("reply_to_message_id", json!(42)),
    ]));
    assert_eq!(retry.len(), 3);
    assert!(retry
        .iter()
        .any(|(key, value)| key == "reply_to_message_id" && *value == json!(42)));
}

#[test]
fn approval_metadata_is_not_a_topic_creation_marker() {
    let metadata = json!({"approval_id": "req-9", "decision": "yes"});
    assert!(dead_topic_may_reroute("111", Some(&metadata)));
    assert!(!dead_topic_may_reroute(
        "111",
        Some(&json!({
            "approval_id": "req-9",
            "telegram_dm_topic_created_for_send": true,
        }))
    ));
}

#[test]
fn repeated_callback_delivery_has_one_idempotency_key() {
    let key = idempotency_key("telegram", "111", 0x0000_0000_0000_0009);
    assert_eq!(key, "telegram:111:0000000000000009");
    assert_eq!(key, idempotency_key("telegram", "111", 9));
}
