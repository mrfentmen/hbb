//! Flood window for Telegram draft frames and message deletes @ `a6d60ed`.
//!
//! PARITY: `plugins/platforms/telegram/telegram_flood_window.py` (177 LOC). A 429
//! `retry_after` arms the chat's send window: draft frames inside it are skipped,
//! deletes wait it out (inline while short, a tracked task past the inline cap),
//! and a 429 on either path arms the window for every other path.
//!
//! Divergence: upstream is async and reads the clock, bot and task set from its
//! adapter. Here the window map, a logical clock and the pending-task registry are
//! explicit values, and sleep / Bot API calls are injected callbacks. No runtime,
//! network or logger dependency; callers own adapter logging.

use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// `telegram_flood_cooldown._MAX_WINDOW_SECONDS`: longest window one refusal arms.
pub const MAX_WINDOW_SECONDS: f64 = 300.0;
/// `telegram_media_flood._MAX_WINDOW_WAITS`: bounded re-checks after a re-armed window.
pub const MAX_WINDOW_WAITS: usize = 3;
/// `adapter._FLOOD_INLINE_WAIT_CAP_SECS`: longer windows move to the background.
pub const FLOOD_INLINE_WAIT_CAP_SECS: f64 = 5.0;

/// The refusal fields this policy reads: PTB's `retry_after` attribute, else the
/// redacted error text that upstream scans for `retry in|after N`.
#[derive(Debug, Clone, PartialEq)]
pub struct FloodError {
    pub retry_after: Option<f64>,
    pub text: String,
}

impl FloodError {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            retry_after: None,
            text: text.into(),
        }
    }

    /// An SDK-style refusal carrying `retry_after`.
    pub fn with_retry_after(seconds: f64) -> Self {
        Self {
            retry_after: Some(seconds),
            text: format!("Flood control exceeded. Retry in {seconds} seconds"),
        }
    }
}

/// Upstream `flood_wait_seconds`: the attribute wins; only its absence reaches the
/// text scan. A present but unusable attribute is not retried as text there.
pub fn flood_wait_seconds(error: &FloodError) -> Option<f64> {
    match error.retry_after {
        Some(seconds) => Some(seconds),
        None => retry_seconds_in_text(&error.text),
    }
}

/// Case-insensitive `retry\s+(?:in|after)\s+(\d+(?:\.\d+)?)` over bytes, so an
/// unrelated Unicode message cannot make a slice split a character.
fn retry_seconds_in_text(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    for start in 0..bytes.len() {
        if !matches!(bytes.get(start..start + 5), Some(w) if w.eq_ignore_ascii_case(b"retry")) {
            continue;
        }
        let mut at = start + 5;
        let after_retry = skip_space(bytes, at);
        if after_retry == at {
            continue;
        }
        at = after_retry;
        let word_len = if matches!(bytes.get(at..at + 2), Some(w) if w.eq_ignore_ascii_case(b"in")) {
            2
        } else if matches!(bytes.get(at..at + 5), Some(w) if w.eq_ignore_ascii_case(b"after")) {
            5
        } else {
            continue;
        };
        at += word_len;
        let after_word = skip_space(bytes, at);
        if after_word == at {
            continue;
        }
        at = after_word;
        let digits = at;
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        if at == digits {
            continue;
        }
        if bytes.get(at).is_some_and(|byte| *byte == b'.') {
            let fraction = at + 1;
            at = fraction;
            while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                at += 1;
            }
            if at == fraction {
                continue;
            }
        }
        return text.get(digits..at)?.parse::<f64>().ok();
    }
    None
}

fn skip_space(bytes: &[u8], mut at: usize) -> usize {
    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}

/// Bot API chat ids: numeric strings (incl. negative ids) canonicalize to integers,
/// `@username` stays a stripped string. Matches `normalize_telegram_chat_id`.
pub fn normalize_chat_id(chat_id: &str) -> String {
    let trimmed = chat_id.trim();
    trimmed
        .parse::<i64>()
        .map(|id| id.to_string())
        .unwrap_or_else(|_| trimmed.to_owned())
}

/// The JSON value a Bot API call carries: integer for numeric chats, string otherwise.
pub fn chat_id_value(chat_id: &str) -> Value {
    let key = normalize_chat_id(chat_id);
    match key.parse::<i64>() {
        Ok(id) => json!(id),
        Err(_) => json!(key),
    }
}

/// Per-chat send flood windows on the injected logical clock. `record` mirrors
/// `_record_send_flood_cooldown`: clamp to `[1, 300]` seconds, then set the deadline.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct FloodWindows {
    pub now: f64,
    until: HashMap<String, f64>,
}

