//! Behavior contract for `plugins/platforms/telegram/telegram_topic_transfer.py` @ a6d60ed.
//! Upstream scenarios come from `tests/gateway/test_telegram_dm_topic_auto_transfer.py`.
//! No network, no project code execution: the transfer hook and authorization check are local
//! closures, the topic cache/config are data, and every assertion is on the rewritten event.

use hermes_platforms::telegram_topic_transfer::{
    apply_root_dm_topic_transfer, apply_topic_prompt_inputs, apply_topic_recovery_with_inputs,
    MessageEvent, MessageKind, Source, TopicTransfer, TopicTransferAdapter, TransferResult,
};
use serde_json::{json, Map};
use std::cell::RefCell;
use std::rc::Rc;

const CHAT: &str = "208214988";

fn event() -> MessageEvent {
    MessageEvent {
        text: "plan the migration".to_string(),
        source: Some(Source {
            chat_id: CHAT.to_string(),
            user_id: Some("42".to_string()),
            message_id: Some("4242".to_string()),
            ..Source::default()
        }),
        message_id: Some("4242".to_string()),
        allow_gateway_control: true,
        ..MessageEvent::default()
    }
}

fn with_topics(mut adapter: TopicTransferAdapter) -> TopicTransferAdapter {
    adapter.dm_topics = vec![
        (format!("{CHAT}:Research"), 222),
        (format!("{CHAT}:Fresh"), 777),
    ];
    adapter.dm_topics_config = vec![json!({
        "chat_id": CHAT,
        "topics": [
            {"name": "Research", "skill": "arxiv"},
            {"name": "Fresh", "skill": "fresh-skill"}
        ]
    })];
    let mut prompts = Map::new();
    prompts.insert(CHAT.to_string(), json!("root prompt"));
    prompts.insert("222".to_string(), json!("lobby prompt"));
    prompts.insert("777".to_string(), json!("topic prompt"));
    let mut extra = Map::new();
    extra.insert(
        "channel_prompts".to_string(),
        serde_json::Value::Object(prompts),
    );
    adapter.config_extra = extra;
    adapter
}

fn counting_hook(
    calls: Rc<RefCell<usize>>,
    thread_id: &'static str,
    created: bool,
) -> Box<dyn FnMut(&Source) -> TransferResult> {
    Box::new(move |_source: &Source| {
        *calls.borrow_mut() += 1;
        Ok(Some(TopicTransfer {
            thread_id: thread_id.to_string(),
            created,
        }))
    })
}

#[test]
fn fresh_topic_moves_turn_and_clears_reply_anchor() {
    let calls = Rc::new(RefCell::new(0));
    let mut adapter = with_topics(TopicTransferAdapter {
        topic_transfer_fn: Some(counting_hook(Rc::clone(&calls), "777", true)),
        ..TopicTransferAdapter::default()
    });
    let mut event = event();

    apply_root_dm_topic_transfer(&mut adapter, &mut event);

    let source = event.source.as_ref().unwrap();
    assert_eq!(source.thread_id.as_deref(), Some("777"));
    assert_eq!(
        source.message_id, None,
        "root DM cannot anchor a reply in the topic"
    );
    assert_eq!(source.chat_topic.as_deref(), Some("Fresh"));
    assert_eq!(event.reply_anchor_override.as_deref(), Some(""));
    assert_eq!(event.auto_skill.as_deref(), Some("fresh-skill"));
    assert_eq!(event.channel_prompt.as_deref(), Some("topic prompt"));
    assert_eq!(*calls.borrow(), 1);
    // The hook sees the root DM, before the rewrite.
    assert_eq!(source.chat_id, CHAT);
}

#[test]
fn fallback_topic_keeps_reply_anchor_and_takes_its_prompt_inputs() {
    let calls = Rc::new(RefCell::new(0));
    let mut adapter = with_topics(TopicTransferAdapter {
        topic_transfer_fn: Some(counting_hook(Rc::clone(&calls), "222", false)),
        ..TopicTransferAdapter::default()
    });
    let mut event = event();

    apply_root_dm_topic_transfer(&mut adapter, &mut event);

    let source = event.source.as_ref().unwrap();
    assert_eq!(source.thread_id.as_deref(), Some("222"));
    assert_eq!(source.message_id.as_deref(), Some("4242"));
    assert_eq!(event.reply_anchor_override, None);
    assert_eq!(source.chat_topic.as_deref(), Some("Research"));
    assert_eq!(event.auto_skill.as_deref(), Some("arxiv"));
    assert_eq!(event.channel_prompt.as_deref(), Some("lobby prompt"));
    assert_eq!(*calls.borrow(), 1);
}

fn no_transfer(setup: impl FnOnce(&mut TopicTransferAdapter, &mut MessageEvent)) {
    let calls = Rc::new(RefCell::new(0));
    let mut adapter = with_topics(TopicTransferAdapter {
        topic_transfer_fn: Some(counting_hook(Rc::clone(&calls), "777", true)),
        ..TopicTransferAdapter::default()
    });
    let mut event = event();
    setup(&mut adapter, &mut event);
    let before = event.clone();

    apply_root_dm_topic_transfer(&mut adapter, &mut event);

    assert_eq!(event, before);
    assert_eq!(
        *calls.borrow(),
        0,
        "transfer hook must not run for this event"
    );
}

