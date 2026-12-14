//! Parity tests for `gateway/relay/inbound_admission.py` @ a6d60ed.
//!
//! Upstream evidence: `tests/gateway/test_pre_gateway_dispatch_relay_reader.py`
//! (one chat admits in arrival order, other chats do not wait, lanes drain to
//! `{}`), `tests/gateway/relay/test_relay_native_turn_lifecycle.py` (a queued
//! delivery is only acknowledged when it starts), and
//! `gateway/relay/adapter.py::_PERMANENT_REFUSALS` / `parked_route_refusal.py`
//! for the refusal split. The collaborator seams are recorded here; concrete
//! delivery stays in the adapter and runner layers.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use hermes_gateway::relay::inbound_admission::{
    AdmissionEvent, AdmissionFailure, AdmissionOutcome, BackgroundTasks, Receipt, RelayAdmission,
    RelayAdmissionHooks, PERMANENT_REFUSALS,
};

#[derive(Clone)]
struct Recorder {
    calls: Arc<Mutex<Vec<String>>>,
    results: Arc<Mutex<VecDeque<Result<Option<Receipt>, AdmissionFailure>>>>,
    replies: Arc<Mutex<Vec<(String, String)>>>,
    task_ids: Arc<Mutex<Vec<u64>>>,
    next_id: Arc<AtomicU64>,
}

impl Default for Recorder {
    fn default() -> Self {
        Self {
            calls: Arc::new(Mutex::new(Vec::new())),
            results: Arc::new(Mutex::new(VecDeque::new())),
            replies: Arc::new(Mutex::new(Vec::new())),
            task_ids: Arc::new(Mutex::new(Vec::new())),
            // Separate id space from the admission tasks so the reply task's
            // registration is visible after the admission task is discarded.
            next_id: Arc::new(AtomicU64::new(1000)),
        }
    }
}

impl Recorder {
    fn push_result(&self, result: Result<Option<Receipt>, AdmissionFailure>) {
        self.results.lock().unwrap().push_back(result);
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn replies(&self) -> Vec<(String, String)> {
        self.replies.lock().unwrap().clone()
    }

    fn task_ids(&self) -> Vec<u64> {
        self.task_ids.lock().unwrap().clone()
    }
}

impl RelayAdmissionHooks for Recorder {
    fn admit_producer(&self, event: &AdmissionEvent) -> Result<Option<Receipt>, AdmissionFailure> {
        self.calls.lock().unwrap().push(event.message_id.clone());
        self.results
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(Some(Receipt)))
    }

    fn refuse_parked_route(&self, _event: &AdmissionEvent, profile: &str, reply_to: &str) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("parked:{profile}:{reply_to}"));
    }

    fn session_key_for_source(&self, event: &AdmissionEvent) -> String {
        format!("key:{}:{}", event.platform, event.chat_id)
    }

    fn spawn_deliver_response(
        &self,
        _event: &AdmissionEvent,
        session_key: &str,
        reply: &str,
        background: &BackgroundTasks,
    ) {
        self.replies
            .lock()
            .unwrap()
            .push((session_key.to_string(), reply.to_string()));
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        background.add(id);
        self.task_ids.lock().unwrap().push(id);
    }
}

fn event(
    platform: &str,
    chat_id: &str,
    message_id: &str,
    consumer_reply: Option<&str>,
) -> AdmissionEvent {
    AdmissionEvent {
        platform: platform.to_string(),
        chat_id: chat_id.to_string(),
        message_id: message_id.to_string(),
        consumer_reply: consumer_reply.map(str::to_string),
    }
}

#[test]
fn one_chat_admits_in_arrival_order_without_blocking_another_chat() {
    let hooks = Recorder::default();
    let admission = RelayAdmission::new(hooks.clone());

    let a1 = admission.admit(event("telegram", "chat-a", "a1", None));
    let a2 = admission.admit(event("telegram", "chat-a", "a2", None));
    let b1 = admission.admit(event("slack", "chat-b", "b1", None));
    assert_eq!(admission.lanes().len(), 2);
    assert_eq!(admission.background_tasks().len(), 3);

    // Running the second task first still commits its predecessor first; the
    // other chat's lane is independent.
    assert_eq!(b1.run(), AdmissionOutcome::Acknowledged);
    assert_eq!(a2.run(), AdmissionOutcome::Acknowledged);
    assert_eq!(hooks.calls(), vec!["b1", "a1", "a2"]);
    assert!(a1.is_done() && a2.is_done() && b1.is_done());
    assert!(admission.lanes().is_empty());
    assert!(admission.background_tasks().is_empty());

    // Re-running a settled task is a no-op, like awaiting a done asyncio.Task.
    assert_eq!(a2.run(), AdmissionOutcome::Acknowledged);
    assert_eq!(hooks.calls(), vec!["b1", "a1", "a2"]);
}

