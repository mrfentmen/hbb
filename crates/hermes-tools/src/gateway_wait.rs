//! Blocking gateway approval wait.
//!
//! PARITY: `approval/gateway_wait.py` @ a6d60ed (312 LOC, ported 1:1).
//!
//! The agent thread enqueues a pending approval, the gateway notifies the
//! user, and the thread blocks until `/approve` / `/deny` resolves it or the
//! approval timeout elapses. Concurrent threads (parallel subagents) block on
//! their own entries; `/approve` resolves the oldest, `/approve all` every
//! pending entry. Queue state is module-level, like upstream
//! `approval.gate._gateway_queues` / `_lock`.
//!
//! PORT SEAMS (documented divergences — every default matches the upstream
//! fail-open path behind its own `try/except` import guard):
//! - `approval.context` (`prompt_authority`, `_get_approval_config`,
//!   `_get_approval_timeout`, `_fire_approval_hook`,
//!   `gateway_approval_surface`): timeout, authority, surface and hooks are
//!   thread-local seams defaulting to 300s / `approvers: ["*"]` / `"gateway"`
//!   / record-only hooks. The routed-profile (`HERMES_HOME` override) timeout
//!   split lives in the unported config crate; tests inject per-thread
//!   timeouts instead.
//! - `tools.context` (`is_interrupted`, `get_interrupt_reason`): the interrupt
//!   bit is the real `crate::interrupt::is_interrupted`; the reason channel is
//!   a thread-local seam defaulting to `None`.
//! - `approval.human_wait` (`activity_heartbeat`, `human_wait_window`): the
//!   poll loop keeps the same shape (deadline + slice wait inside a window
//!   guard) but heartbeat and window are no-ops — the batch-deadline
//!   accounting lives in the unported `agent/` layer.
//! - `approval.notify_lease.current`: owner is a thread-local token
//!   (`None` by default); comparison is value equality, not object identity.
//! - `agent.terminal_approval_batch` (`approval_published`,
//!   `preparing_terminal_approval`, `register_prepared_approval`): preparing
//!   is a thread-local bool (default false); published/prepared are
//!   record-only.
//! - `approval.human_input_hooks.human_input_request`: a no-op outcome guard.
//! - `threading.Event`: [`ApprovalEvent`] over `Mutex<bool>` + `Condvar`.
//!   The poll slice is 10ms, not ~1s — same contract (bounded wait, interrupt
//!   checked each slice), scaled for test speed.
//! - `uuid.uuid4().hex`: 16 bytes from `/dev/urandom`, hex-encoded (32 chars).
//! - `str(text).encode("utf-8", "surrogatepass")`: Rust `&str` is always valid
//!   UTF-8, so `as_bytes()` is identical for every representable input.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;

/// Clamp for every approval wait. Mirrors `agent.deadline.MAX_SAFE_TIMEOUT_S`
/// off-Windows (365 days); larger values overflow `time_t` joins on macOS.
pub const MAX_SAFE_TIMEOUT_S: u64 = 31_536_000;
/// Default `approvals.timeout` (gateway push may take minutes to be seen).
pub const DEFAULT_APPROVAL_TIMEOUT_S: u64 = 300;

// ── identity ─────────────────────────────────────────────────────────────

/// SHA-256 hex of the executed command text.
///
/// PARITY: `_identity_digest` (upstream lines 40-41). `str(text)` coercion is
/// the caller's job; here the input is already `&str`.
pub fn identity_digest(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

// ── authority ────────────────────────────────────────────────────────────

/// Who may answer a prompt. Only the fields `_same_answerers` reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authority {
    pub requester_id: String,
    pub approvers: Vec<String>,
    pub approvers_only: Option<bool>,
}

impl Default for Authority {
    fn default() -> Self {
        Self {
            requester_id: String::new(),
            approvers: vec!["*".to_string()],
            approvers_only: None,
        }
    }
}

/// A follower adopts its leader's answer only when the same people may give
/// it: the default (`approvers: ["*"]`, anyone admitted) or the same
/// requester. Otherwise another requester's deny/grant would answer this wait
/// without its own requester's say.
///
/// PARITY: `_same_answerers` (upstream lines 44-50).
pub fn same_answerers(leader: &Authority, follower: &Authority) -> bool {
    if leader.approvers_only != follower.approvers_only {
        return false;
    }
    if follower.approvers.contains(&"*".to_string())
        && leader.approvers.contains(&"*".to_string())
    {
        return true;
    }
    leader.requester_id == follower.requester_id && leader.approvers == follower.approvers
}

// ── event ────────────────────────────────────────────────────────────────

/// `threading.Event` equivalent: set-once flag + condvar.
#[derive(Debug, Default)]
pub struct ApprovalEvent {
    flag: Mutex<bool>,
    cvar: Condvar,
}

