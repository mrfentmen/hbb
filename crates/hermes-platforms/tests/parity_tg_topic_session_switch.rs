//! Parity for `tests/gateway/test_telegram_topic_session_switch.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: `resume` in topic `17585` rebinds the event to
//! that topic and applies its name/skill/prompt; a session bound to another
//! topic is refused by the caller's authorization seam; recovery only
//! reapplies prompt inputs when the thread id actually changes.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::telegram_topic_transfer::{
    apply_root_dm_topic_transfer, apply_topic_recovery_with_inputs, MessageEvent, Source,
    TopicTransfer, TopicTransferAdapter,
};
use serde_json::json;

fn new_event(text: &str) -> MessageEvent {
    MessageEvent {
        text: text.into(),
        source: Some(Source {
            chat_id: "208214988".into(),
            user_id: Some("208214988".into()),
            message_id: Some("27166".into()),
            ..Source::default()
        }),
        ..MessageEvent::default()
    }
}

fn adapter(thread_id: i64) -> TopicTransferAdapter {
    let mut adapter = TopicTransferAdapter {
        topic_transfer_fn: Some(Box::new(move |_| {
            Ok(Some(TopicTransfer {
                thread_id: thread_id.to_string(),
                created: false,
            }))
        })),
        ..TopicTransferAdapter::default()
    };
    adapter
        .dm_topics
        .push(("208214988:Quarterly Tax Planning".into(), thread_id));
    adapter.dm_topics_config.push(json!({
        "chat_id": "208214988",
        "topics": [{"name": "Quarterly Tax Planning", "skill": "finance"}],
    }));
    adapter.config_extra.insert(
        "channel_prompts".into(),
        json!({"17585": "tax prompt", "208214988": "dm prompt"}),
    );
    adapter
}

#[test]
fn resume_in_a_topic_rebinds_source_and_keeps_its_message_id() {
    let mut adapter = adapter(17585);
    let mut event = new_event("resume sess-topic");
    apply_root_dm_topic_transfer(&mut adapter, &mut event);

    let source = event.source.as_ref().unwrap();
    assert_eq!(source.thread_id.as_deref(), Some("17585"));
    assert_eq!(source.message_id.as_deref(), Some("27166"));
    assert_eq!(source.chat_topic.as_deref(), Some("Quarterly Tax Planning"));
    assert_eq!(event.auto_skill.as_deref(), Some("finance"));
    assert_eq!(event.channel_prompt.as_deref(), Some("tax prompt"));
    assert_eq!(event.reply_anchor_override, None);
}

#[test]
fn a_session_bound_to_another_topic_is_refused_before_switching() {
    let mut adapter = adapter(17585);
    adapter.authorization_check = Some(Box::new(|_, _, _| false));
    let mut event = new_event("resume other-session");
    let before = event.clone();
    apply_root_dm_topic_transfer(&mut adapter, &mut event);
    assert_eq!(event, before);
}

#[test]
fn root_activation_without_a_transfer_creates_no_extra_topic() {
    let mut adapter = TopicTransferAdapter::default();
    let mut event = new_event("resume");
    let before = event.clone();
    apply_root_dm_topic_transfer(&mut adapter, &mut event);
    assert_eq!(event, before);
}

#[test]
fn recovery_reapplies_inputs_only_after_a_thread_change() {
    let adapter = adapter(17585);
    let mut event = new_event("resume");
    if let Some(source) = event.source.as_mut() {
        source.thread_id = Some("17585".into());
    }
    let before = event.source.clone();
    apply_topic_recovery_with_inputs(&adapter, &mut event, |_| {});
    assert_eq!(event.source, before);
    assert_eq!(event.channel_prompt, None);

    let mut event = new_event("resume");
    apply_topic_recovery_with_inputs(&adapter, &mut event, |event| {
        if let Some(source) = event.source.as_mut() {
            source.thread_id = Some("17585".into());
        }
    });
    assert_eq!(event.source.unwrap().thread_id.as_deref(), Some("17585"));
    assert_eq!(event.auto_skill.as_deref(), Some("finance"));
    assert_eq!(event.channel_prompt.as_deref(), Some("tax prompt"));
}
