//! Reaped-session eviction: drop the in-memory turn slot of a route whose
//! durable row was ended while the gateway lived (#99106, the live-gateway
//! variant of #54878).
//!
//! PARITY: `gateway/run_inbound_reaped.py` @ a6d60ed (whole module).
//!
//! Upstream reaches the runner and its `SessionStore` through `getattr`, waits on
//! `SessionStore._lock` in a worker thread (`asyncio.to_thread`), and keeps the
//! verdict about the turn that held the slot before that wait. This crate does
//! not own the runner or the state store yet, so both are injected traits:
//! [`SessionStoreProbe`] is the durable-row read, [`ReapedRunner`] is the slot
//! peek / run-generation / eviction surface. The caller owns scheduling: run
//! [`evict_reaped_agent_off_loop`] off the event loop, as upstream's `await`
//! does, so a slow store read cannot stall the loop.
//!
//! Intentional divergence (typed seams): upstream's `isinstance(sid, str)`,
//! `is True` and `callable()` gates exist to stay inert against `MagicMock`
//! stores in bare Python test runners. Rust's types make those gates
//! unrepresentable; a store with the wrong shape cannot compile. A missing
//! store, an empty id, a non-true verdict and a failed read stay inert.
//!
//! Intentional divergence (return shape): upstream's functions return `None`;
//! these return `Option` / `()` over the same observable effects so callers can
//! observe the verdict without recording a mock runner.

use std::sync::Arc;

/// PARITY: the literal passed to `_hm_evict_running_agent` (upstream line 36)
/// and used by the eviction tests.
pub const REAPED_SESSION_EVICTION_REASON: &str = "reaped_session_eviction";

/// Opaque identity token: upstream compares `state is state` and
/// `state.turn.agent is agent`. Callers wrap their state/agent objects in
/// `Arc`s; pointer identity stands in for Python object identity.
pub type Identity = Arc<dyn std::any::Any + Send + Sync>;

/// The runner's in-memory turn slot at one peek (`_peek_session_state`).
/// Both handles must be stable across peeks while the slot is unchanged.
pub struct RunningSlot {
    pub state: Identity,
    pub agent: Option<Identity>,
}

/// PARITY: `SessionStore.peek_session_id` and
/// `SessionStore._is_session_ended_in_db` (the two blocking state.db reads).
/// `Err` stands in for the exceptions upstream catches at debug level.
pub trait SessionStoreProbe: Send + Sync {
    fn peek_session_id(&self, session_key: &str) -> Result<Option<String>, String>;
    fn is_session_ended_in_db(&self, session_id: &str) -> Result<bool, String>;
}

/// PARITY: the runner seams used by the module. `session_store()` is `None`
/// when the runner has no real store, which keeps the guard inert.
pub trait ReapedRunner: Send + Sync {
    fn session_store(&self) -> Option<&dyn SessionStoreProbe>;
    fn peek_session_state(&self, session_key: &str) -> Option<RunningSlot>;
    fn current_session_run_generation(&self, session_key: &str) -> u64;
    fn is_session_run_current(&self, session_key: &str, generation: u64) -> bool;
    /// PARITY: `_hm_evict_running_agent(session_key, reason)`; failures are
    /// swallowed at debug level upstream.
    fn evict_running_agent(&self, session_key: &str, reason: &str) -> Result<(), String>;
}

/// PARITY: `reaped_session_id` (upstream lines 12-26). The routed session id
/// when state.db says it is ended, else `None`. Blocks on the store; callers on
/// an event loop must invoke it in a worker.
pub fn reaped_session_id(runner: &dyn ReapedRunner, session_key: &str) -> Option<String> {
    let Some(store) = runner.session_store() else {
        return None;
    };
    let sid = match store.peek_session_id(session_key) {
        Ok(sid) => sid?,
        Err(err) => {
            log::debug!("reaped-session staleness check failed: {err}");
            return None;
        }
    };
    if sid.is_empty() {
        return None;
    }
    match store.is_session_ended_in_db(&sid) {
        Ok(true) => Some(sid),
        Ok(false) => None,
        Err(err) => {
            log::debug!("reaped-session staleness check failed: {err}");
            None
        }
    }
}

/// PARITY: `evict_if_reaped` (upstream lines 29-38). Eviction is one-shot: an
/// empty verdict is a no-op and a failed eviction is logged at debug, never
/// propagated into the inbound path.
pub fn evict_if_reaped(runner: &dyn ReapedRunner, session_key: &str, reaped_sid: Option<&str>) {
    let Some(sid) = reaped_sid.filter(|sid| !sid.is_empty()) else {
        return;
    };
    log::warn!(
        "Evicting stale _running_agents entry for {session_key} — durable session {sid} is ended (reaped) in state.db; healing routing on next message (#99106)"
    );
    if let Err(err) = runner.evict_running_agent(session_key, REAPED_SESSION_EVICTION_REASON) {
        log::debug!("reaped-session eviction failed: {err}");
    }
}

/// PARITY: `evict_reaped_agent_off_loop` (upstream lines 41-54). The check ran
/// inline on the loop and stalled it behind `SessionStore._lock` (#153063), so
/// call this from the off-loop path. A slot that changed hands during the check
/// is left alone: the verdict belongs to the turn that held it before the read.
/// Pending turns share one sentinel, so the run generation is checked too.
pub fn evict_reaped_agent_off_loop(runner: &dyn ReapedRunner, session_key: &str) {
    let Some(state) = runner.peek_session_state(session_key) else {
        return;
    };
    let Some(agent) = state.agent.clone() else {
        return;
    };
    let generation = runner.current_session_run_generation(session_key);

    let Some(sid) = reaped_session_id(runner, session_key) else {
        return;
    };

    let same_slot = runner.peek_session_state(session_key).is_some_and(|current| {
        Arc::ptr_eq(&current.state, &state.state)
            && current
                .agent
                .as_ref()
                .is_some_and(|current_agent| Arc::ptr_eq(current_agent, &agent))
    });
    if same_slot && runner.is_session_run_current(session_key, generation) {
        evict_if_reaped(runner, session_key, Some(sid.as_str()));
    }
}