impl ApprovalEvent {
    pub fn new() -> Self {
        Self {
            flag: Mutex::new(false),
            cvar: Condvar::new(),
        }
    }

    pub fn set(&self) {
        let mut flag = self.flag.lock().expect("approval event lock");
        *flag = true;
        self.cvar.notify_all();
    }

    pub fn is_set(&self) -> bool {
        *self.flag.lock().expect("approval event lock")
    }

    /// Block up to `timeout`; `true` when set (matches `Event.wait`).
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        let guard = self.flag.lock().expect("approval event lock");
        if *guard {
            return true;
        }
        let (guard, _) = self
            .cvar
            .wait_timeout(guard, timeout)
            .expect("approval event wait");
        *guard
    }
}

// ── seams ────────────────────────────────────────────────────────────────

thread_local! {
    static TIMEOUT_OVERRIDE: std::cell::RefCell<Option<u64>> = const { std::cell::RefCell::new(None) };
    static AUTHORITY_OVERRIDE: std::cell::RefCell<Option<Authority>> = const { std::cell::RefCell::new(None) };
    static APPROVERS_ONLY_OVERRIDE: std::cell::RefCell<Option<bool>> = const { std::cell::RefCell::new(None) };
    static SURFACE_OVERRIDE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    static OWNER_OVERRIDE: std::cell::RefCell<Option<Option<String>>> = const { std::cell::RefCell::new(None) };
    static PREPARING_OVERRIDE: std::cell::RefCell<bool> = const { std::cell::RefCell::new(false) };
    static INTERRUPT_REASON_OVERRIDE: std::cell::RefCell<Option<Option<String>>> = const { std::cell::RefCell::new(None) };
    static FORCED_INTERRUPTED: std::cell::RefCell<Option<bool>> = const { std::cell::RefCell::new(None) };
}

/// Read `approvals.timeout`: thread-local test value, else
/// `HERMES_APPROVAL_TIMEOUT`, else 300s. Clamped to [`MAX_SAFE_TIMEOUT_S`].
///
/// PARITY: `approval.context._get_approval_timeout` (upstream default 300s).
pub fn get_approval_timeout() -> u64 {
    if let Some(v) = TIMEOUT_OVERRIDE.with(|s| *s.borrow()) {
        return v.min(MAX_SAFE_TIMEOUT_S);
    }
    if let Ok(raw) = std::env::var("HERMES_APPROVAL_TIMEOUT") {
        if let Ok(v) = raw.trim().parse::<i64>() {
            return (v.max(0) as u64).min(MAX_SAFE_TIMEOUT_S);
        }
    }
    DEFAULT_APPROVAL_TIMEOUT_S
}

/// Test seam: override the approval timeout on this thread.
pub fn set_approval_timeout_for_test(timeout: Option<u64>) {
    TIMEOUT_OVERRIDE.with(|s| *s.borrow_mut() = timeout);
}

/// Who may answer a prompt raised now.
///
/// PARITY: `approval.context.prompt_authority` (default `approvers: ["*"]`).
pub fn prompt_authority() -> Authority {
    let mut auth = AUTHORITY_OVERRIDE.with(|s| s.borrow().clone()).unwrap_or_default();
    if let Some(only) = APPROVERS_ONLY_OVERRIDE.with(|s| *s.borrow()) {
        if only {
            auth.approvers_only = Some(true);
        }
    }
    auth
}

/// Test seam: override the authority on this thread.
pub fn set_authority_for_test(auth: Option<Authority>) {
    AUTHORITY_OVERRIDE.with(|s| *s.borrow_mut() = auth);
}

/// Test seam: pin `approvers_only` on the next entries on this thread.
pub fn set_approvers_only_for_test(only: Option<bool>) {
    APPROVERS_ONLY_OVERRIDE.with(|s| *s.borrow_mut() = only);
}

/// Surface a gateway-rendered approval reports: `cli` for a classic CLI
/// session, else `gateway`.
///
/// PARITY: `approval.context.gateway_approval_surface` (default `gateway`;
/// the `cli` branch lives in the unported session-surface crate).
pub fn gateway_approval_surface() -> String {
    SURFACE_OVERRIDE
        .with(|s| s.borrow().clone())
        .unwrap_or_else(|| "gateway".to_string())
}

/// Test seam: override the approval surface on this thread.
pub fn set_surface_for_test(surface: Option<String>) {
    SURFACE_OVERRIDE.with(|s| *s.borrow_mut() = surface);
}

/// Owner lease for a session (`approval.notify_lease.current`). `None` means
/// no lease — every entry on the session shares the owner.
///
/// PARITY: `notify_lease.current(session_key)`; comparison here is value
/// equality on the token, not object identity.
pub fn current_owner(_session_key: &str) -> Option<String> {
    OWNER_OVERRIDE.with(|s| s.borrow().clone().unwrap_or(None))
}

