//! Port of `plugins/platforms/telegram/standalone.py` (pinned `a6d60ed`, 491 LOC): the
//! one-shot Bot API sender behind `hermes send`, `send_message`, and standalone cron delivery.
//!
//! Upstream builds a python-telegram-bot `Bot`, which this crate cannot call. The observable
//! decisions are ported here — notification mode, invisible-only guard, rich fast path,
//! HTML/MarkdownV2 formatting and fallbacks, caption/media routing, album batching and
//! ambiguity handling, secret redaction, and retry classification — while the caller supplies a
//! [`TelegramTransport`] for the actual Bot API requests. A host wires the real transport; tests
//! supply a recording one. No send path is faked in production code.
//!
//! Divergence: transport construction (PTB request pool, proxy, fallback IPs) stays in the host;
//! MarkdownV2 formatting comes from a caller-supplied formatter when the adapter is available.

use crate::telegram_media_retry::same_request_backoff;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Telegram's caption cap for photo/video/document bubbles.
pub const CAPTION_LIMIT: usize = 1024;
/// Bot API text cap for one message, in UTF-16 units.
pub const SPLIT_CAP: usize = 4096;
/// Photos per `sendMediaGroup` request.
pub const ALBUM_CAP: usize = 10;

const NO_DELIVERABLE: &str = "No deliverable text or media remained after processing MEDIA tags";
const IMAGE_EXTS: [&str; 5] = [".jpg", ".jpeg", ".png", ".webp", ".gif"];
const VIDEO_EXTS: [&str; 6] = [".mp4", ".mov", ".avi", ".mkv", ".webm", ".3gp"];
const VOICE_EXTS: [&str; 2] = [".ogg", ".opus"];
const AUDIO_EXTS: [&str; 2] = [".mp3", ".m4a"];
const CAPTION_EXTS: [&str; 13] = [
    ".jpg", ".jpeg", ".png", ".webp", ".gif", ".mp4", ".mov", ".avi", ".mkv", ".webm", ".3gp",
    ".pdf", ".doc",
];
const NOT_RESENT: &str =
    "Telegram never confirmed a photo album; it may already be in the chat, so it was not resent";

/// `display.platforms.telegram.notifications`, defaulting to upstream's `important` mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationsMode {
    Important,
    All,
}

/// Resolve notification mode from config text; anything other than `all` stays `important`.
pub fn resolve_notifications_mode(config: Option<&str>) -> NotificationsMode {
    if config.is_some_and(|value| value.trim().eq_ignore_ascii_case("all")) {
        NotificationsMode::All
    } else {
        NotificationsMode::Important
    }
}

/// `disable_notification` for one send: important mode is silent unless `notify` rings it.
pub fn disable_notification(mode: NotificationsMode, notify: bool) -> bool {
    mode == NotificationsMode::Important && !notify
}

/// Numeric topic id to send, with the forum "General" thread 1 removed like the adapter.
pub fn thread_id_for_send(thread_id: Option<&str>) -> Result<Option<i64>, String> {
    let Some(raw) = thread_id else {
        return Ok(None);
    };
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let digits = raw.strip_prefix('-').unwrap_or(raw);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "Telegram topic '{raw}' is a name, not a thread id: a direct send cannot resolve named topics. Use telegram:<chat_id>:<numeric thread id>, or deliver through a cron job while the gateway is running."
        ));
    }
    let id = raw
        .parse::<i64>()
        .map_err(|_| format!("Invalid Telegram thread id {raw}"))?;
    Ok((id != 1).then_some(id))
}

/// UTF-16 length, the unit Telegram caps (escaping can inflate a raw-short message).
pub fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

fn has_ext(path: &Path, exts: &[&str]) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            let dotted = format!(".{ext}");
            exts.iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(&dotted))
        })
}