impl FloodWindows {
    pub fn record(&mut self, chat_id: &str, wait: f64) {
        let seconds = wait.max(1.0).min(MAX_WINDOW_SECONDS);
        self.until.insert(normalize_chat_id(chat_id), self.now + seconds);
    }

    /// `_send_flood_cooldown_remaining`: an expired entry is consumed and reads as open.
    pub fn remaining(&mut self, chat_id: &str) -> Option<f64> {
        let key = normalize_chat_id(chat_id);
        let deadline = *self.until.get(&key)?;
        let left = deadline - self.now;
        if left > 0.0 {
            Some(left)
        } else {
            self.until.remove(&key);
            None
        }
    }

    pub fn advance(&mut self, seconds: f64) {
        self.now += seconds;
    }
}

/// Arm the chat's window when the refusal carries a wait. True when it did.
pub fn note_flood(windows: &mut FloodWindows, chat_id: &str, error: &FloodError) -> bool {
    match flood_wait_seconds(error) {
        Some(wait) => {
            windows.record(chat_id, wait);
            true
        }
        None => false,
    }
}

/// Observable subset of upstream's gateway `SendResult`; `raw_response` is the
/// adapter-specific metadata, `None` for ordinary results.
#[derive(Debug, Clone, PartialEq)]
pub struct SendResult {
    pub success: bool,
    pub message_id: Option<String>,
    pub error: Option<String>,
    pub raw_response: Option<Value>,
    pub retry_after: Option<f64>,
}

impl SendResult {
    pub fn sent(message_id: Option<String>) -> Self {
        Self {
            success: true,
            message_id,
            error: None,
            raw_response: None,
            retry_after: None,
        }
    }

    pub fn failed(error: impl Into<String>) -> Self {
        Self {
            success: false,
            message_id: None,
            error: Some(error.into()),
            raw_response: None,
            retry_after: None,
        }
    }

    /// The skipped-frame result: success with `{"skipped": true}` and a next frame time.
    pub fn skipped(retry_after: f64) -> Self {
        Self {
            success: true,
            message_id: None,
            error: None,
            raw_response: Some(json!({"skipped": true})),
            retry_after: Some(retry_after),
        }
    }
}

/// A skipped draft frame while the chat is inside its window, else `None` (may fire).
pub fn skipped_draft(windows: &mut FloodWindows, chat_id: &str) -> Option<SendResult> {
    windows.remaining(chat_id).map(SendResult::skipped)
}

/// Steps of `_after_window`. `Deferred` means the caller owns a background delete;
/// `Dropped` is `confirmed` mode refusing to queue one; `Exhausted` is a window
/// that kept re-arming across the bounded wait budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowOutcome {
    Ready,
    Deferred,
    Dropped,
    Exhausted,
}

/// `_after_window`'s wait/re-check loop. The sleep callback owns the clock: it
/// advances `windows` and may re-arm the window (sibling traffic waking mid-sleep).
pub fn wait_out_window<S>(
    windows: &mut FloodWindows,
    chat_id: &str,
    inline: bool,
    confirmed: bool,
    mut sleep: S,
) -> WindowOutcome
where
    S: FnMut(f64, &mut FloodWindows),
{
    for waits in 0..=MAX_WINDOW_WAITS + 1 {
        match windows.remaining(chat_id) {
            None => return WindowOutcome::Ready,
            Some(remaining) => {
                if waits > MAX_WINDOW_WAITS {
                    break;
                }
                if inline && remaining > FLOOD_INLINE_WAIT_CAP_SECS {
                    return if confirmed {
                        WindowOutcome::Dropped
                    } else {
                        WindowOutcome::Deferred
                    };
                }
                sleep(remaining, windows);
            }
        }
    }
    WindowOutcome::Exhausted
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteDisposition {
    /// The Bot API delete ran; the bool is its result.
    Done(bool),
    /// A tracked background task owns the delete; the caller reports success.
    Deferred,
    /// Confirmed mode: past the cap, nothing queued.
    Dropped,
    /// The window kept re-arming past the wait budget.
    Exhausted,
}

impl DeleteDisposition {
    pub fn as_bool(self) -> bool {
        matches!(self, Self::Done(true) | Self::Deferred)
    }
}

/// The Bot API operation a delete waits for. Failures carry the refusal this
/// policy needs to arm the window for every other path.
pub trait DeleteBot {
    fn delete_message(&mut self, chat_id: &str, message_id: i64) -> Result<(), FloodError>;
}

/// A queued background delete, tracked so shutdown can cancel it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingDelete {
    pub id: u64,
    pub chat_id: String,
    pub message_id: i64,
    pub confirmed: bool,
}

/// Upstream `_background_tasks` plus the per-chat windows, without an executor.
#[derive(Debug, Default)]
pub struct FloodState {
    pub windows: FloodWindows,
    pending: Vec<PendingDelete>,
    next_id: u64,
}

