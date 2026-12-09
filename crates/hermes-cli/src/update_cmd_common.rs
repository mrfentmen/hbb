//! Shared leaf helpers for the `hermes update` modules (no Hermes
//! imports; no cycle).
//!
//! PARITY: `hermes_cli/update_cmd_common.py` @ a6d60ed (whole module).
//! The receipt module is read from `sys.modules` upstream, never
//! imported: an older updater can load this tree after the swap while
//! its own, older `update_receipt` (without these calls) stays loaded.
//! Here the receipt door is an injected seam with exactly that
//! tolerance — a door missing a method is a silent no-op.

/// The `update_receipt` door, as far as these helpers call it.
pub trait UpdateReceipt {
    /// Name an exit about to stop this update as one closed token.
    fn record_stop_reason(&self, reason: &str) -> Result<(), String>;
    /// Metrics-row variant for exits before the receipt opens
    /// (`refused` / `failed`).
    fn record_stop_without_receipt(&self, reason: &str, kind: &str) -> Result<(), String>;
}

/// Name the exit about to stop this update as one closed token.
///
/// PARITY: `_record_stop` — `without_receipt` (`refused`/`failed`) is
/// for an exit that fires before the receipt opens: a metrics row only.
/// A missing receipt module or a missing method is a no-op upstream;
/// here `None` receipt is the no-op, and a door error is logged at
/// debug, never raised into the stopping update.
pub fn record_stop(receipt: Option<&dyn UpdateReceipt>, reason: &str, without_receipt: Option<&str>) {
    let Some(receipt) = receipt else {
        return;
    };
    let result = match without_receipt {
        None => receipt.record_stop_reason(reason),
        Some(kind) => receipt.record_stop_without_receipt(reason, kind),
    };
    if let Err(error) = result {
        log::debug!("update stop reason not recorded: {error}");
    }
}

/// Run a non-critical update step; swallow failures and log at debug.
/// The updater must never die on bookkeeping (receipt, notices, cache
/// seeds).
///
/// PARITY: `_best_effort` — the closure is the step; the message is the
/// `%s`-style debug line the inline `try/except` used.
pub fn best_effort(message: &str, step: impl FnOnce() -> Result<(), String>) {
    if let Err(error) = step() {
        log::debug!("{message}: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Recorder {
        calls: RefCell<Vec<String>>,
    }

    impl UpdateReceipt for Recorder {
        fn record_stop_reason(&self, reason: &str) -> Result<(), String> {
            self.calls.borrow_mut().push(format!("reason:{reason}"));
            Ok(())
        }
        fn record_stop_without_receipt(&self, reason: &str, kind: &str) -> Result<(), String> {
            self.calls.borrow_mut().push(format!("without:{kind}:{reason}"));
            Ok(())
        }
    }

    #[test]
    fn stop_routes_to_receipt_or_metrics_variant() {
        let rec = Recorder::default();
        record_stop(Some(&rec), "lock-held", None);
        record_stop(Some(&rec), "bad-config", Some("refused"));
        assert_eq!(
            rec.calls.borrow().as_slice(),
            ["reason:lock-held", "without:refused:bad-config"]
        );
        // No receipt module loaded: upstream no-op, never a panic.
        record_stop(None, "lock-held", None);
        record_stop(None, "lock-held", Some("failed"));
    }

    #[test]
    fn best_effort_swallows_step_failures() {
        best_effort("seed cache", || Err("disk full".into()));
        best_effort("seed cache", || Ok(()));
    }
}
