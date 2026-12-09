//! Behavior parity for `plugins/platforms/telegram/telegram_addressing.py` @ `a6d60ed`.
//!
//! Upstream vectors: `tests/gateway/test_telegram_leading_bot_mentions.py`,
//! `tests/gateway/test_telegram_command_botname.py` and
//! `tests/plugins/platforms/telegram/test_rich_message_addressing.py`. Assertions here are on the
//! ported functions directly (the adapter's other-participant exception belongs to
//! `telegram_context`, not this module). Executable checks deferred to CI (RULES §0.1).

use hermes_platforms::platforms::telegram::telegram_addressing::{
    clean_bot_trigger_text, foreign_command_target, leading_bot_handles, Entity, EntityKind,
    Message,
};
use serde_json::json;
use std::collections::BTreeSet;

const BOT: &str = "hermes_bot";

fn entity(kind: EntityKind, text: &str, span: &str) -> Entity {
    let offset = text.find(span).expect("span present");
    Entity {
        kind,
        offset: offset as i64,
        length: (span.encode_utf16().count()) as i64,
    }
}

fn mention(text: &str, span: &str) -> Entity {
    entity(EntityKind::Mention, text, span)
}

fn bot_command(text: &str, span: &str) -> Entity {
    entity(EntityKind::BotCommand, text, span)
}

fn plain(text: &str, entities: Vec<Entity>) -> Message {
    Message {
        text: Some(text.to_string()),
        entities,
        ..Message::default()
    }
}