impl FloodState {
    fn defer(&mut self, chat_id: &str, message_id: i64, confirmed: bool) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.pending.push(PendingDelete {
            id,
            chat_id: normalize_chat_id(chat_id),
            message_id,
            confirmed,
        });
        id
    }

    pub fn pending(&self) -> &[PendingDelete] {
        &self.pending
    }

    pub fn cancel_background_tasks(&mut self) {
        self.pending.clear();
    }

    /// Run one tracked delete with `inline = false`: it waits the window out but
    /// never re-defers, and removes itself before calling the transport.
    pub fn run_pending<B: DeleteBot, S: FnMut(f64, &mut FloodWindows)>(
        &mut self,
        id: u64,
        bot: &mut B,
        sleep: S,
    ) -> bool {
        let Some(index) = self.pending.iter().position(|job| job.id == id) else {
            return false;
        };
        let job = self.pending.remove(index);
        after_window_delete(
            self,
            bot,
            &job.chat_id,
            job.message_id,
            job.confirmed,
            false,
            sleep,
        )
        .as_bool()
    }
}

/// Run a delete once the chat's window is closed. `inline` is the upstream flag:
/// short waits are slept on the caller's turn, long ones defer past the cap.
pub fn after_window_delete<B: DeleteBot, S: FnMut(f64, &mut FloodWindows)>(
    state: &mut FloodState,
    bot: &mut B,
    chat_id: &str,
    message_id: i64,
    confirmed: bool,
    inline: bool,
    sleep: S,
) -> DeleteDisposition {
    match wait_out_window(
        &mut state.windows,
        chat_id,
        inline,
        confirmed,
        sleep,
    ) {
        WindowOutcome::Ready => match bot.delete_message(chat_id, message_id) {
            Ok(()) => DeleteDisposition::Done(true),
            Err(error) => {
                note_flood(&mut state.windows, chat_id, &error);
                DeleteDisposition::Done(false)
            }
        },
        WindowOutcome::Deferred => {
            state.defer(chat_id, message_id, confirmed);
            DeleteDisposition::Deferred
        }
        WindowOutcome::Dropped => DeleteDisposition::Dropped,
        WindowOutcome::Exhausted => DeleteDisposition::Exhausted,
    }
}

/// `TelegramAdapter.delete_message`: `deleteMessage` outside the chat's window.
/// `None` bot is an adapter with no live replacement: upstream returns False.
pub fn delete_message<B: DeleteBot, S: FnMut(f64, &mut FloodWindows)>(
    state: &mut FloodState,
    bot: Option<&mut B>,
    chat_id: &str,
    message_id: &str,
    confirmed: bool,
    sleep: S,
) -> DeleteDisposition {
    let Some(bot) = bot else {
        return DeleteDisposition::Done(false);
    };
    let Ok(id) = message_id.trim().parse::<i64>() else {
        return DeleteDisposition::Done(false);
    };
    after_window_delete(state, bot, chat_id, id, confirmed, true, sleep)
}

/// `delete_message_confirmed`: True only once the message is gone, never queued.
pub fn delete_message_confirmed<B: DeleteBot, S: FnMut(f64, &mut FloodWindows)>(
    state: &mut FloodState,
    bot: Option<&mut B>,
    chat_id: &str,
    message_id: &str,
    sleep: S,
) -> DeleteDisposition {
    delete_message(state, bot, chat_id, message_id, true, sleep)
}

/// `delete_outside_flood_window` with an arbitrary delete callback.
pub fn delete_outside_flood_window<S, D>(
    windows: &mut FloodWindows,
    chat_id: &str,
    sleep: S,
    mut delete: D,
) -> DeleteDisposition
where
    S: FnMut(f64, &mut FloodWindows),
    D: FnMut() -> bool,
{
    match wait_out_window(windows, chat_id, true, false, sleep) {
        WindowOutcome::Ready => DeleteDisposition::Done(delete()),
        WindowOutcome::Deferred => DeleteDisposition::Deferred,
        WindowOutcome::Dropped => DeleteDisposition::Dropped,
        WindowOutcome::Exhausted => DeleteDisposition::Exhausted,
    }
}

