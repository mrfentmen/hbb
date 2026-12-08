//! Parity oracles for inventory key `tests.tools.test_code_execution`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_code_execution.py —
//! `test_shell_quote_helper` (dangerous text is single-quoted),
//! `test_api_keys_excluded` / `test_tokens_excluded` (credential bytes never
//! reach model-visible output), and `test_command_argument_points_to_terminal`
//! (commands are passed as argv, not shell strings). The generated RPC module
//! is not part of hermes-tools; these oracles use the exported command-output
//! and argv-handling seams instead.

use hermes_tools::guard::redact_secrets;
use hermes_tools::process_registry_output_log::record_exit_command;
use hermes_tools::sudo_askpass::{has_own_stdin_or_askpass, sudo_command_words};

#[test]
fn dangerous_text_is_single_quoted_in_generated_command() {
    // Upstream: test_shell_quote_helper — shell metacharacters are wrapped,
    // not executed, when a generated command embeds a path.
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("proc `whoami` 'quoted'.log");
    let command = record_exit_command(&log, "echo hello");
    assert!(command.contains("proc "), "{command}");
    assert!(command.contains("whoami"), "{command}");
    assert!(command.contains("quoted"), "{command}");
    let exit_line = command.lines().next().expect("exit trap line");
    let quoted = exit_line
        .strip_prefix("__hermes_exit_file=")
        .expect("exit file assignment")
        .strip_suffix("; trap 'printf \"%s\\n\" \"$?\" > \"$__hermes_exit_file\"' EXIT")
        .expect("quote wrapper");
    assert!(quoted.starts_with('\''), "{quoted}");
    assert!(quoted.ends_with('\''), "{quoted}");
    assert!(
        quoted.contains("'\"'\"'"),
        "embedded quote not escaped: {quoted}"
    );
    assert!(command.ends_with("\necho hello"));
}

#[test]
fn api_keys_and_tokens_are_excluded_from_command_output() {
    // Upstream: test_api_keys_excluded / test_tokens_excluded.
    let output = "api_key=private-value\nBearer bearer-secret-value\nplain output\n";
    let redacted = redact_secrets(output);
    assert!(!redacted.contains("private-value"), "{redacted}");
    assert!(!redacted.contains("bearer-secret-value"), "{redacted}");
    assert!(redacted.contains("[REDACTED]"), "{redacted}");
    assert!(redacted.contains("plain output"));
}

#[test]
fn command_arguments_are_inspected_as_words_not_shell_text() {
    // Upstream: test_command_argument_points_to_terminal — argv handling never
    // treats a shell string as an executable path.
    assert_eq!(
        sudo_command_words(Some("sudo -v && sudo echo ok")),
        Some(vec!["sudo".to_string()])
    );
    assert_eq!(sudo_command_words(Some("echo ok")), None);
    assert_eq!(sudo_command_words(None), None);
    assert!(has_own_stdin_or_askpass(Some("sudo -S echo ok")));
    assert!(!has_own_stdin_or_askpass(Some("sudo echo ok")));
}
