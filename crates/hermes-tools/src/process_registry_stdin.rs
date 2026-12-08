//! Why a background process has no writable stdin, phrased as the fix the agent can act on.
//!
//! PARITY: `tools/process_registry_stdin.py` @ a6d60ed (50 lines, ported 1:1).
//! Upstream has no direct tool registration; it is called from
//! `terminal_backends/process_registry.py::_stdin_op` (`write_stdin`/`submit`
//! on a session without a stdin pipe or PTY). The contract appears in
//! `tests/tools/test_process_stdin_unavailable_error.py` (5 tests), mirrored
//! here without spawning processes.
//!
//! Divergences, each at a seam the Python module imports rather than defines:
//! - `_pty_available()` probes `importlib` for `ptyprocess`/`pywinpty`. Rust
//!   has no Python import table, and PTY spawnability is a backend/OS
//!   property, so the caller supplies it as `pty_available`. The
//!   `ProcessRegistry` (OpenCode-1) passes whether its PTY spawn path is
//!   usable; tests pass the literal the upstream test monkeypatched.
//! - `session` is narrowed to [`StdinSessionView`]: the four fields the two
//!   error functions read (`process is None`, `process.stdin is None`,
//!   `pty_fallback`, `output_log`). The live `ProcessSession` stays in the
//!   registry crate; this module never imports another lane's types.

/// Upstream `_NON_INTERACTIVE`.
pub const NON_INTERACTIVE_ADVICE: &str =
    "Pass input non-interactively instead (arguments, a here-doc, or `printf ... | cmd`).";

/// The four `ProcessSession` fields the stdin errors read.
///
/// - `has_process`: `session.process is not None`.
/// - `has_stdin`: `session.process.stdin is not None` (meaningless when
///   `has_process` is false; kept for the `already_exited_error` branch).
/// - `pty_fallback`: `session.pty_fallback` (`""` when no PTY request fell back).
/// - `output_log`: `session.output_log` (`""` for pipe-mode local spawns).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StdinSessionView {
    pub has_process: bool,
    pub has_stdin: bool,
    pub pty_fallback: String,
    pub output_log: String,
}

impl StdinSessionView {
    pub fn new(
        has_process: bool,
        has_stdin: bool,
        pty_fallback: impl Into<String>,
        output_log: impl Into<String>,
    ) -> Self {
        Self {
            has_process,
            has_stdin,
            pty_fallback: pty_fallback.into(),
            output_log: output_log.into(),
        }
    }

    /// A local pipe-mode spawn: live process, no stdin pipe, no fallback, no log.
    pub fn pipe_mode() -> Self {
        Self::new(true, false, "", "")
    }
}

/// Upstream `_no_pty_reason`: why a `pty=true` relaunch of this local
/// pipe-mode session would not help, or `""` when it would.
pub fn no_pty_reason(session: &StdinSessionView, pty_available: bool) -> String {
    if !session.pty_fallback.is_empty() {
        return format!(
            "pty=true was requested but {}, so it runs without stdin",
            session.pty_fallback
        );
    }
    if !session.output_log.is_empty() {
        return "background processes here run in an isolated worker that cannot give them a pseudo-terminal"
            .to_string();
    }
    if !pty_available {
        return "the PTY library (ptyprocess/pywinpty) is not installed".to_string();
    }
    String::new()
}

/// Upstream `already_exited_error`: an exited pipe-mode process had no stdin;
/// if it read stdin it got EOF at once.
pub fn already_exited_error(session: &StdinSessionView, pty_available: bool) -> String {
    if !session.has_process || session.has_stdin {
        return "Process has already finished".to_string();
    }
    let reason = no_pty_reason(session, pty_available);
    if !reason.is_empty() {
        return format!(
            "Process has already finished. It ran without stdin ({reason}), so if it read stdin, it \
             got end-of-file at once. {NON_INTERACTIVE_ADVICE}"
        );
    }
    "Process has already finished. It was started without stdin (terminal background=true without \
     pty=true), so if it read stdin, it got end-of-file at once. Relaunch it with \
     terminal(background=true, pty=true) to send input."
        .to_string()
}

/// Upstream `stdin_unavailable_error`: error for `process_manage`
/// write/submit on a session without a stdin pipe or PTY.
pub fn stdin_unavailable_error(session: &StdinSessionView, pty_available: bool) -> String {
    if !session.has_process {
        return format!(
            "Process stdin not available: it runs on a non-local terminal backend (or was recovered \
             after a restart), which has no live stdin. {NON_INTERACTIVE_ADVICE}"
        );
    }
    let reason = no_pty_reason(session, pty_available);
    if !reason.is_empty() {
        return format!(
            "This process has no stdin: {reason}. Relaunching with pty=true would not help. \
             {NON_INTERACTIVE_ADVICE}"
        );
    }
    "This process was started without stdin (terminal background=true without pty=true). \
     Relaunch it with terminal(background=true, pty=true) to send input."
        .to_string()
}
