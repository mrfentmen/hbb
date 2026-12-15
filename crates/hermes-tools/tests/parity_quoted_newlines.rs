//! Parity oracles for `approval/detection/quoted_newlines.py` @ a6d60ed.
//!
//! Upstream has no dedicated unit test file; the observable contract lives in
//! `tests/approval/test_hardline_blocklist.py` (`_QUOTED_NEWLINE_DATA_ALLOW` /
//! `_QUOTED_NEWLINE_THREATS_BLOCK`) and
//! `tests/approval/test_approval_grep_in_substitution.py`
//! (`TestExecutableSubstitutionBodiesStayExecutable`, benign shapes). These
//! tests pin the masker's scope directly: quoted newlines become spaces,
//! unquoted boundaries and executable substitution bodies survive.

use hermes_tools::quoted_newlines::{mask_quoted_newlines, mask_quoted_newlines_span};

#[test]
fn fast_path_without_newlines_returns_input_unchanged() {
    assert_eq!(mask_quoted_newlines("echo hi"), "echo hi");
    assert_eq!(mask_quoted_newlines(""), "");
}

#[test]
fn single_quoted_newline_is_data() {
    assert_eq!(
        mask_quoted_newlines("git commit -m 'ops notes:\nreboot the box'"),
        "git commit -m 'ops notes: reboot the box'"
    );
}

#[test]
fn double_quoted_newline_is_data() {
    assert_eq!(
        mask_quoted_newlines("hermes send -t telegram \"line1\nshutdown -h now\nline3\""),
        "hermes send -t telegram \"line1 shutdown -h now line3\""
    );
}

#[test]
fn unquoted_newline_survives_as_command_boundary() {
    assert_eq!(
        mask_quoted_newlines("echo hi\nsudo reboot"),
        "echo hi\nsudo reboot"
    );
    assert_eq!(
        mask_quoted_newlines("echo \"a\"\nsudo reboot"),
        "echo \"a\"\nsudo reboot"
    );
}

#[test]
fn carriage_return_inside_quotes_is_data() {
    assert_eq!(mask_quoted_newlines("\"a\rb\""), "\"a b\"");
}

#[test]
fn unquoted_carriage_return_survives() {
    assert_eq!(mask_quoted_newlines("a\rb"), "a\rb");
}

#[test]
fn dollar_paren_inside_double_quotes_stays_executable() {
    // Newline separates commands inside the substitution body: fresh quote
    // state, so it survives as a boundary.
    let cmd = "echo \"$(grep x f\nreboot)\"";
    assert_eq!(mask_quoted_newlines(cmd), cmd);
}

#[test]
fn backtick_inside_double_quotes_stays_executable() {
    let cmd = "echo \"`grep x f\nreboot`\"";
    assert_eq!(mask_quoted_newlines(cmd), cmd);
}

#[test]
fn quoted_data_around_a_real_chained_command() {
    assert_eq!(
        mask_quoted_newlines("hermes send \"line1\nline2\" && sudo reboot"),
        "hermes send \"line1 line2\" && sudo reboot"
    );
}

#[test]
fn comment_newline_survives_but_hash_in_quotes_is_data() {
    assert_eq!(
        mask_quoted_newlines("echo hi # comment\nsudo reboot"),
        "echo hi # comment\nsudo reboot"
    );
    assert_eq!(mask_quoted_newlines("\"a # b\nc\""), "\"a # b c\"");
}

#[test]
fn escaped_quote_does_not_close() {
    assert_eq!(
        mask_quoted_newlines("echo \"a\\\"b\nsudo reboot\""),
        "echo \"a\\\"b sudo reboot\""
    );
}

#[test]
fn unclosed_quote_absorbs_following_newlines() {
    assert_eq!(mask_quoted_newlines("echo \"abc\ndef"), "echo \"abc def");
}

#[test]
fn span_over_full_range_matches_whole_command() {
    let cmd = "git commit -m \"fix\nsudo reboot handling\"";
    let len = cmd.chars().count();
    assert_eq!(
        mask_quoted_newlines_span(cmd, 0, len),
        mask_quoted_newlines(cmd)
    );
}

#[test]
fn span_clamps_and_rejects_empty_range() {
    let cmd = "\"a\nb\"";
    let len = cmd.chars().count();
    assert_eq!(mask_quoted_newlines_span(cmd, 0, len + 100), "\"a b\"");
    assert_eq!(mask_quoted_newlines_span(cmd, 3, 1), "");
}
