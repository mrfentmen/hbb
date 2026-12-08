//! Telegram photo albums (`sendMediaGroup`, 10 per chunk) @ `a6d60ed`.
//!
//! PARITY: `plugins/platforms/telegram/telegram_album.py`. One refused album falls back photo by
//! photo; a lost answer (timeout, 504, reset after write, HTML 5xx, or a Telegram 5xx JSON answer
//! whose resend budget is spent) marks the chunk ambiguous and is never resent in another shape.
//! Telegram's own 5xx JSON answer repeats the SAME media group with the text lane's budget. A stale
//! forum topic retries once without `thread_id`; DM topic lanes keep their own anchor retry.
//!
//! Divergence: upstream is async and calls adapter methods directly. Here the caller implements
//! [`AlbumAdapter`] (blocking sends, already-redacted errors, already-classified error kinds) and
//! supplies the sleep callback; this crate has no SDK import, logger or Bot API transport. Local
//! images are paths reopened for each try, which replaces upstream's rewound file handles. Metadata
//! and `raw_response` are JSON maps; an absent upstream `raw_response` is an empty map here.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::telegram_media_retry::{same_request_backoff, SendErrorKind, SAME_REQUEST_ATTEMPTS};

/// Telegram's media-group cap.
pub const ALBUM_LIMIT: usize = 10;
const CAPTION_LIMIT: usize = 1024;
const MIN_UPLOAD_RATE: f64 = 128.0 * 1024.0;
const MEDIA_WRITE_TIMEOUT: f64 = 60.0;
const MEDIA_SEND_DEADLINE: f64 = 300.0;
const MEDIA_UPLOAD_DEADLINE_MAX: f64 = 3600.0;

/// Upstream's optional adapter metadata dict.
pub type Metadata = Map<String, Value>;

/// The observable subset of gateway `SendResult` used by the album sender.
#[derive(Debug, Clone, PartialEq)]
pub struct SendResult {
    pub success: bool,
    pub error: Option<String>,
    pub link_fallback: bool,
    pub raw_response: Map<String, Value>,
}

impl SendResult {
    /// A confirmed send.
    pub fn ok() -> Self {
        Self {
            success: true,
            error: None,
            link_fallback: false,
            raw_response: Map::new(),
        }
    }

    /// A failed send with its already-redacted reason.
    pub fn failed(error: impl Into<String>) -> Self {
        Self {
            success: false,
            error: Some(error.into()),
            link_fallback: false,
            raw_response: Map::new(),
        }
    }
}

/// A classified, log-safe send failure. `error` must be redacted by the caller, as upstream's
/// `_redact_telegram_error_text` does before it reaches a warning or a `SendResult`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumSendError {
    pub kind: SendErrorKind,
    pub error: String,
    /// Upstream `_is_bad_request_error`: only these can be a stale topic.
    pub bad_request: bool,
}

impl AlbumSendError {
    pub fn new(kind: SendErrorKind, error: impl Into<String>) -> Self {
        Self {
            kind,
            error: error.into(),
            bad_request: false,
        }
    }

    /// A Bot API refusal (a `BadRequest` in upstream's classifier).
    pub fn refused(error: impl Into<String>) -> Self {
        Self {
            kind: SendErrorKind::Refused,
            error: error.into(),
            bad_request: true,
        }
    }

    /// Upstream `_is_thread_not_found_error`.
    pub fn is_thread_not_found(&self) -> bool {
        self.error.to_lowercase().contains("thread not found")
    }
}

/// One `InputMediaPhoto`: either a remote URL or a local path opened by the caller per attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputMedia {
    pub media: MediaInput,
    pub caption: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaInput {
    Url(String),
    Path(PathBuf),
}

impl MediaInput {
    fn on_disk_size(&self) -> u64 {
        match self {
            Self::Url(_) => 0,
            Self::Path(path) => fs::metadata(path).map(|meta| meta.len()).unwrap_or(0),
        }
    }
}

/// The adapter seams the album sender needs. Every error returned here is already classified and
/// redacted; every `SendResult` is the real adapter's result, never a canned success.
pub trait AlbumAdapter {
    fn name(&self) -> &str;