fn split_words(text: &str, cap: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if !current.is_empty() && utf16_len(&current) + 1 + utf16_len(word) > cap {
            chunks.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

/// Text invisible in Telegram (zero-width/format characters only): never send an empty bubble.
pub fn is_visually_empty(text: &str) -> bool {
    text.chars().all(|c| {
        c.is_whitespace()
            || matches!(
                c,
                '\u{200b}' | '\u{2060}' | '\u{feff}' | '\u{00ad}' | '\u{200c}' | '\u{200d}'
            )
    })
}

fn strip_code(text: &str) -> String {
    let mut out = String::new();
    let mut in_code = false;
    for c in text.chars() {
        if c == '`' {
            in_code = !in_code;
        } else if !in_code {
            out.push(c);
        }
    }
    out
}

const HTML_TAGS: [&str; 16] = [
    "b",
    "strong",
    "i",
    "em",
    "u",
    "ins",
    "s",
    "strike",
    "del",
    "a",
    "code",
    "pre",
    "blockquote",
    "tg-spoiler",
    "span",
    concat!("tg-", "em", "oji"),
];

fn tag_end(chars: &[char], start: usize) -> Option<usize> {
    let mut quote = None;
    for (i, &c) in chars.iter().enumerate().skip(start) {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '>' => return Some(i + 1),
            _ => {}
        }
    }
    None
}

fn supported_tag_name(name: &str) -> bool {
    let lowered = name.to_ascii_lowercase();
    HTML_TAGS.contains(&lowered.as_str())
}

fn escape_html_piece(piece: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = piece.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '&' {
            let mut end = i + 1;
            while end < chars.len() && (chars[end].is_ascii_alphanumeric() || chars[end] == '#') {
                end += 1;
            }
            if end < chars.len() && chars[end] == ';' {
                out.extend(chars[i..=end].iter());
                i = end + 1;
                continue;
            }
            out.push_str("&amp;");
            i += 1;
            continue;
        }
        if chars[i] == '<' {
            out.push_str("&lt;");
        } else if chars[i] == '>' {
            out.push_str("&gt;");
        } else {
            out.push(chars[i]);
        }
        i += 1;
    }
    out
}

/// Escape everything Telegram's HTML parse mode does not understand, keeping supported tags.
pub fn escape_non_telegram_markup(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut pos = 0;
    let mut segment_start = 0;
    while pos < chars.len() {
        if chars[pos] != '<' {
            pos += 1;
            continue;
        }
        let Some(end) = tag_end(&chars, pos + 1) else {
            pos += 1;
            continue;
        };
        let plain: String = chars[segment_start..pos].iter().collect();
        out.push_str(&escape_html_piece(&plain));
        let inner: String = chars[pos + 1..end - 1].iter().collect();
        let name = inner
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '>')
            .next()
            .unwrap_or("");
        if supported_tag_name(name) {
            out.extend(chars[pos..end].iter());
        } else {
            out.push_str("&lt;");
            out.push_str(&inner);
            out.push_str("&gt;");
        }
        pos = end;
        segment_start = end;
    }
    let plain: String = chars[segment_start..].iter().collect();
    out.push_str(&escape_html_piece(&plain));
    out
}

/// Bot API parse mode for one message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseMode {
    Html,
    MarkdownV2,
    Plain,
}

impl ParseMode {
    /// Wire value for `parse_mode`; plain text sends no mode at all.
    pub fn as_str(self) -> Option<&'static str> {
        match self {
            Self::Html => Some("HTML"),
            Self::MarkdownV2 => Some("MarkdownV2"),
            Self::Plain => None,
        }
    }
}

/// Formatted text plus the parse mode and HTML flag the sender carries forward.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelegramFormat {
    pub text: String,
    pub mode: ParseMode,
    pub has_html: bool,
}

impl TelegramFormat {
    /// Choose HTML when a supported tag appears outside code; otherwise MarkdownV2.
    pub fn plan(text: &str, markdown_formatter: &dyn Fn(&str) -> String) -> Self {
        if tag_outside_code(text) {
            Self {
                text: escape_non_telegram_markup(text),
                mode: ParseMode::Html,
                has_html: true,
            }
        } else {
            Self {
                text: markdown_formatter(text),
                mode: ParseMode::MarkdownV2,
                has_html: false,
            }
        }
    }
}

