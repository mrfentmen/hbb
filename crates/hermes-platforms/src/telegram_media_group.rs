//! Telegram album (`media_group_id`) debounce (@ `a6d60ed`).
//!
//! PARITY: `plugins/platforms/telegram/telegram_media_group.py`. Telegram sends each album item as
//! its own update and downloads it before merging; one chat's updates run one after another, so a
//! sibling's download can still be running when the first item's debounce fires. Every item counts
//! as in flight from the start of its handler, and a due flush waits for siblings up to a bound so
//! one stuck download cannot hold the album. Per-item notes are inlined into the text but kept
//! separately, because an album merge must never dedupe them away with a caption.
//!
//! Divergence: upstream is async and reads the adapter's config, merge hook, clock and dispatcher.
//! This crate owns only the state and decisions; the host supplies the merge, hold, scheduling and
//! dispatch, so no executor or gateway contract is implied. `elapsed` is measured from the end of
//! the debounce sleep; the host polls at [`IN_FLIGHT_POLL_SECONDS`].

use serde_json::{Map, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// Upstream private event attributes. An item's own notes must never be written to `metadata`:
/// native admission refuses metadata keys outside its allowlist.
pub const ITEM_NOTES_ATTR: &str = "_telegram_item_notes";
pub const CAPTION_TEXT_ATTR: &str = "_telegram_caption_text";

/// Upstream `TelegramAdapter.MEDIA_GROUP_WAIT_SECONDS`: default album debounce.
pub const DEFAULT_MEDIA_GROUP_WAIT_SECONDS: f64 = 1.5;
/// Bound on how long a due flush waits for in-flight siblings.
pub const MEDIA_GROUP_MAX_WAIT_SECONDS: Duration = Duration::from_secs(8);
pub const IN_FLIGHT_POLL_SECONDS: Duration = Duration::from_millis(50);
/// Ceiling for `extra.media_group_wait_seconds`.
pub const MAX_WAIT_SECONDS_CEILING: f64 = 10.0;

/// One inbound album item with the private state the merge reads. `caption_text = Some(..)` means
/// upstream's `_telegram_caption_text` attribute exists; it is the item's text without inlined file
/// content.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AlbumEvent {
    pub text: String,
    pub item_notes: Vec<String>,
    pub caption_text: Option<String>,
    pub media_text_inlined: Vec<bool>,
}

fn append_note(text: &mut String, note: &str) {
    if text.is_empty() {
        text.push_str(note);
    } else {
        text.push_str("\n\n");
        text.push_str(note);
    }
}

/// Append `note` to the item text (the caption survives) and record it as this item's own note.
pub fn add_item_note(event: &mut AlbumEvent, note: &str) {
    append_note(&mut event.text, note);
    event.item_notes.push(note.to_owned());
    if let Some(caption) = event.caption_text.as_mut() {
        append_note(caption, note);
    }
}

/// Copy of this item's notes, including notes identical to its caption.
pub fn item_notes(event: &AlbumEvent) -> Vec<String> {
    event.item_notes.clone()
}

/// Prepend a document's text to the item's caption and flag it as inlined.
pub fn inline_item_text(event: &mut AlbumEvent, injection: &str) {
    event.caption_text = Some(std::mem::take(&mut event.text));
    let caption = event.caption_text.as_deref().unwrap_or("");
    event.text = if caption.is_empty() {
        injection.to_owned()
    } else {
        format!("{injection}\n\n{caption}")
    };
    event.media_text_inlined = vec![true];
}

/// The item's text without inlined file content (its full text when nothing was inlined).
pub fn caption_text(event: &AlbumEvent) -> &str {
    event.caption_text.as_deref().unwrap_or(&event.text)
}

/// `extra.media_group_wait_seconds` with upstream's coercion: unparseable, negative, non-finite or
/// absent values fall back to `default`, and every value is clamped to the ceiling.
pub fn media_group_wait_seconds(config_extra: &Map<String, Value>, default: f64) -> f64 {
    let mut parsed = config_extra
        .get("media_group_wait_seconds")
        .and_then(float_value)
        .unwrap_or(default);
    if !parsed.is_finite() || parsed < 0.0 {
        parsed = default;
    }
    if !parsed.is_finite() {
        return 0.0;
    }
    parsed.clamp(0.0, MAX_WAIT_SECONDS_CEILING)
}

