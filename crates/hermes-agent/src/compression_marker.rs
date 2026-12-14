//! The model-visible compression/elision marker and its matcher.
//!
//! PARITY: `agent/compression_marker.py` @ a6d60ed (whole module, 86 LOC).
//!
//! Tool-call arguments are no longer rewritten by the compressor, but legacy
//! sessions may still carry this marker inside replayed tool-call arguments.
//! This is a dependency-free leaf shared by the elision renderers and the
//! dispatch-boundary detector, so the guard is derived from the marker text
//! instead of re-typing its wording.
//!
//! # Why the marker looks like this (#83714, #121548)
//!
//! The bare `...[truncated]` idiom it replaced was imitated into new tool calls
//! and written to disk. Non-prose delimiters, an explicit "not original
//! content" disclaimer, and per-instance counts keep a copied marker visibly
//! wrong; the counts also make a verbatim copy stale, so the marker must never
//! be re-applied. Every model-visible elision mints the args marker's first
//! sentence only, which keeps it inside the dispatch guard.
//!
//! TRANSLATION NOTE: Python `len()` and slicing count Unicode code points;
//! Rust `chars()` does the same, so multi-byte text counts once per character.
//! Upstream's two `re.compile` guards are hand-written scanners here (this
//! workspace has no regex dependency). Upstream private names are public so
//! renderers and tests share one matcher.

/// PARITY: `_COMPRESSION_MARKER_PREFIX` (upstream line 19).
pub const COMPRESSION_MARKER_PREFIX: &str = "⟪HERMES-CONTEXT-COMPRESSION:";

/// PARITY: `_COMPRESSION_MARKER_TEMPLATE` (upstream lines 20-25). The full
/// tool-call marker; renders with `{omitted:,}` / `{total:,}` counts.
pub const COMPRESSION_MARKER_TEMPLATE: &str = concat!(
    "⟪HERMES-CONTEXT-COMPRESSION: {omitted:,} of {total:,} chars omitted here by Hermes's context compressor. ",
    "This is NOT part of the original tool call and must never be reproduced in new output — always write full, untruncated content.⟫"
);

/// PARITY: `_MARKER_COUNT_RE` (upstream line 28): a rendered omitted/total count.
pub const MARKER_COUNT_RE: &str = r"\d[\d,]*";

/// PARITY: `_ELISION_MARKER_TEMPLATE` (upstream line 49): the first sentence
/// with a closing delimiter, used by every other model-visible elision.
pub const ELISION_MARKER_TEMPLATE: &str = concat!(
    "⟪HERMES-CONTEXT-COMPRESSION: {omitted:,} of {total:,} chars omitted here by Hermes's context compressor.⟫"
);

// The literal tail of the guarded first sentence, after the two counts.
// PARITY: `_COMPRESSION_MARKER_TEMPLATE.split(". ", 1)[0] + "."` (line 33).
const FIRST_SENTENCE_TAIL: &str = " chars omitted here by Hermes's context compressor.";

/// PARITY: `ELISION_MARKER_MAX_LEN` (upstream line 59): the widest marker for
/// any text under ~1 TB — both counts rendered as `999,999,999,999` (15 chars).
pub const ELISION_MARKER_MAX_LEN: usize = 115;

