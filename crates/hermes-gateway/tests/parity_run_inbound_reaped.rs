//! Parity tests for `gateway/run_inbound_reaped.py` @ a6d60ed.
//!
//! Mirrors the durable-row verdict cases in
//! `tests/gateway/test_reaped_session_recovery.py`, the eviction reason checks in
//! `tests/gateway/test_reaped_eviction_interrupts_run.py`, and the race cases in
//! `tests/gateway/test_loop_blockers_off_loop.py` and
//! `tests/gateway/test_reaper_profile_scope.py`. The runner/store seams recorded
//! here belong to the runner and state layers; this module owns the verdict.

use std::any::Any;
use std::sync::{Arc, Mutex};

use hermes_gateway::run_inbound_reaped::{
    evict_if_reaped, evict_reaped_agent_off_loop, reaped_session_id, ReapedRunner, RunningSlot,
    SessionStoreProbe, REAPED_SESSION_EVICTION_REASON,
};

type Opaque = Arc<dyn Any + Send + Sync>;
type SlotChange = Arc<dyn Fn() + Send + Sync>;
const KEY: &str = "agent:main:telegram:dm:106963";

struct SharedSlot {
    state: Opaque,
    agent: Option<Opaque>,
    generation: u64,
}

struct Store {
    peek: Mutex<Result<Option<String>, String>>,
    ended: Mutex<Result<bool, String>>,
    reads: Mutex<usize>,
    ended_reads: Mutex<usize>,
    on_peek: Option<SlotChange>,
}

impl SessionStoreProbe for Store {
    fn peek_session_id(&self, _session_key: &str) -> Result<Option<String>, String> {
        *self.reads.lock().unwrap() += 1;
        if let Some(change) = &self.on_peek {
            change();
        }
        self.peek.lock().unwrap().clone()
    }

    fn is_session_ended_in_db(&self, _session_id: &str) -> Result<bool, String> {
        *self.ended_reads.lock().unwrap() += 1;
        self.ended.lock().unwrap().clone()
    }
}

struct Runner {
    store: Option<Store>,
    slot: Arc<Mutex<Option<SharedSlot>>>,
    evictions: Mutex<Vec<(String, String)>>,
    evict_error: bool,
}

impl ReapedRunner for Runner {
    fn session_store(&self) -> Option<&dyn SessionStoreProbe> {
        self.store.as_ref().map(|store| store as &dyn SessionStoreProbe)
    }

    fn peek_session_state(&self, _session_key: &str) -> Option<RunningSlot> {
        let slot = self.slot.lock().unwrap();
        slot.as_ref().map(|slot| RunningSlot {
            state: slot.state.clone(),
            agent: slot.agent.clone(),
        })
    }

    fn current_session_run_generation(&self, _session_key: &str) -> u64 {
        self.slot
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, |slot| slot.generation)
    }

    fn is_session_run_current(&self, _session_key: &str, generation: u64) -> bool {
        // `generation == captured` models the runner's current-generation gate.
        self.slot
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|slot| slot.generation == generation)
    }

    fn evict_running_agent(&self, session_key: &str, reason: &str) -> Result<(), String> {
        self.evictions
            .lock()
            .unwrap()
            .push((session_key.to_string(), reason.to_string()));
        if self.evict_error {
            return Err("evict transport failed".to_string());
        }
        let mut slot = self.slot.lock().unwrap();
        if let Some(slot) = slot.as_mut() {
            slot.agent = None;
        }
        Ok(())
    }
}

fn runner(reaped: bool) -> Runner {
    let store = Store {
        peek: Mutex::new(Ok(Some("sid-reaped".to_string()))),
        ended: Mutex::new(Ok(reaped)),
        reads: Mutex::new(0),
        ended_reads: Mutex::new(0),
        on_peek: None,
    };
    Runner {
        store: Some(store),
        slot: Arc::new(Mutex::new(Some(SharedSlot {
            state: Arc::new(1u8),
            agent: Some(Arc::new(2u8)),
            generation: 1,
        }))),
        evictions: Mutex::new(Vec::new()),
        evict_error: false,
    }
}

fn change_on_peek(runner: &mut Runner, change: impl Fn(&mut SharedSlot) + Send + Sync + 'static) {
    let slot = Arc::clone(&runner.slot);
    runner.store.as_mut().unwrap().on_peek = Some(Arc::new(move || {
        if let Some(slot) = slot.lock().unwrap().as_mut() {
            change(slot);
        }
    }));
}

