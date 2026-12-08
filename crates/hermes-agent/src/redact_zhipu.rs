//! Zhipu API key matcher for redaction.
//!
//! PARITY: `agent/redact_zhipu.py` @ a6d60ed (whole module, 12 lines).
//!
//! Zhipu keys are unprefixed `id.secret`: the ID is exactly 32 lowercase hex
//! chars, the suffix is a run of at least 16 alphanumerics, and neither side
//! may butt against `[A-Za-z0-9_.-]`. Keeping the provider shape (rather than
//! a generic dotted-token rule) is what stops content-hash filenames such as
//! `<sha>.bundle` and `<md5>.sqlite3` from matching.
//!
//! Rust `regex` has no look-around, so the two zero-width boundaries are
//! checked directly. Every pattern byte is ASCII; bytes outside the boundary
//! class (including UTF-8 continuation bytes) cannot form a key, so byte
//! spans are safe.

use std::ops::Range;

const ID_LEN: usize = 32;
const MIN_SECRET_LEN: usize = 16;

fn is_boundary_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-')
}

/// Byte spans of each Zhipu `id.secret` key, in text order, non-overlapping.
///
/// PARITY: group(1) of `_ZHIPU_API_KEY_RE` (upstream lines 10-12). Python's
/// greedy `{16,}` consumes the whole alphanumeric run; a shorter run, or a run
/// followed by a boundary-class byte, is not a match.
pub fn zhipu_api_key_spans(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        if (start == 0 || !is_boundary_byte(bytes[start - 1]))
            && bytes[start..].len() >= ID_LEN + 1 + MIN_SECRET_LEN
            && bytes[start..start + ID_LEN]
                .iter()
                .all(|&byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
            && bytes[start + ID_LEN] == b'.'
        {
            let secret_start = start + ID_LEN + 1;
            let mut end = secret_start;
            while end < bytes.len() && bytes[end].is_ascii_alphanumeric() {
                end += 1;
            }
            if end - secret_start >= MIN_SECRET_LEN
                && (end == bytes.len() || !is_boundary_byte(bytes[end]))
            {
                spans.push(start..end);
                start = end;
                continue;
            }
        }
        start += 1;
    }
    spans
}

/// Replace every Zhipu key with `mask`.
///
/// PARITY: `_ZHIPU_API_KEY_RE.sub(lambda m: _mask(m.group(1)), text)` in
/// `agent/redact.py` (line 1538 @ a6d60ed). The mask comes from the caller,
/// because the masking policy lives in `agent.redact`, not in this module.
pub fn redact_zhipu_keys(text: &str, mask: &str) -> String {
    let spans = zhipu_api_key_spans(text);
    if spans.is_empty() {
        return text.to_string();
    }
    let mut redacted = String::with_capacity(text.len());
    let mut cursor = 0;
    for span in spans {
        redacted.push_str(&text[cursor..span.start]);
        redacted.push_str(mask);
        cursor = span.end;
    }
    redacted.push_str(&text[cursor..]);
    redacted
}
