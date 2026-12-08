//! Telegram intake parity at `a6d60ed`: business updates are owner-side chats,
//! never a DM to the bot; normal messages and channel posts reach the core.

use hermes_platforms::telegram::parse_webhook_update;
use hermes_platforms::telegram_intake::{effective_update_message, UpdateRefs};

#[derive(Debug)]
struct Msg {
    text: &'static str,
}

fn refs<'a>(
    effective: Option<&'a Msg>,
    message: Option<&'a Msg>,
    business: Option<&'a Msg>,
    edited_business: Option<&'a Msg>,
) -> UpdateRefs<'a, Msg> {
    UpdateRefs {
        effective_message: effective,
        message,
        business_message: business,
        edited_business_message: edited_business,
    }
}

#[test]
fn business_payloads_are_dropped_from_the_effective_message() {
    let msg = Msg {
        text: "dinner tonight?",
    };
    for (business, edited) in [(Some(&msg), None), (None, Some(&msg))] {
        let update = refs(Some(&msg), None, business, edited);
        assert!(effective_update_message(&update).is_none());
    }
}

#[test]
fn normal_messages_and_channel_posts_survive_intake() {
    let msg = Msg { text: "hello bot" };
    let update = refs(Some(&msg), Some(&msg), None, None);
    assert_eq!(effective_update_message(&update).map(|m| m.text), Some("hello bot"));

    let update = refs(None, Some(&msg), None, None);
    assert_eq!(effective_update_message(&update).map(|m| m.text), Some("hello bot"));
}

#[test]
fn a_distinct_business_payload_does_not_drop_the_effective_message() {
    let effective = Msg { text: "hello bot" };
    let business = Msg { text: "hello bot" };
    let update = refs(Some(&effective), None, Some(&business), None);
    assert_eq!(effective_update_message(&update).map(|m| m.text), Some("hello bot"));
}

#[test]
fn webhook_business_updates_never_become_inbound_messages() {
    let business = r#"{"update_id":900,"business_message":{"message_id":7,"chat":{"id":4242,"type":"private"},"text":"dinner tonight?"}}"#;
    assert!(parse_webhook_update(business).unwrap().is_none());

    let edited = r#"{"update_id":901,"edited_business_message":{"message_id":7,"chat":{"id":4242,"type":"private"},"text":"dinner tonight?"}}"#;
    assert!(parse_webhook_update(edited).unwrap().is_none());

    let dm = r#"{"update_id":902,"message":{"message_id":8,"chat":{"id":111,"type":"private"},"text":"hello bot"},"business_message":{"message_id":7,"chat":{"id":4242,"type":"private"},"text":"dinner tonight?"}}"#;
    let inbound = parse_webhook_update(dm).unwrap().unwrap();
    assert_eq!(inbound.text, "hello bot");
    assert_eq!(inbound.chat, "111");

    let post = r#"{"update_id":903,"channel_post":{"message_id":9,"chat":{"id":-1001,"type":"channel"},"text":"broadcast"}}"#;
    assert_eq!(
        parse_webhook_update(post).unwrap().unwrap().text,
        "broadcast"
    );
}