fn is_bot(handle: &str) -> bool {
    handle == BOT || handle.ends_with("bot")
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn clean(text: &str) -> String {
    clean_bot_trigger_text(Some(text), BOT).expect("text stays optional, not absent")
}

#[test]
fn leading_handles_read_only_a_head_run_of_plain_text() {
    for (text, expected) in [
        ("@OtherBot add a lead", &["otherbot"][..]),
        ("@BotA @OtherBot compare these", &["otherbot"]),
        (
            "@AgentBot @OtherBot compare these",
            &["agentbot", "otherbot"],
        ),
        ("@OtherBot: add a lead", &["otherbot"]),
        ("@alice @OtherBot do this", &["otherbot"]),
        ("/status@OtherBot", &["otherbot"]),
        ("@OtherBot moved the wiki", &["otherbot"]),
        ("Note: moved to @OtherBot, please confirm", &[]),
        ("moved to @OtherBot", &[]),
    ] {
        assert_eq!(
            leading_bot_handles(&plain(text, vec![]), is_bot),
            set(expected),
            "text {text:?}"
        );
    }
}

#[test]
fn entity_sources_only_count_entities_at_the_head() {
    let text = "`@OtherBot` add";
    let code = Entity {
        kind: EntityKind::Other("code".to_string()),
        offset: 0,
        length: (text.encode_utf16().count()) as i64,
    };
    assert!(leading_bot_handles(&plain(text, vec![code]), is_bot).is_empty());

    let text = "@OtherBot please deploy now";
    assert_eq!(
        leading_bot_handles(&plain(text, vec![mention(text, "@OtherBot")]), is_bot),
        set(&["otherbot"])
    );

    let caption = "The roof that @OtherBot quoted";
    let message = Message {
        caption: Some(caption.to_string()),
        caption_entities: vec![mention(caption, "@OtherBot")],
        ..Message::default()
    };
    assert!(leading_bot_handles(&message, is_bot).is_empty());
}

#[test]
fn own_handle_in_the_head_run_is_kept_but_a_later_one_is_not_leading() {
    let text = "@OtherBot @hermes_bot compare";
    let message = plain(
        text,
        vec![mention(text, "@OtherBot"), mention(text, "@hermes_bot")],
    );
    assert_eq!(
        leading_bot_handles(&message, is_bot),
        set(&["hermes_bot", "otherbot"])
    );

    let text = "@OtherBot hey @hermes_bot whatsup";
    let message = plain(
        text,
        vec![mention(text, "@OtherBot"), mention(text, "@hermes_bot")],
    );
    // The head run stops at the non-handle word "hey"; own-handle-anywhere is the
    // adapter's separate check, not leading_bot_handles'.
    assert_eq!(leading_bot_handles(&message, is_bot), set(&["otherbot"]));
}

#[test]
fn only_an_opening_command_can_target_another_bot() {
    let text = "/model@OtherBot gpt-5 @hermes_bot";
    assert_eq!(
        foreign_command_target(&plain(text, vec![]), BOT).as_deref(),
        Some("otherbot")
    );
    assert_eq!(
        foreign_command_target(
            &plain(
                text,
                vec![
                    bot_command(text, "/model@OtherBot"),
                    mention(text, "@hermes_bot"),
                ],
            ),
            BOT,
        )
        .as_deref(),
        Some("otherbot")
    );

    // A code entity at that offset is not Telegram's bot_command entity.
    let mut code = bot_command(text, "/model@OtherBot");
    code.kind = EntityKind::Other("code".to_string());
    assert_eq!(
        foreign_command_target(&plain(text, vec![code, mention(text, "@hermes_bot")]), BOT,),
        None
    );

    let own = "/model@hermes_bot gpt-5 @hermes_bot";
    assert_eq!(foreign_command_target(&plain(own, vec![]), BOT), None);

    let addressed = "@hermes_bot /model@jarvis gpt-5";
    assert_eq!(
        foreign_command_target(
            &plain(
                addressed,
                vec![
                    mention(addressed, "@hermes_bot"),
                    bot_command(addressed, "/model@jarvis"),
                ],
            ),
            BOT,
        )
        .as_deref(),
        Some("jarvis")
    );

    // With entities the command suffix may end before punctuation.
    let punctuated = "/model@OtherBot! gpt-5";
    assert_eq!(
        foreign_command_target(
            &plain(punctuated, vec![bot_command(punctuated, "/model@OtherBot")]),
            BOT,
        )
        .as_deref(),
        Some("otherbot")
    );
}

#[test]
fn command_menu_form_keeps_one_space_before_its_arguments() {
    for (text, expected) in [
        ("/reasoning@hermes_bot medium", "/reasoning medium"),
        (
            "/reasoning@hermes_bot: high --global",
            "/reasoning high --global",
        ),
        (
            "/memory@hermes_bot approve abc123",
            "/memory approve abc123",
        ),
        ("/new@hermes_bot", "/new"),
        ("@hermes_bot /model@hermes_bot gpt-5", "/model gpt-5"),
        ("@hermes_bot, /model gpt-5", "/model gpt-5"),
        ("/model @hermes_bot gpt-5", "/model gpt-5"),
        ("/model gpt-5 @hermes_bot", "/model gpt-5"),
        ("/model gpt-5 @hermes_bot @hermes_bot", "/model gpt-5"),
        (
            "/reasoning high @hermes_bot --global",
            "/reasoning high --global",
        ),
        ("/x a @hermes_bot -v", "/x a -v"),
        ("/x a @hermes_bot —global", "/x a —global"),
        ("/reload-mcp@hermes_bot x", "/reload-mcp x"),
    ] {
        assert_eq!(clean(text), expected, "text {text:?}");
    }
}

#[test]
fn legacy_command_and_prose_paths_keep_parent_cleanup() {
    for (text, expected) in [
        ("@hermes_bot /new@hermes_bot/log.txt", "/new/log.txt"),
        ("/new@hermes_bot/log.txt", "/new /log.txt"),
        ("/file.txt is missing", "/file.txt is missing"),
        (
            "/file-name.txt mentions @hermes_bot here",
            "/file-name.txt mentions here",
        ),
        ("/new", "/new"),
        ("/codex-runtime", "/codex-runtime"),
        ("@hermes_bot, summarize this", "summarize this"),
        ("thanks @hermes_bot", "thanks"),
        ("@hermes_bot", "@hermes_bot"),
    ] {
        assert_eq!(clean(text), expected, "text {text:?}");
    }
}

#[test]
fn empty_trigger_and_empty_username_are_returned_unchanged() {
    assert_eq!(clean_bot_trigger_text(None, BOT), None);
    assert_eq!(clean_bot_trigger_text(Some(""), BOT).as_deref(), Some(""));
    assert_eq!(
        clean_bot_trigger_text(Some(" @hermes_bot "), "").as_deref(),
        Some(" @hermes_bot ")
    );
}

#[test]
fn rich_only_message_is_addressed_like_the_same_plain_text() {
    let message = Message {
        rich_message: Some(json!({"blocks": [
            {"type": "paragraph", "text": "@otherbot please deploy now"},
            {"type": "paragraph", "text": "p2"}
        ]})),
        ..Message::default()
    };
    assert_eq!(leading_bot_handles(&message, is_bot), set(&["otherbot"]));

    let message = Message {
        rich_message: Some(json!({"blocks": [
            {"type": "paragraph", "text": "/status@other_bot now"},
            {"type": "paragraph", "text": "second paragraph"}
        ]})),
        ..Message::default()
    };
    assert_eq!(
        foreign_command_target(&message, BOT).as_deref(),
        Some("other_bot")
    );
}

#[test]
fn rich_code_and_linked_labels_address_no_one() {
    let message = Message {
        rich_message: Some(json!({"blocks": [
            {"type": "code", "text": "x"},
            {"type": "paragraph", "text": " @otherbot please explain"}
        ]})),
        ..Message::default()
    };
    assert!(leading_bot_handles(&message, is_bot).is_empty());

    let message = Message {
        rich_message: Some(json!({"blocks": [
            {"type": "paragraph", "text": [
                {"type": "url", "text": "/status@other_bot", "url": "STATUS_PAGE"},
                " @hermes_bot"
            ]}
        ]})),
        ..Message::default()
    };
    // A clickable command-shaped label is a text_link, not a bot_command entity.
    assert_eq!(foreign_command_target(&message, BOT), None);
    assert!(leading_bot_handles(&message, is_bot).is_empty());
}
