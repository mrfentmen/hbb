//! Host-gateway cleanup after a confirmed stop: the rendezvous record and the
//! memoized probe.
//!
//! PARITY: `hermes_cli/gateway_host_record.py` @ a6d60ed. PORT SEAM: the
//! gateway imports become optional callbacks; a missing callback models the
//! source's `ImportError` arm, and an `Err` models any raised exception.

/// The gateway role passed to the host rendezvous store.
pub const ROLE_GATEWAY: &str = "gateway";

/// Drop the host rendezvous record once its owner is provably gone.
///
/// Returns `false` when the seam is missing or the retraction fails, matching
/// the source's fail-open debug log.
pub fn discard_dead_host_record<F>(discard: Option<F>) -> bool
where
    F: FnOnce(&str) -> Result<bool, String>,
{
    let Some(discard) = discard else {
        log::debug!("Host record retraction failed: gateway seam not installed");
        return false;
    };
    match discard(ROLE_GATEWAY) {
        Ok(discarded) => discarded,
        Err(error) => {
            log::debug!("Host record retraction failed: {error}");
            false
        }
    }
}

/// Drop the memoized host-gateway probe after a stop, before a restart starts
/// a new one.
pub fn forget_host_gateway_probe<F>(invalidate: Option<F>)
where
    F: FnOnce() -> Result<(), String>,
{
    let Some(invalidate) = invalidate else {
        log::debug!("Host gateway probe invalidation failed: gateway seam not installed");
        return;
    };
    if let Err(error) = invalidate() {
        log::debug!("Host gateway probe invalidation failed: {error}");
    }
}