/// Test seam: override the owner token on this thread.
pub fn set_owner_for_test(owner: Option<Option<String>>) {
    OWNER_OVERRIDE.with(|s| *s.borrow_mut() = owner);
}

/// Whether the terminal batch is preparing (leader lookup skipped while true).
///
/// PARITY: `agent.terminal_approval_batch.preparing_terminal_approval`.
pub fn preparing_terminal_approval() -> bool {
    PREPARING_OVERRIDE.with(|s| *s.borrow())
}

/// Test seam: set the preparing flag on this thread.
pub fn set_preparing_terminal_for_test(preparing: bool) {
    PREPARING_OVERRIDE.with(|s| *s.borrow_mut() = preparing);
}

/// Per-thread interrupt cause (`tools.context.get_interrupt_reason`).
pub fn get_interrupt_reason() -> Option<String> {
    if let Some(v) = INTERRUPT_REASON_OVERRIDE.with(|s| s.borrow().clone()) {
        return v;
    }
    None
}

/// Test seam: override the interrupt reason on this thread.
pub fn set_interrupt_reason_for_test(reason: Option<Option<String>>) {
    INTERRUPT_REASON_OVERRIDE.with(|s| *s.borrow_mut() = reason);
}

fn is_interrupted() -> bool {
    if let Some(v) = FORCED_INTERRUPTED.with(|s| *s.borrow()) {
        return v;
    }
    crate::interrupt::is_interrupted()
}

/// Test seam: force the interrupt bit on this thread.
pub fn set_interrupted_for_test(interrupted: Option<bool>) {
    FORCED_INTERRUPTED.with(|s| *s.borrow_mut() = interrupted);
}

/// Poll override for tests (`monkeypatch _poll_event`): when set on this
/// thread, [`poll_event`] delegates to it instead of waiting.
pub type PollOverride =
    dyn Fn(&ApprovalEvent, &str, Option<u64>) -> PollState + Send + Sync;

thread_local! {
    static POLL_OVERRIDE: std::cell::RefCell<Option<std::sync::Arc<PollOverride>>> =
        const { std::cell::RefCell::new(None) };
}

/// Test seam: override [`poll_event`] on this thread.
pub fn set_poll_override_for_test(
    override_fn: Option<std::sync::Arc<PollOverride>>,
) {
    POLL_OVERRIDE.with(|s| *s.borrow_mut() = override_fn);
}

// ── hooks / batch / human-input (record-only) ────────────────────────────

/// One plugin-lifecycle hook call.
#[derive(Debug, Clone)]
pub struct HookCall {
    pub name: String,
    pub session_key: String,
    pub command: String,
    pub choice: String,
    pub coalesced: bool,
    pub cancelled: Option<String>,
}

static HOOK_LOG: Lazy<Mutex<Vec<HookCall>>> = Lazy::new(|| Mutex::new(Vec::new()));
static PUBLISHED_LOG: Lazy<Mutex<Vec<String>>> = Lazy::new(|| Mutex::new(Vec::new()));
static PREPARED_LOG: Lazy<Mutex<Vec<(String, String)>>> =
    Lazy::new(|| Mutex::new(Vec::new()));

fn fire_hook(
    name: &str,
    session_key: &str,
    command: &str,
    choice: &str,
    coalesced: bool,
    cancelled: Option<&str>,
) {
    HOOK_LOG
        .lock()
        .expect("hook log lock")
        .push(HookCall {
            name: name.to_string(),
            session_key: session_key.to_string(),
            command: command.to_string(),
            choice: choice.to_string(),
            coalesced,
            cancelled: cancelled.map(str::to_string),
        });
}

/// Calls of `pre_approval_request` / `post_approval_response` (filtered by
/// session_key by tests; process-global like the plugin manager).
pub fn hook_calls() -> Vec<HookCall> {
    HOOK_LOG.lock().expect("hook log lock").clone()
}

/// Test seam: drop recorded hooks.
pub fn clear_hook_log_for_test() {
    HOOK_LOG.lock().expect("hook log lock").clear();
}

/// The batch's current slot published a prompt (`approval_published`).
fn approval_published(session_key: &str) {
    PUBLISHED_LOG
        .lock()
        .expect("published log lock")
        .push(session_key.to_string());
}

/// Sessions with a published prompt (test introspection).
pub fn published_sessions_for_test() -> Vec<String> {
    PUBLISHED_LOG.lock().expect("published log lock").clone()
}

/// Called under the queue lock, before enqueueing (`register_prepared_approval`).
fn register_prepared_approval(session_key: &str, request_id: &str) {
    PREPARED_LOG
        .lock()
        .expect("prepared log lock")
        .push((session_key.to_string(), request_id.to_string()));
}

/// Prepared registrations (test introspection).
pub fn prepared_for_test() -> Vec<(String, String)> {
    PREPARED_LOG.lock().expect("prepared log lock").clone()
}