fn tag_outside_code(text: &str) -> bool {
    let stripped = strip_code(text);
    let chars: Vec<char> = stripped.chars().collect();
    let mut pos = 0;
    while pos < chars.len() {
        if chars[pos] != '<' {
            pos += 1;
            continue;
        }
        let Some(end) = tag_end(&chars, pos + 1) else {
            return false;
        };
        let inner: String = chars[pos + 1..end - 1].iter().collect();
        let name = inner
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '>')
            .next()
            .unwrap_or("");
        if supported_tag_name(name) {
            return true;
        }
        pos = end;
    }
    false
}

/// `(caption, remaining text)` for a single captionable file; multi-file stays per-file.
pub fn media_caption_split(text: &str, media: &[MediaFile]) -> (Option<String>, String) {
    let stripped = text.trim();
    if stripped.is_empty() || media.len() != 1 || utf16_len(stripped) > CAPTION_LIMIT {
        return (None, text.to_string());
    }
    let file = &media[0];
    if file.is_voice || !has_ext(&file.path, &CAPTION_EXTS) {
        return (None, text.to_string());
    }
    (Some(stripped.to_string()), String::new())
}

/// Existing still photos form albums (10 per request), in the given order.
pub fn album_paths(
    media: &[MediaFile],
    force_document: bool,
    caption: Option<&str>,
) -> Vec<PathBuf> {
    if force_document || caption.is_some() || media.len() < 2 {
        return Vec::new();
    }
    if media.iter().any(|file| {
        file.is_voice
            || !file.path.exists()
            || !has_ext(&file.path, &IMAGE_EXTS)
            || has_ext(&file.path, &[".gif"])
    }) {
        return Vec::new();
    }
    media.iter().map(|file| file.path.clone()).collect()
}

/// Bot API method for one media file (extension and voice flag decide).
pub fn media_method(path: &Path, is_voice: bool, force_document: bool) -> &'static str {
    if !force_document && has_ext(path, &IMAGE_EXTS) {
        "sendPhoto"
    } else if has_ext(path, &VIDEO_EXTS) {
        "sendVideo"
    } else if is_voice && has_ext(path, &VOICE_EXTS) {
        "sendVoice"
    } else if has_ext(path, &AUDIO_EXTS) {
        "sendAudio"
    } else {
        "sendDocument"
    }
}

fn is_secret_key(name: &str) -> bool {
    let lowered = name.to_ascii_lowercase();
    matches!(
        lowered.as_str(),
        "access_token"
            | "api_key"
            | "api-key"
            | "auth_token"
            | "auth-token"
            | "signature"
            | "sig"
            | "token"
    )
}

