//! The clarify tool's whole question batch as one owner server→client request.
//!
//! PARITY: `gateway/session_clarify_batch.py` @ a6d60ed (whole module) plus
//! the batch settlement rule it shares with `approval.clarify_batch`.
//!
//! The owner emits one `clarify` request carrying all questions and blocks
//! until the viewer locks every question with `clarify.lock`, the turn is
//! interrupted, or the timeout passes. Locks are revisitable until the last
//! one; the newest answer wins. Values travel only in the viewer's frames —
//! never in logs or the withdrawal event.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

const QUESTION_KEYS: [&str; 4] = ["qid", "question", "choices", "multi_select"];
const POLL: Duration = Duration::from_millis(250);

/// Why a `clarify.lock` could not lock an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockError {
    /// No open batch has that request id (already settled or never existed).
    Expired,
    /// The question id is not part of this batch.
    UnknownQuestion,
}

#[derive(Debug)]
struct Pending {
    session_id: String,
    qids: Vec<String>,
    locked: Map<String, Value>,
    /// True when a waiter is parked on this batch; a fire-and-forget card
    /// raised by `raise_clarify` leaves no result behind when it settles.
    waiting: bool,
}

#[derive(Default)]
struct State {
    next_id: u64,
    open: HashMap<String, Pending>,
    /// Settled result reserved for a parked waiter, keyed by request id.
    settled: HashMap<String, Value>,
}

/// Process-wide table of open clarify batches and the waiters on them.
#[derive(Default)]
pub struct ClarifyBatchRegistry {
    state: Mutex<State>,
    wake: Condvar,
}

impl std::fmt::Debug for ClarifyBatchRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.state.lock().unwrap();
        f.debug_struct("ClarifyBatchRegistry")
            .field("open", &state.open.len())
            .finish_non_exhaustive()
    }
}

fn settle(locked: &Map<String, Value>, outcome: &str) -> Value {
    json!({"answers": Value::Object(locked.clone()), "outcome": outcome})
}

impl ClarifyBatchRegistry {
    fn next_id(state: &mut State) -> String {
        if state.next_id == 0 {
            let seed = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(1);
            state.next_id = seed;
        }
        state.next_id = state.next_id.wrapping_add(1);
        format!("srq-{:012x}", state.next_id)
    }

