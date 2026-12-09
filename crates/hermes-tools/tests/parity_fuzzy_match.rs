//! Parity tests for `fuzzy_match` (`tools/fuzzy_match.py` @ a6d60ed).
//!
//! Oracle: upstream `tests/tools/test_fuzzy_match.py` +
//! `tests/tools/test_fuzzy_match_gutter.py`, ported 1:1 at string level.
//! Exclusions (documented, not weakened):
//! - `test_boundary_newline_never_swallows_the_next_lines_indentation` and
//!   `test_literal_backslashes_survive_absorbed_whitespace` drive
//!   `tools.file_tools.patch_tool` (file-IO wrapper owned by another lane).
//!   The CRLF case asserts patch-tool choice behavior, so it is excluded;
//!   the backslash cases are re-expressed here as direct
//!   `fuzzy_find_and_replace` assertions on the same bytes.
//! - `ast.parse` / `compile` sanity lines are dropped: no Python parser
//!   exists in this crate (agent execution is disabled anyway); the indent
//!   assertions they guarded remain exact.
//! - `test_no_match_on_large_file_is_fast` keeps upstream's 2.0 s ceiling.
//!
//! Deferred to CI (agent execution disabled): `cargo test`.

use hermes_tools::fuzzy_match::{
    boundary_note, find_closest_lines, format_no_match_hint, fuzzy_find_and_replace,
    is_already_applied, strategy_context_aware, GUTTER_STRIPPED_NOTE, IDENTICAL_STRINGS_ERROR,
};

fn replace(
    content: &str,
    old: &str,
    new: &str,
) -> (String, usize, Option<String>, Option<String>) {
    fuzzy_find_and_replace(content, old, new, false, None)
}

fn replace_all(
    content: &str,
    old: &str,
    new: &str,
) -> (String, usize, Option<String>, Option<String>) {
    fuzzy_find_and_replace(content, old, new, true, None)
}

// ── TestExactMatch ───────────────────────────────────────────────────────

#[test]
fn single_replacement() {
    let (new, count, _, err) = replace("hello world", "hello", "hi");
    assert!(err.is_none());
    assert_eq!(count, 1);
    assert_eq!(new, "hi world");
}

#[test]
fn whitespace_only_old_string_rejected() {
    let content = "alpha\n   \nbeta\n";
    let (new, count, _, err) = replace(content, "   ", "XXX");
    assert_eq!(count, 0);
    let err = err.expect("error");
    assert!(err.contains("whitespace"));
    assert_eq!(new, content);
}

#[test]
fn empty_old_string_rejected() {
    let (_, count, _, err) = replace("abc", "", "x");
    assert_eq!(count, 0);
    let err = err.expect("error");
    assert!(err.contains("read the file") && err.contains("write_file"));
}

#[test]
fn identical_strings() {
    let (new, count, _, err) = replace("abc", "abc", "abc");
    assert_eq!(count, 0);
    assert_eq!(new, "abc");
    assert_eq!(err.as_deref(), Some(IDENTICAL_STRINGS_ERROR));
}

#[test]
fn multiline_exact() {
    let (new, count, _, err) = replace("line1\nline2\nline3", "line1\nline2", "replaced");
    assert!(err.is_none());
    assert_eq!(count, 1);
    assert_eq!(new, "replaced\nline3");
}

// ── TestWhitespaceDifference ─────────────────────────────────────────────

#[test]
fn extra_spaces_match() {
    let (new, count, _, _) = replace("def  foo(  x,  y  ):", "def foo( x, y ):", "def bar(x, y):");
    assert_eq!(count, 1);
    assert!(new.contains("bar"));
}

#[test]
fn boundary_space_preserved_after_match() {
    let (new, count, strategy, err) = replace("foo   bar baz", "foo bar", "XY");
    assert!(err.is_none());
    assert_eq!(count, 1);
    assert_eq!(strategy.as_deref(), Some("whitespace_normalized"));
    assert_eq!(new, "XY baz");
}

#[test]
fn boundary_space_preserved_in_code_edit() {
    let content = "result = compute(a,  b) + tail";
    let (new, count, strategy, err) = replace(content, "compute(a, b)", "compute(a, b, c)");
    assert!(err.is_none());
    assert_eq!(count, 1);
    assert_eq!(strategy.as_deref(), Some("whitespace_normalized"));
    assert_eq!(new, "result = compute(a, b, c) + tail");
}

#[test]
fn trailing_ws_still_consumed_when_match_ends_with_space() {
    let (new, count, _, err) = replace("a = foo   + bar", "foo +", "XY");
    assert!(err.is_none());
    assert_eq!(count, 1);
    assert!(new.contains("XY") && new.contains("bar"));
}