/// Test seam: drop batch logs.
pub fn clear_batch_logs_for_test() {
    PUBLISHED_LOG.lock().expect("published log lock").clear();
    PREPARED_LOG.lock().expect("prepared log lock").clear();
}

/// No-op human-wait window guard (`approval.human_wait.human_wait_window`).
pub struct HumanWaitGuard;
/// Mark the enclosed poll as human-wait time (no-op here; the batch-deadline
/// accounting lives in the unported `agent/` layer).
pub fn human_wait_window(_session_key: &str) -> HumanWaitGuard {
    HumanWaitGuard
}

/// No-op activity heartbeat (`approval.human_wait.activity_heartbeat`).
fn activity_heartbeat(_label: &str) -> impl Fn() {
    || {}
}

/// No-op human-input guard (`approval.human_input_hooks.human_input_request`).
pub struct HumanInputGuard {
    /// Outcome reported when the wait ends (`notify_failed`, `timeout`,
    /// `cancelled`, or the choice).
    pub outcome: String,
}

fn human_input_request(_kind: &str, _prompt: &str, _session_key: &str) -> HumanInputGuard {
    HumanInputGuard {
        outcome: String::new(),
    }
}

// ── poll / cancel / finish ───────────────────────────────────────────────

/// Wait outcome: the event fired, the turn was interrupted, or the approval
/// timeout elapsed.
///
/// PARITY: `_poll_event` return `"set"` | `"interrupted"` | `"timeout"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollState {
    Set,
    Interrupted,
    Timeout,
}

impl PollState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Set => "set",
            Self::Interrupted => "interrupted",
            Self::Timeout => "timeout",
        }
    }
}

/// Wait on `event` until it fires, the turn is interrupted, or `timeout_s`
/// elapses (`None` reads [`get_approval_timeout`]).
///
/// PARITY: `_poll_event` (upstream lines 53-81).
pub fn poll_event(
    event: &ApprovalEvent,
    session_key: &str,
    timeout_s: Option<u64>,
) -> PollState {
    if let Some(override_fn) = POLL_OVERRIDE.with(|s| s.borrow().clone()) {
        return override_fn(event, session_key, timeout_s);
    }
    let timeout = timeout_s.unwrap_or_else(get_approval_timeout);
    let deadline = Instant::now() + Duration::from_secs(timeout);
    let heartbeat = activity_heartbeat("waiting for user approval");
    let _window = human_wait_window(session_key);
    loop {
        if is_interrupted() {
            log::info!("Approval wait interrupted — returning deny for session {session_key}");
            return PollState::Interrupted;
        }
        let now = Instant::now();
        if now >= deadline {
            return PollState::Timeout;
        }
        let remaining = deadline - now;
        // 10ms slices (upstream ~1s): same contract, interrupt checked often.
        let slice = remaining.min(Duration::from_millis(10));
        if event.wait_timeout(slice) {
            return PollState::Set;
        }
        heartbeat();
    }
}

/// Normalize a platform adapter's answer onto the canonical vocabulary.
///
/// PARITY: `approval.gate.canonical_approval_choice` (aliases
/// `approve`/`approved`/`allow` → `once`; case/whitespace folded).
pub fn canonical_approval_choice(choice: &str) -> String {
    let normalized = choice.trim().to_lowercase();
    match normalized.as_str() {
        "approve" | "approved" | "allow" => "once".to_string(),
        _ => normalized,
    }
}

// ── entry / queues ───────────────────────────────────────────────────────

/// Data carried for one pending approval (the upstream `entry.data` dict).
#[derive(Debug, Clone)]
pub struct EntryData {
    pub request_id: String,
    pub command: String,
    pub description: String,
    pub pattern_key: String,
    pub pattern_keys: Vec<String>,
    pub timeout_s: u64,
}

/// Input to [`await_gateway_decision`] (the upstream `approval_data` dict).
#[derive(Debug, Clone)]
pub struct ApprovalInput {
    pub command: String,
    pub description: String,
    pub pattern_key: String,
    pub pattern_keys: Vec<String>,
}

impl ApprovalInput {
    pub fn new(
        command: &str,
        description: &str,
        pattern_key: &str,
        pattern_keys: Vec<String>,
    ) -> Self {
        Self {
            command: command.to_string(),
            description: description.to_string(),
            pattern_key: pattern_key.to_string(),
            pattern_keys,
        }
    }
}

/// Snapshot handed to the notify callback (`dict(entry.data)`).
#[derive(Debug, Clone)]
pub struct NotifyData {
    pub request_id: String,
    pub command: String,
    pub description: String,
    pub pattern_key: String,
    pub pattern_keys: Vec<String>,
    pub timeout_s: u64,
}

pub type SettleCallback = dyn Fn(&str) + Send + Sync;

