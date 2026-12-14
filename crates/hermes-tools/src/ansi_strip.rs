//! Strip ANSI escape sequences from subprocess / persisted output.
//!
//! PARITY: tools/ansi_strip.py @ a6d60ed (shim to `utils/text.py` @ a6d60ed;
//! whole surface, incl. `strip_unicode_tags`, `strip_tool_metadata_text`,
//! `strip_unicode_tags_deep`). Earlier history: @ 5d59366.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

const ANSI_ESCAPE: &str = r"\x1b(?:\[[\x30-\x3f]*[\x20-\x2f]*[\x40-\x7e]|\][\s\S]*?(?:\x07|\x1b\\)|[PX^_][\s\S]*?(?:\x1b\\)|[\x20-\x2f]+[\x30-\x7e]|[\x30-\x7e])|\x9b[\x30-\x3f]*[\x20-\x2f]*[\x40-\x7e]|\x9d[\s\S]*?(?:\x07|\x9c)|[\x80-\x9f]";

static ANSI_ESCAPE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(ANSI_ESCAPE).expect("ansi escape re"));
static HAS_ESCAPE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[\x1b\x80-\x9f]").expect("has escape"));
static CONTROL_CHARS_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]").expect("control re"));
static HAS_CONTROL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[\x00-\x08\x0b-\x1f\x7f-\x9f]").expect("has control"));

/// Remove ANSI escape sequences from text (fast path when clean).
pub fn strip_ansi(text: &str) -> String {
    if text.is_empty() || !HAS_ESCAPE.is_match(text) {
        return text.to_string();
    }
    ANSI_ESCAPE_RE.replace_all(text, "").into_owned()
}

/// Sanitize stored/untrusted text before echoing it to a terminal: strips
/// ANSI escapes AND bare control characters, preserving only newlines and
/// tabs (CR normalized to newline).
pub fn sanitize_display_text(text: &str) -> String {
    if text.is_empty() || !HAS_CONTROL.is_match(text) {
        return text.to_string();
    }
    let text = strip_ansi(text);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    CONTROL_CHARS_RE.replace_all(&text, "").into_owned()
}

static HAS_UNICODE_TAG: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[\u{E0000}-\u{E007F}]").expect("has unicode tag"));

static UNICODE_TAG_SUB_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(\u{1F3F4}[\u{E0020}-\u{E007E}]+\u{E007F})|[\u{E0000}-\u{E007F}]")
        .expect("unicode tag sub re")
});

/// Remove invisible Unicode TAG chars (a prompt-injection smuggling channel
/// in untrusted tool output); valid emoji tag sequences are preserved.
///
/// PARITY: `strip_unicode_tags` (upstream @ 5d59366). Fast path when no
/// plane-14 tag chars are present. The kept group is the TR51 emoji tag
/// sequence (black-flag base + spec + CANCEL TAG); every other tag char
/// strips (replacement is group 1 or empty).
pub fn strip_unicode_tags(text: &str) -> String {
    if text.is_empty() || !HAS_UNICODE_TAG.is_match(text) {
        return text.to_string();
    }
    UNICODE_TAG_SUB_RE
        .replace_all(text, |caps: &regex::Captures| {
            caps.get(1)
                .map(|m| m.as_str().to_string())
                .unwrap_or_default()
        })
        .into_owned()
}

fn is_bidi_control(c: char) -> bool {
    matches!(c as u32, 0x202A..=0x202E | 0x2066..=0x2069)
}

/// `strip_unicode_tags` plus bidi override/isolate controls, for MCP tool
/// metadata. ZWJ/ZWNJ are kept: emoji sequences and several scripts need them.
///
/// PARITY: `utils/text.py::strip_tool_metadata_text` @ a6d60ed (via the
/// `tools/ansi_strip.py` shim). Fast path when no bidi controls present.
pub fn strip_tool_metadata_text(text: &str) -> String {
    let stripped = strip_unicode_tags(text);
    if stripped.is_empty() || !stripped.chars().any(is_bidi_control) {
        return stripped;
    }
    stripped.chars().filter(|c| !is_bidi_control(*c)).collect()
}

/// `strip_unicode_tags` applied to every string in a nested JSON value —
/// server-controlled payloads can smuggle invisible TAG chars in nested
/// strings, which a flat strip of the outer text never reaches.
///
/// PARITY: `utils/text.py::strip_unicode_tags_deep` @ a6d60ed. Python tuples
/// have no JSON counterpart, so tuple-shaped inputs arrive as arrays.
pub fn strip_unicode_tags_deep(value: Value) -> Value {
    match value {
        Value::String(s) => Value::String(strip_unicode_tags(&s)),
        Value::Array(items) => {
            Value::Array(items.into_iter().map(strip_unicode_tags_deep).collect())
        }
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| (strip_unicode_tags(&k), strip_unicode_tags_deep(v)))
                .collect(),
        ),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_csi_sequences() {
        assert_eq!(strip_ansi("\x1b[31mred\x1b[0m"), "red");
    }

    #[test]
    fn fast_path_clean_text_passthrough() {
        let t = "plain text";
        assert_eq!(strip_ansi(t), t);
    }

    #[test]
    fn sanitizes_control_chars_and_normalizes_cr() {
        assert_eq!(sanitize_display_text("a\x00b"), "ab");
        assert_eq!(sanitize_display_text("a\r\nb"), "a\nb");
        assert_eq!(sanitize_display_text("a\rb"), "a\nb");
        assert_eq!(sanitize_display_text("\x1b[1mB\x1b[0m"), "B");
    }
}
