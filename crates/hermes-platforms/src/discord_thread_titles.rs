//! Port of `plugins/platforms/discord/adapter_thread_titles.py` (pinned `a6d60ed`).
//!
//! Hermes's own auto-thread title rename must not change the pinned session-context prompt. A
//! guarded rename records `replaced -> title` before its REST edit; only that exact gateway-event
//! step keeps the record. Any other observed name retires it, including a moderator later restoring
//! Hermes's title. Records are in-memory; after a restart a renamed thread renders once.
//!
//! Divergences: upstream is a `contextmanager` over an async REST edit and catches every exception
//! (including cancellation). Here the host calls [`SemanticThreadRenames::begin_attempt`] before the
//! edit and [`SemanticThreadRenames::finish_attempt`] with `success = false` on failure or
//! cancellation; panics are not caught. `discord.Thread` isinstance checks become the [`Channel`]
//! enum, and forum-parent/topic queries are caller-supplied closures.

use std::collections::VecDeque;

use serde_json::{Map, Value};

/// Hard cap on live rename records; the oldest attempt is evicted first.
pub const MAX_RECORDS: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq)]
struct TitleRename {
    id: u64,
    replaced: String,
    title: String,
    last_event_name: String,
    title_seen: bool,
}

/// Handle for one in-flight rename. The host passes it back to `finish_attempt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttemptToken {
    id: u64,
}

/// Hermes's latest guarded title rename per thread id, in insertion order.
#[derive(Debug, Clone, Default)]
pub struct SemanticThreadRenames {
    records: VecDeque<(String, TitleRename)>,
    next_id: u64,
}

impl SemanticThreadRenames {
    /// Record a rename before its REST edit; re-recording moves this thread to the newest slot.
    pub fn begin_attempt(&mut self, thread_id: &str, replaced: &str, title: &str) -> AttemptToken {
        self.next_id += 1;
        let id = self.next_id;
        if let Some(index) = self.index(thread_id) {
            self.records.remove(index);
        }
        self.records.push_back((
            thread_id.to_string(),
            TitleRename {
                id,
                replaced: replaced.to_string(),
                title: title.to_string(),
                last_event_name: replaced.to_string(),
                title_seen: false,
            },
        ));
        while self.records.len() > MAX_RECORDS {
            self.records.pop_front();
        }
        AttemptToken { id }
    }

    /// Drop the record only when this attempt still owns it; a newer attempt keeps its own record.
    pub fn finish_attempt(&mut self, thread_id: &str, token: AttemptToken, success: bool) {
        if success {
            return;
        }
        if let Some(index) = self.index(thread_id) {
            if self.records[index].1.id == token.id {
                self.records.remove(index);
            }
        }
    }

    /// Apply one gateway rename event; only Hermes's own replaced -> title step keeps the record.
    pub fn observe_event(&mut self, thread_id: &str, name: &str) {
        let Some(index) = self.index(thread_id) else {
            return;
        };
        let record = &mut self.records[index].1;
        if name == record.last_event_name {
            return;
        }
        if record.last_event_name == record.replaced && name == record.title {
            record.last_event_name = name.to_string();
        } else {
            self.records.remove(index);
        }
    }

    /// The display name for a thread currently called `name`.
    pub fn display_name(&mut self, thread_id: &str, name: &str) -> String {
        let Some(index) = self.index(thread_id) else {
            return name.to_string();
        };
        let record = &mut self.records[index].1;
        if name == record.title {
            record.title_seen = true;
            return record.replaced.clone();
        }
        if record.title_seen || name != record.replaced {
            self.records.remove(index);
        }
        name.to_string()
    }

    fn index(&self, thread_id: &str) -> Option<usize> {
        self.records
            .iter()
            .position(|(recorded_id, _)| recorded_id == thread_id)
    }
}

/// A Discord guild, reduced to the only field these helpers read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuildInfo {
    pub name: Option<String>,
}

/// A parent channel, including its own guild when the thread has none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelInfo {
    pub name: Option<String>,
    pub guild: Option<GuildInfo>,
}

/// A thread-like channel whose display name may be pinned by a rename record.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreadInfo {
    pub id: String,
    pub name: Option<String>,
    pub parent: Option<ChannelInfo>,
    pub guild: Option<GuildInfo>,
}

/// A guild channel or a thread, as handed to `_guild_channel_labels`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Channel {
    Thread(ThreadInfo),
    Guild {
        id: String,
        name: Option<String>,
        guild: Option<GuildInfo>,
    },
}

/// One raw `THREAD_UPDATE` payload, reduced to the fields the hook reads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ThreadUpdate {
    pub thread_id: String,
    pub data: Map<String, Value>,
}

/// Feed a raw gateway rename payload into the semantic rename tracker.
pub fn observe_raw_thread_update(update: &ThreadUpdate, renames: &mut SemanticThreadRenames) {
    let Some(name) = update.data.get("name").and_then(Value::as_str) else {
        return;
    };
    renames.observe_event(&update.thread_id, name);
}

fn non_empty(value: Option<&String>) -> Option<&str> {
    value.and_then(|text| (!text.is_empty()).then_some(text.as_str()))
}

/// Build a readable chat name for a thread, including forum or parent context when available.
pub fn format_thread_chat_name<F>(
    thread: &ThreadInfo,
    renames: &mut SemanticThreadRenames,
    is_forum_parent: F,
) -> String
where
    F: FnOnce(Option<&ChannelInfo>) -> bool,
{
    let raw_name = non_empty(thread.name.as_ref())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if thread.id.is_empty() {
                "thread".to_string()
            } else {
                thread.id.clone()
            }
        });
    let thread_name = renames.display_name(&thread.id, &raw_name);
    let parent = thread.parent.as_ref();
    let guild = thread
        .guild
        .as_ref()
        .or_else(|| parent.and_then(|p| p.guild.as_ref()));
    let guild_name = guild.and_then(|g| non_empty(g.name.as_ref()));
    let parent_name = parent.and_then(|p| non_empty(p.name.as_ref()));
    if is_forum_parent(parent) {
        if let (Some(guild), Some(parent)) = (guild_name, parent_name) {
            return format!("{guild} / {parent} / {thread_name}");
        }
    }
    match (guild_name, parent_name) {
        (Some(guild), Some(parent)) => format!("{guild} / #{parent} / {thread_name}"),
        (None, Some(parent)) => format!("{parent} / {thread_name}"),
        _ => thread_name,
    }
}

/// `(chat_name, chat_topic)` for a guild channel or thread, as a message posted there gets them.
pub fn guild_channel_labels<F, T>(
    channel: &Channel,
    renames: &mut SemanticThreadRenames,
    is_forum_parent: F,
    effective_topic: T,
) -> (String, Option<String>)
where
    F: FnOnce(Option<&ChannelInfo>) -> bool,
    T: FnOnce(&Channel, bool) -> Option<String>,
{
    match channel {
        Channel::Thread(thread) => (
            format_thread_chat_name(thread, renames, is_forum_parent),
            effective_topic(channel, true),
        ),
        Channel::Guild { id, name, guild } => {
            let chat_name = match (
                guild.as_ref().and_then(|g| non_empty(g.name.as_ref())),
                non_empty(name.as_ref()),
            ) {
                (Some(guild), Some(name)) => format!("{guild} / #{name}"),
                _ => non_empty(name.as_ref())
                    .map(str::to_string)
                    .unwrap_or_else(|| id.clone()),
            };
            (chat_name, effective_topic(channel, false))
        }
    }
}
