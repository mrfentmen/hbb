//! Parity oracles for `tools/process_registry_stdin.py` @ a6d60ed.
//! Mirrors `tests/tools/test_process_stdin_unavailable_error.py` (5 tests):
//! a local `terminal(background=true)` spawn without `pty=true` connects
//! stdin to /dev/null by design, so the error must name the PTY relaunch;
//! a non-local backend keeps its own explanation; an exited EOF reader says
//! why; a failed `pty=true` request is never told to retry `pty=true`.
//! Evidence tier: unit (pure string contract; no processes spawned).

use hermes_tools::process_registry_stdin::{
    already_exited_error, no_pty_reason, stdin_unavailable_error, StdinSessionView,
    NON_INTERACTIVE_ADVICE,
};

fn pipe_mode() -> StdinSessionView {
    StdinSessionView::pipe_mode()
}

#[test]
fn pipe_mode_write_says_to_relaunch_with_pty() {
    // Mirrors test_pipe_mode_write_says_to_relaunch_with_pty: a live
    // pipe-mode session names the PTY relaunch, not a non-local backend.
    let error = stdin_unavailable_error(&pipe_mode(), true);
    assert!(error.contains("pty=true"), "{error}");
    assert!(!error.contains("non-local"), "{error}");
    assert_eq!(
        error,
        "This process was started without stdin (terminal background=true without pty=true). \
         Relaunch it with terminal(background=true, pty=true) to send input."
    );
}

#[test]
fn no_pty_advice_where_a_pty_cannot_be_had() {
    // Mirrors test_no_pty_advice_where_a_pty_cannot_be_had: missing PTY
    // library, or an isolated worker log, means pty=true would not help.
    let error = stdin_unavailable_error(&pipe_mode(), false);
    assert!(error.contains("pty=true would not help"), "{error}");

    let worker = StdinSessionView::new(true, false, "", "worker.log");
    let error = stdin_unavailable_error(&worker, true);
    assert!(error.contains("pty=true would not help"), "{error}");
    assert!(error.contains("isolated worker"), "{error}");
}

#[test]
fn non_local_session_keeps_the_backend_explanation() {
    // Mirrors test_non_local_session_keeps_the_backend_explanation.
    let gone = StdinSessionView::new(false, false, "", "");
    let error = stdin_unavailable_error(&gone, true);
    assert!(error.contains("non-local terminal backend"), "{error}");
    assert!(!error.contains("pty=true"), "{error}");
    assert!(error.contains(NON_INTERACTIVE_ADVICE), "{error}");
}

#[test]
fn a_reader_that_hit_eof_says_why_it_already_exited() {
    // Mirrors test_a_reader_that_hit_eof_says_why_it_already_exited: `read x`
    // on /dev/null returns at once, so the write lands on an exited process.
    let error = already_exited_error(&pipe_mode(), true);
    assert!(error.contains("without stdin"), "{error}");
    assert!(error.contains("pty=true"), "{error}");
    assert_eq!(
        error,
        "Process has already finished. It was started without stdin (terminal background=true without \
         pty=true), so if it read stdin, it got end-of-file at once. Relaunch it with \
         terminal(background=true, pty=true) to send input."
    );
}

#[test]
fn a_failed_pty_request_is_not_told_to_retry_pty() {
    // Mirrors test_a_failed_pty_request_is_not_told_to_retry_pty: the spawn
    // fell back to a pipe, so the advice names that failure instead of
    // repeating the pty=true that just failed.
    let failed = StdinSessionView::new(true, false, "the PTY spawn failed (openpty: out of pseudo-terminals)", "");
    let error = stdin_unavailable_error(&failed, true);
    assert!(error.contains("out of pseudo-terminals"), "{error}");
    assert!(error.contains("pty=true would not help"), "{error}");
    assert!(
        !error.contains("Relaunch it with terminal(background=true, pty=true)"),
        "{error}"
    );

    let exited = already_exited_error(&failed, true);
    assert!(exited.contains("out of pseudo-terminals"), "{exited}");
    assert!(exited.contains("end-of-file at once"), "{exited}");
    assert!(exited.contains(NON_INTERACTIVE_ADVICE), "{exited}");
}

#[test]
fn already_exited_is_bare_when_it_had_stdin_or_no_process() {
    // Upstream first branch: no process, or a stdin pipe, means the "already
    // finished" line carries no stdin diagnosis.
    let with_stdin = StdinSessionView::new(true, true, "", "");
    assert_eq!(already_exited_error(&with_stdin, true), "Process has already finished");
    let no_process = StdinSessionView::new(false, false, "", "");
    assert_eq!(already_exited_error(&no_process, false), "Process has already finished");
}

#[test]
fn missing_pty_library_is_named() {
    let reason = no_pty_reason(&pipe_mode(), false);
    assert_eq!(reason, "the PTY library (ptyprocess/pywinpty) is not installed");
    assert!(reason.is_empty() == false);
    assert_eq!(no_pty_reason(&pipe_mode(), true), "");
}

#[test]
fn fallback_reason_wins_over_worker_and_missing_library() {
    let both = StdinSessionView::new(true, false, "the PTY spawn failed (boom)", "worker.log");
    let reason = no_pty_reason(&both, false);
    assert!(reason.contains("pty=true was requested but"), "{reason}");
    assert!(reason.contains("the PTY spawn failed (boom)"), "{reason}");
}
