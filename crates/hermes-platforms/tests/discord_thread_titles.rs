//! Behavior contract for `plugins/platforms/discord/adapter_thread_titles.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_discord_auto_thread_rename_pin.py`: Hermes's own `replaced -> title`
//! step keeps the pinned name even with a lagging cache, any other rename retires the record, and a
//! failed or cancelled edit drops it without deleting a newer attempt's record.

use std::cell::RefCell;
use std::rc::Rc;

use hermes_platforms::discord_thread_titles::{
    format_thread_chat_name, guild_channel_labels, observe_raw_thread_update, Channel, ChannelInfo,
    GuildInfo, SemanticThreadRenames, ThreadInfo, ThreadUpdate, MAX_RECORDS,
};
use serde_json::json;

const OPENING: &str = "what broke?";
const TITLE: &str = "Database outage";

fn parent() -> ChannelInfo {
    ChannelInfo {
        name: Some("ops".into()),
        guild: Some(GuildInfo {
            name: Some("Hermes Server".into()),
        }),
    }
}

#[test]
fn hermes_title_keeps_the_pinned_name_until_a_moderator_renames() {
    let mut renames = SemanticThreadRenames::default();
    let attempt = renames.begin_attempt("800", OPENING, TITLE);
    renames.finish_attempt("800", attempt, true);
    renames.observe_event("800", TITLE);

    assert_eq!(renames.display_name("800", OPENING), OPENING);
    assert_eq!(renames.display_name("800", TITLE), OPENING);
    renames.observe_event("800", "Renamed by a moderator");
    assert_eq!(renames.display_name("800", TITLE), TITLE);
}

#[test]
fn a_moderator_round_trip_during_the_edit_retires_the_record() {
    let mut renames = SemanticThreadRenames::default();
    let attempt = renames.begin_attempt("800", OPENING, TITLE);
    renames.finish_attempt("800", attempt, true);
    for name in [TITLE, OPENING, TITLE] {
        renames.observe_event("800", name);
    }
    assert_eq!(renames.display_name("800", TITLE), TITLE);
}

#[test]
fn an_unfinished_edit_drops_only_its_own_record() {
    let mut renames = SemanticThreadRenames::default();
    let failed = renames.begin_attempt("800", OPENING, TITLE);
    renames.finish_attempt("800", failed, false);
    assert_eq!(renames.display_name("800", TITLE), TITLE);

    let outer = renames.begin_attempt("800", OPENING, TITLE);
    let inner = renames.begin_attempt("800", OPENING, TITLE);
    renames.finish_attempt("800", inner, true);
    renames.finish_attempt("800", outer, false);
    assert_eq!(renames.display_name("800", TITLE), OPENING);
}

#[test]
fn repeated_event_names_do_not_retire_the_record() {
    let mut renames = SemanticThreadRenames::default();
    let attempt = renames.begin_attempt("800", OPENING, TITLE);
    renames.finish_attempt("800", attempt, true);
    renames.observe_event("800", TITLE);
    renames.observe_event("800", TITLE);
    assert_eq!(renames.display_name("800", OPENING), OPENING);
}

#[test]
fn the_oldest_record_is_evicted_at_the_cap() {
    let mut renames = SemanticThreadRenames::default();
    for index in 0..=MAX_RECORDS {
        let attempt = renames.begin_attempt(&format!("thread-{index}"), OPENING, TITLE);
        renames.finish_attempt(&format!("thread-{index}"), attempt, true);
    }
    assert_eq!(renames.display_name("thread-0", TITLE), TITLE);
    assert_eq!(
        renames.display_name(&format!("thread-{MAX_RECORDS}"), TITLE),
        OPENING
    );
}

#[test]
fn forum_threads_render_guild_parent_and_thread() {
    let thread = ThreadInfo {
        id: "800".into(),
        name: Some(OPENING.into()),
        parent: Some(parent()),
        guild: None,
    };
    let mut renames = SemanticThreadRenames::default();
    let rendered = format_thread_chat_name(&thread, &mut renames, |_| true);
    assert_eq!(rendered, "Hermes Server / ops / what broke?");
}

#[test]
fn non_forum_threads_and_bare_threads_render_fallbacks() {
    let mut thread = ThreadInfo {
        id: "800".into(),
        name: Some(OPENING.into()),
        parent: Some(parent()),
        guild: None,
    };
    let mut renames = SemanticThreadRenames::default();
    assert_eq!(
        format_thread_chat_name(&thread, &mut renames, |_| false),
        "Hermes Server / #ops / what broke?"
    );

    thread.guild = None;
    thread.parent = Some(ChannelInfo {
        name: Some("ops".into()),
        guild: None,
    });
    assert_eq!(
        format_thread_chat_name(&thread, &mut renames, |_| false),
        "ops / what broke?"
    );

    thread.parent = None;
    thread.name = None;
    assert_eq!(
        format_thread_chat_name(&thread, &mut renames, |_| false),
        "800"
    );
}

#[test]
fn guild_channel_labels_distinguish_threads_from_channels() {
    let thread = ThreadInfo {
        id: "800".into(),
        name: Some(TITLE.into()),
        parent: Some(parent()),
        guild: None,
    };
    let mut renames = SemanticThreadRenames::default();
    let attempt = renames.begin_attempt("800", OPENING, TITLE);
    renames.finish_attempt("800", attempt, true);
    renames.observe_event("800", TITLE);

    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&seen);
    let (chat_name, topic) = guild_channel_labels(
        &Channel::Thread(thread),
        &mut renames,
        |_| false,
        |_channel, is_thread| {
            sink.borrow_mut().push(is_thread);
            Some("thread topic".into())
        },
    );
    assert_eq!(chat_name, "Hermes Server / #ops / what broke?");
    assert_eq!(topic.as_deref(), Some("thread topic"));
    assert_eq!(*seen.borrow(), vec![true]);

    let channel = Channel::Guild {
        id: "700".into(),
        name: Some("general".into()),
        guild: Some(GuildInfo {
            name: Some("Hermes Server".into()),
        }),
    };
    let (chat_name, topic) = guild_channel_labels(
        &channel,
        &mut renames,
        |_| false,
        |_channel, is_thread| {
            sink.borrow_mut().push(is_thread);
            Some("channel topic".into())
        },
    );
    assert_eq!(chat_name, "Hermes Server / #general");
    assert_eq!(topic.as_deref(), Some("channel topic"));
    assert_eq!(*seen.borrow(), vec![true, false]);
}

#[test]
fn raw_thread_updates_only_observe_string_names() {
    let mut renames = SemanticThreadRenames::default();
    let attempt = renames.begin_attempt("800", OPENING, TITLE);
    renames.finish_attempt("800", attempt, true);

    let numeric = ThreadUpdate {
        thread_id: "800".into(),
        data: json!({"name": 42}).as_object().unwrap().clone(),
    };
    observe_raw_thread_update(&numeric, &mut renames);
    assert_eq!(renames.display_name("800", OPENING), OPENING);

    let named = ThreadUpdate {
        thread_id: "800".into(),
        data: json!({"name": TITLE}).as_object().unwrap().clone(),
    };
    observe_raw_thread_update(&named, &mut renames);
    assert_eq!(renames.display_name("800", TITLE), OPENING);
}

#[test]
fn observing_an_unknown_thread_is_a_noop() {
    let mut renames = SemanticThreadRenames::default();
    renames.observe_event("missing", TITLE);
    assert_eq!(renames.display_name("missing", TITLE), TITLE);
}
