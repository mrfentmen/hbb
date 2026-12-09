//! Parity for `tests/gateway/test_telegram_clarify_buttons.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: a clarify tap is a callback query, not a new
//! text turn; the tapped card keeps its reply anchor; a toggle in callback
//! metadata is not a topic-creation marker; duplicate taps share one
//! idempotency key. Checks deferred to CI (RULES §0.1).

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
fn clarify_tap_callback_is_not_normalized_as_a_message() {
    let parsed = parse_webhook_update(
        r#"{"update_id":1,"callback_query":{"id":"clarify-tap",
            "from":{"id":777000},"data":"clarify:q1:option-a",
            "message":{"message_id":42,"chat":{"id":777000,"type":"private"},
                       "text":"Pick one"}}}"#,
    )
    .unwrap();
    assert!(parsed.is_none());
}

#[test]
fn clarify_answer_keeps_the_request_message_anchor() {
    let retry = dead_topic_retry_kwargs(&kwargs(&[
        ("chat_id", json!("-100123")),
        ("text", json!("option-a")),
        ("reply_to_message_id", json!(42)),
        ("message_thread_id", json!(20189)),
    ]));
    assert!(retry
        .iter()
        .any(|(key, value)| key == "reply_to_message_id" && *value == json!(42)));
    assert!(!retry.iter().any(|(key, _)| key == "message_thread_id"));
}

#[test]
fn clarify_toggle_metadata_does_not_mark_a_created_topic() {
    let metadata = json!({"clarify_id": "q1", "selected": ["option-a"]});
    assert!(dead_topic_may_reroute("777000", Some(&metadata)));
    assert!(!dead_topic_may_reroute(
        "777000",
        Some(&json!({
            "clarify_id": "q1",
            "telegram_dm_topic_created_for_send": true,
        }))
    ));
}

#[test]
fn duplicate_tap_delivery_deduplicates_to_one_key() {
    let first = idempotency_key("telegram", "777000", 0x0000_0000_0000_0001);
    assert_eq!(first, "telegram:777000:0000000000000001");
    assert_eq!(first, idempotency_key("telegram", "777000", 1));
}
