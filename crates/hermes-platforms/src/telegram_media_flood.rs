//! Port of `plugins/platforms/telegram/telegram_media_flood.py` (pinned `a6d60ed`, MIT).
//! Original work copyright Nous Research.
//!
//! Flood-aware native media upload: a short wait is slept out and the upload retried once; a long
//! wait arms the chat's send window and schedules ONE re-upload after it. The caller gets the
//! canonical `flood_control:<s>` result flagged `failure_notice_sent`/`deferred_upload`, so the
//! base dispatcher does not post a second notice into the penalty. The deferred task owns that
//! notice on every path where the upload cannot land.
//!
//! Divergences from the async upstream: the inherited ContextVar stage is an explicit
//! [`UploadStage`] argument (also passed to nested sends through [`Redo`]); event-loop tasks are
//! tracked std threads; the chat lock, in-memory cooldown, failure notice, and upload boundary are
//! host callbacks ([`MediaFloodHost`]), because this crate has no gateway event loop. The
//! size-scaled budgets, same-request retry, and DM-topic anchor of the adjacent upstream modules
//! stay in their own ledger rows.

use serde_json::{Map, Value};
use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Upstream `adapter._FLOOD_INLINE_WAIT_CAP_SECS`.
pub const DEFAULT_INLINE_WAIT_CAP_SECS: f64 = 5.0;
/// Upstream `_MAX_WINDOW_WAITS`: deferred uploads may wait out a re-armed window this often.
pub const MAX_WINDOW_WAITS: u8 = 3;
/// Upstream `media_caption_limit`.
pub const MEDIA_CAPTION_LIMIT: usize = 1024;

static NEXT_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Python's `str(float)` shape, used by the canonical `flood_control:<s>` error.
fn wait_label(wait: f64) -> String {
    if wait.fract() == 0.0 {
        format!("{wait:.1}")
    } else {
        wait.to_string()
    }
}

fn sleep_secs(wait: f64) {
    if wait > 0.0 && wait.is_finite() {
        thread::sleep(Duration::from_secs_f64(wait));
    }
}

/// An upload failure: Telegram's `retry_after` (attribute or text) or any other error.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaError {
    pub message: String,
    pub retry_after: Option<f64>,
    /// Locally refused because the chat's window is open: no request was made.
    known_window: bool,
}

impl MediaError {
    /// Plain failure: no flood wait.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retry_after: None,
            known_window: false,
        }
    }

    /// PTB-style `RetryAfter`: a `retry_after` value plus Bot API wording.
    pub fn retry_after(secs: f64) -> Self {
        Self {
            message: format!(
                "Flood control exceeded. Retry in {} seconds",
                wait_label(secs)
            ),
            retry_after: Some(secs),
            known_window: false,
        }
    }

    /// Upstream `_KnownFloodWindow`: the request was refused locally, window already armed.
    fn known_window(wait: f64) -> Self {
        Self {
            message: format!("Telegram flood window open; retry in {wait:.1} seconds"),
            retry_after: Some(wait),
            known_window: true,
        }
    }
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl Error for MediaError {}

/// Seconds Telegram asked this call to wait, or `None` for any other error.
///
/// Mirrors `retry_after` attribute first (timedelta is already seconds here), then
/// `retry\s+(?:in|after)\s+(\d+(?:\.\d+)?)` over the error text, case-insensitive.
pub fn flood_wait_seconds(error: &MediaError) -> Option<f64> {
    if let Some(wait) = error.retry_after {
        return Some(wait);
    }
    parse_retry_text(&error.message)
}

fn parse_retry_text(text: &str) -> Option<f64> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut at = 0;
    while at + 5 <= bytes.len() {
        if &bytes[at..at + 5] != b"retry".as_slice() {
            at += 1;
            continue;
        }
        let mut i = at + 5;
        let ws = i;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i == ws {
            at += 1;
            continue;
        }
        if bytes[i..].starts_with(b"in") {
            i += 2;
        } else if bytes[i..].starts_with(b"after") {
            i += 5;
        } else {
            at += 1;
            continue;
        }
        let ws = i;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i == ws {
            at += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            at += 1;
            continue;
        }
        if i < bytes.len() && bytes[i] == b'.' {
            let dot = i;
            i += 1;
            let fraction = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i == fraction {
                i = dot;
            }
        }
        return text[start..i].parse().ok();
    }
    None
}

/// Observable half of upstream's `SendResult` for one media upload.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaSendResult {
    pub success: bool,
    pub message_id: Option<String>,
    pub error: Option<String>,
    pub retry_after: Option<f64>,
    pub raw_response: Map<String, Value>,
}

impl MediaSendResult {
    pub fn delivered(message_id: impl Into<String>) -> Self {
        Self {
            success: true,
            message_id: Some(message_id.into()),
            error: None,
            retry_after: None,
            raw_response: Map::new(),
        }
    }

    pub fn failed(error: impl Into<String>) -> Self {
        Self {
            success: false,
            message_id: None,
            error: Some(error.into()),
            retry_after: None,
            raw_response: Map::new(),
        }
    }