/// Redact query-string and `key=value` secrets before error text reaches a user or model.
pub fn sanitize_error_text(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '?' || chars[i] == '&' {
            out.push(chars[i]);
            i += 1;
            let name_start = i;
            while i < chars.len() && chars[i] != '=' && chars[i] != '&' && !chars[i].is_whitespace()
            {
                i += 1;
            }
            let name: String = chars[name_start..i].iter().collect();
            if i < chars.len() && chars[i] == '=' && is_secret_key(&name) {
                out.push_str(&name);
                out.push_str("=***");
                i += 1;
                while i < chars.len()
                    && chars[i] != '&'
                    && chars[i] != '#'
                    && !chars[i].is_whitespace()
                {
                    i += 1;
                }
            }
            continue;
        }
        if chars[i].is_ascii_alphabetic() || chars[i] == '_' {
            let word_start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[word_start..i].iter().collect();
            let mut after = i;
            while after < chars.len() && chars[after] == ' ' {
                after += 1;
            }
            if after < chars.len() && chars[after] == '=' && is_secret_key(&word) {
                out.push_str(&word);
                out.push_str("=***");
                i = after + 1;
                while i < chars.len()
                    && chars[i] != ','
                    && chars[i] != ';'
                    && !chars[i].is_whitespace()
                {
                    i += 1;
                }
            } else {
                out.push_str(&word);
            }
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Telegram failure classes used by the standalone send decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Refused,
    Flood,
    Unsent,
    ServerError,
    Lost,
    Local,
    Parse,
}

/// A classified failure from the transport. Text is already safe to log.
#[derive(Debug, Clone, PartialEq)]
pub struct SendFailure {
    pub kind: FailureKind,
    pub message: String,
    pub retry_after: Option<f64>,
}

impl SendFailure {
    pub fn new(kind: FailureKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            retry_after: None,
        }
    }

    /// Upstream `may_have_delivered`: a lost reply or Telegram's own 5xx may follow a post.
    pub fn may_have_delivered(&self) -> bool {
        matches!(self.kind, FailureKind::Lost | FailureKind::ServerError)
    }

    pub fn is_thread_not_found(&self) -> bool {
        self.message
            .to_ascii_lowercase()
            .contains("thread not found")
    }

    pub fn is_parse_error(&self) -> bool {
        self.kind == FailureKind::Parse
            || self
                .message
                .to_ascii_lowercase()
                .contains("can't parse entities")
    }

    /// Retry delay in seconds, or `None` when final.
    pub fn retry_delay(&self, attempt: usize) -> Option<f64> {
        match self.kind {
            FailureKind::Flood => Some(self.retry_after.unwrap_or(1.0).max(0.0)),
            FailureKind::Unsent | FailureKind::ServerError => {
                Some(same_request_backoff(attempt).as_secs() as f64)
            }
            _ => None,
        }
    }
}

/// One media file and whether it is a voice note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaFile {
    pub path: PathBuf,
    pub is_voice: bool,
}

/// Options common to every send in one standalone delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendOptions {
    pub thread_id: Option<i64>,
    pub disable_notification: bool,
    pub parse_mode: ParseMode,
}

impl SendOptions {
    /// Wire-shape options for hosts that build Bot API payloads.
    pub fn to_json(&self) -> Value {
        let mut map = serde_json::Map::new();
        if let Some(thread) = self.thread_id {
            map.insert("message_thread_id".into(), json!(thread));
        }
        if self.disable_notification {
            map.insert("disable_notification".into(), json!(true));
        }
        if let Some(mode) = self.parse_mode.as_str() {
            map.insert("parse_mode".into(), json!(mode));
        }
        Value::Object(map)
    }
}

/// Acknowledgement for a delivered message.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MessageAck {
    pub message_id: Option<String>,
}

/// Outcome of an album request, including refused paths that need a per-file fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumResult {
    pub success: bool,
    pub ack: Option<MessageAck>,
    pub failed: Vec<String>,
    pub refused: Vec<PathBuf>,
    pub ambiguous: bool,
    pub error: Option<String>,
}

/// The Bot API operations the sender needs. Hosts pass their real client; tests record calls.
pub trait TelegramTransport {
    fn send_message(&self, text: &str, options: &SendOptions) -> Result<MessageAck, SendFailure>;
    fn send_rich(&self, markdown: &str, options: &SendOptions) -> Result<MessageAck, SendFailure>;
    fn send_media(
        &self,
        path: &Path,
        is_voice: bool,
        caption: Option<&str>,
        options: &SendOptions,
    ) -> Result<MessageAck, SendFailure>;
    fn send_album(
        &self,
        paths: &[PathBuf],
        options: &SendOptions,
    ) -> Result<AlbumResult, SendFailure>;
}

/// Parameters for one standalone delivery.
#[derive(Clone)]
pub struct SendRequest<'a> {
    pub chat_id: &'a str,
    pub message: &'a str,
    pub media: &'a [MediaFile],
    pub thread_id: Option<&'a str>,
    pub notify: bool,
    pub rich_messages: bool,
    pub force_document: bool,
    pub notification_mode: NotificationsMode,
    pub markdown_formatter: &'a dyn Fn(&str) -> String,
}

/// The observable send envelope (upstream's result dict, typed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendOutcome {
    pub success: bool,
    pub platform: &'static str,
    pub chat_id: String,
    pub message_id: Option<String>,
    pub warnings: Vec<String>,
    pub error: Option<String>,
    pub retryable: Option<bool>,
}

