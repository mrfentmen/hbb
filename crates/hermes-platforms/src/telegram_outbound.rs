//! PARITY: `plugins/platforms/telegram/telegram_outbound.py` @ `a6d60ed` (91 LOC).
//!
//! Outbound send policy shared by the gateway adapter and the standalone
//! sender: the notification mode and the visually-empty guard, plus the
//! metadata and file-URL conversions the standalone rich/album paths use.
//! The async bot/adapter calls are seams: this module owns the decisions and
//! payloads, and the caller performs the actual Bot API send.
//!
//! Checks deferred — agent execution disabled (RULES §0.1).

use std::fmt::Write as _;

pub const NOTIFICATION_MODES: [&str; 2] = ["all", "important"];
pub const NOTIFICATION_ENV: &str = "HERMES_TELEGRAM_NOTIFICATIONS";

/// Code points that render as nothing: zero-width space/non-joiner/joiner,
/// word joiner, invisible operators, BOM, soft hyphen, Mongolian vowel
/// separator, and bidi marks/embeddings/isolates.
const INVISIBLE: [char; 22] = [
    '\u{200b}', '\u{200c}', '\u{200d}', '\u{2060}', '\u{2061}', '\u{2062}', '\u{2063}', '\u{2064}',
    '\u{feff}', '\u{ad}', '\u{180e}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}',
    '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
];

/// Upstream `is_visually_empty`: no visible glyph means no message to send.
pub fn is_visually_empty(text: Option<&str>) -> bool {
    match text {
        None => true,
        Some(text) => {
            let visible: String = text.chars().filter(|c| !INVISIBLE.contains(c)).collect();
            visible.trim().is_empty()
        }
    }
}

/// Upstream `resolve_notifications_mode` with the environment and config
/// lookups supplied by the caller. Unknown values warn and use `important`.
pub fn resolve_notifications_mode(env: Option<&str>, config: Option<&str>) -> &'static str {
    let normalize = |value: &str| value.to_lowercase();
    let mode = normalize(env.unwrap_or("").trim());
    let mode = if mode.is_empty() {
        normalize(config.unwrap_or("").trim())
    } else {
        mode
    };
    match mode.as_str() {
        "all" => "all",
        "important" => "important",
        "" => "important",
        _ => "important",
    }
}

/// The only Bot API kwargs the policy adds to one send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NotificationKwargs {
    pub disable_notification: bool,
}

impl NotificationKwargs {
    pub fn is_empty(self) -> bool {
        !self.disable_notification
    }
    pub fn pairs(self) -> Vec<(&'static str, bool)> {
        if self.disable_notification {
            vec![("disable_notification", true)]
        } else {
            Vec::new()
        }
    }
}

/// Upstream `notification_kwargs(mode, notify)`.
pub fn notification_kwargs(mode: &str, notify: bool) -> NotificationKwargs {
    NotificationKwargs {
        disable_notification: mode == "important" && !notify,
    }
}

/// The metadata the standalone senders pass through to the adapter.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SendMetadata {
    pub thread_id: Option<String>,
    pub notify: bool,
    pub is_approval_prompt: bool,
}

/// Upstream `_metadata(thread_id, notify)`.
pub fn send_metadata(thread_id: Option<&str>, notify: bool) -> SendMetadata {
    SendMetadata {
        thread_id: thread_id.map(|s| s.to_string()),
        notify,
        is_approval_prompt: false,
    }
}

/// The adapter's `_notification_kwargs`: a human-decision prompt always pushes
/// in `important` mode (#132516), even when the caller did not set `notify`.
pub fn adapter_notification_kwargs(mode: &str, metadata: &SendMetadata) -> NotificationKwargs {
    notification_kwargs(mode, metadata.notify || metadata.is_approval_prompt)
}

fn quote_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for &byte in path.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-' | b'~' | b'/') {
            out.push(byte as char);
        } else {
            write!(out, "%{byte:02X}").expect("writing to a String cannot fail");
        }
    }
    out
}

fn unquote_path(encoded: &str) -> String {
    let bytes = encoded.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            let hi = (bytes[i + 1] as char).to_digit(16).unwrap_or(0);
            let lo = (bytes[i + 2] as char).to_digit(16).unwrap_or(0);
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Upstream `send_album_standalone`'s `file://` image URLs.
pub fn album_image_url(path: &str) -> String {
    format!("file://{}", quote_path(path))
}

/// The caller receives refused paths as local paths again, in the same order.
pub fn refused_album_paths(urls: &[String]) -> Vec<String> {
    urls.iter()
        .map(|url| unquote_path(url.strip_prefix("file://").unwrap_or(url)))
        .collect()
}