    fn send_image_file(
        &self,
        chat_id: &str,
        image_path: &str,
        caption: Option<&str>,
        metadata: &Metadata,
    ) -> Result<SendResult, AlbumSendError>;

    fn send_image(
        &self,
        chat_id: &str,
        image_url: &str,
        caption: Option<&str>,
        metadata: &Metadata,
    ) -> Result<SendResult, AlbumSendError>;

    fn send_animation(
        &self,
        chat_id: &str,
        animation_url: &str,
        caption: Option<&str>,
        metadata: &Metadata,
    ) -> Result<SendResult, AlbumSendError>;

    /// Upstream `_compress_image_to_jpeg`: `Some(temp path)` when the caller compressed the raster.
    fn compress_image_to_jpeg(&self, path: &str) -> Option<PathBuf>;

    /// Upstream `_media_send_kwargs(...)["read_timeout"]`, the base per-phase stall budget.
    fn media_read_timeout(&self) -> f64;

    /// The `sendMediaGroup` request. `read_timeout`, `write_timeout` and `deadline` are the scaled
    /// budgets; the caller opens each local path afresh so a repeat rewinds the upload.
    fn send_media_group(
        &self,
        chat_id: &str,
        media: &[InputMedia],
        metadata: &Metadata,
        read_timeout: f64,
        write_timeout: Option<f64>,
        deadline: f64,
    ) -> Result<(), AlbumSendError>;

    /// Upstream `_prune_stale_dm_topic_binding`, best effort.
    fn prune_stale_dm_topic_binding(&self, chat_id: &str, thread_id: &str, metadata: &Metadata);
}

/// Upstream's keyword arguments to `send_photo_album`. `media_groups_supported` stands in for the
/// `telegram.InputMediaPhoto` import: false sends every photo on its own.
#[derive(Debug, Clone, PartialEq)]
pub struct AlbumOptions {
    pub media_groups_supported: bool,
    pub per_photo_fallback: bool,
    pub human_delay: f64,
    pub delivered: bool,
    pub ambiguous: bool,
}

impl Default for AlbumOptions {
    fn default() -> Self {
        Self {
            media_groups_supported: true,
            per_photo_fallback: true,
            human_delay: 0.0,
            delivered: false,
            ambiguous: false,
        }
    }
}

/// True when the request may already be in the chat. A Telegram 5xx JSON answer is ambiguous here
/// once its same-request budget is spent, unlike the single-media notice path.
pub fn reply_lost(error: &AlbumSendError) -> bool {
    matches!(
        error.kind,
        SendErrorKind::Lost | SendErrorKind::ServerError
    )
}

/// Upstream `_local_path`: percent-decode a `file://` URL, else `None`.
pub fn local_path(url: &str) -> Option<String> {
    url.strip_prefix("file://").map(unquote)
}

/// Upstream `_caption_1024`: no caption for an empty alt, otherwise at most 1024 characters.
pub fn caption_1024(alt: &str) -> Option<String> {
    if alt.is_empty() {
        None
    } else {
        Some(alt.chars().take(CAPTION_LIMIT).collect())
    }
}

/// Upstream `_without_thread` plus `_metadata_thread_id` / `_dm_topic_fallback`.
pub fn metadata_thread_id(metadata: &Metadata) -> Option<String> {
    let value = metadata
        .get("thread_id")
        .filter(truthy)
        .or_else(|| metadata.get("message_thread_id").filter(truthy))?;
    Some(match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        other => other.to_string(),
    })
}

pub fn dm_topic_fallback(metadata: &Metadata) -> bool {
    metadata
        .get("telegram_dm_topic_reply_fallback")
        .is_some_and(truthy)
}

pub fn without_thread(metadata: &Metadata) -> Metadata {
    let mut stripped = metadata.clone();
    stripped.remove("thread_id");
    stripped.remove("message_thread_id");
    stripped
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::Number(number) => number.as_f64().is_none_or(|n| n == 0.0),
        Value::String(text) => !text.is_empty(),
        _ => true,
    }
}