impl SendOutcome {
    fn ok(chat_id: &str, ack: Option<&MessageAck>, warnings: Vec<String>) -> Self {
        Self {
            success: true,
            platform: "telegram",
            chat_id: chat_id.to_string(),
            message_id: ack.and_then(|r| r.message_id.clone()),
            warnings,
            retryable: None,
            error: None,
        }
    }

    fn fail(chat_id: &str, message: impl Into<String>, retryable: bool) -> Self {
        Self {
            success: false,
            platform: "telegram",
            chat_id: chat_id.to_string(),
            message_id: None,
            warnings: Vec::new(),
            error: Some(sanitize_error_text(&message.into())),
            retryable: Some(retryable),
        }
    }

    /// JSON shape upstream callers read.
    pub fn to_json(&self) -> Value {
        let mut map = serde_json::Map::new();
        map.insert("success".into(), json!(self.success));
        map.insert("platform".into(), json!(self.platform));
        map.insert("chat_id".into(), json!(self.chat_id));
        if let Some(id) = &self.message_id {
            map.insert("message_id".into(), json!(id));
        }
        if !self.warnings.is_empty() {
            map.insert("warnings".into(), json!(self.warnings));
        }
        if let Some(error) = &self.error {
            map.insert("error".into(), json!(error));
        }
        if let Some(retryable) = self.retryable {
            map.insert("retryable".into(), json!(retryable));
        }
        Value::Object(map)
    }
}

fn never_sent(kind: FailureKind) -> bool {
    matches!(
        kind,
        FailureKind::Refused | FailureKind::Flood | FailureKind::Unsent
    )
}

fn send_one_file<T: TelegramTransport>(
    transport: &T,
    file: &MediaFile,
    caption: Option<&str>,
    options: &SendOptions,
    warnings: &mut Vec<String>,
    last: &mut Option<MessageAck>,
) {
    if !file.path.exists() {
        warnings.push(format!(
            "Media file not found, skipping: {}",
            file.path.display()
        ));
        if caption.is_some() && last.is_none() {
            let text = caption.unwrap_or_default();
            if let Ok(ack) = transport.send_message(text, options) {
                *last = Some(ack);
            }
        }
        return;
    }
    match transport.send_media(&file.path, file.is_voice, caption, options) {
        Ok(ack) => *last = Some(ack),
        Err(failure) => {
            let maybe = failure.may_have_delivered();
            let mut message = format!(
                "Failed to send media {}: {}",
                file.path.display(),
                failure.message
            );
            if maybe {
                message.push_str(" (Telegram may still deliver it; do not resend)");
            }
            warnings.push(sanitize_error_text(&message));
            if maybe && last.is_none() {
                *last = Some(MessageAck::default());
            }
        }
    }
}

