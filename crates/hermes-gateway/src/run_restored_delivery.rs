//! Candidate selection for resumed sessions, including Relay-fronted platforms.
//!
//! PARITY: `gateway/run_restored_delivery.py` @ a6d60ed (whole module, 38 LOC).
//!
//! The runner and session store are supplied as closures. `entries` owns the
//! store lock and `_ensure_loaded_locked()` call (upstream lines 15-16), so the
//! snapshot is taken under the same lock. `relay_fronts` is passed only when a
//! Relay primary adapter has a callable `fronts_platform` (upstream lines
//! 12-13); non-callable attributes behave as absent upstream and are modelled
//! as `None` here.

/// PARITY: `gateway.config.Platform.RELAY` (config.py line 265).
pub const RELAY: &str = "relay";

/// PARITY: `GatewayRunner._AUTO_RESUME_REASONS` (run.py line 3525).
pub const AUTO_RESUME_REASONS: [&str; 3] = [
    "restart_timeout",
    "shutdown_timeout",
    "restart_interrupted",
];

/// PARITY: the `origin` fields of `gateway.session.SessionEntry` used here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionOrigin {
    pub platform: String,
}

/// Minimal store snapshot needed for candidate selection. Callers map their
/// full entry to this shape and keep the rest of the entry outside this module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeEntry {
    pub session_key: String,
    pub resume_pending: bool,
    pub suspended: bool,
    pub origin: Option<SessionOrigin>,
    pub resume_reason: Option<String>,
}

/// PARITY: `runner._restart_loop_guard_config()` result (upstream line 33).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestartLoopGuardConfig {
    pub max_restarts: u32,
    pub window_seconds: u32,
    pub max_gap_seconds: u32,
}

/// Snapshot pending entries unless enumeration fails or the boot loop breaker trips.
///
/// PARITY: `resume_pending_candidates` (upstream lines 10-38). An error from
/// any injected closure has the same effect as the upstream broad `except`:
/// enumeration/fronts errors return `None`; guard errors fail open.
pub fn resume_pending_candidates<E>(
    entries: impl FnOnce() -> Result<Vec<ResumeEntry>, E>,
    platform: Option<&str>,
    relay_fronts: Option<&dyn Fn(&str) -> Result<bool, E>>,
    guard_config: impl FnOnce() -> Result<RestartLoopGuardConfig, E>,
    guard_check: impl FnOnce(RestartLoopGuardConfig) -> Result<bool, E>,
) -> Option<Vec<ResumeEntry>> {
    let snapshot = match entries() {
        Ok(snapshot) => snapshot,
        Err(_) => {
            // Upstream logs the exception text; errors may contain user
            // content, so log a fixed label only.
            log::warn!("Failed to enumerate resume-pending sessions");
            return None;
        }
    };

    let fronts = if platform == Some(RELAY) {
        relay_fronts
    } else {
        None
    };
    let mut candidates = Vec::new();
    for entry in snapshot {
        if !entry.resume_pending || entry.suspended {
            continue;
        }
        let Some(origin) = entry.origin.as_ref() else {
            continue;
        };
        let Some(reason) = entry.resume_reason.as_deref() else {
            continue;
        };
        if !AUTO_RESUME_REASONS.contains(&reason) {
            continue;
        }

        let origin_platform = origin.platform.as_str();
        let selected = match platform {
            None => true,
            Some(wanted) if origin_platform == wanted => true,
            Some(_) => match fronts {
                Some(fronts) => match fronts(origin_platform) {
                    Ok(fronted) => fronted,
                    Err(_) => {
                        log::warn!("Failed to enumerate resume-pending sessions");
                        return None;
                    }
                },
                None => false,
            },
        };
        if selected {
            candidates.push(entry);
        }
    }

    if candidates.is_empty() {
        return Some(candidates);
    }

    // Only boots with interrupted sessions count; a tripped boot still serves inbound.
    let config = match guard_config() {
        Ok(config) => config,
        Err(_) => {
            log::debug!("Restart-loop guard check skipped: config unavailable");
            return Some(candidates);
        }
    };
    match guard_check(config) {
        Ok(true) => None,
        Ok(false) => Some(candidates),
        Err(_) => {
            log::debug!("Restart-loop guard check skipped: guard failed");
            Some(candidates)
        }
    }
}
