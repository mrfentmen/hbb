//! Parity oracles for `scripts/_activation.py` @ a6d60ed.
//!
//! Upstream oracle: `tests/scripts/test_activation_guard.py` — the guard
//! returns when the sentinel is non-empty, else exits 1 naming the exact
//! command; `activation_command()` is the POSIX source line on POSIX and
//! the PowerShell line on a native Windows shell. The `platforms` marks
//! there mean each command arm is only eyeballable from its own host, so
//! the Windows arms are covered here through the pure `activation_command_for`
//! core (platform as data, no host faking).
//!
//! Evidence tier: unit (env-var gated; this whole binary runs the env cases
//! sequentially — the sentinel is process-global).

use hermes_tools::scripts_activation::{
    activation_command, activation_command_for, activation_message_for, is_activated,
    is_activated_with, require_activation, resolve_script_name, ACTIVATION_ENV_VAR,
    POSIX_COMMAND, WINDOWS_COMMAND,
};
use std::sync::Mutex;

// The sentinel is process-global; serialize every env-mutating case in
// this binary against each other.
static ENV_LOCK: Mutex<()> = Mutex::new(());

fn with_sentinel(value: Option<&str>, f: impl FnOnce()) {
    let old = std::env::var(ACTIVATION_ENV_VAR).ok();
    match value {
        Some(v) => std::env::set_var(ACTIVATION_ENV_VAR, v),
        None => std::env::remove_var(ACTIVATION_ENV_VAR),
    }
    f();
    match old {
        Some(v) => std::env::set_var(ACTIVATION_ENV_VAR, v),
        None => std::env::remove_var(ACTIVATION_ENV_VAR),
    }
}

#[test]
fn returns_when_activated_and_fails_naming_the_command_when_not() {
    let _guard = ENV_LOCK.lock().unwrap();
    // Upstream: any non-empty value counts (installed-state path today,
    // a bare `1` in earlier revisions).
    for sentinel in ["<installed-state path>", "1"] {
        with_sentinel(Some(sentinel), || {
            assert!(require_activation().is_ok());
            assert!(is_activated());
        });
    }

    // Empty string is falsy upstream (`os.environ.get(...)` non-emptiness).
    for sentinel in [None, Some("")] {
        with_sentinel(sentinel, || {
            assert!(!is_activated());
            let err = require_activation().expect_err("must fail unactivated");
            assert_eq!(err.exit_code(), 1);
            assert!(err.message().contains(activation_command()));
            assert_eq!(err.to_string(), err.message());
        });
    }
}

#[test]
fn sentinel_non_emptiness_semantics() {
    assert!(is_activated_with(Some("<installed-state path>")));
    assert!(is_activated_with(Some("1")));
    assert!(!is_activated_with(Some("")));
    assert!(!is_activated_with(None));
}

#[test]
fn constants_match_upstream() {
    assert_eq!(ACTIVATION_ENV_VAR, "__HERMES_ACTIVATED");
    assert_eq!(POSIX_COMMAND, "source ./activate");
    assert_eq!(WINDOWS_COMMAND, ". .\\activate.ps1");
}

#[cfg(unix)]
#[test]
fn command_is_the_posix_source_line() {
    assert_eq!(activation_command(), "source ./activate");
}

#[test]
fn command_for_posix_ignores_shell_env() {
    // Non-Windows always sources, whatever the caller exports.
    assert_eq!(activation_command_for(false, None, None), POSIX_COMMAND);
    assert_eq!(
        activation_command_for(false, Some("MINGW64"), Some("powershell")),
        POSIX_COMMAND
    );
}

#[test]
fn command_for_windows_shell_matrix() {
    // Native host with no bash markers gets the PowerShell line.
    assert_eq!(activation_command_for(true, None, None), WINDOWS_COMMAND);
    assert_eq!(
        activation_command_for(true, Some(""), Some("")),
        WINDOWS_COMMAND
    );
    assert_eq!(
        activation_command_for(true, None, Some("powershell")),
        WINDOWS_COMMAND
    );
    // Git Bash / MSYS / WSL interop sources the POSIX script.
    assert_eq!(
        activation_command_for(true, Some("MINGW64"), None),
        POSIX_COMMAND
    );
    for shell in [
        "bash",
        "sh",
        "zsh",
        "/bin/bash",
        "/usr/bin/zsh",
        "C:\\Program Files\\Git\\bin\\bash",
    ] {
        assert_eq!(
            activation_command_for(true, None, Some(shell)),
            POSIX_COMMAND,
            "shell {shell}"
        );
    }
}

#[test]
fn script_name_is_basename_or_this_script() {
    assert_eq!(resolve_script_name("scripts/foo.py"), "foo.py");
    assert_eq!(resolve_script_name("C:\\repo\\foo.py"), "foo.py");
    assert_eq!(resolve_script_name(""), "this script");
    assert_eq!(resolve_script_name("/x/dir/"), "this script");
}

#[test]
fn message_names_script_and_command() {
    let body = activation_message_for("foo.py", POSIX_COMMAND);
    assert_eq!(
        body,
        "foo.py: the Hermes environment is not activated.\n\
         From the repository root, run:\n\
         \n\
         \x20   source ./activate\n\
         \n\
         then re-run this script."
    );
    let win = activation_message_for("bar.py", WINDOWS_COMMAND);
    assert!(win.starts_with("bar.py: the Hermes environment is not activated."));
    assert!(win.contains(". .\\activate.ps1"));
}
