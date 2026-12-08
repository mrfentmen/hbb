//! Parity oracles for `approval/detection/grep_spans.py` @ a6d60ed.
//!
//! Upstream behavior is pinned by
//! `tests/approval/test_approval_grep_in_substitution.py` (substitution
//! bounding, malformed fail-closed, benign shapes) plus the option grammar in
//! `approval/detection/patterns.py` (`_GREP_OPTIONS_WITH_ARG`,
//! `_GREP_SHORT_OPTIONS_WITH_ARG`). Executable checks deferred to CI
//! (agent execution disabled).

use hermes_tools::grep_spans::{grep_safe_detection_variant, quoted_grep_pattern_spans};

fn span_text<'a>(command: &'a str) -> Vec<&'a str> {
    let (spans, malformed) = quoted_grep_pattern_spans(command);
    assert!(!malformed, "expected clean parse for {command:?}");
    spans.iter().map(|&(s, e)| &command[s..e]).collect()
}

#[test]
fn pcre_single_quoted_operand_is_a_span() {
    let command = "grep -P 'rm -rf /' file";
    let (spans, malformed) = quoted_grep_pattern_spans(command);
    assert!(!malformed);
    assert_eq!(spans.len(), 1);
    assert_eq!(&command[spans[0].0..spans[0].1], "'rm -rf /'");
}

#[test]
fn non_pcre_grep_has_no_spans() {
    assert_eq!(quoted_grep_pattern_spans("grep 'rm -rf /' file"), (vec![], false));
    assert_eq!(quoted_grep_pattern_spans("egrep 'x' f"), (vec![], false));
    assert_eq!(
        quoted_grep_pattern_spans("grep -F 'sudo reboot' notes.md"),
        (vec![], false)
    );
    assert_eq!(quoted_grep_pattern_spans("echo 'hello'"), (vec![], false));
}

#[test]
fn double_quoted_pattern_is_not_inert() {
    // Double quotes still execute $() and backticks, so the operand stays visible.
    assert_eq!(
        quoted_grep_pattern_spans("grep -P \"rm -rf /\" f"),
        (vec![], false)
    );
}

#[test]
fn explicit_pattern_flag_with_pcre_is_a_span() {
    assert_eq!(span_text("grep -P -e 'safe' f"), vec!["'safe'"]);
    assert_eq!(span_text("grep --perl-regexp 'x' f"), vec!["'x'"]);
    assert_eq!(span_text("grep -Pe 'x' f"), vec!["'x'"]);
}

#[test]
fn attached_regexp_option_masks_the_whole_token() {
    // `--regexp='x'`: the pattern index names the option token itself and the
    // raw token contains `='` with a trailing quote, so it is inert data.
    assert_eq!(
        span_text("grep -P --regexp='rm' f"),
        vec!["--regexp='rm'"]
    );
}

#[test]
fn multiple_explicit_patterns_yield_multiple_spans() {
    assert_eq!(
        span_text("grep -P -e 'a' -e 'b' f"),
        vec!["'a'", "'b'"]
    );
}

#[test]
fn attached_short_pattern_is_not_inert() {
    // `-e'x'`: no `='` in the raw token, so the operand stays visible.
    assert_eq!(quoted_grep_pattern_spans("grep -P -e'x' f"), (vec![], false));
}

#[test]
fn dash_dash_ends_option_parsing() {
    assert_eq!(quoted_grep_pattern_spans("grep -P -- -e"), (vec![], false));
}

#[test]
fn missing_option_argument_is_malformed() {
    assert_eq!(quoted_grep_pattern_spans("grep -e"), (vec![], true));
    assert_eq!(quoted_grep_pattern_spans("grep -P"), (vec![], true));
}

#[test]
fn unterminated_quote_is_malformed() {
    // test_approval_grep_in_substitution.py: genuinely unbalanced quoting
    // fails closed.
    assert_eq!(
        quoted_grep_pattern_spans("grep -P 'unterminated"),
        (vec![], true)
    );
}

#[test]
fn grep_in_substitution_is_bounded_not_malformed() {
    // The canonical false-positive shape: the lexer stops at the `|` inside
    // the substitution instead of swallowing the enclosing quote.
    for command in [
        "sed -n \"$(grep -n X f | cut -d: -f1),+3p\" f",
        "echo \"$(grep -c x f)\"",
        "x=\"$(grep -n foo bar | head -1)\"; echo $x",
        "echo `grep -c x f`",
    ] {
        let (spans, malformed) = quoted_grep_pattern_spans(command);
        assert!(!malformed, "must not be malformed: {command:?}");
        assert!(spans.is_empty(), "no PCRE flag: {command:?}");
    }
}

#[test]
fn wrapped_grep_is_found_but_query_sudo_is_not() {
    assert_eq!(span_text("sudo grep -P 'x' f"), vec!["'x'"]);
    assert_eq!(
        quoted_grep_pattern_spans("sudo -l grep -P 'x' f"),
        (vec![], false)
    );
}

#[test]
fn command_after_separator_keeps_byte_offsets() {
    let command = "echo hi; grep -P 'x' f";
    let (spans, malformed) = quoted_grep_pattern_spans(command);
    assert!(!malformed);
    assert_eq!(spans.len(), 1);
    assert_eq!(&command[spans[0].0..spans[0].1], "'x'");
}

#[test]
fn safe_variant_blanks_spans_and_preserves_length() {
    let command = "grep -P 'rm -rf /' file";
    let (variant, malformed) = grep_safe_detection_variant(command);
    assert!(!malformed);
    assert_eq!(variant.len(), command.len());
    assert!(variant.starts_with("grep -P "));
    assert!(variant.ends_with(" file"));
    assert!(!variant.contains("rm"));
}

#[test]
fn safe_variant_returns_original_without_spans_or_on_malformed() {
    let benign = "grep 'rm -rf /' file";
    assert_eq!(
        grep_safe_detection_variant(benign),
        (benign.to_string(), false)
    );
    let bad = "grep -P 'unterminated";
    assert_eq!(grep_safe_detection_variant(bad), (bad.to_string(), true));
}
