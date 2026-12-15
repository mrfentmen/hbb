//! Port of `plugins/platforms/matrix/voice_mention.py` (pinned `a6d60ed`).
//!
//! Unmentioned MSC3245 voice messages are parked until the same sender sends a
//! bare @mention in the same room. The Rust API keeps the upstream state
//! machine: arrival sequence numbers, a claim floor for late voices, a bounded
//! claim window, and a bounded per-sender queue. A clock seam allows
//! deterministic tests; production uses a process-wide monotonic clock.
//!
//! Divergence: Python's `asyncio.Event` wait becomes a bounded blocking
//! `settle` over `AtomicBool` gates; the observable contract (return once all
//! in-flight gates are released, or after the timeout) is unchanged.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

/// How long a parked voice can be claimed after it arrived.
pub const CLAIM_WINDOW_SECONDS: f64 = 120.0;
/// Upper bound on waiting for a same-batch voice to finish gating.
pub const SETTLE_TIMEOUT_SECONDS: f64 = 5.0;
/// Voices a sender can have parked per room at once.
pub const MAX_PARKED_PER_SENDER: usize = 4;

type Key = (String, String);
type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

fn monotonic_seconds() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START
        .get_or_init(Instant::now)
        .elapsed()
        .as_secs_f64()
}

/// The single MSC3245 voice-message marker check.
pub fn has_voice_marker(content: &Value) -> bool {
    content
        .get("org.matrix.msc3245.voice")
        .is_some_and(|value| !value.is_null())
}

/// True only for an `m.audio` message carrying the MSC3245 marker.
pub fn is_voice_event(content: &Value) -> bool {
    content.get("msgtype").and_then(Value::as_str) == Some("m.audio") && has_voice_marker(content)
}

/// One in-flight voice gate. `seq` orders voices from the same sender.
#[derive(Debug, Clone)]
pub struct VoiceGate {
    seq: i64,
    done: Arc<AtomicBool>,
}

impl VoiceGate {
    /// Arrival sequence of the gated voice.
    pub fn seq(&self) -> i64 {
        self.seq
    }

    /// Whether the gate has been released.
    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }

    fn set_done(&self) {
        self.done.store(true, Ordering::SeqCst);
    }
}

impl PartialEq for VoiceGate {
    fn eq(&self, other: &Self) -> bool {
        self.seq == other.seq
    }
}

impl Eq for VoiceGate {}

/// A parked voice: event id, event content, and the event it relates to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParkedVoice {
    pub event_id: String,
    pub content: Value,
    pub relates_to: Value,
}

#[derive(Debug, Clone)]
struct Entry {
    parked_at: f64,
    seq: i64,
    voice: ParkedVoice,
}

#[derive(Debug, Default)]
struct Inner {
    parked: HashMap<Key, Vec<Entry>>,
    inflight: HashMap<Key, Vec<VoiceGate>>,
    floor: HashMap<Key, i64>,
    next_seq: i64,
}

/// Queue of unmentioned voices waiting for a bare mention claim.
pub struct ParkedVoices {
    inner: Mutex<Inner>,
    clock: Clock,
}

impl Default for ParkedVoices {
    fn default() -> Self {
        Self::new()
    }
}

impl ParkedVoices {
    /// Create a queue using the process-wide monotonic clock.
    pub fn new() -> Self {
        Self::with_clock(Arc::new(monotonic_seconds))
    }