/// One-shot send with adapter-matching fallbacks. All network calls go through `transport`.
pub fn standalone_send<T: TelegramTransport>(request: &SendRequest, transport: &T) -> SendOutcome {
    let thread = match thread_id_for_send(request.thread_id) {
        Ok(thread) => thread,
        Err(message) => return SendOutcome::fail(request.chat_id, message, true),
    };
    if is_visually_empty(request.message) && request.media.is_empty() {
        return SendOutcome::fail(request.chat_id, NO_DELIVERABLE, false);
    }

    let mut options = SendOptions {
        thread_id: thread,
        disable_notification: disable_notification(request.notification_mode, request.notify),
        parse_mode: ParseMode::MarkdownV2,
    };
    let mut warnings = Vec::new();
    let mut last: Option<MessageAck> = None;
    let formatted = TelegramFormat::plan(request.message, request.markdown_formatter);
    options.parse_mode = formatted.mode;

    if !request.message.is_empty() && request.media.is_empty() && request.rich_messages {
        return match transport.send_rich(request.message, &options) {
            Ok(ack) => SendOutcome::ok(request.chat_id, Some(&ack), warnings),
            Err(failure) => SendOutcome::fail(
                request.chat_id,
                format!("Telegram send failed: {}", failure.message),
                never_sent(failure.kind),
            ),
        };
    }

    let (mut caption, mut text) = media_caption_split(&formatted.text, request.media);
    if caption.is_some() && utf16_len(&formatted.text) > CAPTION_LIMIT {
        caption = None;
        text = formatted.text.clone();
    }
    for chunk in split_words(&text, SPLIT_CAP) {
        let mut attempt = options.clone();
        let result = transport.send_message(&chunk, &attempt);
        let ack = match result {
            Ok(ack) => Ok(ack),
            Err(failure) if failure.is_thread_not_found() && attempt.thread_id.is_some() => {
                attempt.thread_id = None;
                options.thread_id = None;
                transport.send_message(&chunk, &attempt)
            }
            Err(failure) if failure.is_parse_error() => {
                attempt.parse_mode = if formatted.has_html {
                    ParseMode::MarkdownV2
                } else {
                    ParseMode::Plain
                };
                match transport.send_message(&chunk, &attempt) {
                    Ok(ack) => Ok(ack),
                    Err(second) if second.is_parse_error() => {
                        attempt.parse_mode = ParseMode::Plain;
                        transport.send_message(&chunk, &attempt)
                    }
                    Err(second) => Err(second),
                }
            }
            Err(failure) => Err(failure),
        };
        match ack {
            Ok(value) => last = Some(value),
            Err(failure) => {
                let retryable = never_sent(failure.kind) && last.is_none();
                return SendOutcome::fail(request.chat_id, failure.message, retryable);
            }
        }
    }

    let mut media = request.media.to_vec();
    let album = album_paths(&media, request.force_document, caption.as_deref());
    for batch in album.chunks(ALBUM_CAP) {
        match transport.send_album(batch, &options) {
            Ok(result) => {
                warnings.extend(result.failed.iter().map(|err| {
                    sanitize_error_text(&format!("Failed to send Telegram photo: {err}"))
                }));
                if result.ambiguous {
                    warnings.push(NOT_RESENT.to_string());
                    if last.is_none() {
                        last = Some(MessageAck::default());
                    }
                }
                if let Some(ack) = &result.ack {
                    last = Some(ack.clone());
                }
                // A refused album goes photo by photo before the next album, in order.
                for path in &result.refused {
                    if let Some(file) = request.media.iter().find(|file| &file.path == path) {
                        send_one_file(
                            transport,
                            file,
                            caption.as_deref(),
                            &options,
                            &mut warnings,
                            &mut last,
                        );
                    }
                }
                if !result.success && result.refused.is_empty() && result.failed.is_empty() {
                    warnings.push(sanitize_error_text(&format!(
                        "Failed to send Telegram photo album: {}",
                        result.error.unwrap_or_default()
                    )));
                }
                media.retain(|file| !batch.contains(&file.path));
            }
            Err(failure) => {
                if failure.may_have_delivered() {
                    warnings.push(NOT_RESENT.to_string());
                    if last.is_none() {
                        last = Some(MessageAck::default());
                    }
                    media.retain(|file| !batch.contains(&file.path));
                } else {
                    warnings.push(sanitize_error_text(&format!(
                        "Failed to send Telegram photo album: {}",
                        failure.message
                    )));
                }
            }
        }
    }

    for file in &media {
        send_one_file(
            transport,
            file,
            caption.as_deref(),
            &options,
            &mut warnings,
            &mut last,
        );
    }

    if let Some(ack) = last {
        SendOutcome::ok(request.chat_id, Some(&ack), warnings)
    } else {
        let mut outcome = SendOutcome::fail(request.chat_id, NO_DELIVERABLE, false);
        outcome.warnings = warnings;
        outcome
    }
}

/// Extra config keys the placeholder `extra` map can carry for this sender.
pub fn extra_keys() -> HashSet<&'static str> {
    HashSet::from([
        "rich_messages",
        "disable_link_previews",
        "base_url",
        "base_file_url",
        "proxy_url",
        "fallback_ips",
    ])
}
