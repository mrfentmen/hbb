//! Credential rotation recovery for live agent sessions.
//!
//! PARITY: `agent/agent_runtime_credentials.py` @ a6d60ed (whole module,
//! lines 1-32). Upstream is a single helper called from
//! `agent/agent_runtime_helpers.py` lines 949-950 on the per-turn
//! `restore_primary_runtime` path.
//!
//! Moves a live session back onto the credential a quota bench rotated it
//! off, once the bench lifts. New sessions already do this through `select()`;
//! without it a long-lived (gateway) session keeps billing the fallback for
//! its whole life (#114501). Credential-only: the model/base_url/compressor
//! restore stays gated on `_fallback_activated` and is not this module's job.
//!
//! Seam (matching the crate's other dependency-safe ports): the live agent
//! object becomes explicit inputs, and the two effects the source performs on
//! it — `pool.reclaim(revert_id, model=...)` and `agent._swap_credential(entry)`
//! — arrive as closures. The flag writes stay with the caller: [`RevertOutcome`]
//! says whether `_credential_pool_revert_id` is cleared, kept, or was never
//! set, exactly mirroring which upstream branches reach line 32.

/// What upstream's `pool.reclaim(revert_id, model=...)` returned.
///
/// PARITY: upstream line 21: [`ReclaimOutcome::Reclaimed`] is a reclaimed
/// entry; [`ReclaimOutcome::CoolingDown`] is "still cooling down; check again
/// next turn" (line 26); [`ReclaimOutcome::Failed`] is the `except Exception`
/// branch (lines 22-24).
pub enum ReclaimOutcome {
    /// The benched credential is available again. Only `id`/`label` travel
    /// here — never the access token (upstream logs id and label, lines 28-31).
    Reclaimed {
        id: Option<String>,
        label: Option<String>,
    },
    /// `reclaim` returned `None`: entry still cooling down.
    CoolingDown,
    /// `reclaim` raised: message is the exception text for the warning log.
    Failed(String),
}

/// What upstream's `agent._swap_credential(entry)` returned.
///
/// Upstream counts everything except an exact `False` as a swap (line 27,
/// `is not False`); the typed bool mirrors the refusing arm.
#[derive(Debug, PartialEq, Eq)]
pub enum SwapOutcome {
    /// Session now bills the reverted credential.
    Swapped,
    /// `_swap_credential` returned `False`.
    Refused,
}

/// The upstream control-flow verdict, including the flag effect.
#[derive(Debug, PartialEq, Eq)]
pub enum RevertOutcome {
    /// No `_credential_pool_revert_id` (falsy): nothing to do; flag untouched
    /// (upstream lines 14-15).
    NothingToDo,
    /// Pool missing, or the session is already on the revert entry: flag
    /// cleared, no reclaim (upstream lines 16-19).
    AlreadyOnRevertEntry,
    /// `reclaim` raised: warning logged, flag kept so the next turn retries
    /// the check (upstream lines 22-24).
    ReclaimFailed,
    /// `reclaim` returned `None`: still cooling down; flag kept, check again
    /// next turn (upstream lines 25-26).
    CoolingDown,
    /// Swap happened: info logged, flag cleared (upstream lines 27-32).
    Reverted,
    /// Swap refused (`False`): no info log, flag still cleared (upstream
    /// lines 27 + 32 — the clear is unconditional once reclaim succeeded).
    SwapRefused,
}

/// Move a live session back onto the credential a quota bench rotated it off.
///
/// PARITY: `_revert_credential_rotation` (upstream lines 8-32), branch for
/// branch. `reclaim` receives `(revert_id, model)`; `swap` receives the
/// reclaimed entry's `(id, label)` and returns whether the session took it.
///
/// Logs mirror the source: a warning on reclaim failure ("Credential revert
/// check failed: ...") and an info on success ("Credential {id} ({label})
/// available again — reverted pool rotation"). Entries carry id/label only,
/// so no credential material can reach the log line.
pub fn revert_credential_rotation(
    revert_id: Option<&str>,
    pool_present: bool,
    current_entry_id: Option<&str>,
    model: Option<&str>,
    reclaim: impl FnOnce(&str, Option<&str>) -> ReclaimOutcome,
    swap: impl FnOnce(Option<&str>, Option<&str>) -> SwapOutcome,
) -> RevertOutcome {
    // `if not revert_id` (upstream lines 13-15): `None` and `""` are falsy;
    // a whitespace-only id is truthy and kept.
    let Some(revert_id) = revert_id.filter(|id| !id.is_empty()) else {
        return RevertOutcome::NothingToDo;
    };
    // Upstream lines 16-19: no pool, or already billing the revert entry.
    if !pool_present || current_entry_id == Some(revert_id) {
        return RevertOutcome::AlreadyOnRevertEntry;
    }
    // Upstream lines 20-26: ask the pool once; failure keeps the flag for the
    // next turn, cooldown keeps it too.
    let (id, label) = match reclaim(revert_id, model) {
        ReclaimOutcome::Failed(exc) => {
            log::warn!("Credential revert check failed: {exc}");
            return RevertOutcome::ReclaimFailed;
        }
        ReclaimOutcome::CoolingDown => return RevertOutcome::CoolingDown,
        ReclaimOutcome::Reclaimed { id, label } => (id, label),
    };
    // Upstream lines 27-32: swap, log on success, clear the flag either way.
    if swap(id.as_deref(), label.as_deref()) == SwapOutcome::Swapped {
        log::info!(
            "Credential {} ({}) available again — reverted pool rotation",
            id.as_deref().unwrap_or("?"),
            label.as_deref().unwrap_or("?"),
        );
        return RevertOutcome::Reverted;
    }
    RevertOutcome::SwapRefused
}