/// Upstream `send_animations`: GIFs go one by one and cannot join a media group.
pub fn send_animations<A: AlbumAdapter, S: Fn(Duration)>(
    adapter: &A,
    chat_id: &str,
    animations: &[(String, String)],
    metadata: &Metadata,
    human_delay: f64,
    sleep: S,
) -> (bool, bool) {
    let mut delivered = false;
    let mut ambiguous = false;
    for (url, alt) in animations {
        if human_delay > 0.0 {
            sleep(Duration::from_secs_f64(human_delay));
        }
        let result = match adapter.send_animation(
            chat_id,
            url,
            if alt.is_empty() { None } else { Some(alt.as_str()) },
            metadata,
        ) {
            Ok(result) => result,
            Err(error) => {
                eprintln!("[{}] Error sending image: {}", adapter.name(), error.error);
                continue;
            }
        };
        let uncertain = uncertain(&result);
        if !result.success && !uncertain {
            eprintln!(
                "[{}] Failed to send image: {}",
                adapter.name(),
                result.error.as_deref().unwrap_or("")
            );
        }
        ambiguous |= uncertain;
        delivered |= (result.success && !result.link_fallback) || uncertain;
    }
    (delivered, ambiguous)
}

/// Upstream `send_photo_album`: `(url, alt)` photos as 10-item albums with per-photo and refused
/// fallbacks. `success` means at least one photo delivered or possibly delivered.
pub fn send_photo_album<A: AlbumAdapter, S: Fn(Duration)>(
    adapter: &A,
    chat_id: &str,
    photos: &[(String, String)],
    metadata: Option<Metadata>,
    options: AlbumOptions,
    sleep: S,
) -> SendResult {
    let mut metadata = metadata.unwrap_or_default();
    let mut detail = AlbumDetail {
        ambiguous: options.ambiguous,
        ..AlbumDetail::default()
    };
    let mut delivered = options.delivered;
    let mut chunks: Vec<&[(String, String)]> = Vec::new();
    if options.media_groups_supported {
        chunks.extend(photos.chunks(ALBUM_LIMIT));
    }

    for (chunk_idx, chunk) in chunks.iter().enumerate() {
        if chunk_idx > 0 && options.human_delay > 0.0 {
            sleep(Duration::from_secs_f64(options.human_delay));
        }
        let (media, sent, _temp) = open_chunk(adapter, chunk, &mut detail.failed);
        if media.is_empty() {
            continue;
        }
        eprintln!(
            "[{}] Sending media group of {} photo(s) (chunk {}/{})",
            adapter.name(),
            media.len(),
            chunk_idx + 1,
            chunks.len()
        );
        match send_chunk(adapter, chat_id, &media, &metadata, &sleep) {
            Ok(used) => {
                metadata = used;
                delivered = true;
                continue;
            }
            Err(error) if reply_lost(&error) => {
                eprintln!(
                    "[{}] send_media_group reply lost (chunk {}/{}); not resending, it may have been posted: {}",
                    adapter.name(),
                    chunk_idx + 1,
                    chunks.len(),
                    error.error
                );
                detail.ambiguous = true;
                delivered = true;
                continue;
            }
            Err(error) => {
                eprintln!(
                    "[{}] send_media_group refused (chunk {}/{}), falling back to per-image: {}",
                    adapter.name(),
                    chunk_idx + 1,
                    chunks.len(),
                    error.error
                );
            }
        }
        if options.per_photo_fallback {
            let (each_delivered, each_ambiguous) = send_each(
                adapter,
                chat_id,
                &sent,
                &metadata,
                options.human_delay,
                &sleep,
                &mut detail.failed,
                &mut detail.deferred,
                &mut detail.linked,
            );
            delivered |= each_delivered;
            detail.ambiguous |= each_ambiguous;
        } else {
            // The caller's later per-file fallback must not land ahead of this chunk.
            detail.refused.extend(sent.iter().cloned());
            for later in chunks.iter().skip(chunk_idx + 1) {
                detail.refused.extend(later.iter().cloned());
            }
            break;
        }
    }

    if chunks.is_empty() {
        if options.per_photo_fallback {
            let (each_delivered, each_ambiguous) = send_each(
                adapter,
                chat_id,
                photos,
                &metadata,
                options.human_delay,
                &sleep,
                &mut detail.failed,
                &mut detail.deferred,
                &mut detail.linked,
            );
            delivered |= each_delivered;
            detail.ambiguous |= each_ambiguous;
        } else {
            detail.refused = photos.to_vec();
        }
    }

    let error = if delivered || !detail.refused.is_empty() {
        None
    } else {
        let mut message = "all images failed to send".to_owned();
        if let Some((_, reason)) = detail.failed.first() {
            message.push_str(": ");
            message.push_str(reason);
        }
        Some(message)
    };

    SendResult {
        success: delivered,
        error,
        link_fallback: false,
        raw_response: detail.into_raw(),
    }
}

