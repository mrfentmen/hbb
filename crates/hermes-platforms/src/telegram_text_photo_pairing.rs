//! Port of `plugins/platforms/telegram/telegram_text_photo_pairing.py` (pinned `a6d60ed`).
//!
//! A short question and the media sent right after it are one turn. The media handler claims the
//! text batch that is still waiting to flush BEFORE its first await; a due text flush then waits for
//! that handler (bounded), and the media absorbs the text when it reaches its own batcher. A lone
//! text, another sender, another topic, or media that arrives after the flush stay unchanged.
//!
//! Divergences: upstream is async and uses `asyncio.Event` plus a handler decorator. Here the shared
//! state is `Rc<RefCell<_>>`, topic-batch keys and waiting are caller-supplied closures, and a scope
//! guard releases the claim when the media handler returns. The bounds and ordering are identical.

use std::cell::{Cell, Ref, RefCell, RefMut};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

/// Upper bound on how long a due text flush waits for a claiming media handler.
pub const CLAIM_MAX_WAIT_SECONDS: f64 = 8.0;
/// The same bound as a duration, ready for a caller-supplied wait.
pub const CLAIM_MAX_WAIT: Duration = Duration::from_secs(8);

/// Documents the download path caches as images; shared with the image download path upstream.
pub const IMAGE_EXTENSIONS: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".webp", ".gif", ".heic", ".heif", ".avif",
];

/// An attachment's filename and MIME type, as the Telegram document gives them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    pub file_name: Option<String>,
    pub mime_type: Option<String>,
}

/// Whether the download path caches this document as an image.
pub fn is_image_document(doc: &Document) -> bool {
    let name = doc.file_name.as_deref().unwrap_or("");
    let base = name.rsplit('/').next().unwrap_or(name);
    let ext = base
        .rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty() && *stem != ".")
        .map(|(_, ext)| ext)
        .unwrap_or("");
    let ext = ext.to_ascii_lowercase();
    // `rsplit_once` returns the suffix without the dot; upstream `splitext` keeps it.
    let ext = format!(".{ext}");
    IMAGE_EXTENSIONS.contains(&ext.as_str())
        || doc
            .mime_type
            .as_deref()
            .is_some_and(|mime| mime.to_ascii_lowercase().starts_with("image/"))
}

/// The media fields the media handler downloads into the turn, not just images.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MediaFlags {
    pub photo: bool,
    pub document: bool,
    pub video: bool,
    pub video_note: bool,
    pub voice: bool,
    pub audio: bool,
}

/// Whether the message carries any attachment the media handler turns into a message.
pub fn carries_media(msg: &Message) -> bool {
    msg.media.photo
        || msg.media.document
        || msg.media.video
        || msg.media.video_note
        || msg.media.voice
        || msg.media.audio
}

/// The observable subset of a Telegram message the claim path reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Message {
    /// Identity used to find the claim when the handler returns.
    pub id: u64,
    pub sender_id: Option<String>,
    pub media: MediaFlags,
    pub media_group_id: Option<String>,
}

/// Message type: only a text-only batch may be claimed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MessageKind {
    #[default]
    Text,
    Other,
}

/// Session identity the media event inherits from the claimed question's recovered route.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Source {
    pub platform: String,
    pub chat_id: String,
    pub chat_type: String,
    pub user_id: Option<String>,
    pub thread_id: Option<String>,
}

/// The observable subset of `MessageEvent` used by pairing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Event {
    pub text: String,
    pub message_type: MessageKind,
    /// Author mirrored off the source; observed groups keep it here only.
    pub user_id: Option<String>,
    pub source: Option<Source>,
    pub media_urls: Vec<String>,
    /// The item's caption text without inlined file content, when that attribute exists.
    pub caption_text: Option<String>,
    pub reply_to_message_id: Option<String>,
    pub reply_to_text: Option<String>,
    pub reply_to_author_id: Option<String>,
    pub reply_to_author_name: Option<String>,
    pub reply_to_is_own_message: bool,
    pub reply_expected: Option<bool>,
    pub auto_skill: Option<String>,
    pub channel_prompt: Option<String>,
    pub routing_pinned: bool,
    pub routing_unbound: bool,
}

impl Event {
    /// Upstream `MessageEvent.sender_id()`: the event's author, else the source's user.
    pub fn sender_id(&self) -> Option<String> {
        self.user_id.clone().or_else(|| {
            self.source
                .as_ref()
                .and_then(|source| source.user_id.clone())
        })
    }
}

/// One text batch waiting to flush. `id` distinguishes a pending event whose contents may change.
#[derive(Debug, Clone)]
pub struct PendingTextBatch {
    pub id: u64,
    pub event: Event,
    pub claim: Option<ClaimSignal>,
}

/// A shared release flag: a due flush waits on it, the media handler sets it on return.
#[derive(Debug, Clone, Default)]
pub struct ClaimSignal(Rc<Cell<bool>>);

impl ClaimSignal {
    pub fn is_set(&self) -> bool {
        self.0.get()
    }

