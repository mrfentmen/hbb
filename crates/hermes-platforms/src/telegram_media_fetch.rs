//! Inbound Telegram file fetch with a bounded retry, plus replied-to media attachment.
//!
//! Port of `plugins/platforms/telegram/telegram_media_fetch.py` @ `a6d60ed`. `get_file` and the
//! download are one read: replaying them can never post anything, so a stalled read is safe to
//! retry once. A Bot API refusal (`BadRequest`), credential failure, or exhausted local pool is a
//! permanent answer and is never replayed.
//!
//! Divergences: upstream is async and borrows classifiers, the redactor and the event/adapter
//! objects from the Python adapter. Here the caller supplies the already-classified error (with
//! already-redacted text), the file source and download as closures, and a sleep function; local
//! file reads use the blocking filesystem. The typed-text fields are plain struct fields instead
//! of private Python attributes; their upstream names are kept as constants. `local_bot_api_path`
//! takes the already-expanded mount root: this crate reads no process environment.

use serde_json::{Map, Value};
use std::path::PathBuf;
use std::time::Duration;

/// Backoff before each further attempt of one inbound file fetch.
pub const FETCH_RETRY_DELAYS: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(5)];

/// Private event attributes upstream keeps off `event.metadata` (native admission refuses unknown
/// metadata keys). In Rust these are [`MessageEvent::typed_text`] and
/// [`MessageEvent::voice_typed_text`].
pub const TYPED_ATTR: &str = "_telegram_typed_text";
pub const VOICE_TYPED_ATTR: &str = "_telegram_replied_voice_typed_text";

/// Adapter default for the maximum inbound document size.
pub const DEFAULT_MAX_DOC_BYTES: u64 = 20 * 1024 * 1024;

/// The typed clarify answer recorded for a reply to a person's voice note, if any.
pub fn replied_voice_typed_text(event: &MessageEvent) -> Option<&str> {
    event.voice_typed_text.as_deref()
}

/// `extra.local_bot_api_root`: where a `--local` server's storage is mounted on this host.
pub fn local_root(extra: &Map<String, Value>) -> Option<String> {
    let text = match extra.get("local_bot_api_root")? {
        Value::Null => String::new(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => String::new(),
        Value::Number(number) => number.to_string(),
        Value::String(value) => value.clone(),
        value => value.to_string(),
    };
    let text = text.trim();
    (!text.is_empty()).then_some(text.to_string())
}

/// A Bot API file as a path segment: `<server dir>/<token>/<kind>/file_N.ext`.
fn is_token_segment(part: &str) -> bool {
    let Some((id, secret)) = part.split_once(':') else {
        return false;
    };
    !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_digit())
        && !secret.is_empty()
        && secret
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `urlsplit(...).path` for the path-like strings a `--local` server reports.
fn url_path(raw: &str) -> &str {
    let trimmed = raw.split(['?', '#']).next().unwrap_or("");
    if let Some(index) = trimmed.find("://") {
        let after_scheme = &trimmed[index + 3..];
        return after_scheme
            .find('/')
            .map_or("", |start| &after_scheme[start..]);
    }
    if let Some(authority) = trimmed.strip_prefix("//") {
        return authority.find('/').map_or("", |start| &authority[start..]);
    }
    trimmed
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// `urllib.parse.unquote` for the ASCII/UTF-8 file paths Bot API reports.
fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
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

/// Host copy of a `--local` Bot API file under `root`, or `None`. The server reports its own path
/// (or that path behind `base_file_url`); the part after the token segment is looked up as
/// `root/<token>/<rest>` then `root/<rest>`. Two stats, no directory walk; `..` never escapes root.
pub fn local_bot_api_path(file_path: &str, root: &str) -> Option<PathBuf> {
    let normalized = percent_decode(url_path(file_path)).replace('\\', "/");
    let parts: Vec<&str> = normalized
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let token_at = parts.iter().position(|part| is_token_segment(part))?;
    if token_at == parts.len() - 1 || parts.contains(&"..") {
        return None;
    }
    let base = PathBuf::from(root);
    let mut with_token = base.join(parts[token_at]);
    let mut without_token = base;
    for &part in &parts[token_at + 1..] {
        with_token.push(part);
        without_token.push(part);
    }
    [with_token, without_token]
        .into_iter()
        .find(|candidate| std::fs::metadata(candidate).is_ok_and(|info| info.is_file()))
}

/// Failure class upstream reads off the adapter's error classifiers. Callers classify their own
/// errors before constructing this value; text must already be redacted for logging.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchErrorKind {
    BadRequest,
    Auth,
    PoolTimeout,
    Network,
    ReadTimeout,
    ReadError,
    ConnectTimeout,
    ConnectError,
    RemoteProtocolError,
    Other,
}

/// A classified, log-safe fetch failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchError {
    pub kind: FetchErrorKind,
    pub message: String,
}