    /// Register a fire-and-forget batch (the agent-side `raise_clarify`
    /// handoff). Returns false when this session already has an open batch.
    pub fn open_batch(&self, session_id: &str, request_id: &str, qids: &[String]) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.open.values().any(|p| p.session_id == session_id) {
            return false;
        }
        state.open.insert(
            request_id.to_string(),
            Pending {
                session_id: session_id.to_string(),
                qids: qids.to_vec(),
                locked: Map::new(),
                waiting: false,
            },
        );
        true
    }

    /// Lock one answer. Revisiting a question overwrites its earlier answer;
    /// the lock that answers every question settles the batch as submitted.
    pub fn lock_answer(
        &self,
        request_id: &str,
        question_id: &str,
        answer: Option<String>,
    ) -> Result<Vec<String>, LockError> {
        let mut state = self.state.lock().unwrap();
        let batch = state.open.get_mut(request_id).ok_or(LockError::Expired)?;
        if !batch.qids.iter().any(|q| q.as_str() == question_id) {
            return Err(LockError::UnknownQuestion);
        }
        let value = answer.map_or(Value::Null, Value::String);
        batch.locked.insert(question_id.to_string(), value);
        let remaining: Vec<String> = batch
            .qids
            .iter()
            .filter(|q| !batch.locked.contains_key(q.as_str()))
            .cloned()
            .collect();
        if remaining.is_empty() {
            let waiting = batch.waiting;
            let result = settle(&batch.locked, "submitted");
            state.open.remove(request_id);
            if waiting {
                state.settled.insert(request_id.to_string(), result);
            }
            drop(state);
            self.wake.notify_all();
        }
        Ok(remaining)
    }

    /// Settle every open batch on a session with an outcome (disconnect,
    /// interrupt, cancel). Returns how many cards were closed.
    pub fn settle_session(&self, session_id: &str, outcome: &str) -> usize {
        let mut state = self.state.lock().unwrap();
        let ids: Vec<String> = state
            .open
            .iter()
            .filter(|(_, p)| p.session_id == session_id)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &ids {
            let pending = state.open.remove(id).expect("listed above");
            if pending.waiting {
                state
                    .settled
                    .insert(id.clone(), settle(&pending.locked, outcome));
            }
        }
        if !ids.is_empty() {
            drop(state);
            self.wake.notify_all();
        }
        ids.len()
    }

    /// Ask the whole batch in one frame and wait for the owner's locks.
    ///
    /// `emit` receives the `clarify` request frame and the closing
    /// `request.cancel` event. `timeout` of `None` waits until answered or
    /// cancelled. A cancelled flag denies with `outcome: cancelled`; a timeout
    /// keeps the answers locked so far and reports `timed_out`.
    pub fn ask_clarify_batch<F>(
        &self,
        session_id: &str,
        questions: &[Value],
        mut emit: F,
        timeout: Option<Duration>,
        cancelled: &AtomicBool,
    ) -> Value
    where
        F: FnMut(Value),
    {
        let wire: Vec<Value> = questions
            .iter()
            .map(|entry| {
                let obj = entry.as_object();
                QUESTION_KEYS
                    .iter()
                    .filter_map(|key| {
                        obj.and_then(|o| o.get(*key))
                            .map(|v| ((*key).to_string(), v.clone()))
                    })
                    .filter(|(_, v)| !v.is_null())
                    .collect::<Map<_, _>>()
                    .into()
            })
            .collect();
        let qids: Option<Vec<String>> = questions
            .iter()
            .map(|entry| entry.get("qid").and_then(Value::as_str).map(str::to_string))
            .collect();

        let Some(qids) = qids.filter(|ids| !ids.is_empty()) else {
            return json!({"answers": {}, "outcome": "cancelled"});
        };

        let request_id = {
            let mut state = self.state.lock().unwrap();
            let id = Self::next_id(&mut state);
            state.open.insert(
                id.clone(),
                Pending {
                    session_id: session_id.to_string(),
                    qids,
                    locked: Map::new(),
                    waiting: true,
                },
            );
            id
        };
        emit(json!({
            "jsonrpc": "2.0", "id": request_id, "method": "clarify",
            "params": {"session_id": session_id, "questions": wire},
        }));

        let deadline = timeout.map(|t| Instant::now() + t);
        let (result, reason) = loop {
            let mut state = self.state.lock().unwrap();
            if let Some(value) = state.settled.remove(&request_id) {
                break (value, "resolved");
            }
            if cancelled.load(Ordering::SeqCst) {
                let locked = state
                    .open
                    .remove(&request_id)
                    .map(|p| p.locked)
                    .unwrap_or_default();
                break (settle(&locked, "cancelled"), "interrupted");
            }
            let now = Instant::now();
            if deadline.is_some_and(|d| now >= d) {
                let locked = state
                    .open
                    .remove(&request_id)
                    .map(|p| p.locked)
                    .unwrap_or_default();
                break (settle(&locked, "timed_out"), "timeout");
            }
            let wait = deadline
                .map(|d| d.saturating_duration_since(now).min(POLL))
                .unwrap_or(POLL);
            let (guard, _) = self.wake.wait_timeout(state, wait).unwrap();
            state = guard;
        };

        // Withdraw the card everywhere. No answer rides the cancellation.
        emit(json!({
            "jsonrpc": "2.0", "method": "event",
            "params": {
                "type": "request.cancel", "session_id": session_id,
                "payload": {"id": request_id, "method": "clarify", "reason": reason},
            },
        }));
        result
    }
}