    pub fn set(&self) {
        self.0.set(true);
    }
}

/// Stand-in for the scheduled flush task: a live one is dropped when its batch is absorbed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FlushTask {
    pub done: bool,
}

#[derive(Debug, Clone)]
struct ClaimRecord {
    key: String,
    pending_id: u64,
    done: ClaimSignal,
}

/// All adapter state the pairing helpers read or change.
#[derive(Debug, Default)]
pub struct PairingState {
    pub pending_text_batches: BTreeMap<String, PendingTextBatch>,
    pub pending_text_batch_tasks: BTreeMap<String, FlushTask>,
    claims: BTreeMap<u64, ClaimRecord>,
    in_flight: BTreeMap<String, usize>,
    next_id: u64,
}

/// Shared adapter state plus the seams the host drives (text batch key and waiting).
#[derive(Debug, Clone, Default)]
pub struct Pairing {
    state: Rc<RefCell<PairingState>>,
}

impl Pairing {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> Ref<'_, PairingState> {
        self.state.borrow()
    }

    pub fn state_mut(&self) -> RefMut<'_, PairingState> {
        self.state.borrow_mut()
    }

    /// Buffer a text event under its batch key; returns the id used to spot a stale claim.
    pub fn queue_text(&self, key: impl Into<String>, event: Event) -> u64 {
        let mut state = self.state.borrow_mut();
        let id = state.next_id;
        state.next_id += 1;
        state.pending_text_batches.insert(
            key.into(),
            PendingTextBatch {
                id,
                event,
                claim: None,
            },
        );
        id
    }

    /// Whether a media handler still holds a claim for this message.
    pub fn has_claim(&self, msg_id: u64) -> bool {
        self.state.borrow().claims.contains_key(&msg_id)
    }

    /// In-flight album items, counted from handler start until the scope guard drops.
    pub fn in_flight(&self, group: &str) -> usize {
        self.state
            .borrow()
            .in_flight
            .get(group)
            .copied()
            .unwrap_or(0)
    }

    /// Count this media item as in flight; dropping the guard releases its text claim too.
    pub fn track_media_handler(&self, msg: &Message) -> MediaTrackingGuard {
        let mut state = self.state.borrow_mut();
        if let Some(group) = &msg.media_group_id {
            *state.in_flight.entry(group.clone()).or_insert(0) += 1;
        }
        MediaTrackingGuard {
            state: Rc::clone(&self.state),
            msg_id: msg.id,
            group: msg.media_group_id.clone(),
        }
    }

    /// Pin the text-only batch waiting to flush in the lane this media event would batch under.
    /// The key function runs on a copy because topic recovery rewrites the event in place.
    pub fn claim_pending_text<F>(&self, msg: &Message, event: &Event, text_batch_key: F) -> bool
    where
        F: FnOnce(&mut Event) -> String,
    {
        if !carries_media(msg) {
            return false;
        }
        let Some(sender) = msg.sender_id.as_deref() else {
            return false;
        };
        let mut routed = event.clone();
        let key = text_batch_key(&mut routed);

        let mut state = self.state.borrow_mut();
        let Some(pending) = state.pending_text_batches.get_mut(&key) else {
            return false;
        };
        if pending.event.sender_id().as_deref() != Some(sender)
            || pending.event.message_type != MessageKind::Text
            || !pending.event.media_urls.is_empty()
            || pending.claim.is_some()
        {
            return false;
        }
        let signal = ClaimSignal::default();
        pending.claim = Some(signal.clone());
        let pending_id = pending.id;
        state.claims.insert(
            msg.id,
            ClaimRecord {
                key,
                pending_id,
                done: signal,
            },
        );
        true
    }

    /// Move the claimed text into this media event and cancel its flush, only in the same lane.
    pub fn absorb_claimed_text<F>(
        &self,
        msg: &Message,
        event: &mut Event,
        text_batch_key: F,
    ) -> bool
    where
        F: FnOnce(&mut Event) -> String,
    {
        let claim = {
            let state = self.state.borrow();
            state.claims.get(&msg.id).cloned()
        };
        let Some(claim) = claim else {
            return false;
        };

        let mut routed = event.clone();
        let key = text_batch_key(&mut routed);
        let pending = {
            let state = self.state.borrow();
            match state.pending_text_batches.get(&key) {
                Some(pending) if claim.key == key && pending.id == claim.pending_id => {
                    Some(pending.event.clone())
                }
                _ => None,
            }
        };
        let Some(pending) = pending else {
            return false; // flushed already (wait expired), or another lane
        };

        adopt_routing(event, &routed);
        {
            let mut state = self.state.borrow_mut();
            state.pending_text_batches.remove(&key);
            state.pending_text_batch_tasks.remove(&key);
        }

        let comment = pending.text.clone();
        event.text = with_comment(&comment, Some(&event.text));
        if let Some(caption) = event.caption_text.clone() {
            event.caption_text = Some(with_comment(&comment, Some(&caption)));
        }
        absorb_reply_expected(event, &pending);
        if pending
            .reply_to_message_id
            .as_deref()
            .is_some_and(|id| !id.is_empty())
            && event.reply_to_message_id.is_none()
        {
            event.reply_to_message_id = pending.reply_to_message_id;
            event.reply_to_text = pending.reply_to_text;
            event.reply_to_author_id = pending.reply_to_author_id;
            event.reply_to_author_name = pending.reply_to_author_name;
            event.reply_to_is_own_message = pending.reply_to_is_own_message;
        }
        true
    }

    /// The quiet period, then (for a claimed batch) the bounded wait for its media handler.
    pub fn wait_text_flush<S, W>(&self, key: &str, delay: Duration, mut sleep: S, mut wait: W)
    where
        S: FnMut(Duration),
        W: FnMut(Duration) -> bool,
    {
        sleep(delay);
        let claim = self
            .state
            .borrow()
            .pending_text_batches
            .get(key)
            .and_then(|pending| pending.claim.clone());
        if let Some(claim) = claim {
            if !claim.is_set() {
                let _ = wait(CLAIM_MAX_WAIT);
            }
        }
    }
}