    /// Create a queue with an injected clock for deterministic tests.
    pub fn with_clock(clock: Clock) -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            clock,
        }
    }

    fn prune_locked(&self, inner: &mut Inner) {
        let cutoff = (self.clock)() - CLAIM_WINDOW_SECONDS;
        inner.parked.retain(|_, entries| {
            entries.retain(|entry| entry.parked_at >= cutoff);
            !entries.is_empty()
        });
    }

    /// An unexpired voice is parked, or one is still being gated.
    pub fn pending(&self, room_id: &str, sender: &str) -> bool {
        let key = (room_id.to_string(), sender.to_string());
        let inner = self.inner.lock().unwrap();
        if inner.inflight.contains_key(&key) {
            return true;
        }
        let cutoff = (self.clock)() - CLAIM_WINDOW_SECONDS;
        inner.parked.get(&key).is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry.parked_at >= cutoff)
        })
    }

    /// Arrival limit for a bare mention: only voices begun before this may be claimed.
    pub fn mark(&self) -> i64 {
        self.inner.lock().unwrap().next_seq
    }

    /// Mark a parkable voice as being gated. Pair with [`Self::release`].
    pub fn begin(&self, room_id: &str, sender: &str) -> VoiceGate {
        let key = (room_id.to_string(), sender.to_string());
        let mut inner = self.inner.lock().unwrap();
        let gate = VoiceGate {
            seq: inner.next_seq,
            done: Arc::new(AtomicBool::new(false)),
        };
        inner.next_seq += 1;
        inner.inflight.entry(key).or_default().push(gate.clone());
        gate
    }

    /// Release a gate (idempotent), dropping its in-flight key when empty.
    pub fn release(&self, room_id: &str, sender: &str, gate: &VoiceGate) {
        gate.set_done();
        let key = (room_id.to_string(), sender.to_string());
        let mut inner = self.inner.lock().unwrap();
        if let Some(gates) = inner.inflight.get_mut(&key) {
            gates.retain(|candidate| candidate.seq != gate.seq);
            if gates.is_empty() {
                inner.inflight.remove(&key);
                inner.floor.remove(&key);
            }
        }
    }

    /// Wait (bounded) for this sender's in-flight voices to park or drop.
    pub fn settle(&self, room_id: &str, sender: &str) {
        let key = (room_id.to_string(), sender.to_string());
        let deadline = (self.clock)() + SETTLE_TIMEOUT_SECONDS;
        loop {
            let gates: Vec<VoiceGate> = self
                .inner
                .lock()
                .unwrap()
                .inflight
                .get(&key)
                .cloned()
                .unwrap_or_default();
            if gates.iter().all(VoiceGate::is_done) || (self.clock)() >= deadline {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Park a gated voice, bounded by [`MAX_PARKED_PER_SENDER`] and the claim floor.
    pub fn park(
        &self,
        room_id: &str,
        sender: &str,
        gate: &VoiceGate,
        event_id: impl Into<String>,
        content: Value,
        relates_to: Value,
    ) {
        let key = (room_id.to_string(), sender.to_string());
        let mut inner = self.inner.lock().unwrap();
        if gate.seq <= inner.floor.get(&key).copied().unwrap_or(-1) {
            return;
        }
        self.prune_locked(&mut inner);
        let entries = inner.parked.entry(key).or_default();
        entries.push(Entry {
            parked_at: (self.clock)(),
            seq: gate.seq,
            voice: ParkedVoice {
                event_id: event_id.into(),
                content,
                relates_to,
            },
        });
        entries.sort_by_key(|entry| entry.seq);
        let overflow = entries.len().saturating_sub(MAX_PARKED_PER_SENDER);
        entries.drain(..overflow);
    }

    /// Pop the newest parked voice begun before `before`, dropping older ones.
    pub fn claim(&self, room_id: &str, sender: &str, before: i64) -> Option<ParkedVoice> {
        let key = (room_id.to_string(), sender.to_string());
        let mut inner = self.inner.lock().unwrap();
        self.prune_locked(&mut inner);
        let entries = inner.parked.get_mut(&key)?;
        let index = entries.iter().rposition(|entry| entry.seq < before)?;
        let claimed = entries[index].clone();
        entries.drain(..=index);
        if entries.is_empty() {
            inner.parked.remove(&key);
        }
        if inner.inflight.contains_key(&key) {
            let floor = inner.floor.entry(key).or_insert(-1);
            *floor = (*floor).max(claimed.seq);
        }
        Some(claimed.voice)
    }
}