// ── TestWrappedProse ─────────────────────────────────────────────────────

#[test]
fn replacement_preserves_text_outside_wrapped_span() {
    for separator in ["\n    ", "\r\n\t", " \n  \t"] {
        let prefix = "# Notes\r\n\r\n- \t ";
        let suffix = "  \t remains unchanged.\r\n\r\nEnd.\r\n";
        let content = format!("{prefix}Keep the original{separator}sentence intact.{suffix}");
        let (out, count, _, err) = replace(&content, "Keep the original sentence intact.", "Updated sentence.");
        assert!(err.is_none(), "{err:?}");
        assert_eq!(count, 1);
        assert_eq!(out.into_bytes(), format!("{prefix}Updated sentence.{suffix}").into_bytes());
    }
}

#[test]
fn repeated_wrapped_sentences_require_explicit_replace_all() {
    let first = "Keep the original\n    sentence intact.";
    let second = "Keep the\r\n\toriginal sentence intact.";
    let (prefix, middle, suffix) = ("- ", "\n\n- ", "  tail\n");
    let content = format!("{prefix}{first}{middle}{second}{suffix}");
    let old = "Keep the original sentence intact.";
    let (out, count, strategy, err) = replace(&content, old, "Updated.");
    assert_eq!(out, content);
    assert_eq!(count, 0);
    assert!(strategy.is_none());
    let err = err.expect("error");
    assert!(err.contains("Found 2 matches"));

    let (out, count, _, err) = replace_all(&content, old, "Updated.");
    assert!(err.is_none(), "{err:?}");
    assert_eq!(count, 2);
    assert_eq!(out, format!("{prefix}Updated.{middle}Updated.{suffix}"));
}

// ── TestIndentDifference ─────────────────────────────────────────────────

#[test]
fn different_indentation() {
    let (new, count, _, _) = replace(
        "    def foo():\n        pass",
        "def foo():\n    pass",
        "def bar():\n    return 1",
    );
    assert_eq!(count, 1);
    assert!(new.contains("bar"));
}

// ── TestIndentationPreservation ──────────────────────────────────────────

#[test]
fn unindented_input_reindented_to_match_file() {
    let content = "class Calculator:\n    def add(self, a, b):\n        result = a + b\n        return result\n";
    let old = "result = a + b\nreturn result";
    let new = "result = a + b\nresult *= 2\nreturn result";
    let (out, count, strategy, err) = replace(content, old, new);
    assert!(err.is_none(), "{err:?}");
    assert_eq!(count, 1);
    assert_ne!(strategy.as_deref(), Some("exact"));
    for marker in ["result = a + b", "result *= 2", "return result"] {
        let line = out.split('\n').find(|l| l.contains(marker)).expect(marker);
        let indent = line.len() - line.trim_start().len();
        assert_eq!(indent, 8, "wrong indent for {marker:?}: {line:?}");
    }
}

#[test]
fn blank_lines_left_alone() {
    let content = "    a = 1\n    b = 2\n";
    let (out, count, _, err) = replace(content, "a = 1\nb = 2", "a = 1\n\nb = 99");
    assert!(err.is_none(), "{err:?}");
    assert_eq!(count, 1);
    let lines: Vec<&str> = out.split('\n').collect();
    assert_eq!(lines[0], "    a = 1");
    assert_eq!(lines[1], "");
    assert_eq!(lines[2], "    b = 99");
}

#[test]
fn mid_line_anchor_keeps_new_string_indentation() {
    for anchor_indent in ["", "    ", "\t"] {
        let content = "def f():\n        total = compute(a,  b)\n";
        let old = format!("{anchor_indent}compute(a, b)");
        let new = format!("{anchor_indent}compute(\n            a, b)");
        let (out, count, strategy, err) = replace(content, &old, &new);
        assert!(err.is_none(), "{err:?}");
        assert_eq!(count, 1);
        assert_ne!(strategy.as_deref(), Some("exact"));
        assert_eq!(out.splitlines().last(), new.splitlines().last());
    }
}

#[test]
fn match_starting_with_line_break_is_reindented() {
    for leading_breaks in ["\n", "\n\n", "\n \t\n", "\r\n", "\r\n\r\n"] {
        for anchor_indent in ["    ", "\t"] {
            let line_break = if leading_breaks.starts_with("\r\n") {
                "\r\n"
            } else {
                "\n"
            };
            let prefix = ["class A:", "    def f(self):", "        x = 1"].join(line_break);
            let content = format!("{prefix}{leading_breaks}        return x{line_break}");
            let old = format!("{leading_breaks}{anchor_indent}return x");
            let new = format!("{leading_breaks}{anchor_indent}return x + 1");
            let (out, count, strategy, err) = replace(&content, &old, &new);
            assert!(err.is_none(), "{err:?} breaks={leading_breaks:?}");
            assert_eq!(count, 1);
            assert_ne!(strategy.as_deref(), Some("exact"));
            assert_eq!(
                out,
                format!("{prefix}{leading_breaks}        return x + 1{line_break}")
            );
        }
    }
}