/// One pending dangerous-command approval inside a gateway session.
///
/// PARITY: `_ApprovalEntry` (upstream lines 19-38).
pub struct ApprovalEntry {
    pub owner: Option<String>,
    pub identity: String,
    pub authority: Authority,
    pub card_deny_only: Mutex<bool>,
    pub data: Mutex<EntryData>,
    pub result: Mutex<Option<String>>,
    pub reason: Mutex<Option<String>>,
    pub cancelled: Mutex<Option<String>>,
    pub expired: Mutex<bool>,
    pub event: Arc<ApprovalEvent>,
    pub settle: Mutex<Option<Arc<SettleCallback>>>,
    pub observers: Mutex<Vec<Arc<SettleCallback>>>,
}

impl ApprovalEntry {
    /// New pending entry. Coalescing key is the digest of what will EXECUTE
    /// (`identity`, defaulting to the displayed `command`); kept off `data`
    /// like `authority`. Born deny-only until a renderer proves its card
    /// shows the whole command.
    ///
    /// PARITY: `_ApprovalEntry.__init__`.
    pub fn new(
        session_key: &str,
        input: &ApprovalInput,
        identity: Option<&str>,
    ) -> Arc<Self> {
        let executed = identity.unwrap_or(&input.command);
        let authority = {
            let mut auth = prompt_authority();
            // Pin the exec-specific policy with the request, not a later reload.
            if APPROVERS_ONLY_OVERRIDE.with(|s| *s.borrow()) == Some(true) {
                auth.approvers_only = Some(true);
            }
            auth
        };
        Arc::new(Self {
            owner: current_owner(session_key),
            identity: identity_digest(executed),
            authority,
            card_deny_only: Mutex::new(true),
            data: Mutex::new(EntryData {
                request_id: new_request_id(),
                command: input.command.clone(),
                description: input.description.clone(),
                pattern_key: input.pattern_key.clone(),
                pattern_keys: input.pattern_keys.clone(),
                // Captured before the entry is published: a coalesced follower
                // waits this same timeout rather than a since-edited config.
                timeout_s: get_approval_timeout(),
            }),
            result: Mutex::new(None),
            reason: Mutex::new(None),
            cancelled: Mutex::new(None),
            expired: Mutex::new(false),
            event: Arc::new(ApprovalEvent::new()),
            settle: Mutex::new(None),
            observers: Mutex::new(Vec::new()),
        })
    }

    fn request_id(&self) -> String {
        self.data.lock().expect("entry data lock").request_id.clone()
    }
}

fn new_request_id() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    let mut rng = std::fs::File::open("/dev/urandom").expect("open /dev/urandom");
    rng.read_exact(&mut bytes).expect("read /dev/urandom");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    hex
}

static QUEUES: Lazy<Mutex<HashMap<String, Vec<Arc<ApprovalEntry>>>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// Test seam: drop every queued approval (tests use unique session keys; the
/// table itself is process-global like upstream).
pub fn clear_queues_for_test() {
    QUEUES.lock().expect("queue lock").clear();
}

/// Pending entries for a session (test introspection).
pub fn queue_len_for_test(session_key: &str) -> usize {
    QUEUES
        .lock()
        .expect("queue lock")
        .get(session_key)
        .map(Vec::len)
        .unwrap_or(0)
}

/// Request ids currently queued for a session (test introspection).
pub fn queued_request_ids_for_test(session_key: &str) -> Vec<String> {
    QUEUES
        .lock()
        .expect("queue lock")
        .get(session_key)
        .map(|q| q.iter().map(|e| e.request_id()).collect())
        .unwrap_or_default()
}

/// Find a queued entry by request id (test introspection; the `Arc` stays
/// valid after the entry leaves the queue, so late-choice commits stay
/// observable).
pub fn find_entry_for_test(
    session_key: &str,
    request_id: &str,
) -> Option<Arc<ApprovalEntry>> {
    QUEUES
        .lock()
        .expect("queue lock")
        .get(session_key)
        .and_then(|q| entry_for_request_locked(q, request_id))
}

fn entry_for_request_locked(
    queue: &[Arc<ApprovalEntry>],
    request_id: &str,
) -> Option<Arc<ApprovalEntry>> {
    queue
        .iter()
        .find(|e| e.request_id() == request_id)
        .cloned()
}

