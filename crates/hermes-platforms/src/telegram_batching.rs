//! Port of `plugins/platforms/telegram/telegram_batching.py` (pinned `a6d60ed`).
//!
//! Telegram sends each album item (and each photo in a burst) as its own update.
//! The adapter merges them into one inbound event: attachments keep their own
//! inlining flag, the album's one caption is judged on its own so a command
//! caption still parses, and a question's resolved topic route is pinned before
//! it can join a batch.
//!
//! Divergence: upstream events are mutable `MessageEvent` objects with private
//! attributes; here those attributes are fields on [`Event`]. Callers supply the
//! caption-merge, route-key, recovery and reroute seams as closures, as upstream
//! callers do. No network or process state lives in this module.

use serde_json::{Map, Value};
use std::collections::HashMap;

/// The routing part of an inbound event that a batch merge needs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Source {
    pub thread_id: Option<String>,
}

/// Observable state of an inbound event through an album/photo-burst merge.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Event {
    pub text: Option<String>,
    pub media_urls: Vec<String>,
    pub media_types: Vec<String>,
    pub media_filenames: Vec<String>,
    pub media_text_inlined: Vec<Option<bool>>,
    pub source: Option<Source>,
    pub auto_skill: Option<String>,
    pub channel_prompt: Option<String>,
    pub metadata: Map<String, Value>,
    pub reply_expected: Option<bool>,
    /// Upstream's private `_telegram_caption_text`: text without inlined file content.
    pub caption_text: Option<String>,
    /// Upstream's private `_telegram_item_notes`, which a merge never dedupes away.
    pub item_notes: Vec<String>,
    pub routing_pinned: bool,
    pub routing_unbound: bool,
}

impl Event {
    /// One turn answers two events: an addressed expectation wins, then an unknown one.
    pub fn absorb_reply_expected(&mut self, other: &Event) {
        if self.reply_expected != Some(true) && other.reply_expected != Some(false) {
            self.reply_expected = other.reply_expected;
        }
    }

    /// Append another event's attachments, keeping each name on its own slot.
    pub fn extend_media(&mut self, other: &Event) {
        if !self.media_filenames.is_empty() || !other.media_filenames.is_empty() {
            let mut names = padded_names(self);
            names.extend(padded_names(other));
            self.media_filenames = names;
        }
        self.media_urls.extend(other.media_urls.iter().cloned());
        self.media_types.extend(other.media_types.iter().cloned());
    }
}

fn padded_names(event: &Event) -> Vec<String> {
    let mut names = event.media_filenames.clone();
    if names.len() < event.media_urls.len() {
        names.resize(event.media_urls.len(), String::new());
    } else {
        names.truncate(event.media_urls.len());
    }
    names
}

/// Legacy events left flags unspecified: pad them with `None` per attachment.
pub fn pad_inline_flags(event: &Event) -> Vec<Option<bool>> {
    let mut flags = event.media_text_inlined.clone();
    if flags.len() < event.media_urls.len() {
        flags.resize(event.media_urls.len(), None);
    }
    flags
}

/// The event's text without inlined file content (its full text when none was inlined).
pub fn caption_text(event: &Event) -> &str {
    event
        .caption_text
        .as_deref()
        .unwrap_or(event.text.as_deref().unwrap_or(""))
}

pub fn item_notes(event: &Event) -> &[String] {
    &event.item_notes
}

/// Whether a caption parses as a slash command. Desktop attachment refs are
/// stripped first, and paths are not command names.
pub fn caption_is_command(caption: &str) -> bool {
    let text = strip_attachment_refs(caption);
    if !text.starts_with('/') {
        return false;
    }
    let token = text.split_whitespace().next().unwrap_or("");
    let name = token[1..].split('@').next().unwrap_or("").to_lowercase();
    !name.contains('/')
}

fn strip_attachment_refs(text: &str) -> &str {
    let mut rest = text.trim();
    loop {
        let Some(after_at) = rest.strip_prefix('@') else {
            return rest;
        };
        let lower = after_at.to_ascii_lowercase();
        let kind_len = if lower.starts_with("image:") {
            6
        } else if lower.starts_with("file:") {
            5
        } else if lower.starts_with("url:") {
            4
        } else {
            return rest;
        };
        let after_kind = &after_at[kind_len..];
        let Some(newline) = after_kind.find('\n') else {
            return if after_kind.is_empty() { after_at } else { "" };
        };
        if newline == 0 {
            return rest;
        }
        rest = after_kind[newline + 1..].trim();
    }
}

/// Upstream `BasePlatformAdapter._merge_caption`: append a new caption unless an
/// identical stripped paragraph is already present.
pub fn merge_caption(existing: Option<&str>, new_text: &str) -> String {
    let Some(existing) = existing.filter(|text| !text.is_empty()) else {
        return new_text.to_string();
    };
    if existing
        .split("\n\n")
        .any(|paragraph| paragraph.trim() == new_text.trim())
    {
        return existing.to_string();
    }
    format!("{existing}\n\n{new_text}").trim().to_string()
}