// ── TestReplaceAll ───────────────────────────────────────────────────────

#[test]
fn multiple_matches_without_flag_errors() {
    let (_, count, _, err) = replace("aaa bbb aaa", "aaa", "ccc");
    assert_eq!(count, 0);
    assert!(err.expect("error").contains("Found 2 matches"));
}

#[test]
fn multiple_matches_with_flag() {
    let (new, count, _, err) = replace_all("aaa bbb aaa", "aaa", "ccc");
    assert!(err.is_none());
    assert_eq!(count, 2);
    assert_eq!(new, "ccc bbb ccc");
}

#[test]
fn unicode_normalized_preserves_each_matches_own_unicode() {
    let content = "Price \u{2018}old\u{2019}\u{2014}ready\nPrice 'old'\u{2014}ready\n";
    let (new, count, strategy, err) = replace_all(
        content,
        "Price 'old'--ready",
        "Price 'new'--ready",
    );
    assert!(err.is_none(), "{err:?}");
    assert_eq!(count, 2);
    assert_eq!(strategy.as_deref(), Some("unicode_normalized"));
    assert_eq!(new, "Price \u{2018}new\u{2019}\u{2014}ready\nPrice 'new'\u{2014}ready\n");
}

#[test]
fn self_overlapping_pattern_non_overlapping_matches() {
    let (new, count, _, err) = replace_all("aaaa", "aa", "b");
    assert!(err.is_none());
    assert_eq!(count, 2);
    assert_eq!(new, "bb");

    let (new, count, _, err) = replace_all("aaa", "a", "b");
    assert!(err.is_none());
    assert_eq!(count, 3);
    assert_eq!(new, "bbb");

    let (new, count, _, err) = replace_all("prefix aaaa suffix", "aa", "b");
    assert!(err.is_none());
    assert_eq!(count, 2);
    assert_eq!(new, "prefix bb suffix");

    let (new, count, _, err) = replace("aaaa", "aa", "b");
    assert_eq!(count, 0);
    assert!(err.expect("error").contains("2 matches"));
    assert_eq!(new, "aaaa");
}

// ── TestUnicodeNormalized ────────────────────────────────────────────────

#[test]
fn em_dash_matched() {
    let (new, count, strategy, err) = replace(
        "return value\u{2014}fallback",
        "return value--fallback",
        "return value or fallback",
    );
    assert_eq!(count, 1, "got err={err:?}");
    assert_eq!(strategy.as_deref(), Some("unicode_normalized"));
    assert!(new.contains("return value or fallback"));
}

#[test]
fn ellipsis_preserved() {
    let (new, count, _, err) = replace(
        "Wait for it\u{2026}and done",
        "Wait for it...and done",
        "Wait for it...then done",
    );
    assert_eq!(count, 1, "got err={err:?}");
    assert_eq!(new, "Wait for it\u{2026}then done");
}

#[test]
fn mixed_unicode_multiline() {
    let content = "Line 1 \u{2014} with dash\nLine 2 \u{201c}quoted\u{201d} text\nLine 3 plain";
    let old = "Line 1 -- with dash\nLine 2 \"quoted\" text\nLine 3 plain";
    let new_str = "Line 1 -- with dash\nLine 2 \"quoted\" text\nLine 3 changed";
    let (new, count, _, err) = replace(content, old, new_str);
    assert_eq!(count, 1, "got err={err:?}");
    assert_eq!(
        new,
        "Line 1 \u{2014} with dash\nLine 2 \u{201c}quoted\u{201d} text\nLine 3 changed"
    );
}

#[test]
fn equal_boundary_inside_expansion_keeps_region_text() {
    let (new, count, strategy, err) =
        replace("value = x\u{2014}y\n", "value = x--y", "value = x-@-y");
    assert_eq!(count, 1, "got err={err:?}");
    assert_eq!(strategy.as_deref(), Some("unicode_normalized"));
    assert_eq!(new, "value = x\u{2014}@\u{2014}y\n");

    let (new, count, strategy, err) = replace("a\u{2026}b\n", "a...b", "a..X.b");
    assert_eq!(count, 1, "got err={err:?}");
    assert_eq!(strategy.as_deref(), Some("unicode_normalized"));
    assert_eq!(new, "a\u{2026}X\u{2026}b\n");
}