/// Unblock waiting agent thread(s): resolve every pending approval
/// (`resolve_all`), the one matching `request_id`, or the oldest (FIFO).
/// Returns the number resolved.
///
/// PARITY: `approval.gate.resolve_gateway_approval` (pop + commit under one
/// lock so a choice acked here can never be lost as a timeout).
pub fn resolve_gateway_approval(
    session_key: &str,
    choice: &str,
    resolve_all: bool,
    reason: Option<&str>,
    request_id: Option<&str>,
) -> usize {
    let choice = canonical_approval_choice(choice);
    let targets: Vec<Arc<ApprovalEntry>> = {
        let mut queues = QUEUES.lock().expect("queue lock");
        let Some(queue) = queues.get_mut(session_key) else {
            return 0;
        };
        if queue.is_empty() {
            return 0;
        }
        let targets: Vec<Arc<ApprovalEntry>> = if let Some(rid) = request_id {
            let Some(pos) = queue.iter().position(|e| e.request_id() == rid) else {
                return 0;
            };
            vec![queue.remove(pos)]
        } else if resolve_all {
            std::mem::take(queue)
        } else {
            vec![queue.remove(0)]
        };
        if queue.is_empty() {
            queues.remove(session_key);
        }
        // Popping the entry and committing its outcome are ONE critical
        // section: the waiter's `_drop_entry` reads under this same lock, so
        // an acked choice can never be popped-and-lost as a timeout.
        for entry in &targets {
            *entry.result.lock().expect("result lock") = Some(choice.clone());
            if let Some(reason) = reason {
                *entry.reason.lock().expect("reason lock") = Some(reason.to_string());
            }
            entry.event.set();
        }
        targets
    };
    targets.len()
}

/// Attach `settle(reason)` to one pending approval; runs once when that wait
/// ends by any path. `false` when the request is no longer pending.
///
/// PARITY: `approval.gate.register_gateway_settle`.
pub fn register_gateway_settle(
    session_key: &str,
    request_id: &str,
    settle: Arc<SettleCallback>,
) -> bool {
    let queues = QUEUES.lock().expect("queue lock");
    let Some(queue) = queues.get(session_key) else {
        return false;
    };
    let Some(entry) = entry_for_request_locked(queue, request_id) else {
        return false;
    };
    *entry.settle.lock().expect("settle lock") = Some(settle);
    true
}

/// Observe a pending approval without replacing its settle hook.
///
/// PARITY: `approval.gate.observe_gateway_settle`.
pub fn observe_gateway_settle(
    session_key: &str,
    request_id: &str,
    observer: Arc<SettleCallback>,
) -> bool {
    let queues = QUEUES.lock().expect("queue lock");
    let Some(queue) = queues.get(session_key) else {
        return false;
    };
    let Some(entry) = entry_for_request_locked(queue, request_id) else {
        return false;
    };
    entry.observers.lock().expect("observer lock").push(observer);
    true
}

/// Remove all approval state for a session. Blocked waits wake withdrawn
/// (nobody denied them).
///
/// PARITY: `approval.gate.clear_session` (queue half; yolo/lease/kernel
/// teardown lives in unported crates).
pub fn clear_session(session_key: &str) {
    if session_key.is_empty() {
        return;
    }
    let entries = QUEUES
        .lock()
        .expect("queue lock")
        .remove(session_key)
        .unwrap_or_default();
    for entry in entries {
        *entry.cancelled.lock().expect("cancelled lock") =
            Some("the session ended before the prompt was answered".to_string());
        entry.event.set();
    }
}

// ── decision ─────────────────────────────────────────────────────────────

/// The agent-side verdict of one wait.
///
/// Upstream shape: `{"resolved", "choice", "reason"}` plus `coalesced=True`
/// for followers, `cancelled` when the prompt was withdrawn, and
/// `notify_failed=True` when the notify callback raised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewayDecision {
    pub resolved: bool,
    pub choice: Option<String>,
    pub reason: Option<String>,
    pub cancelled: Option<String>,
    pub coalesced: bool,
    pub notify_failed: bool,
}

/// Observer-facing outcome: the choice, else `cancelled` / `timeout`.
///
/// PARITY: `_hook_choice` (upstream lines 90-94).
pub fn hook_choice(
    resolved: bool,
    choice: Option<&str>,
    cancelled: Option<&str>,
) -> String {
    if cancelled.is_some() {
        return "cancelled".to_string();
    }
    if resolved {
        choice.unwrap_or("timeout").to_string()
    } else {
        "timeout".to_string()
    }
}

/// Why the wait ended with nobody answering: the turn was interrupted (cause
/// from the per-thread channel), the entry was withdrawn with a stamped cause,
/// or the turn ended under the prompt. `None` for a real answer or timeout.
///
/// PARITY: `_cancel_cause` (upstream lines 83-88).
pub fn cancel_cause(state: PollState, entry: &ApprovalEntry) -> Option<String> {
    match state {
        PollState::Interrupted => Some(
            get_interrupt_reason().unwrap_or_else(|| "turn interrupted".to_string()),
        ),
        PollState::Set => {
            if entry.result.lock().expect("result lock").is_some() {
                None
            } else {
                Some(
                    entry
                        .cancelled
                        .lock()
                        .expect("cancelled lock")
                        .clone()
                        .unwrap_or_else(|| {
                            "the turn ended before the prompt was answered".to_string()
                        }),
                )
            }
        }
        PollState::Timeout => None,
    }
}

