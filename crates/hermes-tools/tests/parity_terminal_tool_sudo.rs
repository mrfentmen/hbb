//! Parity oracles for `tools/terminal_tool_sudo.py` @ a6d60ed (34-line shim)
//! and its target `terminal_backends/sudo.py`.
//!
//! Covered upstream (`tests/tools/test_terminal_tool.py`,
//! `tests/terminal_backends/test_terminal_compound_background.py`,
//! `tests/tools/test_subagent_sudo_prompt.py`): searching for sudo never
//! rewrites; a configured password pipes one line per sudo; explicit empty
//! stays empty without a prompt; headless input returns unchanged; literal
//! sudo spellings (env prefixes, quotes, `/usr/bin/sudo`) rewrite; env
//! operands and prose never rewrite; mention counting; wrong-password shapes;
//! cache invalidation; compound-background rewrite, preservation, redirects,
//! quoting, idempotence, and trailing separators; headless tips.
//!
//! Deferred (other lanes): secret-scope publish, `/dev/tty` prompting,
//! NOPASSWD probing, the askpass prologue, delegated-child ContextVars.

use hermes_tools::terminal_tool_sudo as tts;

fn transform_pw(command: &str, password: Option<&str>) -> (String, Option<String>) {
    let (cmd, stdin) = tts::transform_sudo_command_with_password(Some(command), password);
    (cmd.expect("command"), stdin)
}

#[test]
fn searching_for_sudo_does_not_trigger_rewrite() {
    // test_searching_for_sudo_does_not_trigger_rewrite
    let command = "rg --line-number --no-heading --with-filename 'sudo' . | head -n 20";
    let (out, stdin) = transform_pw(command, Some("testpass"));
    assert_eq!(out, command);
    assert_eq!(stdin, None);
    assert_eq!(tts::count_real_sudo_invocations(command), 0);
}

#[test]
fn actual_sudo_command_uses_configured_password() {
    // test_actual_sudo_command_uses_configured_password
    let (out, stdin) = transform_pw("sudo apt install -y ripgrep", Some("testpass"));
    assert_eq!(out, "sudo -S -p '' apt install -y ripgrep");
    assert_eq!(stdin.as_deref(), Some("testpass\n"));
}

#[test]
fn explicit_empty_sudo_password_tries_empty_without_prompt() {
    // test_explicit_empty_sudo_password_tries_empty_without_prompt: the pure
    // core takes the resolved password as data, so no prompt seam can fire.
    let (out, stdin) = transform_pw("sudo true", Some(""));
    assert_eq!(out, "sudo -S -p '' true");
    assert_eq!(stdin.as_deref(), Some("\n"));
}

#[test]
fn headless_sudo_returns_command_unchanged() {
    // test_headless_sudo_never_runs_backend_nopasswd_probe: with no password
    // available the command is returned unchanged (probe seam stays idle).
    let (out, stdin) = transform_pw("sudo true", None);
    assert_eq!(out, "sudo true");
    assert_eq!(stdin, None);
}

#[test]
fn none_command_stays_none() {
    let (cmd, stdin) = tts::transform_sudo_command_with_password(None, Some("pw"));
    assert_eq!(cmd, None);
    assert_eq!(stdin, None);
}

#[test]
fn literal_sudo_executables_receive_password_stdin() {
    // test_literal_sudo_executables_receive_password_stdin
    for prefix in [
        "",
        "VAR='a b' ",
        "env ",
        "'/usr/bin/env' -i -u UNUSED X=1 ",
        "env --unset=UNUSED --chdir /tmp -- X=1 ",
        "env -uUNUSED -C/tmp ",
    ] {
        for executable in [
            "sudo",
            "/usr/bin/sudo",
            "'/opt/my tools/sudo'",
            "\"/usr/bin/sudo\"",
        ] {
            let command = format!("{prefix}{executable} -u root true");
            let (out, stdin) = transform_pw(&command, Some("testpass"));
            assert_eq!(out, format!("{prefix}{executable} -S -p '' -u root true"), "{command}");
            assert_eq!(stdin.as_deref(), Some("testpass\n"), "{command}");
        }
    }
}

