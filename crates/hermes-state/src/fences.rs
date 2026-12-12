//! Authority fence counters for the persistence boundary.
//!
//! PARITY: `persistence/core/fences.py` @ a6d60ed (whole module).
//!
//! The session authority fences runtime ownership with three counters: the
//! store-wide authority epoch, the per-session mutation revision, and the
//! per-session execution generation. Each is an opaque monotonic value minted
//! by the backend: callers carry it back verbatim and never do arithmetic
//! beyond equality. A stale counter is refused with `persistence.FenceStale`.
//!
//! Upstream defines these as `NewType("...", int)` aliases, so construction is
//! unvalidated and the value is the plain int. `i64` mirrors that surface.

/// PARITY: `AuthorityEpoch = NewType("AuthorityEpoch", int)`.
///
/// Store-wide authority epoch minted by the backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct AuthorityEpoch(i64);

impl AuthorityEpoch {
    /// Carry a minted epoch verbatim (upstream `AuthorityEpoch(value)`).
    pub const fn new(value: i64) -> Self {
        Self(value)
    }

    /// The raw counter value (upstream int identity).
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// PARITY: `SessionRevision = NewType("SessionRevision", int)`.
///
/// Per-session mutation revision minted by the backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct SessionRevision(i64);

impl SessionRevision {
    /// Carry a minted revision verbatim (upstream `SessionRevision(value)`).
    pub const fn new(value: i64) -> Self {
        Self(value)
    }

    /// The raw counter value (upstream int identity).
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// PARITY: `ExecutionGeneration = NewType("ExecutionGeneration", int)`.
///
/// Per-session execution generation minted by the backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct ExecutionGeneration(i64);

impl ExecutionGeneration {
    /// Carry a minted generation verbatim (upstream
    /// `ExecutionGeneration(value)`).
    pub const fn new(value: i64) -> Self {
        Self(value)
    }

    /// The raw counter value (upstream int identity).
    pub const fn get(self) -> i64 {
        self.0
    }
}