/// Releases the claim and the album in-flight count when the media handler returns.
#[must_use = "drop the guard when the media handler returns to release its claim"]
pub struct MediaTrackingGuard {
    state: Rc<RefCell<PairingState>>,
    msg_id: u64,
    group: Option<String>,
}

impl Drop for MediaTrackingGuard {
    fn drop(&mut self) {
        let mut state = self.state.borrow_mut();
        if let Some(claim) = state.claims.remove(&self.msg_id) {
            claim.done.set();
        }
        if let Some(group) = &self.group {
            let left = state
                .in_flight
                .get(group)
                .copied()
                .unwrap_or(1)
                .saturating_sub(1);
            if left == 0 {
                state.in_flight.remove(group);
            } else {
                state.in_flight.insert(group.clone(), left);
            }
        }
    }
}

/// Give the media event the session routing already resolved on its copy.
pub fn adopt_routing(event: &mut Event, routed: &Event) {
    event.routing_unbound = routed
        .source
        .as_ref()
        .and_then(|source| source.thread_id.as_deref())
        == event
            .source
            .as_ref()
            .and_then(|source| source.thread_id.as_deref());
    event.source = routed.source.clone();
    event.auto_skill = routed.auto_skill.clone();
    event.channel_prompt = routed.channel_prompt.clone();
    event.routing_pinned = true;
}

/// Upstream `MessageEvent.absorb_reply_expected`: an addressed message wins, then an unknown one.
pub fn absorb_reply_expected(event: &mut Event, other: &Event) {
    if event.reply_expected != Some(true) && other.reply_expected != Some(false) {
        event.reply_expected = other.reply_expected;
    }
}

/// Upstream `_merge_caption`: append unless an identical trimmed block is already present.
pub fn merge_caption(existing: Option<&str>, incoming: &str) -> String {
    let Some(existing) = existing.filter(|text| !text.is_empty()) else {
        return incoming.to_string();
    };
    if existing
        .split("\n\n")
        .any(|block| block.trim() == incoming.trim())
    {
        return existing.to_string();
    }
    format!("{existing}\n\n{incoming}").trim().to_string()
}

/// Whether a caption parses as a slash command (attachment refs are stripped first).
pub fn caption_is_command(caption: &str) -> bool {
    command_name(caption).is_some()
}

/// The absorbed comment joined to the media caption: a command caption must lead to parse.
pub fn with_comment(comment: &str, caption: Option<&str>) -> String {
    let Some(caption) = caption.filter(|caption| !caption.is_empty()) else {
        return comment.to_string();
    };
    if caption_is_command(caption) {
        merge_caption(Some(caption), comment)
    } else {
        merge_caption(Some(comment), caption)
    }
}

/// Upstream `MessageEvent.get_command()` on a caption with gateway control allowed.
fn command_name(text: &str) -> Option<String> {
    let first = strip_attachment_refs(text).split_whitespace().next()?;
    let raw = first.strip_prefix('/')?;
    let name = raw.split('@').next().unwrap_or("").to_ascii_lowercase();
    (!name.is_empty() && !name.contains('/')).then_some(name)
}

/// Upstream `_command_text`: leading Desktop attachment references do not hide a command.
fn strip_attachment_refs(text: &str) -> &str {
    let mut rest = text.trim_start();
    loop {
        let lower = rest.to_ascii_lowercase();
        let Some(prefix) = ["@image:", "@file:", "@url:"]
            .into_iter()
            .find(|prefix| lower.starts_with(*prefix))
        else {
            return rest;
        };
        let after = &rest[prefix.len()..];
        let newline = after.find('\n');
        let body = newline.map_or(after, |index| &after[..index]);
        if body.is_empty() {
            return rest;
        }
        rest = newline.map_or("", |index| &after[index + 1..]);
        rest = rest.trim_start();
    }
}