#[test]
fn guarded_events_are_never_moved() {
    no_transfer(|adapter, _| adapter.topic_transfer_fn = None);
    no_transfer(|_, event| event.source.as_mut().unwrap().chat_type = "group".to_string());
    no_transfer(|_, event| event.source = None);
    no_transfer(|_, event| event.internal = true);
    no_transfer(|_, event| event.text = "/topic help".to_string());
    no_transfer(|_, event| {
        event
            .metadata
            .insert("gateway_session_key".to_string(), json!("  agent:main  "));
    });
    no_transfer(|adapter, _| {
        adapter.authorization_check = Some(Box::new(|_user, _chat_type, _chat_id| false));
    });
}

#[test]
fn plaintext_restart_is_a_lobby_command_and_is_idempotent() {
    let calls = Rc::new(RefCell::new(0));
    let mut adapter = with_topics(TopicTransferAdapter {
        topic_transfer_fn: Some(counting_hook(Rc::clone(&calls), "777", true)),
        ..TopicTransferAdapter::default()
    });
    let mut event = event();

    for phrase in ["please restart the gateway", "Restart Hermes!"] {
        event.text = phrase.to_string();
        apply_root_dm_topic_transfer(&mut adapter, &mut event);
        assert_eq!(event.text, "/restart");
        assert_eq!(event.source.as_ref().unwrap().thread_id, None);
        assert_eq!(*calls.borrow(), 0);
    }

    let before = event.clone();
    apply_root_dm_topic_transfer(&mut adapter, &mut event);
    assert_eq!(event, before);
}

#[test]
fn hook_failure_is_a_no_op() {
    let mut adapter = TopicTransferAdapter {
        topic_transfer_fn: Some(Box::new(|_| Err("createForumTopic failed".to_string()))),
        ..TopicTransferAdapter::default()
    };
    let mut event = event();
    let before = event.clone();

    apply_root_dm_topic_transfer(&mut adapter, &mut event);

    assert_eq!(event, before);
}

#[test]
fn recovery_applies_prompt_inputs_only_when_the_thread_changes() {
    let adapter = with_topics(TopicTransferAdapter::default());
    let mut event = event();
    event.source.as_mut().unwrap().thread_id = Some("1".to_string());
    event.source.as_mut().unwrap().chat_topic = Some("Old".to_string());
    event.auto_skill = Some("old-skill".to_string());
    event.channel_prompt = Some("old prompt".to_string());

    apply_topic_recovery_with_inputs(&adapter, &mut event, |event| {
        event.source.as_mut().unwrap().thread_id = Some("222".to_string());
    });

    assert_eq!(
        event.source.as_ref().unwrap().thread_id.as_deref(),
        Some("222")
    );
    assert_eq!(
        event.source.as_ref().unwrap().chat_topic.as_deref(),
        Some("Research")
    );
    assert_eq!(event.auto_skill.as_deref(), Some("arxiv"));
    assert_eq!(event.channel_prompt.as_deref(), Some("lobby prompt"));

    let mut untouched = event.clone();
    apply_topic_recovery_with_inputs(&adapter, &mut untouched, |event| {
        event.text = "a lobby message".to_string();
    });
    assert_ne!(untouched, event); // text changed, inputs stayed put
    assert_eq!(untouched.auto_skill.as_deref(), Some("arxiv"));
    assert_eq!(untouched.channel_prompt.as_deref(), Some("lobby prompt"));
}

#[test]
fn channel_prompt_prefers_thread_then_parent_and_ignores_blank_values() {
    let mut adapter = TopicTransferAdapter::default();
    let mut prompts = Map::new();
    prompts.insert(CHAT.to_string(), json!("root prompt"));
    prompts.insert("777".to_string(), json!("   "));
    let mut extra = Map::new();
    extra.insert(
        "channel_prompts".to_string(),
        serde_json::Value::Object(prompts),
    );
    adapter.config_extra = extra;
    let mut event = event();
    event.source.as_mut().unwrap().thread_id = Some("777".to_string());

    apply_topic_prompt_inputs(&adapter, &mut event);
    assert_eq!(event.channel_prompt.as_deref(), Some("root prompt"));
    assert_eq!(event.source.as_ref().unwrap().chat_topic, None);

    adapter.config_extra.insert(
        "channel_prompts".to_string(),
        json!(["not", "a", "mapping"]),
    );
    apply_topic_prompt_inputs(&adapter, &mut event);
    assert_eq!(event.channel_prompt, None);
}

#[test]
fn non_text_events_cannot_be_coerced_into_commands() {
    let calls = Rc::new(RefCell::new(0));
    let mut adapter = with_topics(TopicTransferAdapter {
        topic_transfer_fn: Some(counting_hook(Rc::clone(&calls), "777", true)),
        ..TopicTransferAdapter::default()
    });
    let mut event = event();
    event.message_type = MessageKind::Other;
    event.text = "restart gateway".to_string();

    apply_root_dm_topic_transfer(&mut adapter, &mut event);

    assert_eq!(event.text, "restart gateway");
    assert_eq!(
        event.source.as_ref().unwrap().thread_id.as_deref(),
        Some("777")
    );
    assert_eq!(*calls.borrow(), 1);
}
