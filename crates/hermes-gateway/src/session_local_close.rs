//! The picker's view of a canonical local session its last viewer closed, as main listed it.
//!
//! PARITY: `gateway/session_local_close.py` @ a6d60ed (whole module, 39 LOC).
//!
//! Main's sidecar stamps `tui_close` (`/new`, a resume switch) and `tui_shutdown`
//! (exit) on the row it owned; pickers then listed it as resumable. The stamp
//! itself belongs to the owner's `session.detach {end_reason}` — this module
//! only decides which live rows read as closed.
//!
//! LAYERING NOTE: upstream reads `authority.sessions`, the binding receipt and
//! the store row itself. This crate has no authority/store surface yet, so those
//! three reads arrive as [`LocalSessionFacts`] (the batched live listing passes
//! the same facts upstream). The decision, including receipt invalidation and
//! Python truthiness, stays here.

/// PARITY: the `execution_state == 'idle'` literal (upstream lines 23, 33).
pub const IDLE: &str = "idle";

/// PARITY: `gateway/session_history_mount.py::_ROUTE_PREFIX`.
const HISTORY_ROUTE_PREFIX: &str = "history:";

/// The live-feed row facts read from `authority.sessions`.
///
/// PARITY: fields of `LiveSession` used by the two upstream predicates.
#[derive(Clone, Copy, Debug)]
pub struct LiveSession<'a> {
    /// Python `if live.subscribers`: a dict of viewers upstream; any non-zero
    /// count is truthy here.
    pub subscribers: usize,
    pub detached: bool,
    /// Upstream `live.source is None`.
    pub source: Option<&'a str>,
    pub route: &'a str,
}

/// PARITY: `gateway/session_history_mount.py::is_history_mount` (the check this
/// module inlines at upstream lines 25 and 35).
pub fn is_history_mount(live: &LiveSession<'_>) -> bool {
    live.source.is_none() && live.route.starts_with(HISTORY_ROUTE_PREFIX)
}

/// Verdict on facts already read: the live listings read `target_ended_at` for a
/// whole batch in one off-loop query.
///
/// PARITY: `closed_idle_unviewed` (upstream lines 20-27).
pub fn closed_idle_unviewed(
    live: Option<&LiveSession<'_>>,
    execution_state: &str,
    target_ended_at: Option<f64>,
) -> bool {
    let Some(live) = live else {
        return false;
    };
    if live.subscribers != 0 || execution_state != IDLE {
        return false;
    }
    if live.detached || is_history_mount(live) {
        return true; // an old messaging conversation or a stored one: history once no one views it
    }
    target_ended_at.is_some()
}

/// The reads `closed_and_unviewed` performs against the authority and store.
///
/// PARITY: `authority.sessions.get(session_id)`, `_local_target` (upstream
/// lines 13-17), and `row and row.ended_at` (upstream line 39). `local_target`
/// is `None` for a refused, non-local or malformed receipt; `target_ended_at`
/// is `None` when no row or no end stamp was read.
#[derive(Clone, Copy, Debug)]
pub struct LocalSessionFacts<'a> {
    pub live: Option<LiveSession<'a>>,
    pub execution_state: &'a str,
    pub local_target: Option<&'a str>,
    pub target_ended_at: Option<f64>,
}

/// A live-feed row main would list as resumable: closed, idle and with no viewer left.
///
/// PARITY: `closed_and_unviewed` (upstream lines 30-39). The gate on a falsy
/// `target` is kept before the shared verdict: an API binding, malformed
/// receipt or empty target has no row to read, so only a detached or stored
/// row can still read as closed.
pub fn closed_and_unviewed(facts: &LocalSessionFacts<'_>) -> bool {
    let target_ended_at = match facts.local_target {
        Some(target) if !target.is_empty() => facts.target_ended_at,
        _ => None,
    };
    closed_idle_unviewed(facts.live.as_ref(), facts.execution_state, target_ended_at)
}
