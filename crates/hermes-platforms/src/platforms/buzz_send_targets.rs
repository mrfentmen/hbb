//! Buzz `send_message` native target syntax.
//!
//! PARITY: `plugins/platforms/buzz/send_targets.py` @ a6d60ed (whole module):
//! `_SEND_UUID_RE` + `SEND_ENTRY_KWARGS = {"target_ref_syntax_fn": regex_stripped_parser(_SEND_UUID_RE)}`.
//! Upstream `regex_stripped_parser` returns `(ref.strip(), None)` when the regex
//! fully matches, else `None`. The pinned regex is a fixed-shape UUID, so this
//! crate needs no regex dependency to match it.

/// Python's str.strip() and `\s` include U+001C..U+001F; Rust's is_whitespace does not.
fn is_py_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{001c}'..='\u{001f}')
}

/// `^\s*[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\s*$`, `IGNORECASE`.
fn is_buzz_uuid(s: &str) -> bool {
    let mut parts = s.split('-');
    for len in [8, 4, 4, 4, 12] {
        let Some(part) = parts.next() else { return false };
        if part.len() != len || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
            return false;
        }
    }
    parts.next().is_none()
}

/// Upstream `SEND_ENTRY_KWARGS["target_ref_syntax_fn"]`: claim a native Buzz UUID
/// as `(chat_id, None)`, returning the stripped ref verbatim (no case folding).
pub fn parse_send_target(target_ref: &str) -> Option<(&str, Option<&str>)> {
    let stripped = target_ref.trim_matches(is_py_space);
    is_buzz_uuid(stripped).then_some((stripped, None))
}
