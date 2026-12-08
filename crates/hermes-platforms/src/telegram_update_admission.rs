//! Telegram update admission (port of `plugins/platforms/telegram/update_admission.py`
//! @ `a6d60ed`, MIT, Nous Research).
//!
//! Every update is admitted once per receiving bot before handler dispatch. Completed ids live in
//! a bounded in-memory set and in a per-bot receipt file under the adapter's Hermes home, so a
//! rebuilt adapter still drops Telegram redeliveries. A claim stays active while dispatch and its
//! scheduled tasks own it; only a served update is receipted. The decision to receipt is shared
//! with the host: `Claim` exposes the handoff markers (`accept`, `mark_completed`, `mark_failed`,
//! `add_owner`) and `release` applies the upstream rule.
//!
//! Divergences from the Python module, all at the PTB boundary this crate does not own:
//! - There is no asyncio runtime here. PTB's task pinning is exposed as explicit
//!   `add_owner`/`release` calls, and receipt writes are atomic and synchronous instead of
//!   coalesced by a background task. On-disk shape and TTL are unchanged.
//! - The async `PerChatUpdateProcessor` tail futures become an explicit [`LaneScheduler`]:
//!   the host calls `enter` in arrival order, checks `is_ready` before dispatch, and calls
//!   `release` (or `cancel`) when the update finishes. FIFO, per-topic lanes and cancellation
//!   handoff are the same decisions without an executor.
//! - `Update` is a `serde_json::Value` in PTB's `to_dict()` shape. Field-name logging takes only
//!   keys, never values, so no user content reaches the log.
//! - Callback wrapping, conversation traversal and error-handler identity are PTB registration
//!   details with no equivalent surface in this crate; the host owns them.

use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// Upstream `DEFAULT_MAX_CONCURRENT_UPDATES`.
pub const DEFAULT_MAX_CONCURRENT_UPDATES: usize = 32;
/// Upstream `_SEEN_CAP`: hard bound on completed history in memory.
pub const SEEN_CAP: usize = 4096;
/// Bot API keeps an unconfirmed update for at most 24 hours.
pub const RECEIPT_TTL_SECONDS: f64 = 24.0 * 60.0 * 60.0;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64())
}

/// Upstream `_receipt_path`.
pub fn receipt_path(dir: &Path, bot_id: &str) -> PathBuf {
    dir.join(format!("telegram_update_receipts_{bot_id}.json"))
}

fn coerce_int(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Number(number)) => {
            if let Some(integer) = number.as_i64() {
                integer
            } else if let Some(unsigned) = number.as_u64() {
                unsigned.min(i64::MAX as u64) as i64
            } else if let Some(float) = number.as_f64() {
                if float.is_finite() {
                    float as i64
                } else {
                    0
                }
            } else {
                0
            }
        }
        Some(Value::String(text)) => text.trim().parse().unwrap_or(0),
        Some(Value::Bool(flag)) => i64::from(*flag),
        _ => 0,
    }
}

/// Upstream `build_update_processor`: config `extra`, default 32, bad values fall back.
pub fn max_concurrent_updates(extra: Option<&Value>) -> usize {
    let raw = extra.and_then(|config| config.get("max_concurrent_updates"));
    let limit = coerce_int(raw);
    if limit < 1 {
        DEFAULT_MAX_CONCURRENT_UPDATES
    } else {
        limit as usize
    }
}

fn visible_names(object: &serde_json::Map<String, Value>) -> Vec<&str> {
    let mut names: Vec<&str> = object
        .iter()
        .filter(|(_, value)| **value != Value::Bool(false))
        .map(|(name, _)| name.as_str())
        .collect();
    names.sort_unstable();
    names
}

