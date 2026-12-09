//! Parity for `tests/gateway/test_telegram_dm_topic_auto_transfer.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: opt-in root DM opens a fresh topic and its
//! first reply is sent by thread id alone; a topic-creation failure is a
//! no-op that leaves lobby recovery intact; a root-DM command stays in the
//! lobby; channel prompts prefer the exact thread id over the parent chat.
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::telegram_topic_transfer::{
    apply_root_dm_topic_transfer, apply_topic_prompt_inputs, MessageEvent, Source, TopicTransfer,
    TopicTransferAdapter,
};
use serde_json::json;

fn event(text: &str) -> MessageEvent {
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

#[test]
fn opt_in_transfer_opens_a_topic_and_clears_the_root_anchor() {
    let mut adapter = TopicTransferAdapter {
        topic_transfer_fn: Some(Box::new(|_| {
            Ok(Some(TopicTransfer {
                thread_id: "17585".into(),
                created: true,
            }))
        })),
        ..TopicTransferAdapter::default()
    };
    adapter.dm_topics.push(("208214988:Research".into(), 17585));
    adapter.dm_topics_config.push(json!({
        "chat_id": "208214988",
        "topics": [{"name": "Research", "skill": "deep-research"}],
    }));
    adapter.config_extra.insert(
        "channel_prompts".into(),
        json!({"17585": "thread prompt", "208214988": "dm prompt"}),
    );

    let mut event = event("start research");
    apply_root_dm_topic_transfer(&mut adapter, &mut event);

    let source = event.source.as_ref().unwrap();
    assert_eq!(source.thread_id.as_deref(), Some("17585"));
    assert_eq!(source.message_id, None);
    assert_eq!(source.chat_topic.as_deref(), Some("Research"));
    assert_eq!(event.reply_anchor_override.as_deref(), Some(""));
    assert_eq!(event.auto_skill.as_deref(), Some("deep-research"));
    assert_eq!(event.channel_prompt.as_deref(), Some("thread prompt"));
}

#[test]
fn topic_creation_failure_leaves_lobby_recovery_untouched() {
    let mut adapter = TopicTransferAdapter {
        topic_transfer_fn: Some(Box::new(|_| Err("createForumTopic: 429".into()))),
        ..TopicTransferAdapter::default()
    };
    let mut event = event("start research");
    let before = event.clone();
    apply_root_dm_topic_transfer(&mut adapter, &mut event);
    assert_eq!(event, before);
}

#[test]
fn root_dm_command_stays_in_the_lobby_even_when_opted_in() {
    let mut adapter = TopicTransferAdapter {
        topic_transfer_fn: Some(Box::new(|_| {
            Ok(Some(TopicTransfer {
                thread_id: "17585".into(),
                created: true,
            }))
        })),
        ..TopicTransferAdapter::default()
    };
    let mut event = event("/topic");
    event.allow_gateway_control = true;
    apply_root_dm_topic_transfer(&mut adapter, &mut event);
    assert_eq!(event.source.unwrap().thread_id, None);
}

#[test]
fn parent_chat_prompt_is_used_when_thread_has_no_prompt() {
    let mut adapter = TopicTransferAdapter::default();
    adapter.config_extra.insert(
        "channel_prompts".into(),
        json!({"208214988": "dm prompt", "9999": ""}),
    );
    let mut event = event("hello");
    if let Some(source) = event.source.as_mut() {
        source.thread_id = Some("9999".into());
    }
    apply_topic_prompt_inputs(&adapter, &mut event);
    assert_eq!(event.channel_prompt.as_deref(), Some("dm prompt"));
}
