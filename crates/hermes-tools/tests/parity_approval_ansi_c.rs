//! Parity tests for `expand_ansi_c_quotes`
//! (`approval/detection/ansi_c.py` @ a6d60ed).
//!
//! Oracle: `tests/approval/test_approval_ansi_c_quoting.py`. The gate
//! assertions (`detect_hardline_command`) live in another lane; this module
//! owns the rewrite, so tests pin the rewritten string the scanner sees.

use hermes_tools::approval_ansi_c::expand_ansi_c_quotes;

#[test]
fn hex_octal_and_unicode_spell_rm() {
    assert_eq!(expand_ansi_c_quotes(r"$'\x72\x6d' -rf /"), "'rm' -rf /");
    assert_eq!(expand_ansi_c_quotes(r"$'\162\155' -rf /"), "'rm' -rf /");
    assert_eq!(expand_ansi_c_quotes(r"$'\u0072m' -rf /"), "'rm' -rf /");
    assert_eq!(expand_ansi_c_quotes(r"$'\x72\x6d' -rf $'\x2f'"), "'rm' -rf '/'");
}

#[test]
fn adjacent_prefix_concatenates() {
    assert_eq!(expand_ansi_c_quotes(r"r$'m' -rf /"), "r'm' -rf /");
}

#[test]
fn locale_translation_drops_dollar() {
    assert_eq!(expand_ansi_c_quotes(r#"$"rm" -rf /"#), "\"rm\" -rf /");
}

#[test]
fn escaped_quote_expands_without_breaking_quote_state() {
    // `\'` does not close a $'...' span; the decoded `'` is respelled `"'"`.
    assert_eq!(
        expand_ansi_c_quotes(r"echo $'\'' ; rm -rf /"),
        "echo ''\"'\"'' ; rm -rf /"
    );
    assert_eq!(
        expand_ansi_c_quotes("echo $'\\''\nrm -rf /"),
        "echo ''\"'\"''\nrm -rf /"
    );
}

#[test]
fn unterminated_span_left_as_is() {
    let cmd = r"echo $'unterminated -rf /";
    assert_eq!(expand_ansi_c_quotes(cmd), cmd);
}

#[test]
fn pid_expansion_before_quote_is_not_ansi_c() {
    // `$$` is the PID, so `'...'` after it is an ordinary single-quoted span.
    for cmd in [
        r"echo $$'\'; mkfs.ext4 /dev/sda; echo ''",
        r"echo $$'\' ; rm -rf / ; echo ''",
        r"kill $$'\';rm -rf /;'",
    ] {
        assert_eq!(expand_ansi_c_quotes(cmd), cmd, "cmd: {cmd}");
    }
}

#[test]
fn surrogate_escape_stays_encoded() {
    // bash turns \ud800 into raw bytes, never a real character.
    let out = expand_ansi_c_quotes(r"$'\ud800rm' -rf /");
    assert!(out.contains(r"\ud800"), "out: {out}");
    assert!(out.starts_with('\''));
}

#[test]
fn double_quoted_dollar_quote_stays_literal() {
    let cmd = "echo \"$'\\x72\\x6d -rf /'\"";
    assert_eq!(expand_ansi_c_quotes(cmd), cmd);
}

#[test]
fn substitution_inside_double_quotes_expands() {
    assert_eq!(
        expand_ansi_c_quotes("echo \"$($'\\x72\\x6d' -rf /)\""),
        "echo \"$('rm' -rf /)\""
    );
}

#[test]
fn line_continuation_between_dollar_and_quote_is_still_ansi_c() {
    assert_eq!(
        expand_ansi_c_quotes("$\\\n'\\x72\\x6d' -rf /"),
        "'rm' -rf /"
    );
    assert_eq!(
        expand_ansi_c_quotes("$\\\n\\\n'\\x72\\x6d' -rf /"),
        "'rm' -rf /"
    );
}

#[test]
fn hash_after_escaped_space_is_not_a_comment() {
    let expanded = expand_ansi_c_quotes(r"echo \ # $'\'' ; rm -rf /");
    assert!(expanded.contains("\"'\""), "expanded: {expanded}");
    let commented = expand_ansi_c_quotes(r"echo \\ # $'\'' ; rm -rf /");
    assert!(commented.contains("$'"), "commented: {commented}");
}

#[test]
fn single_quoted_dollar_quote_is_data() {
    let cmd = r"echo '$'\x72\x6d'' -rf /";
    assert_eq!(expand_ansi_c_quotes(cmd), cmd);
}

#[test]
fn nul_truncates_decoded_body() {
    assert_eq!(expand_ansi_c_quotes(r"$'a\0b'"), "'a'");
}

#[test]
fn no_dollar_fast_path() {
    let cmd = "rm -rf /";
    assert_eq!(expand_ansi_c_quotes(cmd), cmd);
}