/// Upstream `_field_names`: field names of an update and its nested objects, never values.
/// PTB serializes unset service flags as `false`; those count as absent.
pub fn field_names(update: &Value) -> String {
    let Some(object) = update.as_object() else {
        return String::new();
    };
    visible_names(object)
        .into_iter()
        .map(|name| match object.get(name).and_then(Value::as_object) {
            Some(child) => format!("{name}({})", visible_names(child).join(",")),
            None => name.to_owned(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The one INFO line an unserved update produces (upstream `_release_claim`).
pub fn unserved_log_line(update_id: i64, fields: &str) -> String {
    format!(
        "[Telegram] Update {update_id} matched no core handler; not receipted (fields: {fields})"
    )
}

fn valid_update_id(uid: &str) -> bool {
    let digits = uid.strip_prefix('-').unwrap_or(uid);
    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

fn atomic_write(path: &Path, payload: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let sequence = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = (now() * 1_000_000_000.0) as u128;
    let temp = path.with_extension(format!("tmp-{}-{sequence}-{nanos}", std::process::id()));
    let result = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&temp)?;
        file.write_all(payload.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    if let Some(parent) = path.parent() {
        if let Ok(directory) = File::open(parent) {
            let _ = directory.sync_all();
        }
    }
    result
}

/// Insertion-ordered completed history with upstream's oldest-eviction bound.
#[derive(Debug, Default)]
struct Seen(Vec<(String, f64)>);

impl Seen {
    fn contains(&self, key: &str) -> bool {
        self.0.iter().any(|(stored, _)| stored == key)
    }

    fn put(&mut self, key: String, timestamp: f64) {
        self.0.retain(|(stored, _)| stored != &key);
        self.0.push((key, timestamp));
        while self.0.len() > SEEN_CAP {
            self.0.remove(0);
        }
    }

    fn fresh_for(&self, bot_id: &str, cutoff: f64) -> Vec<(String, f64)> {
        let prefix = format!("{bot_id}:");
        self.0
            .iter()
            .filter_map(|(key, timestamp)| {
                let uid = key.strip_prefix(&prefix)?;
                (timestamp.is_finite() && *timestamp > cutoff && valid_update_id(uid))
                    .then(|| (uid.to_owned(), *timestamp))
            })
            .collect()
    }

    fn keys(&self) -> Vec<String> {
        self.0.iter().map(|(key, _)| key.clone()).collect()
    }
}

#[derive(Debug)]
struct ClaimState {
    accepted: bool,
    completed: bool,
    failed: bool,
    owners: usize,
}

#[derive(Debug)]
struct Inner {
    receipt_dir: PathBuf,
    seen: Seen,
    pending: HashMap<String, ClaimState>,
    receipts_loaded: HashSet<String>,
    dispatched_total: u64,
}

impl Inner {
    /// Upstream `_load_receipts`: once per bot, before that bot's first admission check.
    fn load_receipts(&mut self, bot_id: &str) {
        if !self.receipts_loaded.insert(bot_id.to_owned()) {
            return;
        }
        let path = receipt_path(&self.receipt_dir, bot_id);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return,
            Err(error) => {
                eprintln!(
                    "[Telegram] Ignoring unreadable update receipts at {}: {error}",
                    path.display()
                );
                return;
            }
        };
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let Ok(payload) = serde_json::from_str::<Value>(text) else {
            return;
        };
        let Some(ids) = payload.get("update_ids").and_then(Value::as_object) else {
            return;
        };
        let cutoff = now() - RECEIPT_TTL_SECONDS;
        let mut fresh: Vec<(f64, String)> = ids
            .iter()
            .filter_map(|(uid, timestamp)| {
                let timestamp = timestamp.as_f64()?;
                (timestamp.is_finite() && timestamp > cutoff && valid_update_id(uid))
                    .then(|| (timestamp, uid.clone()))
            })
            .collect();
        fresh.sort_by(|left, right| left.0.total_cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
        for (timestamp, uid) in fresh {
            self.seen.put(format!("{bot_id}:{uid}"), timestamp);
        }
    }

    fn record_receipt(&mut self, key: &str) {
        self.seen.put(key.to_owned(), now());
        let bot_id = key.split_once(':').map_or(key, |(bot, _)| bot);
        self.flush(bot_id);
    }

    fn flush(&self, bot_id: &str) {
        let cutoff = now() - RECEIPT_TTL_SECONDS;
        let ids: BTreeMap<String, f64> = self.seen.fresh_for(bot_id, cutoff).into_iter().collect();
        let path = receipt_path(&self.receipt_dir, bot_id);
        if let Err(error) = atomic_write(&path, &json!({ "update_ids": ids }).to_string()) {
            eprintln!(
                "[Telegram] Failed to persist update receipts to {}: {error}",
                path.display()
            );
        }
    }
}

/// Bounded admission state shared by dispatch and all of an update's scheduled tasks.
#[derive(Clone, Debug)]
pub struct UpdateAdmission {
    inner: Arc<Mutex<Inner>>,
}

/// Upstream `process_update` decision: a new claim or a replay to drop.
#[derive(Debug)]
pub enum Admission {
    Admitted(Claim),
    Duplicate,
}

impl Admission {
    pub fn is_admitted(&self) -> bool {
        matches!(self, Admission::Admitted(_))
    }

    pub fn claim(self) -> Option<Claim> {
        match self {
            Admission::Admitted(claim) => Some(claim),
            Admission::Duplicate => None,
        }
    }
}

/// What releasing the last owner did (upstream `_release_claim`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaimRelease {
    /// Another PTB task still owns the claim; nothing is decided yet.
    StillActive,
    /// Served update: receipt recorded and persisted.
    Receipted,
    /// No handler served it: the formatted INFO line is returned for the host logger.
    Unserved(String),
    /// A failure before handoff left the update unreceipted and unreported as unserved.
    Failed,
    AlreadyReleased,
}

/// One admitted update. Cloning is deliberately not offered: owners are pinned through
/// [`Claim::add_owner`] and settled through [`Claim::release`].
#[derive(Debug)]
pub struct Claim {
    inner: Arc<Mutex<Inner>>,
    key: String,
    update_id: i64,
    fields: String,
}

impl UpdateAdmission {
    /// `receipt_dir` is the adapter's Hermes home (no `~/.hermes` assumption here).
    pub fn new(receipt_dir: impl Into<PathBuf>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                receipt_dir: receipt_dir.into(),
                seen: Seen::default(),
                pending: HashMap::new(),
                receipts_loaded: HashSet::new(),
                dispatched_total: 0,
            })),
        }
    }

    /// Upstream `process_update`: count the dispatch, seed receipts for this bot, then claim
    /// the update atomically unless a completed or active claim already owns its id.
    pub fn admit(&self, bot_id: &str, update_id: i64, update: &Value) -> Admission {
        let key = format!("{bot_id}:{update_id}");
        let mut inner = self.inner.lock().expect("admission lock poisoned");
        inner.dispatched_total += 1;
        inner.load_receipts(bot_id);
        if inner.seen.contains(&key) || inner.pending.contains_key(&key) {
            return Admission::Duplicate;
        }
        let fields = field_names(update);
        inner.pending.insert(
            key.clone(),
            ClaimState {
                accepted: false,
                completed: false,
                failed: false,
                owners: 1,
            },
        );
        Admission::Admitted(Claim {
            inner: Arc::clone(&self.inner),
            key,
            update_id,
            fields,
        })
    }

    pub fn dispatched_total(&self) -> u64 {
        self.inner
            .lock()
            .expect("admission lock poisoned")
            .dispatched_total
    }

    pub fn inflight_update_ids(&self) -> Vec<String> {
        self.inner
            .lock()
            .expect("admission lock poisoned")
            .pending
            .keys()
            .cloned()
            .collect()
    }

    pub fn seen_update_ids(&self) -> Vec<String> {
        self.inner
            .lock()
            .expect("admission lock poisoned")
            .seen
            .keys()
    }
}