impl FetchError {
    pub fn new(kind: FetchErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// A transport failure other than a Bot API refusal or a pool timeout.
pub fn is_retryable_fetch_error(kind: FetchErrorKind) -> bool {
    matches!(
        kind,
        FetchErrorKind::Network
            | FetchErrorKind::ReadTimeout
            | FetchErrorKind::ReadError
            | FetchErrorKind::ConnectTimeout
            | FetchErrorKind::ConnectError
            | FetchErrorKind::RemoteProtocolError
    )
}

/// What upstream reads off its `file_obj` to find a `--local` host copy.
pub trait TelegramFile {
    fn file_path(&self) -> Option<&str>;
}

/// One attachment: the file object plus its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedFile<F> {
    pub file_obj: F,
    pub data: Vec<u8>,
}

fn wait_for_retry(
    error: &FetchError,
    what: &str,
    attempt: usize,
    sleep: &mut impl FnMut(Duration),
) -> bool {
    if !is_retryable_fetch_error(error.kind) {
        return false;
    }
    let Some(&delay) = FETCH_RETRY_DELAYS.get(attempt - 1) else {
        return false;
    };
    let message = &error.message;
    eprintln!(
        "[Telegram] {what}: fetch failed on attempt {attempt}/{} ({message}), retrying in {:?}s",
        FETCH_RETRY_DELAYS.len() + 1,
        delay.as_secs_f64()
    );
    sleep(delay);
    true
}

/// `get_file()` and the download retried as one unit: a half-read download is not resumable.
/// `local_root` comes from [`local_root`]; when set, a `--local` host copy wins over the download.
pub fn fetch_telegram_file<F, G, D, S>(
    what: &str,
    local_root: Option<&str>,
    mut get_file: G,
    mut download: D,
    mut sleep: S,
) -> Result<FetchedFile<F>, FetchError>
where
    F: TelegramFile,
    G: FnMut() -> Result<F, FetchError>,
    D: FnMut(&F) -> Result<Vec<u8>, FetchError>,
    S: FnMut(Duration),
{
    let mut attempt = 0;
    loop {
        attempt += 1;
        let file_obj = match get_file() {
            Ok(file) => file,
            Err(error) => {
                if wait_for_retry(&error, what, attempt, &mut sleep) {
                    continue;
                }
                return Err(error);
            }
        };
        let data = if let Some(root) = local_root {
            match file_obj
                .file_path()
                .and_then(|path| local_bot_api_path(path, root))
            {
                Some(host_path) => match std::fs::read(host_path) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        let error = FetchError::new(
                            FetchErrorKind::Network,
                            format!("local Bot API file read failed ({:?})", error.kind()),
                        );
                        if wait_for_retry(&error, what, attempt, &mut sleep) {
                            continue;
                        }
                        return Err(error);
                    }
                },
                None => match download(&file_obj) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        if wait_for_retry(&error, what, attempt, &mut sleep) {
                            continue;
                        }
                        return Err(error);
                    }
                },
            }
        } else {
            match download(&file_obj) {
                Ok(bytes) => bytes,
                Err(error) => {
                    if wait_for_retry(&error, what, attempt, &mut sleep) {
                        continue;
                    }
                    return Err(error);
                }
            }
        };
        return Ok(FetchedFile { file_obj, data });
    }
}

/// Observable subset of upstream `MessageEvent` used by the replied-to media and typed-text paths.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageEvent {
    pub text: String,
    pub media_urls: Vec<String>,
    pub media_types: Vec<String>,
    /// `None` is a legacy unspecified flag (upstream `None`); `Some(false)` is an inline false.
    pub media_text_inlined: Vec<Option<bool>>,
    pub message_type: MessageType,
    pub typed_text: Option<String>,
    pub voice_typed_text: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MessageType {
    #[default]
    Text,
    Photo,
    Video,
    Audio,
    Other,
}

/// Upstream `CachedMedia`: the file reference the agent receives instead of inlined document text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedMedia {
    pub path: String,
    pub media_type: String,
    pub kind: String,
    pub display_name: String,
}

/// Status and payload of `adapter._download_observed_media`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadResult {
    None,
    Ok(CachedMedia),
    /// Raw `file_size` of an attachment too big to fetch.
    Oversized(u64),
    Failed,
    Unreadable,
}

/// Observable subset of the replied-to message: whether the reply is a voice note from a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyMessage {
    pub is_voice: bool,
    pub from_user_is_bot: bool,
}

