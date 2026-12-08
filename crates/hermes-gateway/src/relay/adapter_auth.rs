//! Relay credential lifecycle for the relay adapter.
//!
//! PARITY: `gateway/relay/adapter_auth.py` @ a6d60ed (whole module, 61 LOC).
//!
//! Upstream `RelayAdapter` mixes this in: `connect()` records a retryable
//! `relay_credentials_missing` fatal when the transport refuses to dial, and a
//! one-shot monitor turns a later terminal 4401 (`auth_revoked`) into a
//! non-retryable `relay_disabled` fatal plus a best-effort notification.
//!
//! Divergence: this crate owns no async runtime, so [`start_revocation_monitor`]
//! reports whether the caller must spawn [`watch_for_revocation`] instead of
//! spawning an asyncio task itself. [`watch_for_revocation`] clears the latch
//! when it exits, so a later handshake can arm the monitor again.

use std::future::Future;
use std::time::Duration;

/// Upstream `_set_fatal_error("relay_credentials_missing", ...)` (line 28).
pub const CREDENTIALS_MISSING_CODE: &str = "relay_credentials_missing";
/// Upstream `_set_fatal_error("relay_disabled", ...)` (line 55).
pub const DISABLED_CODE: &str = "relay_disabled";
/// Exact user-facing text (upstream lines 55-56).
pub const DISABLED_MESSAGE: &str =
    "Relay disabled (opted out — recreate the instance to re-enable)";
/// Upstream `_watch_for_revocation` default poll interval.
pub const DEFAULT_POLL_INTERVAL_S: f64 = 1.0;

/// The fatal state a platform adapter publishes to status and dashboards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayFatalError {
    pub code: &'static str,
    pub message: String,
    pub retryable: bool,
}

/// Fatal state plus the one-shot monitor latch of a relay adapter.
#[derive(Debug, Default)]
pub struct RelayAuthLifecycle {
    fatal_error: Option<RelayFatalError>,
    revocation_monitor_running: bool,
}

impl RelayAuthLifecycle {
    /// PARITY: the adapter's `fatal_error_code` / `fatal_error_message` /
    /// `fatal_error_retryable` triple, published atomically.
    pub fn fatal_error(&self) -> Option<&RelayFatalError> {
        self.fatal_error.as_ref()
    }

    fn set_fatal_error(&mut self, code: &'static str, message: String, retryable: bool) {
        self.fatal_error = Some(RelayFatalError {
            code,
            message,
            retryable,
        });
    }

    /// PARITY: `_await_relay_credentials` (upstream lines 21-29): record
    /// `str(exc)` verbatim and report the connect as failed.
    pub fn await_relay_credentials(&mut self, exc_message: &str) -> bool {
        self.set_fatal_error(CREDENTIALS_MISSING_CODE, exc_message.to_owned(), true);
        false
    }

    /// PARITY: `_start_revocation_monitor` (upstream lines 31-42): a live
    /// monitor is never replaced. Returns `true` only when a new monitor must
    /// be spawned; the spawn itself belongs to the caller (see module header).
    pub fn start_revocation_monitor(&mut self) -> bool {
        if self.revocation_monitor_running {
            false
        } else {
            self.revocation_monitor_running = true;
            true
        }
    }

    /// The spawned monitor has ended; a later handshake may arm it again.
    pub fn revocation_monitor_finished(&mut self) {
        self.revocation_monitor_running = false;
    }

    pub fn revocation_monitor_running(&self) -> bool {
        self.revocation_monitor_running
    }
}

/// PARITY: `getattr(transport, "auth_revoked", False)` (upstream line 51).
pub trait RelayAuthTransport {
    fn auth_revoked(&self) -> bool;
}

/// PARITY: `_watch_for_revocation` (upstream lines 44-61). Polls until the
/// transport latches a terminal revocation, then publishes the non-retryable
/// fatal and attempts one notification. Notification failure is swallowed;
/// the fatal state stays set.
///
/// `sleep` and `notify` are supplied by the owning runtime: this crate owns no
/// async executor. Pass [`DEFAULT_POLL_INTERVAL_S`] for the upstream default.
pub async fn watch_for_revocation<S, SF, N, NF, E>(
    lifecycle: &mut RelayAuthLifecycle,
    transport: Option<&dyn RelayAuthTransport>,
    poll_interval_s: f64,
    mut sleep: S,
    notify: N,
)
where
    S: FnMut(Duration) -> SF,
    SF: Future<Output = ()>,
    N: FnOnce() -> NF,
    NF: Future<Output = Result<(), E>>,
{
    let Some(transport) = transport else {
        lifecycle.revocation_monitor_finished();
        return;
    };
    // `asyncio.sleep` yields immediately for a non-positive interval.
    let interval = if poll_interval_s.is_finite() && poll_interval_s > 0.0 {
        Duration::from_secs_f64(poll_interval_s)
    } else {
        Duration::ZERO
    };
    while !transport.auth_revoked() {
        sleep(interval).await;
    }
    log::warn!("relay credential revoked (opt-out) — marking the relay adapter disabled");
    lifecycle.set_fatal_error(DISABLED_CODE, DISABLED_MESSAGE.to_owned(), false);
    if notify().await.is_err() {
        log::debug!("relay revocation fatal-error notify failed");
    }
    lifecycle.revocation_monitor_finished();
}