#[test]
fn lane_key_includes_the_platform() {
    let hooks = Recorder::default();
    let admission = RelayAdmission::new(hooks.clone());

    let telegram = admission.admit(event("telegram", "chat-a", "t1", None));
    let slack = admission.admit(event("slack", "chat-a", "s1", None));
    assert_eq!(admission.lanes().len(), 2);

    assert_eq!(slack.run(), AdmissionOutcome::Acknowledged);
    assert_eq!(hooks.calls(), vec!["s1"]);
    assert_eq!(telegram.run(), AdmissionOutcome::Acknowledged);
    assert_eq!(hooks.calls(), vec!["s1", "t1"]);
}

#[test]
fn permanent_authority_refusals_are_acknowledged_and_not_replayed() {
    for reason in PERMANENT_REFUSALS {
        let hooks = Recorder::default();
        hooks.push_result(Err(AdmissionFailure::Authority {
            reason: (*reason).to_string(),
        }));
        let admission = RelayAdmission::new(hooks.clone());
        let task = admission.admit(event("telegram", "chat-a", "m1", None));

        assert_eq!(task.run(), AdmissionOutcome::Acknowledged, "{reason}");
        assert_eq!(hooks.calls(), vec!["m1"], "{reason}");
        assert!(hooks.replies().is_empty(), "{reason}");
        assert!(admission.background_tasks().is_empty(), "{reason}");
    }
}

#[test]
fn retryable_failures_withhold_the_ack() {
    for (failure, text) in [
        (
            AdmissionFailure::Authority {
                reason: "session_busy".to_string(),
            },
            "session_busy",
        ),
        (
            AdmissionFailure::Other("disk I/O error".to_string()),
            "disk I/O error",
        ),
    ] {
        let hooks = Recorder::default();
        hooks.push_result(Err(failure));
        let admission = RelayAdmission::new(hooks.clone());
        let task = admission.admit(event("telegram", "chat-a", "m1", None));

        assert_eq!(
            task.run(),
            AdmissionOutcome::Withhold(text.to_string()),
            "{text}"
        );
        assert_eq!(hooks.calls(), vec!["m1"], "{text}");
        assert!(hooks.replies().is_empty(), "{text}");
    }
}

#[test]
fn a_parked_route_is_refused_to_the_sender_and_acknowledged() {
    let hooks = Recorder::default();
    hooks.push_result(Err(AdmissionFailure::Parked {
        profile: "work".to_string(),
    }));
    let admission = RelayAdmission::new(hooks.clone());
    let task = admission.admit(event("telegram", "chat-a", "m1", None));

    assert_eq!(task.run(), AdmissionOutcome::Acknowledged);
    assert_eq!(hooks.calls(), vec!["m1", "parked:work:m1"]);
    assert!(hooks.replies().is_empty());
}

#[test]
fn a_consumed_delivery_dispatches_its_reply_off_the_reader() {
    let hooks = Recorder::default();
    hooks.push_result(Ok(None));
    let admission = RelayAdmission::new(hooks.clone());
    let task = admission.admit(event("telegram", "chat-a", "m1", Some("one moment")));

    assert_eq!(task.run(), AdmissionOutcome::Acknowledged);
    assert_eq!(
        hooks.replies(),
        vec![("key:telegram:chat-a".to_string(), "one moment".to_string())]
    );
    let ids = hooks.task_ids();
    assert_eq!(ids.len(), 1);
    assert!(admission.background_tasks().contains(ids[0]));
    admission.background_tasks().discard(ids[0]);
    assert!(!admission.background_tasks().contains(ids[0]));
}

#[test]
fn a_committed_receipt_or_a_replyless_skip_dispatches_nothing() {
    for (result, reply) in [(Ok(Some(Receipt)), Some("ignored")), (Ok(None), None)] {
        let hooks = Recorder::default();
        hooks.push_result(result);
        let admission = RelayAdmission::new(hooks.clone());
        let task = admission.admit(event("telegram", "chat-a", "m1", reply));

        assert_eq!(task.run(), AdmissionOutcome::Acknowledged);
        assert!(hooks.replies().is_empty());
        assert!(hooks.task_ids().is_empty());
    }
}

#[test]
fn a_previous_failure_does_not_stop_the_next_delivery() {
    let hooks = Recorder::default();
    hooks.push_result(Err(AdmissionFailure::Other("boom".to_string())));
    hooks.push_result(Ok(Some(Receipt)));
    let admission = RelayAdmission::new(hooks.clone());

    let first = admission.admit(event("telegram", "chat-a", "m1", None));
    let second = admission.admit(event("telegram", "chat-a", "m2", None));
    assert_eq!(second.run(), AdmissionOutcome::Acknowledged);
    assert_eq!(first.run(), AdmissionOutcome::Withhold("boom".to_string()));
    assert_eq!(hooks.calls(), vec!["m1", "m2"]);
    assert!(admission.lanes().is_empty());
}
