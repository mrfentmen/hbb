//! Backend capability declaration.
//!
//! PARITY: `persistence/core/capabilities.py` @ a6d60ed (whole module).
//! Backends advertise facts about themselves; application code branches on
//! these declared facts, never on a backend's name. Each `true` flag
//! carries the behavioral floor defined by the owning capability contract
//! (for search: what query forms and visibility rules must hold), not a
//! promise of identical scores or internals.

/// Declared facts about one assembled backend. No defaults: every assembly
/// states its capabilities explicitly.
///
/// PARITY: `PersistenceCapabilities`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersistenceCapabilities {
    pub full_text_search: bool,
    pub substring_search: bool,
    pub transactional_claims: bool,
    pub cross_process: bool,
    pub remote: bool,
    /// Committed writes survive closing and reopening the assembled backend
    /// over the same store. Declaring backends run the reopen-durability
    /// contract cases through `reopen()`; non-declaring backends (the
    /// in-memory reference) skip them via the capability gate and refuse
    /// `reopen()` with `persistence.CapabilityUnsupported`.
    pub reopen_durability: bool,
    /// The backend enforces authority epoch, session revision, and execution
    /// generation fences with the validation order defined by each authority
    /// operation, refusing stale fences with `persistence.FenceStale`.
    pub authority_fences: bool,
    /// The backend persists the fail-closed admission lifecycle
    /// (admit/claim/settle/cancel/recover/resolve-unknown with digest dedup,
    /// per-session FIFO, and unknown barriers).
    pub durable_admissions: bool,
    /// Composite mutations commit their retry receipt in the same atomic
    /// transition as the domain write (worker sequenced writes, atomic
    /// bindings); an exact duplicate replays its stored result instead of
    /// re-executing.
    pub receipted_writes: bool,
    /// The assembly offers this backend's physical admin capability
    /// (doctor, journal mode, schema repair, index optimize, VACUUM,
    /// physical backup and restore); a backend without it answers the
    /// admin doors with an unsupported result.
    pub physical_admin: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_flag_is_explicit_at_construction() {
        let caps = PersistenceCapabilities {
            full_text_search: true,
            substring_search: false,
            transactional_claims: true,
            cross_process: false,
            remote: false,
            reopen_durability: true,
            authority_fences: true,
            durable_admissions: false,
            receipted_writes: true,
            physical_admin: false,
        };
        assert!(caps.authority_fences && caps.reopen_durability);
        assert!(!caps.substring_search && !caps.physical_admin);
        let copy = caps;
        assert_eq!(copy, caps);
    }
}