fn float_value(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.parse::<f64>().ok(),
        Value::Bool(flag) => Some(if *flag { 1.0 } else { 0.0 }),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

/// The album a routed lane still waits for: upstream splits the lane key at `|`.
pub fn album_group_key(media_group_id: &str) -> &str {
    media_group_id
        .split_once('|')
        .map_or(media_group_id, |(group, _)| group)
}

/// In-flight album item counts, keyed by raw `media_group_id` (upstream `_media_group_in_flight`).
/// Shared cells let a handler keep its guard while the flush still reads the counts.
#[derive(Debug, Default)]
pub struct InFlight {
    counts: Rc<RefCell<HashMap<String, usize>>>,
}

impl InFlight {
    pub fn count(&self, group: &str) -> usize {
        self.counts.borrow().get(group).copied().unwrap_or(0)
    }

    /// Count one item in flight until the guard drops. A non-album item is not tracked.
    pub fn track(&self, group: Option<&str>) -> Option<InFlightGuard> {
        let key = group?.to_owned();
        let mut counts = self.counts.borrow_mut();
        *counts.entry(key.clone()).or_insert(0) += 1;
        Some(InFlightGuard {
            key,
            counts: Rc::clone(&self.counts),
        })
    }
}

/// RAII half of `tracking_album_item` / `tracking_album_items`: the handler's whole scope is
/// guarded, including an early return.
#[derive(Debug)]
pub struct InFlightGuard {
    key: String,
    counts: Rc<RefCell<HashMap<String, usize>>>,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let mut counts = self.counts.borrow_mut();
        let left = counts
            .get(&self.key)
            .copied()
            .unwrap_or(1)
            .saturating_sub(1);
        if left > 0 {
            counts.insert(self.key.clone(), left);
        } else {
            counts.remove(&self.key);
        }
    }
}

/// Pending album events and their flush generations. One generation per lane: a new item makes
/// older flush tasks stale, so they cannot dispatch a partial album.
#[derive(Debug, Clone, Default)]
pub struct MediaGroupState {
    pub events: HashMap<String, AlbumEvent>,
    tasks: HashMap<String, u64>,
    next_generation: u64,
}

impl MediaGroupState {
    /// Generation of the task that currently owns `lane`.
    pub fn generation(&self, lane: &str) -> Option<u64> {
        self.tasks.get(lane).copied()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueOutcome {
    Held,
    Rearmed {
        lane: String,
        generation: u64,
        cancelled_prior: bool,
    },
}

/// Merge an item into its pending album and (re)arm the flush: cancel any prior task, then hand the
/// caller a new generation to run the debounce and bounded wait with. `merge` is the adapter's
/// `_merge_into_pending` seam and returns the lane used (routing may split it with `|`). `hold`
/// handles an item arriving during a disconnect, when PTB has already advanced the offset.
pub fn queue_media_group_event(
    state: &mut MediaGroupState,
    media_group_id: &str,
    event: AlbumEvent,
    should_hold: bool,
    hold: impl FnOnce(AlbumEvent),
    merge: impl FnOnce(&mut HashMap<String, AlbumEvent>, &str, AlbumEvent) -> String,
) -> QueueOutcome {
    if should_hold {
        hold(event);
        return QueueOutcome::Held;
    }
    let lane = merge(&mut state.events, media_group_id, event);
    let cancelled_prior = state.tasks.contains_key(&lane);
    state.next_generation += 1;
    let generation = state.next_generation;
    state.tasks.insert(lane.clone(), generation);
    QueueOutcome::Rearmed {
        lane,
        generation,
        cancelled_prior,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlushDecision {
    /// A newer item rearmed the lane; this task must not dispatch.
    Superseded,
    /// A sibling is still downloading; poll again at [`IN_FLIGHT_POLL_SECONDS`].
    Wait,
    /// No event is pending for this lane.
    Idle,
    /// Popped and owned by this task; the host dispatches it as one turn.
    Dispatch(AlbumEvent),
}

/// State of a due flush. Waiting happens before the host pops the event, so a sibling landing
/// meanwhile can cancel this task without losing the album.
pub fn flush_decision(
    state: &mut MediaGroupState,
    lane: &str,
    generation: u64,
    in_flight: &InFlight,
    elapsed: Duration,
    max_wait: Duration,
) -> FlushDecision {
    if state.generation(lane) != Some(generation) {
        return FlushDecision::Superseded;
    }
    if !state.events.contains_key(lane) {
        return FlushDecision::Idle;
    }
    if in_flight.count(album_group_key(lane)) > 0 && elapsed < max_wait {
        return FlushDecision::Wait;
    }
    state.tasks.remove(lane);
    FlushDecision::Dispatch(state.events.remove(lane).expect("event checked above"))
}
