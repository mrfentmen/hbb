//! Activation guard for repository scripts, ported from
//! `scripts/_activation.py` @ a6d60ed (71 LOC).
//!
//! Every script in the checkout assumes it runs under the PM-activated
//! environment (`source ./activate` on POSIX, `. .\activate.ps1` on
//! Windows). A script run with a bare system interpreter fails much later
//! with a confusing `ModuleNotFoundError`; the guard fails immediately,
//! naming the exact command for the caller's shell.
//!
//! DOCUMENTED DIVERGENCE: upstream `require_activation()` prints to stderr
//! and raises `SystemExit(1)`. Rust has no process-wide exit exception,
//! so `require_activation()` returns `Result<(), ActivationError>` carrying
//! the exact stderr body and exit code 1; the binary prints the message to
//! stderr and exits. Nothing is printed or exited inside this module, which
//! stays side-effect free at import like upstream.

use std::env;
use std::fmt;

/// Sentinel exported by the activate scripts; any non-empty value means
/// "an ancestor shell activated" (its value is the installed-state path
/// the environment was built from; earlier revisions wrote a bare `1`).
pub const ACTIVATION_ENV_VAR: &str = "__HERMES_ACTIVATED";
/// Exact command that activates this checkout in a POSIX shell.
pub const POSIX_COMMAND: &str = "source ./activate";
/// Exact command that activates this checkout in a native Windows shell.
pub const WINDOWS_COMMAND: &str = ". .\\activate.ps1";

/// Last path component of `value`, splitting on both `/` and `\` so a
/// Windows-style `SHELL` or `argv[0]` resolves on any host (superset of
/// upstream `os.path.basename`, which splits on the host separator only).
fn basename_of(value: &str) -> &str {
    value.rsplit(|c| c == '/' || c == '\\').next().unwrap_or_default()
}

/// The exact command that activates this checkout for the given caller.
/// Pure-function core of `activation_command()`: the platform is data, so
/// the Windows arms are unit-testable from any host.
pub fn activation_command_for(
    is_windows: bool,
    msystem: Option<&str>,
    shell: Option<&str>,
) -> &'static str {
    if !is_windows {
        return POSIX_COMMAND;
    }
    // A bash-family shell on Windows (Git Bash, MSYS, WSL interop) sources
    // the POSIX script; only a native host gets the PowerShell one.
    if msystem.is_some_and(|v| !v.is_empty()) {
        return POSIX_COMMAND;
    }
    if shell.is_some_and(|s| matches!(basename_of(s), "bash" | "sh" | "zsh")) {
        return POSIX_COMMAND;
    }
    WINDOWS_COMMAND
}

/// The exact command that activates this checkout in the caller's shell.
pub fn activation_command() -> &'static str {
    let msystem = env::var("MSYSTEM").ok();
    let shell = env::var("SHELL").ok();
    activation_command_for(cfg!(windows), msystem.as_deref(), shell.as_deref())
}

/// Sentinel semantics: only a non-empty value counts as activated.
pub fn is_activated_with(value: Option<&str>) -> bool {
    value.is_some_and(|v| !v.is_empty())
}

/// Whether the launching shell sourced the activate script.
pub fn is_activated() -> bool {
    is_activated_with(env::var(ACTIVATION_ENV_VAR).ok().as_deref())
}

/// `os.path.basename(argv0) or "this script"`.
pub fn resolve_script_name(argv0: &str) -> &str {
    let base = basename_of(argv0);
    if base.is_empty() {
        "this script"
    } else {
        base
    }
}

/// Basename of the current process's `argv[0]`, or `"this script"`.
pub fn current_script_name() -> String {
    resolve_script_name(&env::args().next().unwrap_or_default()).to_string()
}

/// Exact stderr body for `script`, naming `command`.
pub fn activation_message_for(script: &str, command: &str) -> String {
    format!(
        "{script}: the Hermes environment is not activated.\n\
         From the repository root, run:\n\
         \n\
         \x20   {command}\n\
         \n\
         then re-run this script."
    )
}

/// Exact stderr body for `script` under the caller's shell.
pub fn activation_message(script: &str) -> String {
    activation_message_for(script, activation_command())
}

/// Failure from `require_activation()`: the stderr body plus exit code 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivationError {
    message: String,
}

impl ActivationError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// The exact text the caller prints to stderr.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Upstream `SystemExit(1)`.
    pub fn exit_code(&self) -> i32 {
        1
    }
}

impl fmt::Display for ActivationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ActivationError {}

/// Exit the process (via `Err`) unless the launching shell sourced the
/// activate script. `Ok(())` when the sentinel is non-empty.
pub fn require_activation() -> Result<(), ActivationError> {
    if is_activated() {
        return Ok(());
    }
    Err(ActivationError::new(activation_message(
        &current_script_name(),
    )))
}
