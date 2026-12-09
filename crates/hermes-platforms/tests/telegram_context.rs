//! Upstream-derived parity tests for `plugins/platforms/telegram/telegram_context.py`
//! (pinned `a6d60ed`). Cases mirror `tests/gateway/test_telegram_group_gating.py`
//! (`test_reply_expected_follows_who_the_group_message_addresses`) and
//! `tests/plugins/platforms/telegram/test_rich_message_addressing.py`.
//! The adapter seams are test doubles; the decisions under test are the real port.

use hermes_platforms::telegram_context::{
    addressing_text, group_identity_prompt, group_reply_expected, group_trigger_text,
    mentions_other_participants, starts_with_other_participant_mention, Bot, ContextAdapter,
    Entity, EntityKind, Message, Reply,
};

fn mention(offset: usize, handle: &str) -> Entity {
    Entity {
        kind: EntityKind::Mention,
        offset,
        length: handle.len(),
        user_id: None,
    }
}

fn text_mention(user_id: i64) -> Entity {
    Entity {
        kind: EntityKind::TextMention,
        offset: 0,
        length: 1,
        user_id: Some(user_id),
    }
}

fn group(text: &str) -> Message {
    Message {
        text: text.to_string(),
        chat_type: "group".to_string(),
        ..Message::default()
    }
}

fn with_mention(mut message: Message, handle: &str) -> Message {
    let offset = addressing_text(&message).find(handle).unwrap();
    let entity = mention(offset, handle);
    if message.text.contains(handle) {
        message.entities.push(entity);
    } else if message.caption.contains(handle) {
        message.caption_entities.push(entity);
    } else {
        message.rich_entities.push(entity);
    }
    message
}

fn test_adapter() -> ContextAdapter {
    ContextAdapter {
        bot: Some(Bot {
            id: Some(999),
            username: Some("hermes_bot".to_string()),
        }),
        is_group_chat: Some(Box::new(|message| message.chat_type == "group")),
        is_reply_to_bot: Some(Box::new(|message| {
            message.reply_to.as_ref().and_then(|reply| reply.author_id) == Some(999)
        })),
        mentions_bot: Some(Box::new(|message| {
            [
                (&message.text, &message.entities),
                (&message.caption, &message.caption_entities),
                (&message.rich_text, &message.rich_entities),
            ]
            .iter()
            .any(|(text, entities)| {
                entities.iter().any(|entity| {
                    entity.kind == EntityKind::Mention
                        && text.get(entity.offset..entity.offset + entity.length)
                            == Some("@hermes_bot")
                })
            })
        })),
        matches_mention_patterns: Some(Box::new(|message| {
            addressing_text(message).contains("hermes")
        })),
        clean_bot_trigger_text: Some(Box::new(|text| {
            text.map(|text| text.replace("@hermes_bot", "").trim().to_string())
        })),
    }
}

#[test]
fn other_participants_are_named_by_handle_or_user_id() {
    let adapter = test_adapter();
    let own = with_mention(group("@hermes_bot deploy"), "@hermes_bot");
    assert!(!mentions_other_participants(&adapter, &own));

    let both = with_mention(
        with_mention(group("@hermes_bot , @ops_bot listening?"), "@hermes_bot"),
        "@ops_bot",
    );
    assert!(mentions_other_participants(&adapter, &both));

    let mut text_mention_bot = group("hi");
    text_mention_bot.entities = vec![text_mention(999)];
    assert!(!mentions_other_participants(&adapter, &text_mention_bot));

    let mut text_mention_other = group("hi");
    text_mention_other.entities = vec![text_mention(222)];
    assert!(mentions_other_participants(&adapter, &text_mention_other));
}

#[test]
fn entity_spans_use_utf16_offsets() {
    let adapter = test_adapter();
    let mut message = group("🙂 @ops_bot deploy");
    // The emoji is two UTF-16 units, the space one: the handle starts at unit 3.
    message.entities = vec![mention(3, "@ops_bot")];
    assert!(mentions_other_participants(&adapter, &message));
}

#[test]
fn only_a_leading_foreign_mention_counts_as_a_new_addressee() {
    let adapter = test_adapter();
    let leading = with_mention(group("@ops_bot are we buying the fridge?"), "@ops_bot");
    assert!(starts_with_other_participant_mention(&adapter, &leading));

    let mid = with_mention(group("what did @ops_bot say?"), "@ops_bot");
    assert!(!starts_with_other_participant_mention(&adapter, &mid));
}

