//! Characters that must not reach a terminal or a model.
//!
//! PARITY: utils/text.py @ a6d60ed. Upstream tests: test_ansi_strip.py,
//! test_unicode_tag_strip.py.
//!
//! PORT SEAMS:
//! - The Python regex is expressed as a small scanner; it accepts the same
//!   ECMA-48 forms (CSI, OSC, DCS/SOS/PM/APC, nF, Fp/Fe/Fs, 8-bit C1).
//! - `strip_unicode_tags_deep` walks a `serde_json::Value`; Python's tuple
//!   has no JSON counterpart, so tuple-shaped inputs arrive as arrays.

use serde_json::Value;

fn in_range(c: char, lo: u32, hi: u32) -> bool {
    let n = c as u32;
    n >= lo && n <= hi
}

/// End of the escape sequence starting at `at`, or `None` if it is not a
/// complete match (the leading ESC must then be preserved).
fn esc_end(chars: &[char], at: usize) -> Option<usize> {
    let next = *chars.get(at + 1)?;
    match next {
        '[' => {
            let mut j = at + 2;
            while j < chars.len() && in_range(chars[j], 0x30, 0x3f) {
                j += 1;
            }
            while j < chars.len() && in_range(chars[j], 0x20, 0x2f) {
                j += 1;
            }
            if j < chars.len() && in_range(chars[j], 0x40, 0x7e) {
                Some(j + 1)
            } else {
                None
            }
        }
        ']' => string_terminator(chars, at + 2, &['\u{7}', '\u{1b}']),
        'P' | 'X' | '^' | '_' => string_terminator(chars, at + 2, &['\u{1b}']),
        c if in_range(c, 0x20, 0x2f) => {
            let mut j = at + 1;
            while j < chars.len() && in_range(chars[j], 0x20, 0x2f) {
                j += 1;
            }
            if j < chars.len() && in_range(chars[j], 0x30, 0x7e) {
                Some(j + 1)
            } else {
                None
            }
        }
        c if in_range(c, 0x30, 0x7e) => Some(at + 2),
        _ => None,
    }
}

fn string_terminator(chars: &[char], from: usize, stops: &[char]) -> Option<usize> {
    let mut j = from;
    while j < chars.len() {
        if stops.contains(&chars[j]) {
            if chars[j] == '\u{1b}' {
                if chars.get(j + 1) == Some(&'\\') {
                    return Some(j + 2);
                }
                j += 1;
                continue;
            }
            return Some(j + 1);
        }
        j += 1;
    }
    None
}

/// Remove ANSI escape sequences; clean text passes through unchanged.
pub fn strip_ansi(text: &str) -> String {
    if !text
        .chars()
        .any(|c| c == '\u{1b}' || in_range(c, 0x80, 0x9f))
    {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\u{1b}' {
            if let Some(end) = esc_end(&chars, i) {
                i = end;
                continue;
            }
        } else if c == '\u{9b}' {
            let mut j = i + 1;
            while j < chars.len() && in_range(chars[j], 0x30, 0x3f) {
                j += 1;
            }
            while j < chars.len() && in_range(chars[j], 0x20, 0x2f) {
                j += 1;
            }
            if j < chars.len() && in_range(chars[j], 0x40, 0x7e) {
                i = j + 1;
                continue;
            }
            i += 1;
            continue;
        } else if c == '\u{9d}' {
            if let Some(end) = string_terminator(&chars, i + 1, &['\u{7}', '\u{9c}']) {
                i = end;
            } else {
                i += 1;
            }
            continue;
        } else if in_range(c, 0x80, 0x9f) {
            i += 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Sanitize untrusted text before echoing it to a terminal: strip escape
/// sequences and bare controls, keep tab/newline, fold CR into newline.
pub fn sanitize_display_text(text: &str) -> String {
    if !text
        .chars()
        .any(|c| in_range(c, 0x00, 0x08) || in_range(c, 0x0b, 0x1f) || in_range(c, 0x7f, 0x9f))
    {
        return text.to_string();
    }
    let stripped = strip_ansi(text);
    let folded = stripped.replace("\r\n", "\n").replace('\r', "\n");
    folded
        .chars()
        .filter(|c| {
            !in_range(*c, 0x00, 0x08)
                && *c != '\u{0b}'
                && *c != '\u{0c}'
                && !in_range(*c, 0x0e, 0x1f)
                && *c != '\u{7f}'
        })
        .collect()
}

fn is_tag(c: char) -> bool {
    in_range(c, 0xE0000, 0xE007F)
}

/// Remove invisible Unicode TAG chars while preserving valid emoji tag
/// sequences (TR51 flags: black flag + tag spec + cancel tag).
pub fn strip_unicode_tags(text: &str) -> String {
    if !text.chars().any(is_tag) {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\u{1F3F4}' {
            let mut j = i + 1;
            while j < chars.len() && in_range(chars[j], 0xE0020, 0xE007E) {
                j += 1;
            }
            if j > i + 1 && chars.get(j) == Some(&'\u{E007F}') {
                out.extend(chars[i..=j].iter());
                i = j + 1;
                continue;
            }
        }
        if !is_tag(c) {
            out.push(c);
        }
        i += 1;
    }
    out
}

/// [`strip_unicode_tags`] plus bidi override/isolate controls, for MCP tool
/// metadata. ZWJ/ZWNJ are kept: emoji sequences and several scripts need them.
pub fn strip_tool_metadata_text(text: &str) -> String {
    let stripped = strip_unicode_tags(text);
    if !stripped
        .chars()
        .any(|c| in_range(c, 0x202A, 0x202E) || in_range(c, 0x2066, 0x2069))
    {
        return stripped;
    }
    stripped
        .chars()
        .filter(|c| !in_range(*c, 0x202A, 0x202E) && !in_range(*c, 0x2066, 0x2069))
        .collect()
}

/// [`strip_unicode_tags`] applied to every string in a nested JSON value.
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