/// Python's `{:,}` integer format: group decimal digits in threes.
fn grouped_count(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// PARITY: `_elision_marker(omitted, total)` (upstream lines 52-55).
/// Render the non-imitable elision marker with per-instance byte counts.
pub fn elision_marker(omitted: usize, total: usize) -> String {
    let omitted = grouped_count(omitted);
    let total = grouped_count(total);
    ELISION_MARKER_TEMPLATE
        .replace("{omitted:,}", &omitted)
        .replace("{total:,}", &total)
}

/// Byte length of a `\d[\d,]*` match at the start of `rest`, if one is there.
fn rendered_count_len(rest: &str) -> Option<usize> {
    let mut chars = rest.char_indices();
    let (_, first) = chars.next()?;
    if !first.is_ascii_digit() {
        return None;
    }
    let mut end = first.len_utf8();
    for (index, c) in chars {
        if c.is_ascii_digit() || c == ',' {
            end = index + c.len_utf8();
        } else {
            break;
        }
    }
    Some(end)
}

/// PARITY: `_COMPRESSION_MARKER_RE.search(text)` (upstream lines 32-36): the
/// full rendered first sentence of a minted marker, found anywhere in `text`.
pub fn contains_compression_marker(text: &str) -> bool {
    for (start, _) in text.match_indices(COMPRESSION_MARKER_PREFIX) {
        let rest = &text[start + COMPRESSION_MARKER_PREFIX.len()..];
        let Some(rest) = rest.strip_prefix(' ') else {
            continue;
        };
        let Some(omitted_len) = rendered_count_len(rest) else {
            continue;
        };
        let Some(rest) = rest[omitted_len..].strip_prefix(" of ") else {
            continue;
        };
        let Some(total_len) = rendered_count_len(rest) else {
            continue;
        };
        if rest[total_len..].starts_with(FIRST_SENTENCE_TAIL) {
            return true;
        }
    }
    false
}

/// PARITY: `_COMPRESSION_MARKER_ARTIFACT_RE.search(text)` (upstream lines
/// 42-44): a marker cut by a later boundary may not reach the full sentence,
/// so the dispatch guard accepts the prefix plus whitespace and one count.
pub fn contains_compression_marker_artifact(text: &str) -> bool {
    for (start, _) in text.match_indices(COMPRESSION_MARKER_PREFIX) {
        let rest = &text[start + COMPRESSION_MARKER_PREFIX.len()..];
        let count_start = rest
            .char_indices()
            .find(|(_, c)| !c.is_whitespace())
            .map_or(rest.len(), |(index, _)| index);
        if count_start > 0 && rendered_count_len(&rest[count_start..]).is_some() {
            return true;
        }
    }
    false
}

/// Alias for [`contains_compression_marker`], for callers that read the guard
/// as a predicate.
pub fn is_compression_marker(text: &str) -> bool {
    contains_compression_marker(text)
}

/// Alias for [`contains_compression_marker_artifact`].
pub fn is_compression_marker_artifact(text: &str) -> bool {
    contains_compression_marker_artifact(text)
}

/// PARITY: `elide(text, limit)` (upstream lines 62-79). Cap `text` at `limit`
/// characters, marking the elision. Unchanged when it already fits; otherwise
/// `head + marker` with accurate omitted/total counts, never over `limit`
/// unless `limit` cannot hold the marker at all, in which case marker only.
pub fn elide(text: &str, limit: usize) -> String {
    let total = text.chars().count();
    if total <= limit {
        return text.to_owned();
    }

    let marker = elision_marker(total, total);
    let marker_len = marker.chars().count();
    if limit <= marker_len {
        return marker;
    }

    let head: String = text.chars().take(limit - marker_len).collect();
    // Python `str.rstrip()` also strips U+001C..U+001F; Rust's
    // `char::is_whitespace()` alone does not.
    let kept = head
        .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '\u{001c}'..='\u{001f}'));
    let omitted = total - kept.chars().count();
    let rendered = elision_marker(omitted, total);
    let mut out = String::with_capacity(kept.len() + rendered.len());
    out.push_str(kept);
    out.push_str(&rendered);
    out
}

/// PARITY: `elide_middle(text, head, tail)` (upstream lines 81-86). Keep
/// `head` characters from the start and `tail` from the end, eliding the middle.
pub fn elide_middle(text: &str, head: usize, tail: usize) -> String {
    let total = text.chars().count();
    if total <= head + tail {
        return text.to_owned();
    }

    let marker = elision_marker(total - head - tail, total);
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(total - tail).collect();
    let mut out = String::with_capacity(start.len() + marker.len() + end.len());
    out.push_str(&start);
    out.push_str(&marker);
    out.push_str(&end);
    out
}
