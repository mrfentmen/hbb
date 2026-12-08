//! Shared interpreter-shutdown predicate for background work that outlives
//! process teardown (cron delivery, concurrent tool submission, retry paths).
//!
//! PARITY: `tools/interpreter_shutdown.py` @ a6d60ed (34 LOC generated shim
//! forwarding to `agent/interpreter_shutdown.py`); the predicate here is the
//! behavior that shim exposes.
//!
//! Upstream checks `sys.is_finalizing()` first, then treats an already-raised
//! "cannot schedule new futures" error as the same signal: the
//! `concurrent.futures` flag can be set a hair before finalization flips. The
//! short prefix catches both CPython messages — the module-global variant and
//! the "... after shutdown" variant from a pool whose `shutdown()` ran.
//!
//! DIVERGENCE: Rust has no interpreter finalization phase: process exit ends
//! background threads without unwinding them, so no `is_finalizing()` flag
//! exists for this module to read and `None` is always false. A caller that
//! owns a shutdown flag (for example `daemon_pool`'s pool shutdown) gates on
//! it at its own boundary; this module only classifies an error that already
//! reached the caller.

use std::error::Error;

const SHUTDOWN_MARKER: &str = "cannot schedule new futures";

/// Upstream `interpreter_shutting_down(exc)`: true when an error raised by a
/// scheduling attempt says shutdown is under way.
pub fn interpreter_shutting_down(exc: Option<&dyn Error>) -> bool {
    exc.is_some_and(|err| is_shutdown_message(&err.to_string()))
}

/// Classify the error text itself. Rust scheduling failures can arrive as a
/// panic payload (see `daemon_pool::submit`) rather than an `Error`, so this
/// is the form those call sites use.
pub fn is_shutdown_message(message: &str) -> bool {
    message.to_lowercase().contains(SHUTDOWN_MARKER)
}