#[test]
fn sudo_rewrite_preserves_env_operands_and_prose() {
    // test_sudo_rewrite_preserves_env_operands_and_prose
    for command in [
        "echo '/usr/bin/sudo true'",
        "env echo sudo true",
        "env -u sudo echo ok",
        "env --chdir sudo echo ok",
        "env --unset=sudo echo ok",
        "env -- sudo=1 echo ok",
        ">/tmp/sudo echo ok",
        "env 2>/tmp/sudo echo ok",
        "env > /tmp/sudo echo ok",
        "/tmp/{a,b}/sudo true",
        "env X=1 -u UNUSED sudo",
        "env - -u UNUSED sudo",
        "env echo /usr/bin/sudo",
        "/tmp/*/sudo true",
        "env -S 'sudo true'",
        "env --unknown sudo true",
        "env --help sudo",
        "bash -c 'sudo true'",
        "echo ok # prose; /usr/bin/sudo true",
        "\"/usr/bin/sudo",
        "env -u sudo",
        "env X=sudo",
        "\"X=1\" /usr/bin/sudo true",
    ] {
        let (out, stdin) = transform_pw(command, Some("testpass"));
        assert_eq!(out, command, "{command}");
        assert_eq!(stdin, None, "{command}");
    }
}

#[test]
fn count_real_sudo_invocations_ignores_mentions() {
    // test_count_real_sudo_invocations_ignores_mentions
    assert_eq!(tts::count_real_sudo_invocations("grep sudo README.md"), 0);
    assert_eq!(tts::count_real_sudo_invocations("sudo a; sudo b"), 2);
}

#[test]
fn compound_sudo_needs_one_line_per_invocation() {
    let (out, stdin) = transform_pw("sudo a && sudo b", Some("pw"));
    assert_eq!(out, "sudo -S -p '' a && sudo -S -p '' b");
    assert_eq!(stdin.as_deref(), Some("pw\npw\n"));
}

#[test]
fn wrong_password_failure_matches_all_rejection_forms() {
    // test_sudo_wrong_password_failure_matches_all_rejection_forms
    for output in [
        "sudo: authentication failed",
        "sudo: incorrect password attempt",
        "sudo: 1 incorrect password attempt",
        "sudo: 3 incorrect password attempts",
        "sudo: maximum 3 incorrect authentication attempts",
        "Sorry, try again.",
        "sudo-rs: Authentication failed, try again.",
        "sudo-rs: Incorrect authentication attempt",
        "sudo-rs: Maximum 3 incorrect authentication attempts",
        "[sudo] password for alice: Sorry, try again.",
        "[sudo: authenticate] Password: sudo-rs: Authentication failed, try again.",
    ] {
        assert!(tts::sudo_wrong_password_failure(output), "{output}");
    }
    for output in [
        "sudo: no password was provided",
        "sudo: a password is required",
        "sudo: no tty present",
        "apt-get install -y ripgrep",
        "Oct 26 10:00:01 host sudo: alice : 1 incorrect password attempt ; TTY=pts/0",
    ] {
        assert!(!tts::sudo_wrong_password_failure(output), "{output}");
    }
}

#[test]
fn counted_rejection_clears_the_cached_password() {
    // test_sudo_1_9_counted_wrong_password_clears_cached_password
    let scope = "parity-sudo-cache-1";
    tts::set_cached_sudo_password_for_scope(scope, "stale");
    let output = "Sorry, try again.\n\nsudo: no password was provided\nsudo: 1 incorrect password attempt\n";
    assert!(tts::sudo_wrong_password_failure(output));
    assert!(tts::invalidate_cached_sudo_for_scope(
        "sudo true",
        output,
        scope,
        false
    ));
    assert_eq!(tts::cached_sudo_password_for_scope(scope), "");
    tts::reset_cached_sudo_passwords();
}

#[test]
fn invalidation_refuses_without_count_cache_or_with_env_password() {
    let scope = "parity-sudo-cache-2";
    tts::set_cached_sudo_password_for_scope(scope, "stale");
    // no sudo invocation in the command
    assert!(!tts::invalidate_cached_sudo_for_scope(
        "echo hi",
        "sudo: 1 incorrect password attempt",
        scope,
        false
    ));
    // env-configured passwords are never cache entries
    assert!(!tts::invalidate_cached_sudo_for_scope(
        "sudo true",
        "sudo: 1 incorrect password attempt",
        scope,
        true
    ));
    // non-rejection output keeps the cache
    assert!(!tts::invalidate_cached_sudo_for_scope(
        "sudo true",
        "sudo: a password is required",
        scope,
        false
    ));
    assert_eq!(tts::cached_sudo_password_for_scope(scope), "stale");
    tts::reset_cached_sudo_passwords();
    assert_eq!(tts::cached_sudo_password_for_scope(scope), "");
}

#[test]
fn compound_background_rewrites_and_preserves() {
    // TestRewrites / TestPreserved
    assert_eq!(tts::rewrite_compound_background("A && B &"), "A && { B & }");
    assert_eq!(tts::rewrite_compound_background("A || B &"), "A || { B & }");
    assert_eq!(
        tts::rewrite_compound_background("A && B &\nfalse || C &"),
        "A && { B & }\nfalse || { C & }"
    );
    assert_eq!(tts::rewrite_compound_background("sleep 5 &"), "sleep 5 &");
    assert_eq!(tts::rewrite_compound_background("   \n\t"), "   \n\t");
}