#[derive(Debug, Default)]
struct AlbumDetail {
    failed: Vec<(String, String)>,
    deferred: Vec<String>,
    linked: Vec<String>,
    refused: Vec<(String, String)>,
    ambiguous: bool,
}

impl AlbumDetail {
    fn into_raw(&self) -> Map<String, Value> {
        let mut raw = Map::new();
        if self.failed.is_empty()
            && self.deferred.is_empty()
            && self.linked.is_empty()
            && self.refused.is_empty()
            && !self.ambiguous
        {
            return raw;
        }
        raw.insert("failed".into(), json!(self.failed));
        raw.insert("deferred".into(), json!(self.deferred));
        raw.insert("linked".into(), json!(self.linked));
        raw.insert("refused".into(), json!(self.refused));
        raw.insert("ambiguous".into(), json!(self.ambiguous));
        raw
    }
}

struct TempFiles(Vec<PathBuf>);

impl Drop for TempFiles {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

/// Upstream `_open_chunk`: unreadable or missing files land in `failed`, never in the media group.
fn open_chunk<A: AlbumAdapter>(
    adapter: &A,
    chunk: &[(String, String)],
    failed: &mut Vec<(String, String)>,
) -> (Vec<InputMedia>, Vec<(String, String)>, TempFiles) {
    let mut media = Vec::new();
    let mut sent = Vec::new();
    let mut temp = Vec::new();
    for (url, alt) in chunk {
        let source = if let Some(path) = local_path(url) {
            if !Path::new(&path).exists() {
                eprintln!(
                    "[{}] Skipping missing image in media group: {}",
                    adapter.name(),
                    path
                );
                failed.push((path, "file not found".into()));
                continue;
            }
            let mut source = PathBuf::from(&path);
            if let Some(compressed) = adapter.compress_image_to_jpeg(&path) {
                temp.push(compressed.clone());
                source = compressed;
            }
            if let Err(error) = File::open(&source) {
                failed.push((path, error.to_string()));
                continue;
            }
            MediaInput::Path(source)
        } else {
            MediaInput::Url(url.clone())
        };
        media.push(InputMedia {
            media: source,
            caption: caption_1024(alt),
        });
        sent.push((url.clone(), alt.clone()));
    }
    (media, sent, TempFiles(temp))
}

/// Upstream `_send_chunk`: repeat Telegram's own 5xx JSON answer with the text lane's budget, then
/// one retry without a stale forum topic. Returns the metadata later chunks should use.
fn send_chunk<A: AlbumAdapter, S: Fn(Duration)>(
    adapter: &A,
    chat_id: &str,
    media: &[InputMedia],
    metadata: &Metadata,
    sleep: &S,
) -> Result<Metadata, AlbumSendError> {
    let read_timeout = adapter.media_read_timeout();
    let (read, write, deadline) = scaled_budget(media, read_timeout);
    let send = |meta: &Metadata| -> Result<(), AlbumSendError> {
        for attempt in 0..SAME_REQUEST_ATTEMPTS {
            match adapter.send_media_group(chat_id, media, meta, read, write, deadline) {
                Ok(()) => return Ok(()),
                Err(error) => {
                    if error.kind != SendErrorKind::ServerError
                        || attempt == SAME_REQUEST_ATTEMPTS - 1
                    {
                        return Err(error);
                    }
                    let delay = same_request_backoff(attempt);
                    eprintln!(
                        "[{}] Telegram 5xx on media group (attempt {}/{}), resending it in {}s: {}",
                        adapter.name(),
                        attempt + 1,
                        SAME_REQUEST_ATTEMPTS,
                        delay.as_secs(),
                        error.error
                    );
                    sleep(delay);
                }
            }
        }
        unreachable!("the last attempt returns or raises")
    };

    match send(metadata) {
        Ok(()) => Ok(metadata.clone()),
        Err(error) if stale_topic(&error, metadata) => {
            let stale = metadata_thread_id(metadata).unwrap_or_default();
            eprintln!(
                "[{}] Thread {} not found for media group, retrying without message_thread_id",
                adapter.name(),
                stale
            );
            adapter.prune_stale_dm_topic_binding(chat_id, &stale, metadata);
            let stripped = without_thread(metadata);
            send(&stripped)?;
            Ok(stripped)
        }
        Err(error) => Err(error),
    }
}

fn scaled_budget(media: &[InputMedia], read_timeout: f64) -> (f64, Option<f64>, f64) {
    let bytes: u64 = media.iter().map(|item| item.media.on_disk_size()).sum();
    let extra = bytes as f64 / MIN_UPLOAD_RATE;
    if extra <= 0.0 {
        return (read_timeout, None, MEDIA_SEND_DEADLINE);
    }
    let deadline = MEDIA_SEND_DEADLINE
        .max((MEDIA_SEND_DEADLINE + 1.5 * extra).min(MEDIA_UPLOAD_DEADLINE_MAX));
    (read_timeout + extra, Some(MEDIA_WRITE_TIMEOUT + extra), deadline)
}

fn stale_topic(error: &AlbumSendError, metadata: &Metadata) -> bool {
    error.bad_request
        && error.is_thread_not_found()
        && metadata_thread_id(metadata).is_some()
        && !dm_topic_fallback(metadata)
}

fn uncertain(result: &SendResult) -> bool {
    result
        .raw_response
        .get("delivery_uncertain")
        .is_some_and(truthy)
        || result.raw_response.get("ambiguous").is_some_and(truthy)
}

/// Upstream `_send_one` and `_send_each`: one upload per photo, with failed, deferred and linked
/// verdicts. A photo that may be in the chat counts as both delivered and ambiguous.
fn send_each<A: AlbumAdapter, S: Fn(Duration)>(
    adapter: &A,
    chat_id: &str,
    photos: &[(String, String)],
    metadata: &Metadata,
    human_delay: f64,
    sleep: &S,
    failed: &mut Vec<(String, String)>,
    deferred: &mut Vec<String>,
    linked: &mut Vec<String>,
) -> (bool, bool) {
    let mut delivered = false;
    let mut ambiguous = false;
    for (index, (url, alt)) in photos.iter().enumerate() {
        if index > 0 && human_delay > 0.0 {
            sleep(Duration::from_secs_f64(human_delay));
        }
        let caption = if alt.is_empty() { None } else { Some(alt.as_str()) };
        let result = match local_path(url) {
            Some(path) => adapter
                .send_image_file(chat_id, &path, caption, metadata)
                .unwrap_or_else(|error| {
                    eprintln!("[{}] Photo send failed: {}", adapter.name(), error.error);
                    SendResult::failed(error.error)
                }),
            None => adapter
                .send_image(chat_id, url, caption, metadata)
                .unwrap_or_else(|error| {
                    eprintln!("[{}] Photo send failed: {}", adapter.name(), error.error);
                    SendResult::failed(error.error)
                }),
        };
        let is_uncertain = uncertain(&result);
        ambiguous |= is_uncertain;
        delivered |= (result.success && !result.link_fallback) || is_uncertain;
        if result.success && result.link_fallback {
            linked.push(url.clone());
        }
        if !result.success && !is_uncertain {
            failed.push((
                local_path(url).unwrap_or_else(|| url.clone()),
                result.error.clone().unwrap_or_else(|| "send failed".into()),
            ));
            if result.raw_response.get("deferred_upload").is_some_and(truthy) {
                deferred.push(url.clone());
            }
        }
    }
    (delivered, ambiguous)
}

fn unquote(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) =
                (hex_digit(bytes[index + 1]), hex_digit(bytes[index + 2]))
            {
                decoded.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
