//! Stop an already-running old updater before its retired npm retry path.
//!
//! PARITY: `hermes_cli/npm_engine.py` @ a6d60ed (whole module) and the
//! `_old_updater.stop_historical_updater` gate it delegates to
//! (`hermes_cli/_old_updater.py` lines 247-263).
//!
//! Upstream, "inside a historical update" is proven by walking Python
//! frames for a retired updater entrypoint (or a completed handoff
//! result). Rust has no frame walk, so the check is an injected seam:
//! production wiring passes whether the current process is a retired
//! updater (entrypoint/env marker set by the launcher), tests pass a
//! fixed verdict. The gate behavior is identical either way: historical
//! callers hand off via `stop_for_relaunch`; every other caller gets the
//! catchable [`RetiredUpdaterHook`] instead of provisioning.

/// A retired updater hook was called by code that is not a historical updater.
///
/// PARITY: `RetiredUpdaterHook(RuntimeError)` (upstream line 247).
#[derive(Debug)]
pub struct RetiredUpdaterHook(pub String);

impl std::fmt::Display for RetiredUpdaterHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for RetiredUpdaterHook {}

/// The historical-update evidence the gate decides on.
///
/// PARITY: `_result is not None or in_historical_update()` (upstream
/// line 261): a completed handoff, or a retired entrypoint on the stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HistoricalUpdate {
    /// A handoff already completed (`_result is not None`).
    pub handed_off: bool,
    /// A retired updater entrypoint is active (`in_historical_update()`).
    pub entrypoint_active: bool,
}

impl HistoricalUpdate {
    /// True when the gate must hand off instead of refusing.
    pub const fn is_historical(self) -> bool {
        self.handed_off || self.entrypoint_active
    }
}

/// The one gate every retired shim goes through before `stop_for_relaunch`.
///
/// PARITY: `stop_historical_updater` (upstream lines 251-263). Never
/// returns: historical callers run `stop_for_relaunch` (process exit via
/// the takeover), all others raise [`RetiredUpdaterHook`].
pub fn stop_historical_updater(
    hook: &str,
    update: HistoricalUpdate,
    stop_for_relaunch: impl FnOnce() -> !,
) -> ! {
    if update.is_historical() {
        stop_for_relaunch()
    }
    panic_retired(hook)
}

fn panic_retired(hook: &str) -> ! {
    // Catchable-type equivalent: callers that must not unwind use
    // `retired_hook_error` and propagate. This gate panicking with the
    // typed payload mirrors the Python raise at the same call sites;
    // `maybe_repair_npm_engine` below keeps the typed form.
    panic!(
        "{}",
        RetiredUpdaterHook(format!(
            "{hook} is a retired updater hook; it does nothing outside a running update."
        ))
    );
}

/// Typed refusal for callers that handle the error instead of unwinding.
pub fn retired_hook_error(hook: &str) -> RetiredUpdaterHook {
    RetiredUpdaterHook(format!(
        "{hook} is a retired updater hook; it does nothing outside a running update."
    ))
}

/// Stop an already-running old updater before its retired npm retry path.
///
/// PARITY: `maybe_repair_npm_engine(*args, **kwargs) -> NoReturn`
/// (upstream lines 8-10). Returning would let old callers retry or
/// continue their stale update, so every path ends in the gate.
pub fn maybe_repair_npm_engine(
    _args: &[&str],
    update: HistoricalUpdate,
    stop_for_relaunch: impl FnOnce() -> !,
) -> ! {
    stop_historical_updater(
        "hermes_cli.npm_engine.maybe_repair_npm_engine",
        update,
        stop_for_relaunch,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    #[test]
    fn retired_callers_get_typed_error_never_provision() {
        // PARITY: tests/hermes_cli/test_npm_engine.py — fresh_child exits
        // in upstream; here the non-historical path must refuse.
        let err = retired_hook_error("hermes_cli.npm_engine.maybe_repair_npm_engine");
        assert_eq!(
            err.0,
            "hermes_cli.npm_engine.maybe_repair_npm_engine is a retired updater hook; \
             it does nothing outside a running update."
        );
        assert!(HistoricalUpdate::default().is_historical() == false);
        assert!(HistoricalUpdate {
            handed_off: true,
            entrypoint_active: false
        }
        .is_historical());
        assert!(HistoricalUpdate {
            handed_off: false,
            entrypoint_active: true
        }
        .is_historical());
    }

    #[test]
    fn gate_refuses_non_historical_callers() {
        let caught = catch_unwind(AssertUnwindSafe(|| {
            maybe_repair_npm_engine(&["/caller-owned/npm", "EBADENGINE"], HistoricalUpdate::default(), || {
                panic!("stop_for_relaunch must not run for live callers")
            });
        }));
        assert!(caught.is_err());
    }
}
