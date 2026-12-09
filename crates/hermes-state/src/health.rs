//! Store health: the corruption latch and the readiness probe, answered
//! without opening, creating, migrating or repairing a store.
//!
//! PARITY: `persistence/core/health.py` @ a6d60ed (whole module).

/// The scope's latched store state: `CORRUPT` once the backend observed
/// structural damage; it never clears in-process.
///
/// PARITY: `StorageState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageState {
    Ok,
    Corrupt,
}

impl StorageState {
    /// The persisted/wire literal (`"ok"` / `"corrupt"`).
    ///
    /// PARITY: the `StorageState` enum values.
    pub const fn as_str(self) -> &'static str {
        match self {
            StorageState::Ok => "ok",
            StorageState::Corrupt => "corrupt",
        }
    }
}

/// One readiness probe.
///
/// PARITY: `StorageProbe` — `detail` is `"not initialized"` (no store
/// yet), `"corrupt"` (latched or newly found damaged), the failing
/// error's class name, or `None` when healthy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageProbe {
    pub status: ProbeStatus,
    pub detail: Option<String>,
}

/// Probe status literal (`"ok"` / `"degraded"`).
///
/// PARITY: the `status: Literal["ok", "degraded"]` field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeStatus {
    Ok,
    Degraded,
}

impl ProbeStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            ProbeStatus::Ok => "ok",
            ProbeStatus::Degraded => "degraded",
        }
    }
}

impl StorageProbe {
    /// A healthy store.
    pub fn ok() -> Self {
        StorageProbe {
            status: ProbeStatus::Ok,
            detail: None,
        }
    }

    /// No store yet: healthy, with the `"not initialized"` detail.
    pub fn not_initialized() -> Self {
        StorageProbe {
            status: ProbeStatus::Ok,
            detail: Some("not initialized".to_string()),
        }
    }

    /// Latched or newly found structural damage.
    pub fn corrupt() -> Self {
        StorageProbe {
            status: ProbeStatus::Degraded,
            detail: Some("corrupt".to_string()),
        }
    }

    /// Any other probe failure: degraded, detail is the error's class name.
    pub fn failed(class_name: impl Into<String>) -> Self {
        StorageProbe {
            status: ProbeStatus::Degraded,
            detail: Some(class_name.into()),
        }
    }
}

/// The latched-state + probe contract every persistence backend answers.
///
/// PARITY: the `StorageHealth` protocol — `storage_state()` is
/// process-local with no store access; `probe()` reads once, never
/// creates or migrates, latching structural failures as corrupt.
pub trait StorageHealth {
    fn storage_state(&self) -> StorageState;
    fn probe(&self) -> StorageProbe;
}

/// In-process corruption latch for one store scope.
///
/// PARITY: the latch behind `StorageState` — set once observed, never
/// clears in-process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CorruptionLatch {
    corrupt: bool,
}

impl CorruptionLatch {
    pub fn new() -> Self {
        Self::default()
    }

    /// Latch structural damage (idempotent; no unlatch exists upstream).
    pub fn latch_corrupt(&mut self) {
        self.corrupt = true;
    }

    pub fn state(&self) -> StorageState {
        if self.corrupt {
            StorageState::Corrupt
        } else {
            StorageState::Ok
        }
    }

    pub fn is_corrupt(&self) -> bool {
        self.corrupt
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latch_starts_ok_and_never_clears() {
        let mut latch = CorruptionLatch::new();
        assert_eq!(latch.state(), StorageState::Ok);
        assert_eq!(latch.state().as_str(), "ok");
        latch.latch_corrupt();
        latch.latch_corrupt();
        assert!(latch.is_corrupt());
        assert_eq!(latch.state().as_str(), "corrupt");
        assert_eq!(StorageProbe::corrupt().detail.as_deref(), Some("corrupt"));
        assert_eq!(StorageProbe::corrupt().status.as_str(), "degraded");
    }

    #[test]
    fn probe_shapes_match_upstream_details() {
        assert_eq!(StorageProbe::ok().detail, None);
        assert_eq!(StorageProbe::ok().status, ProbeStatus::Ok);
        assert_eq!(
            StorageProbe::not_initialized().detail.as_deref(),
            Some("not initialized")
        );
        assert_eq!(StorageProbe::not_initialized().status, ProbeStatus::Ok);
        let failed = StorageProbe::failed("OperationalError");
        assert_eq!(failed.status, ProbeStatus::Degraded);
        assert_eq!(failed.detail.as_deref(), Some("OperationalError"));
    }
}