    /// Upstream `adapter._flood_cap_result(wait)`.
    pub fn flood_capped(wait: f64) -> Self {
        Self {
            success: false,
            message_id: None,
            error: Some(format!("flood_control:{}", wait_label(wait))),
            retry_after: Some(wait),
            raw_response: Map::new(),
        }
    }

    fn deferred(mut self) -> Self {
        self.raw_response
            .insert("failure_notice_sent".into(), Value::Bool(true));
        self.raw_response
            .insert("deferred_upload".into(), Value::Bool(true));
        self
    }
}

/// Host seam for the adapter state this module touches: connection, chat cooldown,
/// failure notice, and the caller's own failure handling.
pub trait MediaFloodHost: Send + Sync {
    fn connected(&self) -> bool;
    fn missing_path_error(&self, label: &str, path: &Path) -> String;
    fn flood_remaining(&self, chat: &str) -> Option<f64>;
    fn record_flood_cooldown(&self, chat: &str, wait: f64);
    fn notify_failure(
        &self,
        chat: &str,
        source: &str,
        is_voice: bool,
        metadata: &Map<String, Value>,
    );
    fn on_error(&self, error: &MediaError) -> MediaSendResult;
}

/// How far this upload has already gone through flood recovery. Nested sends inherit it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadStage {
    Fresh,
    InlineRetry,
    Deferred,
}

pub type RedoResult = Result<MediaSendResult, MediaError>;
/// Repeat one public send on the given path (a private copy when deferred) at this stage.
pub type Redo = Arc<dyn Fn(Option<PathBuf>, UploadStage) -> RedoResult + Send + Sync>;

/// One local-file upload, including the source a caller may delete on return (TTS, temp JPEG).
pub struct LocalUpload<'a> {
    pub label: &'a str,
    pub path: &'a Path,
    pub source: Option<&'a Path>,
    pub chat: &'a str,
    pub metadata: &'a Map<String, Value>,
    pub media_key: &'a str,
    pub stage: UploadStage,
}

/// Private copy of a caller-owned file, removed when the deferred task drops it.
struct PrivateCopy {
    root: PathBuf,
    path: PathBuf,
}

impl Drop for PrivateCopy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn keep_private_copy(source: &Path) -> Option<PrivateCopy> {
    let name = source.file_name()?;
    for _ in 0..100 {
        let seq = NEXT_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("hermes-tg-flood-{}-{seq}", std::process::id()));
        if fs::create_dir(&root).is_err() {
            continue;
        }
        let path = root.join(name);
        if fs::copy(source, &path).is_err() {
            let _ = fs::remove_dir_all(&root);
            return None;
        }
        return Some(PrivateCopy { root, path });
    }
    None
}

/// Flood recovery shell shared by every native media sender.
pub struct MediaFlood<H: MediaFloodHost + 'static> {
    host: Arc<H>,
    inline_cap_secs: f64,
    chat_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    deferred: Mutex<Vec<JoinHandle<()>>>,
}