// ── TestUnicodeSpaceAndMinusNormalized ────────────────────────────────────

#[test]
fn unicode_minus_matched_and_preserved() {
    let content = "offset = value \u{2212} 1\nprint(offset)\n";
    let (new, count, strategy, err) =
        replace(content, "offset = value - 1", "offset = delta - 1");
    assert_eq!(count, 1, "got err={err:?}");
    assert_eq!(strategy.as_deref(), Some("unicode_normalized"));
    assert!(new.contains("delta \u{2212} 1"), "got {new:?}");
}

#[test]
fn ideographic_space_cjk_line() {
    let content = "標題\u{3000}第一章\nbody text\n";
    let (new, count, strategy, err) = replace(content, "標題 第一章", "標題 第二章");
    assert_eq!(count, 1, "got err={err:?}");
    assert_eq!(strategy.as_deref(), Some("unicode_normalized"));
    assert!(new.contains("標題\u{3000}第二章"), "got {new:?}");
}

// ── TestBlockAnchorThreshold ─────────────────────────────────────────────

#[test]
fn high_similarity_matches() {
    let content = "def foo():\n    x = 1\n    y = 2\n    return x + y\n";
    let pattern = "def foo():\n    x = 1\n    y = 9\n    return x + y";
    let (_, count, _, _) = replace(content, pattern, "def foo():\n    return 0\n");
    assert_eq!(count, 1);
}

#[test]
fn completely_different_middle_does_not_match() {
    let content = "class Foo:\n    completely = 'unrelated'\n    content = 'here'\n    nothing = 'in common'\n    pass\n";
    let pattern = "class Foo:\n    x = 1\n    y = 2\n    z = 3\n    pass";
    let (_, count, strategy, _) = replace(content, pattern, "replaced");
    assert_eq!(count, 0, "matched via strategy={strategy:?}");
}

// ── TestEscapeDriftGuard ─────────────────────────────────────────────────

#[test]
fn drift_blocked_apostrophe() {
    let content = "line\n    x = 1\nline";
    let old_string = "line\n  x = \\'a\\'\nline";
    let new_string = "line\n  x = \\'b\\'\nline";
    let (new, count, _, err) = replace(content, old_string, new_string);
    assert_eq!(count, 0);
    let err = err.expect("error");
    assert!(err.contains("Escape-drift"));
    assert!(err.to_lowercase().contains("backslash"));
    assert_eq!(new, content);
}

#[test]
fn drift_blocked_double_quote() {
    let content = "line\n    x = 1\nline";
    let old_string = "line\n  x = \\\"a\\\"\nline";
    let new_string = "line\n  x = \\\"b\\\"\nline";
    let (_, count, _, err) = replace(content, old_string, new_string);
    assert_eq!(count, 0);
    assert!(err.expect("error").contains("Escape-drift"));
}

#[test]
fn drift_allowed_when_file_genuinely_has_backslash_escapes() {
    let content = "line\n  x = \\'a\\'\nline";
    let old_string = "line\n  x = \\'a\\'\nline";
    let new_string = "line\n  x = \\'b\\'\nline";
    let (new, count, _, err) = replace(content, old_string, new_string);
    assert!(err.is_none(), "{err:?}");
    assert_eq!(count, 1);
    assert!(new.contains("\\'b\\'"));
}

#[test]
fn drift_allowed_on_exact_match() {
    let (_, count, strategy, err) =
        replace("hello \\'world\\'", "hello \\'world\\'", "hello \\'there\\'");
    assert!(err.is_none());
    assert_eq!(count, 1);
    assert_eq!(strategy.as_deref(), Some("exact"));
}

#[test]
fn no_drift_check_when_new_string_lacks_suspect_chars() {
    let (_, count, _, err) = replace(
        "def foo():\n    pass",
        "def foo():\n  pass",
        "def bar():\n  return 1",
    );
    assert!(err.is_none());
    assert_eq!(count, 1);
}

// ── TestNewlineLiteralDrift ──────────────────────────────────────────────

fn assert_drift_rejected(content: &str, old_string: &str, new_string: &str, all: bool) {
    let (new, count, _, err) =
        fuzzy_find_and_replace(content, old_string, new_string, all, None);
    assert_eq!(count, 0);
    let err = err.expect("error");
    assert!(err.contains("Escape-drift"), "got {err:?}");
    assert_eq!(new, content);
}

#[test]
fn drifted_line_break_rejected() {
    assert_drift_rejected(
        "def greet():\n    print(\"hi\")\n",
        "def greet():\\n    print(\"hi\")",
        "def greet():\\n    print(\"hello\")",
        false,
    );
}