#[test]
fn reply_expected_follows_who_the_group_message_addresses() {
    let adapter = test_adapter();
    let cases: Vec<(Message, Option<bool>)> = vec![
        (
            with_mention(group("@hermes_bot when is rent due?"), "@hermes_bot"),
            Some(true),
        ),
        (
            Message {
                reply_to: Some(Reply {
                    message_id: Some(10),
                    author_id: Some(999),
                    ..Reply::default()
                }),
                ..group("sure, saturday")
            },
            Some(true),
        ),
        (group("hermes, add milk to the list"), Some(true)),
        (
            Message {
                text: String::new(),
                caption: "/status".to_string(),
                ..group("")
            },
            Some(true),
        ),
        (group(" /status"), Some(true)),
        (
            Message {
                chat_type: "private".to_string(),
                ..group("hello")
            },
            Some(true),
        ),
        (
            Message {
                reply_to: Some(Reply {
                    message_id: Some(10),
                    author_id: Some(222),
                    ..Reply::default()
                }),
                ..group("yes, saturday")
            },
            Some(false),
        ),
        (
            with_mention(group("@alice are we buying the fridge?"), "@alice"),
            Some(false),
        ),
        (group("the fridge arrives on saturday"), Some(false)),
        (group("are we buying the fridge on saturday?"), None),
        (with_mention(group("what did @alice say?"), "@alice"), None),
        (
            Message {
                is_topic_message: true,
                message_thread_id: Some(5),
                reply_to: Some(Reply {
                    message_id: Some(5),
                    author_id: Some(222),
                    ..Reply::default()
                }),
                ..group("anyone up for dinner?")
            },
            None,
        ),
        (
            Message {
                reply_to: Some(Reply::default()),
                ..group("agreed?")
            },
            None,
        ),
        (
            Message {
                reply_to: Some(Reply {
                    message_id: Some(10),
                    author_id: Some(777000),
                    sender_chat: true,
                }),
                ..group("when does it start?")
            },
            None,
        ),
        (
            Message {
                text: String::new(),
                voice: true,
                ..group("")
            },
            None,
        ),
        (
            Message {
                text: String::new(),
                audio: true,
                video_note: true,
                ..group("")
            },
            None,
        ),
        (
            Message {
                text: String::new(),
                caption: "the fridge arrives on saturday".to_string(),
                voice: true,
                ..group("")
            },
            Some(false),
        ),
        (
            Message {
                text: String::new(),
                ..group("")
            },
            Some(false),
        ),
    ];
    for (message, expected) in cases {
        assert_eq!(
            group_reply_expected(&adapter, &message, &message.chat_type),
            expected,
            "message {:?}",
            addressing_text(&message)
        );
    }
}

#[test]
fn rich_only_group_messages_are_addressed_like_plain_text() {
    let adapter = test_adapter();
    let plain = with_mention(group("@ops_bot deploy now"), "@ops_bot");
    let rich = Message {
        text: String::new(),
        rich_text: "@ops_bot deploy now".to_string(),
        ..group("")
    };
    let rich = with_mention(rich, "@ops_bot");
    assert_eq!(addressing_text(&plain), addressing_text(&rich));
    assert_eq!(
        group_reply_expected(&adapter, &plain, "group"),
        group_reply_expected(&adapter, &rich, "group")
    );
    assert_eq!(group_reply_expected(&adapter, &rich, "group"), Some(false));
}

#[test]
fn trigger_handle_is_stripped_only_for_the_sole_addressee() {
    let adapter = test_adapter();
    let sole = with_mention(group("@hermes_bot deploy"), "@hermes_bot");
    assert_eq!(
        group_trigger_text(&adapter, &sole, Some(&sole.text)),
        Some("deploy".to_string())
    );

    let both = with_mention(
        with_mention(group("@hermes_bot , @ops_bot listening?"), "@hermes_bot"),
        "@ops_bot",
    );
    assert_eq!(
        group_trigger_text(&adapter, &both, Some(&both.text)),
        Some(both.text.clone())
    );

    let dm = Message {
        chat_type: "private".to_string(),
        ..both
    };
    assert_eq!(
        group_trigger_text(&adapter, &dm, Some(&dm.text)),
        Some(", @ops_bot listening?".to_string())
    );
}

#[test]
fn identity_line_is_stable_and_only_added_in_groups_with_a_bot() {
    let adapter = test_adapter();
    let message = group("hello");
    let line = "Your Telegram bot username in this group: @hermes_bot. \
                Mentions of other bots are not requests for you to relay the message.";
    assert_eq!(
        group_identity_prompt(&adapter, &message, Some("You are Hermes.")),
        Some(format!("You are Hermes.\n\n{line}"))
    );
    assert_eq!(
        group_identity_prompt(&adapter, &message, None),
        Some(line.to_string())
    );

    let dm = Message {
        chat_type: "private".to_string(),
        ..message.clone()
    };
    assert_eq!(
        group_identity_prompt(&adapter, &dm, Some("You are Hermes.")),
        Some("You are Hermes.".to_string())
    );

    let no_bot = ContextAdapter {
        bot: None,
        ..test_adapter()
    };
    assert_eq!(
        group_identity_prompt(&no_bot, &message, Some("You are Hermes.")),
        Some("You are Hermes.".to_string())
    );

    let no_username = ContextAdapter {
        bot: Some(Bot {
            id: Some(999),
            username: None,
        }),
        ..test_adapter()
    };
    assert_eq!(
        group_identity_prompt(&no_username, &message, Some("You are Hermes.")),
        Some("You are Hermes.".to_string())
    );
}