impl<H: MediaFloodHost + 'static> MediaFlood<H> {
    pub fn new(host: Arc<H>) -> Self {
        Self::with_inline_cap(host, DEFAULT_INLINE_WAIT_CAP_SECS)
    }

    pub fn with_inline_cap(host: Arc<H>, inline_cap_secs: f64) -> Self {
        Self {
            host,
            inline_cap_secs,
            chat_locks: Mutex::new(HashMap::new()),
            deferred: Mutex::new(Vec::new()),
        }
    }

    /// Existence check, flood-aware slot, upload, and recovery for one local file.
    pub fn send_local_file(&self, upload: LocalUpload<'_>, redo: Redo) -> MediaSendResult {
        if !self.host.connected() {
            return MediaSendResult::failed("Not connected");
        }
        if !upload.path.exists() {
            return MediaSendResult::failed(
                self.host.missing_path_error(upload.label, upload.path),
            );
        }
        let source = upload.source.unwrap_or(upload.path).to_path_buf();
        let basename = upload
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let what = format!("{} {}", upload.media_key, basename);
        let first = match self.wait_for_slot(upload.chat, upload.stage) {
            Ok(()) => redo.clone()(Some(source.clone()), upload.stage),
            Err(window) => Err(window),
        };
        match first {
            Ok(result) => result,
            Err(error) => match self.recover(
                &error,
                upload.chat,
                redo,
                &what,
                Some(source),
                upload.metadata,
                upload.stage,
            ) {
                Some(Ok(result)) => result,
                Some(Err(error)) => self.host.on_error(&error),
                None => self.host.on_error(&error),
            },
        }
    }

    /// Chat send slot, gated inside the lock right before the request. A fresh upload inside a
    /// window raises without a request; a retry or deferred upload waits it out with the lock
    /// released, bounded by [`MAX_WINDOW_WAITS`].
    fn wait_for_slot(&self, chat: &str, stage: UploadStage) -> Result<(), MediaError> {
        let mut waits = 0u8;
        loop {
            let remaining = {
                let lock = self.chat_lock(chat);
                let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                match self.host.flood_remaining(chat) {
                    None => return Ok(()),
                    Some(wait)
                        if stage == UploadStage::Fresh
                            || waits >= MAX_WINDOW_WAITS
                            || (stage == UploadStage::InlineRetry
                                && wait > self.inline_cap_secs) =>
                    {
                        return Err(MediaError::known_window(wait));
                    }
                    Some(wait) => wait,
                }
            };
            waits += 1;
            sleep_secs(remaining);
        }
    }

    /// Recover one flood refusal. `None`: not a flood, or recovery is exhausted (the caller then
    /// reports the failure, after the deferred path has waited out the window).
    pub fn recover(
        &self,
        error: &MediaError,
        chat: &str,
        redo: Redo,
        what: &str,
        source: Option<PathBuf>,
        metadata: &Map<String, Value>,
        stage: UploadStage,
    ) -> Option<RedoResult> {
        let wait = flood_wait_seconds(error)?;
        if stage == UploadStage::Deferred {
            if !error.known_window {
                self.host.record_flood_cooldown(chat, wait);
            }
            sleep_secs(wait);
            return None;
        }
        if error.known_window {
            let refused = MediaSendResult::flood_capped(wait);
            return Some(Ok(
                self.defer(chat, redo, source, wait, refused, what, metadata)
            ));
        }
        if stage == UploadStage::Fresh && wait <= self.inline_cap_secs {
            if wait > 0.0 {
                self.host.record_flood_cooldown(chat, wait);
            }
            sleep_secs(wait);
            return Some(redo(source, UploadStage::InlineRetry));
        }
        self.host.record_flood_cooldown(chat, wait);
        let refused = MediaSendResult::flood_capped(wait);
        Some(Ok(
            self.defer(chat, redo, source, wait, refused, what, metadata)
        ))
    }

    /// Schedule one re-upload on a private copy of `source` and return the flagged refusal.
    fn defer(
        &self,
        chat: &str,
        redo: Redo,
        source: Option<PathBuf>,
        wait: f64,
        refused: MediaSendResult,
        what: &str,
        metadata: &Map<String, Value>,
    ) -> MediaSendResult {
        let kept = source.as_deref().and_then(keep_private_copy);
        let upload = kept
            .as_ref()
            .map(|copy| copy.path.clone())
            .or_else(|| source.clone());
        let host = self.host.clone();
        let lock = self.chat_lock(chat);
        let chat = chat.to_owned();
        let source = source.unwrap_or_default();
        let what = what.to_owned();
        let metadata = metadata.clone();
        let handle = thread::spawn(move || {
            sleep_secs(wait);
            let outcome = redo(upload.clone(), UploadStage::Deferred);
            let is_voice = what.starts_with("voice ");
            match outcome {
                Ok(result) => {
                    if result.success {
                        // Delivered: the deferred task owns the result, not a notice.
                    } else if let Some(again) = result.retry_after {
                        host.record_flood_cooldown(&chat, again);
                        sleep_secs(again);
                        post_notice(host.as_ref(), &lock, &chat, &source, is_voice, &metadata);
                    } else if upload.as_ref().is_some_and(|path| !path.exists()) {
                        post_notice(host.as_ref(), &lock, &chat, &source, is_voice, &metadata);
                    }
                    // A failure that reached the upload: its own on_error posted the notice once.
                }
                Err(error) => {
                    if let Some(again) = flood_wait_seconds(&error) {
                        host.record_flood_cooldown(&chat, again);
                        sleep_secs(again);
                    }
                    post_notice(host.as_ref(), &lock, &chat, &source, is_voice, &metadata);
                }
            }
            drop(kept);
        });
        self.deferred
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(handle);
        refused.deferred()
    }

    fn chat_lock(&self, chat: &str) -> Arc<Mutex<()>> {
        let mut locks = self.chat_locks.lock().unwrap_or_else(|e| e.into_inner());
        locks
            .entry(chat.to_owned())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    /// Join every scheduled upload. Tests and shutdown callers use this to prove the deferred
    /// work settled; production hosts may track the same threads through their own seam.
    pub fn wait_for_deferred(&self) {
        loop {
            let handle = self
                .deferred
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pop();
            match handle {
                Some(handle) => {
                    let _ = handle.join();
                }
                None => break,
            }
        }
    }

    pub fn pending_deferred(&self) -> usize {
        self.deferred
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }
}

/// Notice loop: check and send under the chat lock so no sibling re-arms the window between the
/// check and the notice. Cap the waits, but always check once after the last one.
fn post_notice<H: MediaFloodHost>(
    host: &H,
    lock: &Mutex<()>,
    chat: &str,
    source: &Path,
    is_voice: bool,
    metadata: &Map<String, Value>,
) {
    for waits in 0..=MAX_WINDOW_WAITS + 1 {
        let still = {
            let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            match host.flood_remaining(chat) {
                None => {
                    host.notify_failure(chat, &source.to_string_lossy(), is_voice, metadata);
                    return;
                }
                Some(wait) => wait,
            }
        };
        if waits > MAX_WINDOW_WAITS {
            break;
        }
        sleep_secs(still);
    }
}
