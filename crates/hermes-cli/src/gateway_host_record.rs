//! Host-gateway cleanup after a confirmed stop: the rendezvous record
//! and the memoized probe.
//!
//! PARITY: `hermes_cli/gateway_host_record.py` @ a6d60ed (whole
//! module). Both doors (`gateway.host_rendezvous`,
//! `gateway.host_attach`) belong to the gateway lane; they enter as
//! injected seams. The contract here is the failure posture: a cleanup
//! failure never escapes — it logs and reports `false` / no-op.

/// Drop the host rendezvous record once its owner is provably gone
/// (after a confirmed stop).
///
/// PARITY: `_discard_dead_host_record` — `True` when the discard ran,
/// `False` on any failure (logged at debug, never raised).
pub fn discard_dead_host_record(discard: &dyn Fn() -> Result<bool, String>) -> bool {
    match discard() {
        Ok(discarded) => discarded,
        Err(error) => {
            log::debug!("Host record retraction failed: {error}");
            false
        }
    }
}

/// Drop the memoized host-gateway probe after a stop, before the
/// restart starts a new one. The probe is cached for
/// `HOST_GATEWAY_CACHE_TTL_S` and a stop finishes well inside it, so
/// the in-process `run_gateway` read "PID <stopped> serves this
/// profile", printed "nothing to start" and exited 0 with no gateway
/// running.
///
/// PARITY: `_forget_host_gateway_probe` — invalidation is best-effort;
/// a failure logs and is swallowed.
pub fn forget_host_gateway_probe(invalidate: &dyn Fn() -> Result<(), String>) {
    if let Err(error) = invalidate() {
        log::debug!("Host gateway probe invalidation failed: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discard_reports_verdict_and_swallows_failure() {
        assert!(discard_dead_host_record(&|| Ok(true)));
        assert!(!discard_dead_host_record(&|| Ok(false)));
        assert!(!discard_dead_host_record(&|| Err("boom".into())));
    }

    #[test]
    fn forget_probe_never_panics_on_failure() {
        forget_host_gateway_probe(&|| Ok(()));
        forget_host_gateway_probe(&|| Err("no cache".into()));
    }
}
