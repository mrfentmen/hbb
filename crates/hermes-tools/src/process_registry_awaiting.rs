//! Whether a background process still has a completion notice on its way to
//! the agent that spawned it.
//!
//! PARITY: `agent/completion_notices/awaiting.py` @ `a6d60ed` (124 LOC,
//! reached through the `tools/process_registry_awaiting.py` shim, which only
//! forwards imports and `run_module`). Ports the decision predicates; the
//! queue mechanics stay with the registry owner.
//!
//! A notice is pending from the moment its process can produce it until a
//! consumer finishes routing it:
//! 1. a notifying process is still running;
//! 2. its exit is recorded but the completion is not yet published (the
//!    registry keeps such entries out of pruning);
//! 3. the event sits in the completion queue;
//! 4. a consumer dequeued it and is still routing it (an in-flight hold,
//!    taken atomically with the dequeue and released after routing).
//!
//! SEAMS (documented, OpenCode-1 owns the process registry):
//! * Queue movement (`take_ready` dequeue, `drained_for` requeue, shutdown
//!   drain) and the queue mutex live with the registry owner; [`InFlightHolds`]
//!   carries only the hold counts, keyed the same way (`owner_task_id`).
//! * Delegation copy-held marks (`mark_copy_held` / `unmark_copy_held`) belong
//!   to the delegation runtime; the caller applies them alongside
//!   [`InFlightHolds::take`] / [`release`](InFlightHolds::release).
//! * Upstream state 1 reads liveness through `_any_running`, which refreshes
//!   checkpoint-recovered entries first. The caller runs that refresh and
//!   passes post-refresh liveness in [`ProcessView::running`].

use std::collections::HashMap;
use std::sync::Mutex;

/// Minimal view of one process-registry entry. Field mapping to upstream
/// attribute reads: `owner_task_id`, `notify_on_complete`, `watch_patterns`
/// (non-empty), `_watch_disabled`, `exited`, `_completion_event.is_set()`
/// (as `completion_published`), and post-refresh liveness (`running`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessView {
    /// Raw spawning owner id; the same field agent close kills by.
    pub owner_task_id: String,
    pub notify_on_complete: bool,
    pub has_watch_patterns: bool,
    pub watch_disabled: bool,
    pub exited: bool,
    /// Whether the completion event was published (`_completion_event` set).
    pub completion_published: bool,
    /// Post-refresh liveness (upstream `_any_running` predicate input).
    pub running: bool,
}

impl ProcessView {
    /// A live entry that can still produce a notice.
    pub fn live(owner: &str, notify_on_complete: bool) -> Self {
        Self {
            owner_task_id: owner.to_string(),
            notify_on_complete,
            has_watch_patterns: false,
            watch_disabled: false,
            exited: false,
            completion_published: false,
            running: true,
        }
    }
}

/// Upstream `_notifies`: notify flag, or active (non-disabled) watch patterns.
pub fn notifies(entry: &ProcessView) -> bool {
    entry.notify_on_complete || (entry.has_watch_patterns && !entry.watch_disabled)
}

/// Upstream `retained_for_delivery`: a finished entry whose completion is not
/// yet published. Pruning it would erase the only record that a notice is
/// coming, so the registry keeps it until publication.
pub fn retained_for_delivery(finish_claimed: bool, completion_published: bool) -> bool {
    finish_claimed && !completion_published
}

/// Owner ids dequeued-but-unrouted, with take/release counts. Mirrors the
/// upstream `_in_flight` counter plus `_adjust` (empty owners ignored, counts
/// removed at zero). Lock order note: upstream always takes this after the
/// queue mutex, never before.
#[derive(Debug, Default)]
pub struct InFlightHolds {
    counts: Mutex<HashMap<String, usize>>,
}

impl InFlightHolds {
    pub fn new() -> Self {
        Self::default()
    }

    /// Hold one routing slot per non-empty owner (upstream `take_ready` hold).
    pub fn take(&self, owner_ids: impl IntoIterator<Item = impl AsRef<str>>) {
        self.adjust(owner_ids, 1);
    }

    /// End the hold after routing returns (upstream `release`).
    pub fn release(&self, owner_ids: impl IntoIterator<Item = impl AsRef<str>>) {
        self.adjust(owner_ids, -1);
    }

    /// Whether `owner` currently has any held (in-flight) event.
    pub fn is_held(&self, owner: &str) -> bool {
        self.counts.lock().unwrap().get(owner).is_some_and(|&n| n > 0)
    }

    fn adjust(&self, owner_ids: impl IntoIterator<Item = impl AsRef<str>>, delta: i64) {
        let mut counts = self.counts.lock().unwrap();
        for id in owner_ids {
            let owner = id.as_ref();
            if owner.is_empty() {
                continue;
            }
            let next = counts.get(owner).copied().unwrap_or(0) as i64 + delta;
            if next <= 0 {
                counts.remove(owner);
            } else {
                counts.insert(owner.to_string(), next as usize);
            }
        }
    }
}

/// Upstream `awaits_notification`: whether a process spawned by one of
/// `owner_task_ids` still has a notice on its way. Keyed on the raw spawning
/// owner, so it survives compression rotating the session key.
///
/// State 1 uses [`notifies`] (notify flag or active watches); state 2 checks
/// `notify_on_complete` only, matching upstream (watch-only exits publish no
/// completion event). States 3 and 4 read the queued owner ids and the
/// in-flight holds together, as upstream does under one mutex.
pub fn awaits_notification(
    entries: &[ProcessView],
    queued_owner_ids: &[&str],
    holds: &InFlightHolds,
    owner_task_ids: &[&str],
) -> bool {
    let owners: Vec<&str> = owner_task_ids
        .iter()
        .copied()
        .filter(|o| !o.is_empty())
        .collect();
    if owners.is_empty() {
        return false;
    }
    let owned = |id: &str| owners.contains(&id);
    // (1) Running: a notifying process owned by one of the owners.
    if entries
        .iter()
        .any(|e| e.running && owned(&e.owner_task_id) && notifies(e))
    {
        return true;
    }
    // (2) Exit recorded, completion not yet published.
    if entries.iter().any(|e| {
        owned(&e.owner_task_id)
            && e.notify_on_complete
            && e.exited
            && !e.completion_published
    }) {
        return true;
    }
    // (4) In flight, then (3) queued — read together, as upstream does.
    if owners.iter().any(|o| holds.is_held(o)) {
        return true;
    }
    queued_owner_ids.iter().any(|id| owned(id))
}

/// Split drained events into owned (`mine`) and foreign, mirroring
/// `drained_for`: the caller requeues the foreign ones and routes the owned
/// ones, keeping every dequeued event held until routing returns.
pub fn partition_mine<T>(events: Vec<T>, owns: impl Fn(&T) -> bool) -> (Vec<T>, Vec<T>) {
    let mut mine = Vec::new();
    let mut foreign = Vec::new();
    for evt in events {
        if owns(&evt) {
            mine.push(evt);
        } else {
            foreign.push(evt);
        }
    }
    (mine, foreign)
}