impl Claim {
    fn update_state(&self, change: impl FnOnce(&mut ClaimState)) {
        let mut inner = self.inner.lock().expect("admission lock poisoned");
        if let Some(state) = inner.pending.get_mut(&self.key) {
            change(state);
        }
    }

    /// A native/plugin callback accepted the update: handoff happened, retries are unsafe.
    pub fn accept(&self) {
        self.update_state(|state| {
            if state.owners > 0 {
                state.accepted = true;
            }
        });
    }

    /// A core group-0 handler served the update (upstream's `completed`, not observer return).
    pub fn mark_completed(&self) {
        self.update_state(|state| state.completed = true);
    }

    /// Preparation or a scheduled task failed before or after handoff.
    pub fn mark_failed(&self) {
        self.update_state(|state| state.failed = true);
    }

    /// Upstream's pin of a scheduled PTB task before its callback can enter.
    pub fn add_owner(&self) {
        self.update_state(|state| {
            if state.owners > 0 {
                state.owners += 1;
            }
        });
    }

    /// Release one owner. The last owner decides the receipt.
    pub fn release(&self) -> ClaimRelease {
        let mut inner = self.inner.lock().expect("admission lock poisoned");
        let owners = match inner.pending.get(&self.key) {
            Some(state) => state.owners,
            None => return ClaimRelease::AlreadyReleased,
        };
        if owners > 1 {
            inner
                .pending
                .get_mut(&self.key)
                .expect("claim was present")
                .owners -= 1;
            return ClaimRelease::StillActive;
        }
        let state = inner.pending.remove(&self.key).expect("claim was present");
        if state.accepted || (state.completed && !state.failed) {
            inner.record_receipt(&self.key);
            ClaimRelease::Receipted
        } else if state.failed {
            ClaimRelease::Failed
        } else {
            let line = unserved_log_line(self.update_id, &self.fields);
            eprintln!("{line}");
            ClaimRelease::Unserved(line)
        }
    }
}

