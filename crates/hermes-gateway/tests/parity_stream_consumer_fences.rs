//! Tier: unit — mirrors `tests/gateway/test_escape_reasoning_fences.py` and
//! `tests/gateway/test_code_fence_tracking.py` §I for
//! `gateway.stream_consumer_fences` @ a6d60ed, plus the `open_code_fence_span`
//! branches the fallback consumer owns.

use hermes_gateway::stream_consumer_fences::{
    ensure_closed_code_fences, escape_code_fences_for_display, open_code_fence_span,
};

// Oracle: test_single_fence_escaped.
#[test]
fn single_fence_is_escaped_before_display_wrapping() {
    let text = "model used ```python\nx = 1\n``` in its thinking";
    let result = escape_code_fences_for_display(text);
    assert!(!result.contains("```"));
    assert!(result.contains("\\`\\`\\`"));
}

// Oracle: test_multiple_fences_all_escaped.
#[test]
fn every_fence_is_escaped() {
    let text = "```\nblock1\n``` and ```python\nblock2\n```";
    let result = escape_code_fences_for_display(text);
    assert_eq!(result.matches("```").count(), 0);
    assert_eq!(result.matches("\\`\\`\\`").count(), 4);
}

// Oracle: test_noop_balanced_triple.
#[test]
fn balanced_fences_are_unchanged() {
    let text = "```\nblock\n```\ncontent";
    assert_eq!(ensure_closed_code_fences(text), text);
}

// Oracle: test_closes_unclosed_mid_message.
#[test]
fn unclosed_fence_mid_message_is_closed_at_the_end() {
    let text = "before\n```\nunclosed block\nmore text here";
    let result = ensure_closed_code_fences(text);
    assert_eq!(result.matches("```").count() % 2, 0);
    assert!(result.ends_with("\n```"));
}

// Oracle: test_both_triple_and_single_unclosed.
#[test]
fn unclosed_triple_and_inline_markers_both_get_closed() {
    let result = ensure_closed_code_fences("```\ncode\nstill open `inline");
    assert!(result.ends_with("`"));
    assert_eq!(result, "```\ncode\nstill open `inline\n```");
}

// Oracle: test_single_inline_code_in_prose.
#[test]
fn orphan_inline_backtick_is_closed() {
    let text = "Use `handle: \"abc\" in prose";
    let result = ensure_closed_code_fences(text);
    assert_eq!(result, format!("{text}`"));
    assert_eq!(result.matches('`').count() % 2, 0);
}

// Oracle: test_multiple_single_backtick_pairs.
#[test]
fn paired_inline_spans_are_unchanged() {
    let text = "Use `cmd1` for X and `cmd2` for Y.";
    assert_eq!(ensure_closed_code_fences(text), text);
}

// Empty text has no orphan markers; a closing fence goes on its own line even
// when the model left trailing newlines behind.
#[test]
fn empty_text_and_trailing_newlines() {
    assert_eq!(ensure_closed_code_fences(""), "");
    assert_eq!(
        ensure_closed_code_fences("```\ncode\n\n\n"),
        "```\ncode\n```"
    );
}

// Backticks inside complete fenced regions must not pollute the standalone
// inline count: one ``` pair plus one ` inside it stays unchanged.
#[test]
fn complete_fences_are_stripped_before_the_inline_count() {
    let text = "```\n`inline\n```\nplain";
    assert_eq!(ensure_closed_code_fences(text), text);
}

// Even with an orphan inline tick, a closed fence region does not change the
// count outside it.
#[test]
fn inline_count_ignores_closed_regions() {
    let text = "```\n`inline\n```\nplain `open";
    assert_eq!(ensure_closed_code_fences(text), format!("{text}`"));
}

// No open fence at the cut: balanced head returns None.
#[test]
fn no_open_fence_at_the_cut() {
    let text = "```python\nx = 1\n```\nafter";
    assert_eq!(open_code_fence_span(text, 22), None);
    assert_eq!(open_code_fence_span(text, 0), None);
}

// A cut before the third backtick has no complete opener yet.
#[test]
fn cut_inside_the_opener_is_not_a_fence() {
    assert_eq!(open_code_fence_span("```python\nx", 2), None);
}

// Cut inside a language tag: the whole opener line is returned, read from the
// full text. Offsets are character offsets, matching Python's string indices.
#[test]
fn cut_inside_a_language_tag_returns_the_whole_opener_line() {
    let text = "αβ```python\nx = 1\n";
    let span = open_code_fence_span(text, 6);
    assert_eq!(span, Some((2, 11)));
    let (start, end) = span.unwrap();
    let line: String = text.chars().skip(start).take(end - start).collect();
    assert_eq!(line, "```python");
}

// An opener with no newline runs to the end of the text.
#[test]
fn opener_without_a_newline_runs_to_the_end() {
    let text = "before\n```python";
    assert_eq!(open_code_fence_span(text, text.chars().count()), Some((7, 16)));
}
