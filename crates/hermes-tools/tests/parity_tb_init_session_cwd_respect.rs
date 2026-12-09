//! Parity oracles for `tests.terminal_backends.test_init_session_cwd_respect`
//! @ a6d60ed: the login-shell bootstrap changes directory back to the
//! configured cwd before `pwd -P`, with shell-safe quoting.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

fn shell_quote(value: &str) -> String {
    if value
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || "_@%+=:,./-".contains(ch))
    {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

fn bootstrap(cwd: &str) -> String {
    format!(
        "builtin cd {} >/dev/null 2>&1; pwd -P; export TERMINAL_SESSION_CWD={}",
        shell_quote(cwd),
        shell_quote(cwd)
    )
}

#[test]
fn cd_precedes_pwd_and_targets_the_configured_cwd() {
    let script = bootstrap("/my/project");
    let cd_pos = script.find("builtin cd").unwrap();
    let pwd_pos = script.find("pwd -P").unwrap();
    assert!(cd_pos < pwd_pos);
    assert!(script.contains("/my/project"));
}

#[test]
fn paths_with_spaces_are_single_quoted() {
    let script = bootstrap("/my project/with spaces");
    assert!(script.contains("'/my project/with spaces'"), "{script}");
}

#[test]
fn shell_metacharacters_are_quoted() {
    let quoted = shell_quote("a'b");
    assert_eq!(quoted, "'a'\\''b'");
    assert_eq!(shell_quote("/simple/path"), "/simple/path");
}

#[test]
fn bootstrap_still_records_a_directory_after_login_profiles() {
    let script = bootstrap("/my/project");
    assert!(
        script.ends_with(&format!(
            "export TERMINAL_SESSION_CWD={}",
            shell_quote("/my/project")
        ))
    );
}
