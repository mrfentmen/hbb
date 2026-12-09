//! Parity for `tests/gateway/test_telegram_topic_mode.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: root-DM auto transfer creates topic `777`
//! (`created = true`), clears the root reply anchor, applies the new topic's
//! name/skill/prompt; opt-in off leaves the lobby untouched; a `/restart`
//! command or unauthorized sender is never moved; lobby recovery keeps the
//! last bound topic `222` and its message id when `created = false`.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::telegram_topic_transfer::{
    apply_root_dm_topic_transfer, apply_topic_recovery_with_inputs, MessageEvent, Source,
    TopicTransfer, TopicTransferAdapter,
};
use serde_json::json;

fn dm_event(text: &str) -> MessageEvent {
    MessageEvent {
        text: text.into(),
        source: Some(Source {
            chat_id: "208214988".into(),
            user_id: Some("208214988".into()),
            message_id: Some("999".into()),
            ..Source::default()
        }),
        ..MessageEvent::default()
    }
}

fn adapter_with_topic(thread_id: i64, name: &str, created: bool) -> TopicTransferAdapter {
    let mut adapter = TopicTransferAdapter {
        topic_transfer_fn: Some(Box::new(move |_| {
            Ok(Some(TopicTransfer {
                thread_id: thread_id.to_string(),
                created,
            }))
        })),
        ..TopicTransferAdapter::default()
    };
    adapter
        .dm_topics
        .push((format!("208214988:{name}"), thread_id));
    adapter.dm_topics_config.push(json!({
        "chat_id": "208214988",
        "topics": [{"name": name, "skill": "research"}],
    }));
    adapter.config_extra.insert(
        "channel_prompts".into(),
        json!({"777": "topic prompt", "222": "lobby prompt"}),
    );
    adapter
}

#[test]
fn opted_in_root_dm_transfer_creates_topic_and_clears_root_anchor() {
    let mut adapter = adapter_with_topic(777, "Quarterly Tax Planning", true);
    let mut event = dm_event("resume");
    apply_root_dm_topic_transfer(&mut adapter, &mut event);

    let source = event.source.as_ref().unwrap();
    assert_eq!(source.thread_id.as_deref(), Some("777"));
    assert_eq!(source.message_id, None);
    assert_eq!(source.chat_topic.as_deref(), Some("Quarterly Tax Planning"));
    assert_eq!(event.reply_anchor_override.as_deref(), Some(""));
    assert_eq!(event.auto_skill.as_deref(), Some("research"));
    assert_eq!(event.channel_prompt.as_deref(), Some("topic prompt"));
}

#[test]
fn lobby_recovery_keeps_the_bound_topic_and_message_id() {
    let mut adapter = adapter_with_topic(222, "lobby", false);
    let mut event = dm_event("continue");
    apply_root_dm_topic_transfer(&mut adapter, &mut event);

    let source = event.source.as_ref().unwrap();
    assert_eq!(source.thread_id.as_deref(), Some("222"));
    assert_eq!(source.message_id.as_deref(), Some("999"));
    assert_eq!(source.chat_topic.as_deref(), Some("lobby"));
    assert_eq!(event.reply_anchor_override, None);
}

#[test]
fn transfer_is_off_without_an_opt_in_hook() {
    let mut adapter = TopicTransferAdapter::default();
    let mut event = dm_event("hello");
    let before = event.clone();
    apply_root_dm_topic_transfer(&mut adapter, &mut event);
    assert_eq!(event, before);
}

#[test]
fn gateway_command_and_internal_event_stay_in_the_lobby() {
    for text in ["/restart", "/topic"] {
        let mut adapter = adapter_with_topic(777, "topic", true);
        let mut event = dm_event(text);
        event.allow_gateway_control = true;
        apply_root_dm_topic_transfer(&mut adapter, &mut event);
        assert_eq!(event.source.unwrap().thread_id, None, "{text}");
    }

    let mut adapter = adapter_with_topic(777, "topic", true);
    let mut event = dm_event("hello");
    event.internal = true;
    apply_root_dm_topic_transfer(&mut adapter, &mut event);
    assert_eq!(event.source.unwrap().thread_id, None);
}

#[test]
fn unauthorized_sender_is_never_moved_into_a_topic() {
    let mut adapter = adapter_with_topic(777, "topic", true);
    adapter.authorization_check = Some(Box::new(|user_id, chat_type, chat_id| {
        assert_eq!(user_id, "208214988");
        assert_eq!(chat_type, "dm");
        assert_eq!(chat_id, "208214988");
        false
    }));
    let mut event = dm_event("hello");
    apply_root_dm_topic_transfer(&mut adapter, &mut event);
    assert_eq!(event.source.unwrap().thread_id, None);
}

#[test]
fn plaintext_restart_is_coerced_before_the_lobby_command_guard() {
    let mut adapter = adapter_with_topic(777, "topic", true);
    let mut event = dm_event("please restart the gateway");
    event.allow_gateway_control = true;
    apply_root_dm_topic_transfer(&mut adapter, &mut event);
    assert_eq!(event.text, "/restart");
    assert_eq!(event.source.unwrap().thread_id, None);
}

#[test]
fn recovery_applies_prompt_inputs_only_when_the_thread_changes() {
    let adapter = adapter_with_topic(17585, "research", false);
    let mut event = dm_event("resume");
    apply_topic_recovery_with_inputs(&adapter, &mut event, |event| {
        if let Some(source) = event.source.as_mut() {
            source.thread_id = Some("17585".into());
        }
    });
    let source = event.source.as_ref().unwrap();
    assert_eq!(source.chat_topic.as_deref(), Some("research"));
    assert_eq!(event.auto_skill.as_deref(), Some("research"));
}