#[test]
fn legitimate_backslash_n_in_code_applies() {
    let content = "def greet():\n    print(\"hi\\n\")\n    return 1\n";
    let (new, count, _, err) = replace(
        content,
        "def greet():\n  print(\"hi\\n\")\n  return 1",
        "def greet():\n  print(\"hello\\n\")\n  return 1",
    );
    assert!(err.is_none(), "{err:?}");
    assert_eq!(count, 1);
    assert!(new.contains("print(\"hello\\n\")"));
}

#[test]
fn drift_next_to_legitimate_backslash_n_rejected() {
    assert_drift_rejected(
        "def greet():\n    message = build_greeting_message(\"hi\\n\")\n    return message\n",
        "def greet():\\n    message = build_greeting_message(\"hi\\n\")\n    return message",
        "def greet():\\n    message = build_greeting_message(\"hello\\n\")\n    return message",
        false,
    );
}

#[test]
fn drift_rejected_under_replace_all() {
    assert_drift_rejected("x = 1\ny = 2\n\nx = 1\ny = 2\n", "x = 1\\ny = 2", "x = 1\\ny = 3", true);
}

// ── TestFindClosestLines / TestFormatNoMatchHint ─────────────────────────

#[test]
fn finds_similar_line() {
    let result = find_closest_lines(
        "def baz():",
        "def foo():\n    pass\ndef bar():\n    return 1\n",
        2,
        3,
    );
    assert!(result.contains("def foo") || result.contains("def bar"));
}

#[test]
fn hint_fires_on_could_not_find_with_match() {
    let result = format_no_match_hint(
        Some("Could not find a match for old_string in the file"),
        0,
        "def baz():",
        "def foo():\n    pass\ndef bar():\n    pass\n",
    );
    assert!(result.contains("Did you mean"));
    assert!(result.contains("foo") || result.contains("bar"));
}

#[test]
fn hint_silent_on_escape_drift_error() {
    let result = format_no_match_hint(
        Some("Escape-drift detected: old_string and new_string contain the literal sequence '\\\\''..."),
        0,
        "x = \\'1\\'",
        "x = 1\n",
    );
    assert_eq!(result, "");
}

#[test]
fn hint_silent_on_identical_strings() {
    let result = format_no_match_hint(Some(IDENTICAL_STRINGS_ERROR), 0, "foo", "foo bar\n");
    assert_eq!(result, "");
}

#[test]
fn hint_silent_when_match_count_nonzero() {
    let result = format_no_match_hint(
        Some("Could not find a match for old_string in the file"),
        1,
        "foo",
        "foo bar\n",
    );
    assert_eq!(result, "");
}

#[test]
fn hint_silent_on_none_error() {
    let result = format_no_match_hint(None, 0, "foo", "bar\n");
    assert_eq!(result, "");
}

#[test]
fn hint_silent_when_no_similar_content() {
    let result = format_no_match_hint(
        Some("Could not find a match for old_string in the file"),
        0,
        "totally_unique_xyzzy_qux",
        "abc\nxyz\n",
    );
    assert_eq!(result, "");
}

// ── TestEscapeNormalizedNewString ────────────────────────────────────────

#[test]
fn tab_in_new_string_unescaped_under_escape_normalized() {
    let content = "def hello():\n\tprint(\"before\")\n";
    let old_string = "def hello():\n\\tprint(\"before\")\n";
    let new_string = "def hello():\n\\tprint(\"after\")\n";
    let (new, count, strategy, err) = replace(content, old_string, new_string);
    assert!(err.is_none(), "unexpected error: {err:?}");
    assert_eq!(count, 1);
    assert_eq!(strategy.as_deref(), Some("escape_normalized"));
    assert!(new.contains("\tprint(\"after\")"));
    assert!(!new.contains("\\t"));
}

#[test]
fn tab_in_new_string_unescaped_under_exact() {
    let content = "def hello():\n\tprint(\"before\")\n";
    let old_string = "\tprint(\"before\")";
    let new_string = "\\tprint(\"after\")";
    let (new, count, strategy, err) = replace(content, old_string, new_string);
    assert!(err.is_none(), "unexpected error: {err:?}");
    assert_eq!(count, 1);
    assert_eq!(strategy.as_deref(), Some("exact"));
    assert!(new.contains("\tprint(\"after\")"));
    assert!(!new.contains("\\t"));
}

#[test]
fn carriage_return_in_new_string_unescaped() {
    let content = "line1\r\nline2\r\n";
    let old_string = "line1\\r\nline2\\r\n";
    let new_string = "replaced\\r\n";
    let (new, count, strategy, err) = replace(content, old_string, new_string);
    assert!(err.is_none(), "unexpected error: {err:?}");
    assert_eq!(count, 1);
    assert_eq!(strategy.as_deref(), Some("escape_normalized"));
    assert!(new.contains("replaced\r\n"));
}

