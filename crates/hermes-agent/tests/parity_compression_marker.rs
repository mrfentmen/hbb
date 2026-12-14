//! Rust parity tests for `agent/compression_marker.py` @ a6d60ed and
//! `tests/agent/test_compression_marker.py` @ a6d60ed.
//!
//! The upstream file pins two things: every minted elision marker is caught by
//! the dispatch-boundary guard, and no renderer emits the imitable
//! `...[truncated]` idiom. Those renderers are not ported yet, so these tests
//! drive the shared leaf (`elide` / `elide_middle`) that every renderer must use,
//! plus the guard and the exact marker text and counts.

use hermes_agent::compression_marker::{
    contains_compression_marker, contains_compression_marker_artifact, elide, elide_middle,
    elision_marker, COMPRESSION_MARKER_PREFIX, COMPRESSION_MARKER_TEMPLATE,
    ELISION_MARKER_MAX_LEN, ELISION_MARKER_TEMPLATE,
};

fn imitable_truncation(text: &str) -> bool {
    text.contains("...[") || text.contains("…[")
}

// TIER: unit — test_minted_marker_is_caught_by_the_dispatch_boundary_guard.
#[test]
fn minted_marker_is_caught_by_the_dispatch_boundary_guard() {
    let text = "y".repeat(4000);
    for out in [elide(&text, 199), elide_middle(&text, 100, 100)] {
        assert!(contains_compression_marker(&out), "{out}");
        assert!(contains_compression_marker_artifact(&out), "{out}");
        assert!(!imitable_truncation(&out), "{out}");
    }
}

// TIER: unit — no model-visible path may emit the imitable idiom.
#[test]
fn elision_never_emits_the_imitable_truncation_idiom() {
    let quoted = "a'b\"c ".repeat(400);
    let out = elide(&quoted, 199);
    assert!(contains_compression_marker(&out));
    assert!(out.contains("Hermes's"));
    assert!(!imitable_truncation(&out), "{out}");
}

// TIER: unit — text that fits is untouched; oversized text is capped exactly.
#[test]
fn elide_fits_and_caps_at_the_limit() {
    let text = "y".repeat(4000);
    assert_eq!(elide(&text, 4000), text);
    assert_eq!(elide(&text, 4001), text);

    let out = elide(&text, 199);
    assert_eq!(out.chars().count(), 199);
    assert_eq!(&out[..104], &text[..104]);
    assert!(out.ends_with(&elision_marker(3_896, 4_000)), "{out}");
    assert!(out.contains("3,896 of 4,000"), "{out}");

    for limit in ELISION_MARKER_MAX_LEN..300 {
        assert!(elide(&text, limit).chars().count() <= limit, "limit {limit}");
    }
}

// TIER: unit — a budget too small for marker plus content yields the marker
// alone, not a marker-only quote that could be mistaken for a real elision.
#[test]
fn elide_too_small_for_content_returns_the_marker() {
    assert_eq!(elide(&"y".repeat(100), 10), elision_marker(100, 100));
    assert_eq!(elide("", 0), "");
}

// TIER: unit — the head is right-stripped before the omitted count is minted.
#[test]
fn elide_rstrips_the_head() {
    let text = format!("{} {}", "a".repeat(103), "b".repeat(3896));
    assert_eq!(text.chars().count(), 4000);
    let out = elide(&text, 199);
    assert_eq!(
        out,
        format!("{}{}", "a".repeat(103), elision_marker(3_897, 4_000))
    );
    assert_eq!(out.chars().count(), 198);
}

