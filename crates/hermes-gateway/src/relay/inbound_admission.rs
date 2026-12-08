//! Native admission of a connector-delivered relay message.
//!
//! PARITY: `gateway/relay/inbound_admission.py` @ a6d60ed (whole module, 61 LOC).
//!
//! Admission runs off the socket reader, after any earlier admission of the same
//! chat, so one chat's deliveries still commit in arrival order while a hook may
//! await `adapter.send()` (whose `outbound_result` only that reader delivers).
//! A permanent refusal returns, so the transport ACKs the frame; any other
//! failure withholds the ACK so the connector redelivers. A parked target is
//! refused to the sender and ACKed: a withheld frame would stall the connector's
//! ordered, ack-gated buffer drain for every profile on this instance.
//!
//! LAYERING NOTE: upstream creates `asyncio.Task`s over a live adapter and
//! runner. This crate owns no event loop or `TurnRunner` yet, so the chain is a
//! deterministic driver: [`AdmissionTask::run`] executes the captured previous
//! task first (ignoring its outcome, as `asyncio.wait` does) and then admits.
//! The four collaborator calls are injected traits; concrete adapters and
//! runners implement them in the owning layer.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// PARITY: `gateway/relay/adapter.py::_PERMANENT_REFUSALS`.
pub const PERMANENT_REFUSALS: &[&str] = &[
    "permission_denied",
    "invalid_params",
    "admission_conflict",
    "profile_mismatch",
    "not_found",
];

/// PARITY: `exc.reason not in _PERMANENT_REFUSALS` (upstream line 49).
pub fn is_permanent_refusal(reason: &str) -> bool {
    PERMANENT_REFUSALS.contains(&reason)
}

/// PARITY: `(event.source.platform.value, event.source.chat_id)` (line 19).
pub type Lane = (String, String);

/// The relay frame admitted here. `consumer_reply` is upstream
/// `event._consumer_reply`: a `post_gateway_admission` plugin consumed the
/// delivery and left its reply for the caller's own reply leg.
pub struct AdmissionEvent {
    pub platform: String,
    pub chat_id: String,
    pub message_id: String,
    pub consumer_reply: Option<String>,
}

impl AdmissionEvent {
    pub fn lane(&self) -> Lane {
        (self.platform.clone(), self.chat_id.clone())
    }
}

/// A committed producer receipt (upstream's non-`None` `admit_producer` value).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Receipt;

/// Upstream failure classes that change the ACK decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionFailure {
    /// `ParkedProfileRefusal`: retryable, but ACKed and refused to the sender.
    Parked { profile: String },
    /// `AuthorityRefusal`: permanent variants are ACKed, others withhold.
    Authority { reason: String },
    /// Any other exception from `admit_producer` withholds the ACK.
    Other(String),
}

impl fmt::Display for AdmissionFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parked { profile } => write!(f, "parked profile {profile}"),
            Self::Authority { reason } => f.write_str(reason),
            Self::Other(message) => f.write_str(message),
        }
    }
}

/// What the transport does when the returned task settles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionOutcome {
    /// Committed, deliberately acknowledged, or a consumed reply dispatched.
    Acknowledged,
    /// Upstream re-raised; the connector replays the frame. Carries the failure
    /// text for the caller's diagnostics, never a logged user payload.
    Withhold(String),
}

/// The adapter's `_background_tasks`: every admission task and the reply task
/// spawned by a consumer is registered here and discarded once done.
#[derive(Default)]
pub struct BackgroundTasks(Mutex<HashSet<u64>>);

impl BackgroundTasks {
    pub fn add(&self, id: u64) {
        self.0.lock().unwrap().insert(id);
    }

    pub fn discard(&self, id: u64) {
        self.0.lock().unwrap().remove(&id);
    }

    pub fn contains(&self, id: u64) -> bool {
        self.0.lock().unwrap().contains(&id)
    }

    pub fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.lock().unwrap().is_empty()
    }
}

/// The seams upstream reaches through `adapter`, `runner` and module imports:
/// `admit_producer`, `refuse_parked_route`, `runner._session_key_for_source`
/// and `create_task(deliver_response(...))`.
pub trait RelayAdmissionHooks: Send + Sync {
    fn admit_producer(&self, event: &AdmissionEvent) -> Result<Option<Receipt>, AdmissionFailure>;
    fn refuse_parked_route(&self, event: &AdmissionEvent, profile: &str, reply_to: &str);
    fn session_key_for_source(&self, event: &AdmissionEvent) -> String;
    /// Schedule the consumed reply off the reader. The implementation registers
    /// its task id in `background` and discards it when the task finishes.
    fn spawn_deliver_response(
        &self,
        event: &AdmissionEvent,
        session_key: &str,
        reply: &str,
        background: &BackgroundTasks,
    );
}