#[test]
fn newline_in_new_string_not_unescaped() {
    let content = "line1\nline2\n";
    let (new, count, _, err) = replace(content, "line1\nline2", "alpha\\nbeta");
    assert!(err.is_none(), "unexpected error: {err:?}");
    assert_eq!(count, 1);
    assert!(new.contains("alpha\\nbeta"));
    assert!(!new.contains("alpha\nbeta"));
}

#[test]
fn mixed_tab_and_newline_only_tab_unescaped() {
    let content = "def foo():\n\tpass\n";
    let (new, count, _, err) = replace(
        content,
        "def foo():\n\tpass\n",
        "def bar():\\n\\treturn 1\\n",
    );
    assert!(err.is_none(), "unexpected error: {err:?}");
    assert_eq!(count, 1);
    assert!(new.contains("\treturn 1"));
    assert!(!new.contains("\\t"));
    assert!(new.contains("\\n"));
}

#[test]
fn exact_match_preserves_literal_backslash_t_in_string_literal() {
    let content = "sep = \"\\t\"\n";
    let (new, count, strategy, err) = replace(content, "sep = \"\\t\"\n", "sep = \"\\tab\"\n");
    assert!(err.is_none(), "unexpected error: {err:?}");
    assert_eq!(count, 1);
    assert_eq!(strategy.as_deref(), Some("exact"));
    assert!(new.contains("sep = \"\\tab\""));
    assert!(!new.contains('\t'));
}

#[test]
fn no_escape_sequences_passthrough() {
    let (new, count, _, err) = replace(
        "def foo():\n    return 1\n",
        "def foo():\n    return 1\n",
        "def foo():\n    return 2\n",
    );
    assert!(err.is_none());
    assert_eq!(count, 1);
    assert!(new.contains("return 2"));
}

#[test]
fn literal_backslashes_survive_absorbed_whitespace() {
    // String-level form of the patch_tool cases: a tab/CR the match absorbs
    // (wrap whitespace, a CRLF line ending) is no evidence of escape drift.
    let cases = [
        (
            b"# Notes\r\n\r\nKeep the original\r\n  sentence intact.\r\nEnd.\r\n".as_slice(),
            "Keep the original sentence intact.",
        ),
        (
            b"x\nKeep the\n\toriginal sentence intact.\ny\n".as_slice(),
            "Keep the original sentence intact.",
        ),
        (
            b"# Notes\r\n\r\nKeep the original\r\nsentence intact.\r\nEnd.\r\n".as_slice(),
            "Keep the original\nsentence intact.",
        ),
    ];
    for (original, old_string) in cases {
        let original = std::str::from_utf8(original).unwrap();
        let new_string = "Use C:\\reports\\tmp for notes.";
        let start = original.find("Keep").unwrap();
        let end = original.find("intact.").unwrap() + "intact.".len();
        let (out, count, _, err) = replace(original, old_string, new_string);
        assert!(err.is_none(), "{err:?} for {old_string:?}");
        assert_eq!(count, 1);
        assert_eq!(out, format!("{}{}{}", &original[..start], new_string, &original[end..]));
    }
}

// ── TestContextAwareCorrectness ──────────────────────────────────────────

#[test]
fn half_garbage_block_does_not_match() {
    let content = "config_value = 100\nthreshold = 200\n";
    let (result, count, strategy, err) = replace(
        content,
        "config_value = 999\ntotally_unrelated_line_here",
        "config_value = 42\ntotally_unrelated_line_here",
    );
    assert_eq!(count, 0, "should not match, got strategy={strategy:?}");
    assert!(err.is_some());
    assert!(result.contains("threshold = 200"));
}

#[test]
fn replace_all_refuses_similarity_strategy() {
    let content = "aX\nbY\naX\nbY\naX\nbY\n";
    let (result, count, strategy, err) = replace_all(content, "aX\nbZ", "QQ\nRR");
    assert_eq!(count, 0, "should refuse, got strategy={strategy:?}");
    assert!(err.is_some());
    assert_eq!(result, content);
}

#[test]
fn all_lines_matching_still_replaces() {
    let content = "alpha one\nbeta two\ngamma three\n";
    let (result, count, _, err) =
        replace(content, "alpha one\nbeta 2\ngamma three", "alpha one\nbeta TWO\ngamma three");
    assert_eq!(count, 1, "err={err:?}");
    assert!(result.contains("beta TWO"));
}