// TIER: unit — Python `str.rstrip()` strips U+001C..U+001F (FS/GS/RS/US) as
// whitespace; `char::is_whitespace()` does not.
#[test]
fn elide_rstrips_python_control_separators() {
    for separator in ['\u{001c}', '\u{001d}', '\u{001e}', '\u{001f}'] {
        let text = format!("{}{}{}", "a".repeat(103), separator, "b".repeat(3896));
        assert_eq!(text.chars().count(), 4000);
        let out = elide(&text, 199);
        assert_eq!(
            out,
            format!("{}{}", "a".repeat(103), elision_marker(3_897, 4_000)),
            "separator U+{:04X}",
            separator as u32
        );
    }

    // A non-whitespace control char (ESC) must survive the strip.
    let text = format!("{}\u{001b}{}", "a".repeat(103), "b".repeat(3896));
    let out = elide(&text, 199);
    let prefix = format!("{}\u{001b}", "a".repeat(103));
    assert!(out.starts_with(prefix.as_str()), "{out}");
}

// TIER: unit — head and tail are kept verbatim, middle count is accurate.
#[test]
fn elide_middle_keeps_head_and_tail() {
    let text = "y".repeat(4000);
    let out = elide_middle(&text, 100, 100);
    assert_eq!(
        out,
        format!(
            "{}{}{}",
            "y".repeat(100),
            elision_marker(3_800, 4_000),
            "y".repeat(100)
        )
    );
    assert_eq!(elide_middle(&text, 2000, 2000), text);
    assert_eq!(elide_middle("abc", 0, 0), elision_marker(3, 3));
}

// TIER: unit — counts are comma-grouped; the max length pins the widest case.
#[test]
fn marker_counts_are_grouped_and_max_len_is_the_widest_rendering() {
    assert_eq!(
        elision_marker(1_234_567, 89),
        "⟪HERMES-CONTEXT-COMPRESSION: 1,234,567 of 89 chars omitted here by Hermes's context compressor.⟫"
    );
    assert_eq!(ELISION_MARKER_MAX_LEN, 115);
    assert_eq!(
        ELISION_MARKER_MAX_LEN,
        elision_marker(999_999_999_999, 999_999_999_999)
            .chars()
            .count()
    );
}

// TIER: unit — the artifact guard accepts a cut marker but never a bare prefix
// or template; the full-sentence guard needs both rendered counts.
#[test]
fn guards_distinguish_minted_markers_from_bare_text() {
    assert!(contains_compression_marker_artifact(&format!(
        "{COMPRESSION_MARKER_PREFIX} 12"
    )));
    assert!(contains_compression_marker_artifact(&format!(
        "{COMPRESSION_MARKER_PREFIX}\n123"
    )));
    for bare in [
        COMPRESSION_MARKER_PREFIX.to_owned(),
        format!("{COMPRESSION_MARKER_PREFIX} "),
        format!("{COMPRESSION_MARKER_PREFIX} abc"),
        COMPRESSION_MARKER_TEMPLATE.to_owned(),
        ELISION_MARKER_TEMPLATE.to_owned(),
    ] {
        assert!(
            !contains_compression_marker_artifact(&bare),
            "bare text matched artifact guard: {bare}"
        );
        assert!(
            !contains_compression_marker(&bare),
            "bare text matched marker guard: {bare}"
        );
    }

    assert!(!contains_compression_marker(&format!(
        "{COMPRESSION_MARKER_PREFIX} 12"
    )));
    assert!(contains_compression_marker(&format!(
        "{COMPRESSION_MARKER_PREFIX} 12 of 34 chars omitted here by Hermes's context compressor."
    )));
    let full = COMPRESSION_MARKER_TEMPLATE
        .replace("{omitted:,}", "1")
        .replace("{total:,}", "2");
    assert!(contains_compression_marker(&full));
}

// TIER: unit — Python counts characters, not UTF-8 bytes.
#[test]
fn unicode_text_is_measured_in_characters() {
    let text = "é".repeat(400);
    assert_eq!(elide(&text, 400), text);
    let out = elide(&text, 199);
    let marker_len = elision_marker(400, 400).chars().count();
    let kept_len = 199 - marker_len;
    assert_eq!(out.chars().count(), 199);
    assert_eq!(
        out.chars().take(kept_len).collect::<String>(),
        "é".repeat(kept_len)
    );
    assert!(out.ends_with(&elision_marker(400 - kept_len, 400)));
}