/// Fire the post hook and build the decision.
///
/// PARITY: `_finish` (upstream lines 77-80).
fn finish(
    session_key: &str,
    command: &str,
    resolved: bool,
    choice: Option<String>,
    reason: Option<String>,
    cancelled: Option<String>,
    coalesced: bool,
) -> GatewayDecision {
    let hook = hook_choice(resolved, choice.as_deref(), cancelled.as_deref());
    fire_hook(
        "post_approval_response",
        session_key,
        command,
        &hook,
        coalesced,
        cancelled.as_deref(),
    );
    GatewayDecision {
        resolved,
        choice,
        reason,
        cancelled,
        coalesced,
        notify_failed: false,
    }
}

/// Wait on an already-pending identical approval instead of re-prompting.
///
/// Adopts the leader's decision: `session`/`always` → approval;
/// `deny` → denial carrying the leader's reason; leader timeout / our own
/// deadline → unresolved. `once` returns `None`: single-use consent covers
/// only the leader's execution, so the caller must issue a fresh prompt.
/// Hooks fire with `coalesced=True`.
///
/// PARITY: `_await_coalesced_leader` (upstream lines 97-121).
pub fn await_coalesced_leader(
    session_key: &str,
    leader: &Arc<ApprovalEntry>,
    command: &str,
) -> Option<GatewayDecision> {
    fire_hook(
        "pre_approval_request",
        session_key,
        command,
        "",
        true,
    );
    let timeout = leader.data.lock().expect("entry data lock").timeout_s;
    let mut state = poll_event(&leader.event, session_key, Some(timeout));
    if state == PollState::Set
        && leader.result.lock().expect("result lock").is_none()
        && *leader.expired.lock().expect("expired lock")
    {
        state = PollState::Timeout;
    }
    let cancelled = cancel_cause(state, leader);
    let (choice, resolved) = match state {
        PollState::Interrupted => (Some("deny".to_string()), true),
        PollState::Timeout => (None, false),
        PollState::Set => {
            let choice = leader.result.lock().expect("result lock").clone();
            let resolved = choice.is_some();
            (choice, resolved)
        }
    };
    if choice.as_deref() == Some("once") {
        return None;
    }
    let reason = leader.reason.lock().expect("reason lock").clone();
    Some(finish(
        session_key,
        command,
        resolved,
        choice,
        reason,
        cancelled,
        true,
    ))
}

// ── main wait ────────────────────────────────────────────────────────────

/// Enqueue `input`, notify the user, and block until resolved or timed out.
///
/// Identical concurrent approvals (same `identity` — the executed command,
/// defaulting to the displayed `command` — and pattern-key set) are
/// coalesced: followers adopt the leader's `session`/`always`/`deny`/timeout;
/// a `once` covers only the leader, so followers fall through to ONE fresh
/// prompt they coalesce on.
///
/// PARITY: `_await_gateway_decision` (upstream lines 124-228).
pub fn await_gateway_decision(
    session_key: &str,
    notify: impl FnOnce(&NotifyData) -> Result<(), String>,
    input: &ApprovalInput,
    surface: Option<&str>,
    identity: Option<&str>,
) -> GatewayDecision {
    let surface = match surface {
        Some("gateway") | None => gateway_approval_surface(),
        Some(s) => s.to_string(),
    };
    let owner = current_owner(session_key);
    let keys = input.pattern_keys.clone();
    let entry = ApprovalEntry::new(session_key, input, identity);
    let timeout_s = entry.data.lock().expect("entry data lock").timeout_s;
    let command = input.command.clone();

    // The leader lookup and the enqueue are ONE critical section: split, two
    // identical requests both miss each other and the user gets duplicates.
    let entry_for_wait: Arc<ApprovalEntry> = loop {
        let leader: Option<Arc<ApprovalEntry>> = {
            let mut queues = QUEUES.lock().expect("queue lock");
            let mut found = None;
            if !preparing_terminal_approval() {
                if let Some(queue) = queues.get(session_key) {
                    found = queue
                        .iter()
                        .find(|e| {
                            e.owner == owner
                                && e.identity == entry.identity
                                && e.data.lock().expect("entry data lock").pattern_keys == keys
                                && same_answerers(&e.authority, &entry.authority)
                        })
                        .cloned();
                }
            }
            if found.is_none() {
                register_prepared_approval(session_key, &entry.request_id());
                queues
                    .entry(session_key.to_string())
                    .or_default()
                    .push(entry.clone());
            }
            found
        };
        match leader {
            None => break entry.clone(),
            Some(leader) => {
                if let Some(decision) = await_coalesced_leader(session_key, &leader, &command)
                {
                    return decision;
                }
                // `once` released the followers: re-coalesce behind whoever
                // re-prompts first, so the user still sees one prompt.
            }
        }
    };

    let request_id = entry_for_wait.request_id();
    let notify_data = {
        let data = entry_for_wait.data.lock().expect("entry data lock");
        NotifyData {
            request_id: data.request_id.clone(),
            command: data.command.clone(),
            description: data.description.clone(),
            pattern_key: data.pattern_key.clone(),
            pattern_keys: data.pattern_keys.clone(),
            timeout_s: data.timeout_s,
        }
    };

    let mut human = human_input_request("approval", &command, session_key);
    fire_hook(
        "pre_approval_request",
        session_key,
        &command,
        "",
        false,
    );
    if let Err(exc) = notify(&notify_data) {
        log::warn!("Gateway approval notify failed: {exc}");
        drop_entry(session_key, &entry_for_wait, PollState::Timeout, true);
        fire_hook(
            "post_approval_response",
            session_key,
            &command,
            "notify_failed",
            false,
            None,
        );
        human.outcome = "notify_failed".to_string();
        return GatewayDecision {
            resolved: false,
            choice: None,
            reason: None,
            cancelled: Some("the approval prompt could not be delivered".to_string()),
            coalesced: false,
            notify_failed: true,
        };
    }
    approval_published(session_key);
    log::info!(
        "Approval prompt handed to gateway notifier (request_id={} session={} surface={})",
        notify_data.request_id,
        session_key,
        surface
    );

    let state = poll_event(&entry_for_wait.event, session_key, Some(timeout_s));
    let cancelled = cancel_cause(state, &entry_for_wait);
    if state == PollState::Interrupted {
        *entry_for_wait.cancelled.lock().expect("cancelled lock") = cancelled.clone();
        entry_for_wait.event.set();
    }
    let choice = drop_entry(session_key, &entry_for_wait, state, false);
    let choice = if state == PollState::Interrupted {
        Some("deny".to_string())
    } else {
        choice
    };
    // A choice that landed in the gap between the deadline check and leaving
    // the queue is an answer, not a timeout.
    let resolved = state != PollState::Timeout || choice.is_some();
    let outcome = hook_choice(resolved, choice.as_deref(), cancelled.as_deref());
    human.outcome = outcome.clone();
    log::info!(
        "Approval wait ended (state={} resolved={} choice={:?} request_id={} session={})",
        state.as_str(),
        resolved,
        choice,
        request_id,
        session_key
    );
    let reason = entry_for_wait.reason.lock().expect("reason lock").clone();
    finish(
        session_key,
        &command,
        resolved,
        choice,
        reason,
        cancelled,
        false,
    )
}