#[test]
fn no_match_on_large_file_is_fast() {
    use std::time::Instant;
    let big: String = (0..10000)
        .map(|i| format!("line {i} content here"))
        .collect::<Vec<_>>()
        .join("\n");
    let patt: String = (0..40)
        .map(|i| format!("nomatch xyzzy {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let start = Instant::now();
    let matches = strategy_context_aware(&big, &patt);
    let elapsed = start.elapsed();
    assert!(matches.is_empty());
    // Was ~5.5s before the anchor pre-filter upstream; generous ceiling.
    assert!(elapsed.as_secs_f64() < 2.0, "took {:?}", elapsed);
}

// ── TestBackslashDoublingDrift ───────────────────────────────────────────

fn doubled_case(n_file: usize, n_args: usize) -> (String, String) {
    let bf = "\\".repeat(n_file);
    let ba = "\\".repeat(n_args);
    let content = format!(
        "    \"native `C:{bf}Users{bf}<user>{bf}...` paths. X \"\n    \"next line\"\n"
    );
    let old = format!(
        "    \"native `C:{ba}Users{ba}<user>{ba}...` paths. X \"\n    \"next line\""
    );
    (content, old)
}

#[test]
fn doubled_backslashes_blocked() {
    let (content, old) = doubled_case(2, 4);
    let new = old.clone() + " # touched";
    let (result, count, _, err) = replace(&content, &old, &new);
    assert_eq!(count, 0);
    let err = err.expect("error");
    assert!(err.contains("intentional backslashes"), "got {err:?}");
    assert_eq!(result, content);
}

#[test]
fn matching_backslashes_apply() {
    let (content, old) = doubled_case(2, 2);
    let new = old.replace("next line", "next line edited");
    let (result, count, _, err) = replace(&content, &old, &new);
    assert_eq!(count, 1, "err={err:?}");
    assert!(err.is_none());
    assert!(result.contains("next line edited"));
}

#[test]
fn intentional_backslash_reduction_exact_match_allowed() {
    let b = "\\";
    let content = format!("x = \"a{b}{b}{b}{b}b\"\ny = 1\n");
    let old = format!("x = \"a{b}{b}{b}{b}b\"");
    let new = format!("x = \"a{b}{b}b\"");
    let (_, count, strategy, err) = replace(&content, &old, &new);
    assert_eq!(count, 1, "err={err:?}");
    assert!(err.is_none());
    assert_eq!(strategy.as_deref(), Some("exact"));
}

#[test]
fn model_corrected_new_string_requires_clean_anchor() {
    let (content, old) = doubled_case(2, 4);
    let b = "\\";
    let new = old
        .replace(b.repeat(4).as_str(), b.repeat(2).as_str())
        .replace("next line", "corrected");
    let (result, count, _, err) = replace(&content, &old, &new);
    assert_eq!(count, 0);
    assert!(err.expect("error").contains("intentional backslashes"));
    assert_eq!(result, content);
}

#[test]
fn single_prose_backslash_not_blocked() {
    let b = "\\";
    let content = format!("text with one {b} backslash here\nanother line\n");
    let old = format!("text with one {b}{b} backslash here\nanother line");
    let new = old.clone() + " more";
    let (_, _, _, err) = replace(&content, &old, &new);
    match err {
        None => {}
        Some(e) => assert!(!e.contains("twice"), "got {e:?}"),
    }
}

#[test]
fn verified_quote_drift_is_corrected() {
    let b = "\\";
    let content = "print('hello world')\nrest = 1\n";
    let old = format!("print({b}'hello world{b}')\nrest = 1");
    let new = format!("print({b}'hello there{b}')\nrest = 1");
    let (result, count, _, err) = replace(content, &old, &new);
    assert_eq!(count, 1, "err={err:?}");
    assert!(err.is_none());
    assert_eq!(result, "print('hello there')\nrest = 1\n");
}

// ── Gutter recovery (test_fuzzy_match_gutter.py) ─────────────────────────

const FILE: &str = "def foo():\n    x = 1\n\n    return x\n";

#[test]
fn gutter_pasted_old_string_is_recovered() {
    for new in [
        "def foo():\n    x = 2\n\n    return x".to_string(),
        "41|def foo():\n42|    x = 2\n43|\n44|    return x".to_string(),
        "41|def foo():\n42|    x = 2\n\n44|    return x".to_string(),
    ] {
        let mut notes: Vec<String> = Vec::new();
        let old = "41|def foo():\n42|    x = 1\n43|\n44|    return x";
        let (result, count, _, err) =
            fuzzy_find_and_replace(FILE, old, &new, false, Some(&mut notes));
        assert_eq!((err, count), (None, 1));
        assert_eq!(result, "def foo():\n    x = 2\n\n    return x\n");
        assert_eq!(notes, vec![GUTTER_STRIPPED_NOTE.to_string()]);
    }
}

#[test]
fn gutter_recovery_never_rewrites_a_wrong_or_literal_region() {
    let cases = [
        ("ids:\n7|x\nnames:\nalice\nbob\n", "1|alice\n2|bob", "X"),
        ("a\nb\n", "3|a\n9|b", "X"),
        ("a\nb\n", "1|a\nb", "X"),
        (
            "def g():\n    return 1\n\ndef foo():\n    x = 1\n",
            "1|def foo():\n2|    x = 9",
            "1|def foo():\n2|    x = 2",
        ),
        (
            FILE,
            "1|def foo():\n2|    x = 1",
            "1|def foo():\n    y = 0\n2|    x = 1",
        ),
    ];
    for (content, old, new) in cases {
        let (result, count, _, err) = replace(content, old, new);
        assert_eq!(count, 0);
        assert!(err.is_some(), "expected error for {old:?}");
        assert_eq!(result, content);
    }
}

const LONG: &str = "def compute_total(items, discount_rate):\n    subtotal = sum(item.price for item in items)\n    return subtotal * (1 - discount_rate)\n";

#[test]
fn gutter_paste_is_stripped_before_similarity_matching() {
    let long_old: String = LONG
        .split('\n')
        .filter(|l| !l.is_empty())
        .enumerate()
        .map(|(i, l)| format!("{}|{l}", 41 + i))
        .collect::<Vec<_>>()
        .join("\n");
    // Long lines: a raw `N|` paste is similar enough for context_aware, which
    // would write the prefixes into the file unless stripped first.
    let (result, count, _, err) = replace(
        LONG,
        &long_old,
        &long_old.replace("1 - discount", "1.0 - discount"),
    );
    assert_eq!(
        (err, count, result.as_str()),
        (None, 1, LONG.replace("1 - discount", "1.0 - discount").as_str())
    );
    // Deleting a line leaves new_string with a single numbered line.
    let (result, count, _, err) = replace(FILE, "1|def foo():\n2|    x = 1", "1|def foo():");
    assert_eq!((err, count, result.as_str()), (None, 1, "def foo():\n\n    return x\n"));
}

#[test]
fn pasted_blank_gutter_lines_are_not_a_whitespace_anchor() {
    let content = "import os\n\n\ndef a():\n    return 1\n";
    let (result, count, _, err) = replace_all(content, "2|\n3|", "2|");
    assert_eq!((count, result.as_str()), (0, content));
    assert!(err.is_some());
}

#[test]
fn single_gutter_line_is_recovered_whole_or_refused() {
    let cases: [(String, String, String, Option<String>); 4] = [
        (
            LONG.to_string(),
            "42|    subtotal = sum(item.price for item in items)".to_string(),
            "42|    subtotal = sum(i.price for i in items)".to_string(),
            Some(LONG.replace("item.price for item in", "i.price for i in")),
        ),
        (
            LONG.to_string(),
            "42|    subtotal = sum(item.price for item in items)".to_string(),
            "    subtotal = sum(i.price for i in items)".to_string(),
            Some(LONG.replace("item.price for item in", "i.price for i in")),
        ),
        ("a = 4\nb = 5\n".to_string(), "2|4".to_string(), "2|9".to_string(), None),
        (
            "value = compute_total(cart, 0.1)\n".to_string(),
            "3|value = compute_total(cart, 0.3)".to_string(),
            "3|value = compute_total(cart, 0.2)".to_string(),
            None,
        ),
    ];
    for (content, old, new, expected) in &cases {
        let (result, count, _, err) = replace(content, old, new);
        match expected {
            None => {
                assert_eq!((count, result.as_str()), (0, content.as_str()));
                assert!(err.is_some(), "expected error for {old:?}");
            }
            Some(want) => {
                assert_eq!((err, count, result.as_str()), (None, 1, want.as_str()));
            }
        }
    }
}

// ── Public helpers without upstream tests (docstring-derived) ────────────

#[test]
fn already_applied_noop_shape() {
    assert!(is_already_applied(
        "print('hello there')\nrest = 1\n",
        "print('hello')",
        "print('hello there')\nrest = 1\n"
    ));
    assert!(!is_already_applied("abc", "zzz", "short"));
    assert!(!is_already_applied("abc abc", "abc", "abc"));
}

#[test]
fn boundary_note_only_for_similarity_strategies() {
    assert_eq!(boundary_note(&[Some("exact")], "old_string's", ""), None);
    assert_eq!(boundary_note(&[None], "old_string's", ""), None);
    let note = boundary_note(&[Some("block_anchor")], "old_string's", "")
        .expect("note");
    assert!(note.contains("block_anchor"));
    assert!(note.contains("approximately"));
}