#[test]
fn reaped_id_needs_a_nonempty_peek_and_a_true_durable_verdict() {
    let live = runner(true);
    assert_eq!(reaped_session_id(&live, KEY).as_deref(), Some("sid-reaped"));
    assert_eq!(*live.store.as_ref().unwrap().reads.lock().unwrap(), 1);
    assert_eq!(*live.store.as_ref().unwrap().ended_reads.lock().unwrap(), 1);

    let not_ended = runner(false);
    assert_eq!(reaped_session_id(&not_ended, KEY), None);
    assert_eq!(*not_ended.store.as_ref().unwrap().ended_reads.lock().unwrap(), 1);

    let mut no_peek = runner(true);
    no_peek.store.as_mut().unwrap().peek = Mutex::new(Ok(None));
    assert_eq!(reaped_session_id(&no_peek, KEY), None);
    assert_eq!(*no_peek.store.as_ref().unwrap().ended_reads.lock().unwrap(), 0);

    let mut empty = runner(true);
    empty.store.as_mut().unwrap().peek = Mutex::new(Ok(Some(String::new())));
    assert_eq!(reaped_session_id(&empty, KEY), None);

    let mut no_store = runner(true);
    no_store.store = None;
    assert_eq!(reaped_session_id(&no_store, KEY), None);
}

#[test]
fn reaped_id_survives_store_failures() {
    let mut peek_failed = runner(true);
    peek_failed.store.as_mut().unwrap().peek = Mutex::new(Err("lock busy".to_string()));
    assert_eq!(reaped_session_id(&peek_failed, KEY), None);

    let mut check_failed = runner(true);
    check_failed.store.as_mut().unwrap().ended = Mutex::new(Err("db busy".to_string()));
    assert_eq!(reaped_session_id(&check_failed, KEY), None);
}

#[test]
fn evict_if_reaped_uses_the_registered_reason_only_for_a_live_verdict() {
    let quiet = runner(true);
    evict_if_reaped(&quiet, KEY, None);
    evict_if_reaped(&quiet, KEY, Some(""));
    assert!(quiet.evictions.lock().unwrap().is_empty());

    let evicted = runner(true);
    evict_if_reaped(&evicted, KEY, Some("sid-reaped"));
    assert_eq!(
        *evicted.evictions.lock().unwrap(),
        vec![(KEY.to_string(), REAPED_SESSION_EVICTION_REASON.to_string())]
    );

    let mut failed = runner(true);
    failed.evict_error = true;
    evict_if_reaped(&failed, KEY, Some("sid-reaped"));
    assert_eq!(failed.evictions.lock().unwrap().len(), 1);
}

#[test]
fn off_loop_evicts_a_stable_reaped_slot() {
    let reaped = runner(true);
    evict_reaped_agent_off_loop(&reaped, KEY);
    assert_eq!(
        *reaped.evictions.lock().unwrap(),
        vec![(KEY.to_string(), REAPED_SESSION_EVICTION_REASON.to_string())]
    );
    assert!(reaped.slot.lock().unwrap().as_ref().unwrap().agent.is_none());
}

#[test]
fn off_loop_never_reads_the_store_without_a_running_agent() {
    let mut idle = runner(true);
    idle.slot.lock().unwrap().as_mut().unwrap().agent = None;
    evict_reaped_agent_off_loop(&idle, KEY);
    assert_eq!(*idle.store.as_ref().unwrap().reads.lock().unwrap(), 0);
    assert!(idle.evictions.lock().unwrap().is_empty());

    let mut no_state = runner(true);
    *no_state.slot.lock().unwrap() = None;
    evict_reaped_agent_off_loop(&no_state, KEY);
    assert_eq!(*no_state.store.as_ref().unwrap().reads.lock().unwrap(), 0);
    assert!(no_state.evictions.lock().unwrap().is_empty());
}

#[test]
fn off_loop_leaves_a_slot_that_changed_hands_during_the_check() {
    let mut released = runner(true);
    change_on_peek(&mut released, |slot| slot.agent = None);
    evict_reaped_agent_off_loop(&released, KEY);
    assert!(released.evictions.lock().unwrap().is_empty());

    let mut replaced = runner(true);
    change_on_peek(&mut replaced, |slot| slot.agent = Some(Arc::new(9u8)));
    evict_reaped_agent_off_loop(&replaced, KEY);
    assert!(replaced.evictions.lock().unwrap().is_empty());

    let mut state_swapped = runner(true);
    change_on_peek(&mut state_swapped, |slot| slot.state = Arc::new(3u8));
    evict_reaped_agent_off_loop(&state_swapped, KEY);
    assert!(state_swapped.evictions.lock().unwrap().is_empty());

    let mut newer_generation = runner(true);
    change_on_peek(&mut newer_generation, |slot| slot.generation += 1);
    evict_reaped_agent_off_loop(&newer_generation, KEY);
    assert!(newer_generation.evictions.lock().unwrap().is_empty());
}

#[test]
fn off_loop_does_not_evict_on_a_failed_check() {
    let mut failed = runner(true);
    failed.store.as_mut().unwrap().peek = Mutex::new(Err("lock still held".to_string()));
    evict_reaped_agent_off_loop(&failed, KEY);
    assert!(failed.evictions.lock().unwrap().is_empty());
}