struct Inner<H> {
    hooks: H,
    lanes: Mutex<HashMap<Lane, AdmissionTask<H>>>,
    background: BackgroundTasks,
    next_id: AtomicU64,
}

/// PARITY: `admit_relay_delivery` (upstream lines 10-25) — creates the lane
/// task, registers it, and returns it to the transport reader.
pub struct RelayAdmission<H> {
    inner: Arc<Inner<H>>,
}

impl<H: RelayAdmissionHooks> RelayAdmission<H> {
    pub fn new(hooks: H) -> Self {
        Self {
            inner: Arc::new(Inner {
                hooks,
                lanes: Mutex::new(HashMap::new()),
                background: BackgroundTasks::default(),
                next_id: AtomicU64::new(1),
            }),
        }
    }

    pub fn admit(&self, event: AdmissionEvent) -> AdmissionTask<H> {
        let lane = event.lane();
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let previous = self.inner.lanes.lock().unwrap().get(&lane).cloned();
        let task = AdmissionTask {
            inner: Arc::clone(&self.inner),
            state: Arc::new(TaskState {
                id,
                lane: lane.clone(),
                event,
                previous,
                outcome: OnceLock::new(),
            }),
        };
        self.inner.lanes.lock().unwrap().insert(lane, task.clone());
        self.inner.background.add(id);
        task
    }

    /// Live lane keys, for the caller's diagnostics. Empty once every chat's
    /// last admission has settled (upstream `_admission_lanes == {}`).
    pub fn lanes(&self) -> Vec<Lane> {
        self.inner.lanes.lock().unwrap().keys().cloned().collect()
    }

    pub fn background_tasks(&self) -> &BackgroundTasks {
        &self.inner.background
    }

    fn admit_now(&self, event: &AdmissionEvent) -> AdmissionOutcome {
        match self.inner.hooks.admit_producer(event) {
            Err(AdmissionFailure::Parked { profile }) => {
                self.inner
                    .hooks
                    .refuse_parked_route(event, &profile, &event.message_id);
                AdmissionOutcome::Acknowledged
            }
            Err(AdmissionFailure::Authority { reason }) if is_permanent_refusal(&reason) => {
                log::warn!(
                    "relay inbound refused ({reason}) for {} chat={}; acknowledged, not replayed",
                    event.platform,
                    event.chat_id
                );
                AdmissionOutcome::Acknowledged
            }
            Err(failure) => AdmissionOutcome::Withhold(failure.to_string()),
            Ok(Some(_receipt)) => AdmissionOutcome::Acknowledged,
            Ok(None) => {
                if let Some(reply) = &event.consumer_reply {
                    let key = self.inner.hooks.session_key_for_source(event);
                    self.inner.hooks.spawn_deliver_response(
                        event,
                        &key,
                        reply,
                        &self.inner.background,
                    );
                }
                AdmissionOutcome::Acknowledged
            }
        }
    }

    fn task_done(&self, id: u64, lane: &Lane) {
        {
            let mut lanes = self.inner.lanes.lock().unwrap();
            if lanes.get(lane).is_some_and(|task| task.state.id == id) {
                lanes.remove(lane);
            }
        }
        self.inner.background.discard(id);
    }
}

struct TaskState<H> {
    id: u64,
    lane: Lane,
    event: AdmissionEvent,
    previous: Option<AdmissionTask<H>>,
    outcome: OnceLock<AdmissionOutcome>,
}

/// PARITY: the `asyncio.Task` returned by `admit_relay_delivery`, driven
/// explicitly until an event loop owns the relay reader.
pub struct AdmissionTask<H> {
    inner: Arc<Inner<H>>,
    state: Arc<TaskState<H>>,
}

impl<H> Clone for AdmissionTask<H> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            state: Arc::clone(&self.state),
        }
    }
}

impl<H: RelayAdmissionHooks> AdmissionTask<H> {
    /// PARITY: `_admit_after` (upstream lines 28-32): wait on the previous
    /// task, ignore its outcome, then admit this frame.
    pub fn run(&self) -> AdmissionOutcome {
        if let Some(outcome) = self.state.outcome.get() {
            return outcome.clone();
        }
        if let Some(previous) = &self.state.previous {
            let _ = previous.run();
        }
        let outcome = self.inner.admit_now(&self.state.event);
        let _ = self.state.outcome.set(outcome.clone());
        self.inner.task_done(self.state.id, &self.state.lane);
        outcome
    }

    pub fn is_done(&self) -> bool {
        self.state.outcome.get().is_some()
    }

    pub fn id(&self) -> u64 {
        self.state.id
    }
}
