//! Port of `plugins/platforms/telegram/telegram_split.py` (pinned `a6d60ed`).
//!
//! A reply that needs more messages than the adapter's cap goes out as one document instead of
//! hundreds of back-to-back sends; a due multipart anchor is dropped unless the opt-out is off or
//! the reply is routed by a private-DM topic. The sent-text index stores the chunk's text with code
//! kept verbatim; the plain fallback strips MarkdownV2 escapes and emphasis outside code.
//!
//! Divergences: upstream helpers are async and read their seams off the live adapter. Here the
//! adapter-owned pieces (rich-part count, formatting, truncation, topic test, local-file upload,
//! caption cap) are caller-supplied closures, and `strip_mdv2` is the public name of upstream's
//! `_strip_mdv2`. No regex dependency is added: the six passes and the code-region scan are
//! hand-rolled to the same byte/word-boundary semantics.

/// Telegram `sendDocument` cap headroom: keep each reply file well under 50 MB.
pub const REPLY_FILE_MAX_BYTES: usize = 45 * 1024 * 1024;

/// A flood stage at or past this value means the deferred re-upload is a no-op: the messages
/// fallback already delivered the reply.
pub const DEFERRED_REUPLOAD_FLOOD_STAGE: usize = 2;

/// The observable subset of event metadata this module reads: the thread id for topic routing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    pub thread_id: Option<String>,
}

/// The observable subset of upstream `SendResult` for a reply-document upload.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SendResult {
    pub success: bool,
    pub error: Option<String>,
}

/// `reply_to` for a reply sent as `parts` messages. A multipart reply loses its anchor when the
/// adapter opted out, unless it is a private-DM topic send (the topic is routed by the anchor).
pub fn split_reply_anchor<F>(
    anchor_multipart_replies: bool,
    chat_id: &str,
    reply_to: Option<&str>,
    metadata: Option<&Metadata>,
    parts: usize,
    is_private_dm_topic_send: F,
) -> Option<String>
where
    F: FnOnce(&str, Option<&str>, Option<&Metadata>) -> bool,
{
    if anchor_multipart_replies
        || parts <= 1
        || is_private_dm_topic_send(
            chat_id,
            metadata.and_then(|meta| meta.thread_id.as_deref()),
            metadata,
        )
    {
        reply_to.map(str::to_string)
    } else {
        None
    }
}

/// Count UTF-16 code units, the unit Telegram's message limit and truncation use.
pub fn utf16_len(text: &str) -> usize {
    text.chars()
        .map(|ch| if (ch as u32) <= 0xFFFF { 1 } else { 2 })
        .sum()
}

/// Messages `send(content)` would post: rich parts when it goes out rich, else its formatted
/// MarkdownV2 chunks (escaping can push raw-sized text past the UTF-16 limit).
pub fn reply_message_count<R, F, T>(
    max_message_length: usize,
    content: &str,
    metadata: Option<&Metadata>,
    rich_part_count: R,
    format_message: F,
    truncate_message: T,
) -> usize
where
    R: FnOnce(&str, Option<&Metadata>) -> Option<usize>,
    F: FnOnce(&str) -> String,
    T: FnOnce(&str, usize) -> Vec<String>,
{
    if let Some(parts) = rich_part_count(content, metadata) {
        return parts;
    }
    let formatted = format_message(content);
    if utf16_len(&formatted) <= max_message_length {
        return 1;
    }
    truncate_message(&formatted, max_message_length).len()
}

/// The `sendDocument` kwargs built for a long reply file. `handle` comes from the upload path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyDocument {
    pub handle: String,
    pub filename: String,
    pub caption: Option<String>,
}

/// Build one `sendDocument` request: the caller's filename or the path's basename, and a capped
/// caption.
pub fn build_reply_document(
    handle: impl Into<String>,
    file_path: &str,
    file_name: Option<&str>,
    caption: Option<&str>,
    caption_1024: impl FnOnce(Option<&str>) -> Option<String>,
) -> ReplyDocument {
    let filename = file_name.map(str::to_string).unwrap_or_else(|| {
        file_path
            .rsplit('/')
            .next()
            .unwrap_or(file_path)
            .to_string()
    });
    ReplyDocument {
        handle: handle.into(),
        filename,
        caption: caption_1024(caption),
    }
}

/// The long reply file and the upload handle the caller supplies to `send_reply_document`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplyFile {
    pub handle: String,
    pub path: String,
    pub file_name: Option<String>,
    pub caption: Option<String>,
}

/// The local-file upload request a reply document makes. The caller performs the real send and
/// its inline flood retry; this module only owns the request shape and the failed-result policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentSend {
    pub kind: &'static str,
    pub path: String,
    pub chat_id: String,
    pub reply_to: Option<String>,
    pub metadata: Option<Metadata>,
    pub field: &'static str,
    pub document: ReplyDocument,
    pub source: String,
}

