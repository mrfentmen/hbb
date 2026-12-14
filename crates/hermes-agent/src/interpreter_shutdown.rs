//! Shared interpreter-shutdown predicate for scheduling races at teardown.
//!
//! PARITY: `agent/interpreter_shutdown.py` @ a6d60ed (whole module, lines 1-25).
//!
//! Once finalization starts, scheduling new work only produces noise: prints
//! after the TUI exited, tracebacks in `errors.log`, futile retries. CPython
//! reports this as `cannot schedule new futures after interpreter shutdown`
//! or the shorter `... after shutdown`; the shared prefix catches both.
//!
//! DIVERGENCE: `sys.is_finalizing()` is a CPython process-global with no Rust
//! counterpart, so the caller passes it as `finalizing` (the same explicit
//! adapter pattern `interrupt_compat` uses for Python-only state probes).
//! Likewise `exc` is passed as its rendered text. Exception-type filtering
//! stays with the caller, as in upstream callers that check `RuntimeError`
//! before invoking this predicate.

/// True when process teardown has started.
///
/// PARITY: `interpreter_shutting_down` (upstream lines 19-25):
/// `sys.is_finalizing() or "cannot schedule new futures" in str(exc).lower()`.
pub fn interpreter_shutting_down(finalizing: bool, error: Option<&str>) -> bool {
    if finalizing {
        return true;
    }
    error.is_some_and(|message| message.to_lowercase().contains("cannot schedule new futures"))
}