/// Upstream `_topic_lane` plus `PerChatUpdateProcessor._lane_keys` inputs. The host resolves
/// `adopted_topic` through its own topic-routing seam before arriving here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageLane {
    pub chat_id: Option<i64>,
    pub is_topic_message: bool,
    pub forum_topic_created: bool,
    pub thread_id: Option<i64>,
    pub adopted_topic: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LaneKey {
    Chat(i64),
    Topic(i64, String),
}

/// FIFO lanes this update waits on and holds. Adopted openers hold both the chat lane and the
/// topic lane; replies and topic-creation service messages stay on the chat lane.
pub fn lane_keys(message: &MessageLane) -> Vec<LaneKey> {
    let Some(chat) = message.chat_id else {
        return Vec::new();
    };
    if let Some(topic) = &message.adopted_topic {
        return vec![LaneKey::Chat(chat), LaneKey::Topic(chat, topic.clone())];
    }
    if message.is_topic_message && !message.forum_topic_created {
        if let Some(thread) = message.thread_id {
            return vec![LaneKey::Topic(chat, thread.to_string())];
        }
    }
    vec![LaneKey::Chat(chat)]
}

/// Reservation for one update's lane wait. Ready means every lane's head is this ticket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneTicket {
    id: u64,
    keys: Vec<LaneKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaneEntry {
    Ready(LaneTicket),
    Queued(LaneTicket),
}

/// Upstream's per-lane tail futures as explicit FIFO state. No thread or executor is owned:
/// arrival order is `enter`, dispatch gate is `is_ready`, completion is `release`/`cancel`.
#[derive(Debug, Default)]
pub struct LaneScheduler {
    queues: HashMap<LaneKey, VecDeque<u64>>,
    next: u64,
}

impl LaneScheduler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enter(&mut self, keys: Vec<LaneKey>) -> LaneEntry {
        self.next += 1;
        let ticket = LaneTicket {
            id: self.next,
            keys: keys.clone(),
        };
        let blocked = keys
            .iter()
            .any(|key| self.queues.get(key).is_some_and(|queue| !queue.is_empty()));
        for key in keys {
            self.queues.entry(key).or_default().push_back(ticket.id);
        }
        if blocked {
            LaneEntry::Queued(ticket)
        } else {
            LaneEntry::Ready(ticket)
        }
    }

    pub fn is_ready(&self, ticket: &LaneTicket) -> bool {
        ticket
            .keys
            .iter()
            .all(|key| self.queues.get(key).and_then(|queue| queue.front()) == Some(&ticket.id))
    }

    pub fn release(&mut self, ticket: &LaneTicket) {
        for key in &ticket.keys {
            if let Some(queue) = self.queues.get_mut(key) {
                queue.retain(|id| *id != ticket.id);
                if queue.is_empty() {
                    self.queues.remove(key);
                }
            }
        }
    }

    /// A cancelled waiter hands its turn on; this never disturbs the running predecessor.
    pub fn cancel(&mut self, ticket: &LaneTicket) {
        self.release(ticket);
    }
}