/// A command caption carried by a later item leads, so it still parses.
pub fn command_first<F>(captions: &str, incoming: &str, merge: &F) -> Option<String>
where
    F: Fn(Option<&str>, &str) -> String,
{
    if !captions.is_empty() && caption_is_command(incoming) && !caption_is_command(captions) {
        Some(merge(Some(incoming), captions))
    } else {
        None
    }
}

/// One item's caption with its own notes kept, deduping a note already at the end.
pub fn merged_text<F>(
    text: Option<&str>,
    event: &Event,
    incoming: Option<&str>,
    merge: &F,
) -> Option<String>
where
    F: Fn(Option<&str>, &str) -> String,
{
    let mut caption = incoming.unwrap_or("").to_string();
    let mut notes: Vec<String> = Vec::new();
    for note in item_notes(event).iter().rev() {
        if caption.ends_with(note) {
            caption.truncate(caption.len() - note.len());
            caption = caption.trim_end_matches('\n').to_string();
            notes.insert(0, note.clone());
        }
    }
    let mut result = if caption.is_empty() {
        text.map(str::to_string)
    } else {
        Some(merge(text, &caption))
    };
    for note in notes {
        result = Some(match result {
            Some(text) if !text.is_empty() => format!("{text}\n\n{note}"),
            _ => note,
        });
    }
    result
}

/// Give an event the session route already resolved on another event, and pin it.
pub fn adopt_routing(event: &mut Event, routed: &Event) {
    let same_thread = thread_id(event) == thread_id(routed);
    event.routing_unbound = same_thread;
    event.source = routed.source.clone();
    event.auto_skill = routed.auto_skill.clone();
    event.channel_prompt = routed.channel_prompt.clone();
    event.routing_pinned = true;
}

/// Route an event before it can join a batch, then pin the result. Only a pinned
/// event that recovery left unbound may be routed again.
pub fn resolve_routing<G>(event: &mut Event, unbound_again: bool, recover: G)
where
    G: FnOnce(&mut Event),
{
    if event.source.is_none() {
        return;
    }
    if event.routing_pinned && !(unbound_again && event.routing_unbound) {
        return;
    }
    let before = thread_id(event);
    if !has_session_key(event) {
        recover(event);
        event.routing_unbound = thread_id(event) == before;
    }
    event.routing_pinned = true;
}

fn thread_id(event: &Event) -> Option<String> {
    event
        .source
        .as_ref()
        .and_then(|source| source.thread_id.clone())
}

fn has_session_key(event: &Event) -> bool {
    event
        .metadata
        .get("gateway_session_key")
        .map(|value| match value {
            Value::String(text) => !text.trim().is_empty(),
            Value::Null => false,
            other => !other.to_string().trim().is_empty(),
        })
        .unwrap_or(false)
}

/// Merge an album/photo-burst item into its pending batch and return the lane
/// used. An event whose route differs from the base lane joins a `key|route`
/// lane; the base lane is re-routed first when its own route was not found.
pub fn merge_batched_event<F, R, G>(
    pending: &mut HashMap<String, Event>,
    key: &str,
    event: Event,
    merge: &F,
    route_key: &R,
    reroute: G,
) -> String
where
    F: Fn(Option<&str>, &str) -> String,
    R: Fn(&Event) -> Option<String>,
    G: FnMut(&mut Event),
{
    let route = route_key(&event);
    let mut reroute = reroute;
    let mut lane = format!("{key}|{}", route.as_deref().unwrap_or("None"));
    let base_differs = pending
        .get(key)
        .is_some_and(|base| route_key(base) != route);
    if let Some(base) = pending.get_mut(key).filter(|_| base_differs) {
        reroute(base);
    }
    let base_route = pending.get(key).and_then(route_key);
    if !pending.contains_key(&lane) && (base_route.is_none() || base_route == route) {
        lane = key.to_string();
    }

    let Some(existing) = pending.get_mut(&lane) else {
        pending.insert(lane.clone(), event);
        return lane;
    };

    let existing_caption = caption_text(existing).to_string();
    let incoming_caption = caption_text(&event).to_string();
    let incoming_text = event.text.clone();
    existing.absorb_reply_expected(&event);
    let mut flags = pad_inline_flags(existing);
    flags.extend(pad_inline_flags(&event));
    existing.media_text_inlined = flags;
    existing.extend_media(&event);

    let captions = command_first(&existing_caption, &incoming_caption, merge)
        .or_else(|| {
            merged_text(
                Some(&existing_caption),
                &event,
                Some(&incoming_caption),
                merge,
            )
        })
        .unwrap_or_default();
    let text = merged_text(
        existing.text.as_deref(),
        &event,
        incoming_text.as_deref(),
        merge,
    );
    existing.text = text;

    if existing.caption_text.is_some() || event.caption_text.is_some() {
        existing.caption_text = Some(captions.clone());
        if caption_is_command(&captions) {
            existing.text = Some(captions);
            existing.media_text_inlined = pad_inline_flags(existing)
                .into_iter()
                .map(|flag| {
                    if flag == Some(true) {
                        Some(false)
                    } else {
                        flag
                    }
                })
                .collect();
        }
    }
    lane
}