/// Leave the queue and return the choice committed so far. Reading the result
/// and removing the entry are one critical section under the queue lock:
/// `resolve_gateway_approval` commits under the same lock, so a choice that
/// landed after the deadline check but before this removal is still honoured.
///
/// Returns the committed choice. `notify_failed` marks a delivery failure
/// (followers wake withdrawn, not timed out).
fn drop_entry(
    session_key: &str,
    entry: &Arc<ApprovalEntry>,
    state: PollState,
    notify_failed: bool,
) -> Option<String> {
    let (choice, callbacks): (Option<String>, Vec<(Arc<SettleCallback>, String)>) = {
        let mut queues = QUEUES.lock().expect("queue lock");
        let choice = entry.result.lock().expect("result lock").clone();
        if let Some(queue) = queues.get_mut(session_key) {
            if let Some(pos) = queue.iter().position(|e| Arc::ptr_eq(e, entry)) {
                queue.remove(pos);
            }
            if queue.is_empty() {
                queues.remove(session_key);
            }
        }
        let settle = entry.settle.lock().expect("settle lock").take();
        let observers = std::mem::take(&mut *entry.observers.lock().expect("observer lock"));
        if choice.is_none() && (state == PollState::Timeout || notify_failed) {
            *entry.expired.lock().expect("expired lock") =
                state == PollState::Timeout && !notify_failed;
            if notify_failed {
                *entry.cancelled.lock().expect("cancelled lock") =
                    Some("the approval prompt could not be delivered".to_string());
            }
            entry.event.set();
        }
        let mut callbacks = Vec::new();
        // `request.cancel` carries a RequestCancelReason: a committed choice
        // is `resolved`; a withdrawn entry is `session_closed`.
        let reason: String = if state == PollState::Timeout && choice.is_some() {
            "resolved".to_string()
        } else if state == PollState::Set {
            if choice.is_some() {
                "resolved".to_string()
            } else {
                "session_closed".to_string()
            }
        } else if notify_failed {
            "notify_failed".to_string()
        } else {
            state.as_str().to_string()
        };
        if settle.is_some() || !observers.is_empty() {
            if let Some(settle) = settle {
                callbacks.push((settle, reason.clone()));
            }
            for observer in observers {
                callbacks.push((observer, reason.clone()));
            }
        }
        (choice, callbacks)
    };
    for (callback, reason) in callbacks {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            callback(&reason);
        }));
        if result.is_err() {
            log::debug!("approval settle hook failed");
        }
    }
    choice
}
