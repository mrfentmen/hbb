//! Parity tests for `agent/redact_command_segments.py` @ a6d60ed.
//!
//! Executable checks deferred — agent execution disabled (RULES §0.1); CI
//! runs the gate. Cases mirror the upstream `redact` command-classifier tests.

use hermes_agent::redact_command_segments::command_segments;

#[test]
fn splits_on_unquoted_separators_and_trims_segments() {
    assert_eq!(
        command_segments("cat .env | grep KEY"),
        vec!["cat .env", "grep KEY"]
    );
    assert_eq!(
        command_segments("echo '---' && cat .env"),
        vec!["echo '---'", "cat .env"]
    );
    assert_eq!(command_segments("a ; b & c"), vec!["a", "b", "c"]);
}

#[test]
fn drops_empty_segments() {
    assert!(command_segments("").is_empty());
    assert!(command_segments("|||").is_empty());
    assert_eq!(command_segments("| a |"), vec!["a"]);
    assert_eq!(command_segments("a;;b"), vec!["a", "b"]);
}

#[test]
fn quoted_awk_and_grep_programs_stay_one_segment() {
    assert_eq!(
        command_segments("awk '{print $1; print $2}' ~/.bashrc"),
        vec!["awk '{print $1; print $2}' ~/.bashrc"]
    );
    assert_eq!(
        command_segments("grep 'foo|bar' ~/.hermes/config.yaml"),
        vec!["grep 'foo|bar' ~/.hermes/config.yaml"]
    );
    assert_eq!(
        command_segments("cat \"$HERMES_HOME/config.yaml\""),
        vec!["cat \"$HERMES_HOME/config.yaml\""]
    );
}

#[test]
fn quoted_separators_are_ignored_between_real_segments() {
    assert_eq!(
        command_segments("echo \"a;b\" | grep 'x&y'; tail .env"),
        vec!["echo \"a;b\"", "grep 'x&y'", "tail .env"]
    );
}

#[test]
fn backslash_is_not_an_escape() {
    // Windows path stays a single segment.
    assert_eq!(
        command_segments(r"cat C:\Users\test\.env"),
        vec![r"cat C:\Users\test\.env"]
    );
    // A backslash before a separator does not suppress the split.
    assert_eq!(
        command_segments(r"echo foo\|bar"),
        vec![r"echo foo\", "bar"]
    );
}

#[test]
fn unterminated_quote_keeps_remainder_in_one_segment() {
    assert_eq!(
        command_segments("cat 'unterminated; still quoted"),
        vec!["cat 'unterminated; still quoted"]
    );
}