#[test]
fn compound_background_redirects_quotes_and_idempotence() {
    // TestRedirectsNotConfused / TestQuotingAndParens / TestIdempotence
    assert_eq!(
        tts::rewrite_compound_background("echo hi &>/dev/null"),
        "echo hi &>/dev/null"
    );
    assert_eq!(
        tts::rewrite_compound_background("A && B 2>&1 &"),
        "A && { B 2>&1 & }"
    );
    assert_eq!(
        tts::rewrite_compound_background("echo 'A && B &'"),
        "echo 'A && B &'"
    );
    assert_eq!(
        tts::rewrite_compound_background(r"echo A \&\& B"),
        r"echo A \&\& B"
    );
    assert_eq!(
        tts::rewrite_compound_background("# A && B &\nC"),
        "# A && B &\nC"
    );
    let once = tts::rewrite_compound_background("A && B &");
    assert_eq!(tts::rewrite_compound_background(&once), once);
    let multi = tts::rewrite_compound_background("cd /tmp && server &\nsleep 1");
    assert_eq!(tts::rewrite_compound_background(&multi), multi);
    // malformed input must not crash
    let _ = tts::rewrite_compound_background("A && &");
    assert_eq!(
        tts::rewrite_compound_background("A\t&&\tB\t&"),
        "A\t&&\t{ B\t& }"
    );
}

#[test]
fn compound_background_trailing_statements_keep_a_separator() {
    // TestTrailingStatementSeparator
    assert_eq!(
        tts::rewrite_compound_background("echo hi && sleep 5 & echo done"),
        "echo hi && { sleep 5 & } ; echo done"
    );
    assert_eq!(
        tts::rewrite_compound_background("a && b & c && d"),
        "a && { b & } ; c && d"
    );
    assert_eq!(
        tts::rewrite_compound_background("a && b &; c"),
        "a && { b & }; c"
    );
    assert_eq!(
        tts::rewrite_compound_background("a && b &\necho next"),
        "a && { b & }\necho next"
    );
    assert_eq!(
        tts::rewrite_compound_background("a && b & | cat"),
        "a && { b & } | cat"
    );
    assert_eq!(
        tts::rewrite_compound_background("case $x in p) b && c & ;; esac"),
        "case $x in p) b && { c & } ;; esac"
    );
}

#[test]
fn headless_failures_get_a_tip_otherwise_unchanged() {
    // TestDelegatedChildFailureMessaging (pure-flag form of the same tips)
    let out = tts::handle_sudo_failure("sudo: a password is required", true, false, "/h");
    assert!(out.contains("To enable sudo over messaging"));
    assert!(out.contains("SUDO_PASSWORD"));
    let out = tts::handle_sudo_failure("sudo: a password is required", false, true, "/h");
    assert!(out.contains("cannot prompt for a sudo password"));
    assert!(out.contains("SUDO_PASSWORD"));
    let plain = "sudo: a password is required";
    assert_eq!(tts::handle_sudo_failure(plain, false, false, "/h"), plain);
    assert_eq!(
        tts::handle_sudo_failure("apt-get ok", true, false, "/h"),
        "apt-get ok"
    );
}

#[test]
fn env_assignment_detection_matches_upstream() {
    assert!(tts::looks_like_env_assignment("VAR=1"));
    assert!(tts::looks_like_env_assignment("VAR='a b'"));
    assert!(!tts::looks_like_env_assignment("=1"));
    assert!(!tts::looks_like_env_assignment("sudo"));
    assert!(!tts::looks_like_env_assignment("\"X=1\""));
}

#[test]
fn password_origin_is_a_stable_prefixed_hash() {
    let a = tts::sudo_password_origin("hunter2");
    let b = tts::sudo_password_origin("hunter2");
    assert_eq!(a, b);
    assert!(a.starts_with("sudo-password:"));
    assert_eq!(a.len(), "sudo-password:".len() + 16);
    assert_ne!(a, tts::sudo_password_origin("hunter3"));
}

#[test]
fn diagnostic_matcher_fires_on_sudo_lines_only() {
    assert!(tts::is_sudo_diagnostic("sudo: a password is required"));
    assert!(tts::is_sudo_diagnostic("Sorry, try again."));
    assert!(!tts::is_sudo_diagnostic("apt-get install -y ripgrep"));
}

#[test]
fn sudo_error_reports_its_message() {
    let err = hermes_tools::terminal_tool_sudo::SudoError::new("boom");
    assert_eq!(err.message(), "boom");
    assert_eq!(err.to_string(), "boom");
    fn assert_std_error<E: std::error::Error>(_: &E) {}
    assert_std_error(&err);
}