fn append_observed_note(existing: &str, note: &str) -> String {
    if note.is_empty() {
        return existing.to_string();
    }
    if existing.is_empty() {
        note.to_string()
    } else {
        format!("{existing}\n\n{note}")
    }
}

fn attach_cached(event: &mut MessageEvent, cached: &CachedMedia, note: &str, retype: bool) {
    let mut flags = std::mem::take(&mut event.media_text_inlined);
    if flags.len() < event.media_urls.len() {
        flags.resize(event.media_urls.len(), None);
    }
    flags.push(Some(false));
    event.media_text_inlined = flags;
    event.media_urls.push(cached.path.clone());
    event.media_types.push(cached.media_type.clone());
    if retype && event.media_urls.len() == 1 {
        let kind = match cached.kind.as_str() {
            "image" => Some(MessageType::Photo),
            "video" => Some(MessageType::Video),
            "audio" => Some(MessageType::Audio),
            _ => None,
        };
        if let Some(kind) = kind {
            event.message_type = kind;
        }
    }
    event.text = append_observed_note(&event.text, note);
    let kind = &cached.kind;
    let path = &cached.path;
    eprintln!("[Telegram] Cached replied-to {kind} at {path}");
}

/// Attach the media of the message this turn replies to. An attachment that cannot be cached still
/// leaves a note, so the agent never answers from the caption alone. A person's replied voice note
/// keeps the reply's own type: retyped AUDIO would skip transcription.
pub fn cache_replied_media(
    reply_msg: Option<&ReplyMessage>,
    event: &mut MessageEvent,
    max_doc_bytes: u64,
    mut download: impl FnMut(&ReplyMessage, &str) -> DownloadResult,
) {
    let Some(reply) = reply_msg else {
        return;
    };
    // Typed text before any replied-to note: a chunk merged beside a voice reply keeps only this.
    if event.typed_text.is_none() {
        event.typed_text = Some(event.text.trim().to_string());
    }
    let note = match download(reply, "replied-to media") {
        DownloadResult::Ok(cached) => {
            let spoken = reply.is_voice && !reply.from_user_is_bot;
            let kind = &cached.kind;
            let name = &cached.display_name;
            let path = &cached.path;
            let mut note = format!("[Replied-to {kind} '{name}' saved at: {path}]");
            if spoken {
                // The typed reply, not the replied-to speech or this note, answers a clarify.
                event.voice_typed_text = event.typed_text.clone();
                note.push_str(
                    " [Any transcript quoted above is that replied-to voice note, not this message.]",
                );
            }
            attach_cached(event, &cached, &note, !spoken);
            return;
        }
        DownloadResult::Oversized(size) => {
            let limit_mb = max_doc_bytes / (1024 * 1024);
            eprintln!("[Telegram] Replied-to attachment skipped (size={size})");
            format!(
                "[Replied-to Telegram attachment too large or unverifiable, not cached. Maximum: {limit_mb} MB.]"
            )
        }
        DownloadResult::Failed => {
            "[Replied-to Telegram attachment could not be downloaded, not cached.]".to_string()
        }
        DownloadResult::Unreadable => {
            eprintln!("[Telegram] Replied-to attachment unreadable, not cached");
            "[Replied-to Telegram attachment could not be read, not cached.]".to_string()
        }
        DownloadResult::None => return,
    };
    event.text = append_observed_note(&event.text, &note);
}

fn typed_text(event: &MessageEvent) -> &str {
    // "" is a recorded value: a reply with no typed text still counts.
    if let Some(typed) = &event.voice_typed_text {
        return typed;
    }
    if let Some(typed) = &event.typed_text {
        return typed;
    }
    event.text.trim()
}

/// Typed text of a chunk about to merge into the pending batch, read BEFORE the merge appends its
/// text: every chunk's text in order without replied-to notes, and whether any chunk replied to a
/// voice note. `None` means there is nothing to record.
pub fn merged_typed_text(
    existing: Option<&MessageEvent>,
    event: &MessageEvent,
) -> Option<(String, bool)> {
    let existing = existing?;
    if event.text.trim().is_empty() {
        return None;
    }
    let existing_has_voice = replied_voice_typed_text(existing).is_some();
    let voice = existing_has_voice || replied_voice_typed_text(event).is_some();
    let text = [typed_text(existing), typed_text(event)]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Some((text, voice))
}

/// Record the merged typed text on the pending batch before any note is appended to it.
pub fn record_typed_text(existing: &mut MessageEvent, merged: (String, bool)) {
    let (typed, voice) = merged;
    if voice {
        existing.voice_typed_text = Some(typed.clone());
    }
    existing.typed_text = Some(typed);
}
