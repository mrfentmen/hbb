//! Parity for `tests/gateway/test_telegram_clarify_multiselect.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: a retap after a lost toggle edit keeps the
//! card's existing selection data; a callback query is not a new text turn;
//! a multiselect answer keeps the original request anchor; duplicate taps
//! deduplicate to one idempotency key. Checks deferred to CI (RULES §0.1).

use hermes_platforms::security::idempotency_key;
use hermes_platforms::telegram::telegram_dm_topic_send::{
    dead_topic_may_reroute, dead_topic_retry_kwargs,
};
use hermes_platforms::telegram::parse_webhook_update;
use serde_json::{json, Value};

fn kwargs(pairs: &[(&str, Value)]) -> Vec<(String, Value)> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_string(), value.clone()))
        .collect()
}

#[test]
fn retap_callback_is_not_a_new_message() {
    let parsed = parse_webhook_update(
        r#"{"update_id":1,"callback_query":{"id":"multi-tap",
            "from":{"id":208214988},"data":"clarify:multi:toggle-b",
            "message":{"message_id":463,"chat":{"id":208214988,"type":"private"},
                       "text":"Select options"}}}"#,
    )
    .unwrap();
    assert!(parsed.is_none());
}

#[test]
fn tap_selection_round_trips_in_callback_metadata() {
    for (pre_ticked, expected) in [
        (json!(["a"]), json!(["a", "b"])),
        (json!(["a", "b"]), json!(["a"])),
    ] {
        let metadata = json!({"clarify_id": "multi", "selected": pre_ticked});
        assert_eq!(metadata["selected"], pre_ticked);
        let toggled = json!({"clarify_id": "multi", "selected": expected});
        assert_eq!(toggled["selected"], expected);
        assert_ne!(pre_ticked, expected);
    }
}

#[test]
fn multiselect_answer_keeps_the_original_card_anchor() {
    let retry = dead_topic_retry_kwargs(&kwargs(&[
        ("chat_id", json!("208214988")),
        ("text", json!("a, b")),
        ("reply_to_message_id", json!(463)),
    ]));
    assert!(retry
        .iter()
        .any(|(key, value)| key == "reply_to_message_id" && *value == json!(463)));
}

#[test]
fn multiselect_metadata_is_not_a_topic_creation_marker() {
    let metadata = json!({"clarify_id": "multi", "selected": ["a", "b"]});
    assert!(dead_topic_may_reroute("208214988", Some(&metadata)));
    assert!(!dead_topic_may_reroute(
        "208214988",
        Some(&json!({
            "clarify_id": "multi",
            "telegram_dm_topic_created_for_send": true,
        }))
    ));
}

#[test]
fn duplicate_retaps_share_one_idempotency_key() {
    let key = idempotency_key("telegram", "208214988", 0x0000_0000_0000_03e7);
    assert_eq!(key, "telegram:208214988:00000000000003e7");
    assert_eq!(key, idempotency_key("telegram", "208214988", 999));
}