/// The adapter capabilities `send_draft` reaches. Text formatting, threading and
/// the AI-action budget stay with the adapter; only the flood gate lives here.
pub trait DraftBot {
    fn connected(&self) -> bool;
    fn supports_message_draft(&self) -> bool;
    fn max_message_length(&self) -> usize;
    fn plain_drafts(&self) -> bool;
    fn should_attempt_rich_draft(&self, content: &str) -> bool;
    fn rich_messages_enabled(&self) -> bool;
    fn rich_drafts_enabled(&self) -> bool;
    fn needs_rich_rendering(&self, text: &str) -> bool;
    fn format_message(&self, text: &str) -> String;
    fn truncate_message(&self, content: &str, max: usize) -> String;
    fn thread_kwargs(&self, chat_id: &str, metadata: Option<&Value>) -> Map<String, Value>;
    fn claim_ai_action(&mut self, chat_id: &str) -> f64;
    fn try_send_rich_draft(
        &mut self,
        chat_id: &str,
        draft_id: i64,
        content: &str,
        metadata: Option<&Value>,
    ) -> bool;
    fn send_message_draft(&mut self, kwargs: Map<String, Value>) -> Result<bool, FloodError>;
    fn is_bad_request_error(&self, error: &FloodError) -> bool;
}

/// UTF-16 code units: Telegram's limit counts an astral character twice.
pub fn utf16_len(text: &str) -> usize {
    text.chars()
        .map(|ch| if (ch as u32) > 0xFFFF { 2 } else { 1 })
        .sum()
}

/// `fit_prefix(content, budget, utf16_len, suffix="")`: longest prefix within the
/// budget, never splitting a surrogate pair, with no chunk marker.
pub fn fit_prefix(text: &str, budget: usize) -> String {
    let mut used = 0;
    let mut end = 0;
    for (index, ch) in text.char_indices() {
        let units = if (ch as u32) > 0xFFFF { 2 } else { 1 };
        if used + units > budget {
            break;
        }
        used += units;
        end = index + ch.len_utf8();
    }
    text[..end].to_owned()
}

fn draft_text<B: DraftBot>(bot: &B, content: &str, plain_drafts: bool) -> String {
    let max = bot.max_message_length();
    if utf16_len(content) <= max {
        content.to_owned()
    } else if plain_drafts {
        fit_prefix(content, max)
    } else {
        bot.truncate_message(content, max)
    }
}

fn over_budget<B: DraftBot>(bot: &mut B, chat_id: &str) -> Option<SendResult> {
    let delay = bot.claim_ai_action(chat_id);
    if delay > 0.0 {
        Some(SendResult::skipped(delay))
    } else {
        None
    }
}

/// `TelegramAdapter.send_draft` body: rich draft, then MarkdownV2 then plain
/// `sendMessageDraft`, with the chat's flood window checked at each boundary.
pub fn send_draft<B: DraftBot>(
    bot: &mut B,
    windows: &mut FloodWindows,
    chat_id: &str,
    draft_id: i64,
    content: &str,
    metadata: Option<&Value>,
) -> SendResult {
    if !bot.connected() {
        return SendResult::failed("not_connected");
    }
    if let Some(skipped) = skipped_draft(windows, chat_id) {
        return skipped;
    }
    let plain_drafts = bot.plain_drafts();
    if !plain_drafts && bot.should_attempt_rich_draft(content) {
        if let Some(over) = over_budget(bot, chat_id) {
            return over;
        }
        if bot.try_send_rich_draft(chat_id, draft_id, content, metadata) {
            return SendResult::sent(None);
        }
    }
    if let Some(skipped) = skipped_draft(windows, chat_id) {
        return skipped;
    }
    if !bot.supports_message_draft() {
        return SendResult::failed("api_unavailable");
    }
    let text = draft_text(bot, content, plain_drafts);
    let plain_preview = plain_drafts
        || (bot.rich_messages_enabled()
            && !bot.rich_drafts_enabled()
            && bot.needs_rich_rendering(&text));
    let modes: &[bool] = if plain_preview { &[false] } else { &[true, false] };
    for &use_markdown in modes {
        let mut kwargs = Map::new();
        kwargs.insert("chat_id".to_owned(), chat_id_value(chat_id));
        kwargs.insert("draft_id".to_owned(), json!(draft_id));
        kwargs.insert(
            "text".to_owned(),
            json!(if use_markdown {
                bot.format_message(&text)
            } else {
                text.clone()
            }),
        );
        if use_markdown {
            kwargs.insert("parse_mode".to_owned(), json!("MarkdownV2"));
        }
        for (key, value) in bot.thread_kwargs(chat_id, metadata) {
            kwargs.insert(key, value);
        }
        if let Some(over) = over_budget(bot, chat_id) {
            return over;
        }
        match bot.send_message_draft(kwargs) {
            Ok(true) => return SendResult::sent(None),
            Ok(false) => return SendResult::failed("draft_rejected"),
            Err(error) => {
                if use_markdown && bot.is_bad_request_error(&error) {
                    continue;
                }
                if note_flood(windows, chat_id, &error) {
                    return skipped_draft(windows, chat_id)
                        .unwrap_or_else(|| SendResult::failed("draft_rejected"));
                }
                return SendResult::failed(error.text);
            }
        }
    }
    SendResult::failed("draft_rejected")
}
