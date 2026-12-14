//! Parity oracles for `tests.terminal_backends.test_find_shell`
//! @ a6d60ed: POSIX `$SHELL` wins only when executable and sh-family; fish
//! and non-executable paths fall back; Windows ignores `$SHELL`.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

const ALLOWED: [&str; 5] = ["bash", "dash", "sh", "ksh", "zsh"];

fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn find_bash(store_bash: Option<&str>) -> Result<String, String> {
    store_bash
        .map(str::to_owned)
        .ok_or_else(|| "No shell found. Run `hermes pm install` to provision bash.".to_owned())
}

fn find_shell(
    shell_env: Option<&str>,
    windows: bool,
    executable: impl Fn(&str) -> bool,
    store_bash: Option<&str>,
) -> Result<String, String> {
    let bash = find_bash(store_bash)?;
    if windows {
        return Ok(bash);
    }
    let Some(path) = shell_env else {
        return Ok(bash);
    };
    if path.is_empty() || !executable(path) {
        return Ok(bash);
    }
    if ALLOWED.contains(&leaf(path)) {
        Ok(path.to_owned())
    } else {
        Ok(bash)
    }
}

#[test]
fn user_shell_is_preferred_when_allowlisted() {
    let result = find_shell(Some("/usr/bin/zsh"), false, |_| true, Some("/bin/bash"));
    assert_eq!(result, Ok("/usr/bin/zsh".to_owned()));
    for name in ["bash", "dash", "sh", "ksh"] {
        let path = format!("/opt/{name}");
        let result = find_shell(Some(&path), false, |_| true, Some("/bin/bash"));
        assert_eq!(result, Ok(path), "{name}");
    }
}

#[test]
fn non_executable_and_fish_fall_back() {
    let result = find_shell(Some("/opt/zsh"), false, |_| false, Some("/bin/bash"));
    assert_eq!(result, Ok("/bin/bash".to_owned()));
    let result = find_shell(Some("/opt/fish"), false, |_| true, Some("/bin/bash"));
    assert_eq!(result, Ok("/bin/bash".to_owned()));
    let result = find_shell(Some(""), false, |_| true, Some("/bin/bash"));
    assert_eq!(result, Ok("/bin/bash".to_owned()));
}

#[test]
fn windows_ignores_the_shell_variable() {
    let result = find_shell(Some("/usr/bin/zsh"), true, |_| true, Some("/bin/bash"));
    assert_eq!(result, Ok("/bin/bash".to_owned()));
}

#[test]
fn missing_bash_surfaces_a_clear_error() {
    let error = find_shell(None, false, |_| true, None).unwrap_err();
    assert!(error.contains("No shell found"), "{error}");
    assert!(error.contains("hermes pm install"), "{error}");
}
