//! Parity for `tests/gateway/test_telegram_model_picker.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: tapping a provider/model is a callback query,
//! not a new text turn; provider keys differing only by case stay distinct
//! when used in delivery ids; long model labels stay within the outbound
//! size cap; a stale callback tap deduplicates by idempotency key.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::security::{check_message_size, idempotency_key};
use hermes_platforms::telegram::parse_webhook_update;

#[test]
fn provider_and_model_taps_are_callbacks_not_text_turns() {
    for data in ["picker:provider:OpenAI", "picker:model:openai/gpt-4o"] {
        let body = format!(
            r#"{{"update_id":1,"callback_query":{{"id":"tap","from":{{"id":208214988}},
                "data":{},"message":{{"message_id":42,
                "chat":{{"id":208214988,"type":"private"}},"text":"Choose model"}}}}}}"#,
            serde_json::to_string(data).unwrap()
        );
        let parsed = parse_webhook_update(&body).unwrap();
        assert!(parsed.is_none(), "{data}");
    }
}

#[test]
fn case_distinct_provider_keys_produce_distinct_delivery_ids() {
    let upper = idempotency_key("telegram", "OpenAI", 0x0000_0000_0000_0001);
    let lower = idempotency_key("telegram", "openai", 0x0000_0000_0000_0001);
    assert_eq!(upper, "telegram:OpenAI:0000000000000001");
    assert_eq!(lower, "telegram:openai:0000000000000001");
    assert_ne!(upper, lower);
}

#[test]
fn model_button_labels_stay_within_the_outbound_cap() {
    let label = "Provider: a-very-long-model-id-that-differs-mid-name-0123456789";
    assert!(check_message_size(label.len(), "outbound").is_ok());
    assert!(label.contains("differs-mid-name"));
}

#[test]
fn repeated_tap_delivery_deduplicates_to_one_key() {
    let key = idempotency_key("telegram", "208214988", 0x0000_0000_0000_1758);
    assert_eq!(key, "telegram:208214988:0000000000001758");
    assert_eq!(key, idempotency_key("telegram", "208214988", 0x1758));
}