/// `sendDocument` for a long reply file, as a failed result rather than a text notice. A deferred
/// re-upload at a late flood stage does nothing because the messages fallback already delivered it.
pub fn send_reply_document<S>(
    file: &ReplyFile,
    chat_id: &str,
    reply_to: Option<&str>,
    metadata: Option<&Metadata>,
    flood_stage: usize,
    caption_1024: impl FnOnce(Option<&str>) -> Option<String>,
    mut send_local_file: S,
) -> SendResult
where
    S: FnMut(DocumentSend) -> Result<(), String>,
{
    if flood_stage >= DEFERRED_REUPLOAD_FLOOD_STAGE {
        return SendResult {
            success: false,
            error: Some("long reply file superseded by messages".into()),
        };
    }
    let request = DocumentSend {
        kind: "File",
        path: file.path.clone(),
        chat_id: chat_id.to_string(),
        reply_to: reply_to.map(str::to_string),
        metadata: metadata.cloned(),
        field: "document",
        document: build_reply_document(
            &file.handle,
            &file.path,
            file.file_name.as_deref(),
            file.caption.as_deref(),
            caption_1024,
        ),
        source: file.path.clone(),
    };
    match send_local_file(request) {
        Ok(()) => SendResult {
            success: true,
            error: None,
        },
        Err(error) => SendResult {
            success: false,
            error: Some(error),
        },
    }
}

/// The sent-text index entry for one chunk: code kept verbatim, the rest stripped.
pub fn quotable_text(text: &str, mdv2: bool) -> String {
    let mut out = String::new();
    let mut pos = 0;
    while let Some((start, end)) = next_code_region(text, pos) {
        out.push_str(&strip_mdv2(&text[pos..start]));
        let region = &text[start..end];
        if mdv2 {
            out.push_str(&unescape_code_backslashes(region));
        } else {
            out.push_str(region);
        }
        pos = end;
    }
    out.push_str(&strip_mdv2(&text[pos..]));
    out
}

/// Upstream `_strip_mdv2`: remove escapes and formatting markers for the plain fallback.
pub fn strip_mdv2(text: &str) -> String {
    let cleaned = unescape_formatting(text);
    let cleaned = strip_delimited(&cleaned, '*', 2);
    let cleaned = strip_delimited(&cleaned, '*', 1);
    let cleaned = strip_italic(&cleaned);
    let cleaned = strip_delimited(&cleaned, '~', 1);
    strip_delimited(&cleaned, '|', 2)
}

/// Regex `\\([_*\[\]()~`>#\+\-=|{}.!\\])` -> the escaped character, applied once.
fn unescape_formatting(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\'
            && i + 1 < chars.len()
            && matches!(
                chars[i + 1],
                '_' | '*'
                    | '['
                    | ']'
                    | '('
                    | ')'
                    | '~'
                    | '`'
                    | '>'
                    | '#'
                    | '+'
                    | '-'
                    | '='
                    | '|'
                    | '{'
                    | '}'
                    | '.'
                    | '!'
                    | '\\'
            )
        {
            out.push(chars[i + 1]);
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// `d([^d]+)d` for a one-character marker; `width` is 2 for `**` and `||`.
fn strip_delimited(text: &str, marker: char, width: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == marker && (chars.get(i + 1) == Some(&marker)) == (width == 2) {
            let start = i + width;
            let mut end = start;
            while end < chars.len() && chars[end] != marker {
                end += 1;
            }
            let closing = (0..width).all(|offset| chars.get(end + offset) == Some(&marker));
            if end > start && closing {
                out.extend(&chars[start..end]);
                i = end + width;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Regex `(?<!\w)_([^_]+)_(?!\w)`: snake_case keeps its underscores.
fn strip_italic(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '_' && (i == 0 || !is_word(chars[i - 1])) {
            let start = i + 1;
            let mut end = start;
            while end < chars.len() && chars[end] != '_' {
                end += 1;
            }
            if end > start
                && end < chars.len()
                && (end + 1 == chars.len() || !is_word(chars[end + 1]))
            {
                out.extend(&chars[start..end]);
                i = end + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn is_word(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

/// Unescape only a backslash before a backtick or a backslash, inside MarkdownV2 code.
fn unescape_code_backslashes(region: &str) -> String {
    let chars: Vec<char> = region.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() && (chars[i + 1] == '`' || chars[i + 1] == '\\')
        {
            out.push(chars[i + 1]);
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Next regex `` ```.*?(?:```|\Z)|`[^`\n]*` `` match, as byte offsets.
fn next_code_region(text: &str, from: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            if bytes.get(i + 1) == Some(&b'`') && bytes.get(i + 2) == Some(&b'`') {
                return Some(match find_bytes(bytes, i + 3, b"```") {
                    Some(close) => (i, close + 3),
                    None => (i, bytes.len()),
                });
            }
            let mut end = i + 1;
            while end < bytes.len() && bytes[end] != b'`' && bytes[end] != b'\n' {
                end += 1;
            }
            if bytes.get(end) == Some(&b'`') {
                return Some((i, end + 1));
            }
        }
        i += 1;
    }
    None
}

fn find_bytes(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(from);
    }
    (from..=haystack.len().saturating_sub(needle.len()))
        .find(|&index| &haystack[index..index + needle.len()] == needle)
}
