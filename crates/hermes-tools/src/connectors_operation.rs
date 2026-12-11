//! One backend-owned connection operation per `manage_connections` call.
//!
//! PARITY: `tools/connectors/operation.py` @ a6d60ed (290 LOC, 1:1
//! observable behavior for the operation core) and its oracle
//! `tests/tools/test_connectors_operation.py` (7 tests, all ported).
//!
//! A `ConnectionOperation` owns one card flow: backend watcher transitions
//! move targets through the contract, the waiting driver sleeps on the wake
//! flag, and the first `settle` freezes the result every later frame carries.
//! The only I/O is one log line per transition and per settle, exactly like
//! upstream.
//!
//! DOCUMENTED DIVERGENCES:
//! - The contract (`TargetState`, `Actor`, `SettleReason`, `allowed`,
//!   `resolves`, `TRANSITIONS`, `KINDS`) is embedded here verbatim from
//!   `tools/connectors/contract.py`. That module is not on `main` yet (open
//!   `tools.connectors.contract` port); embedding keeps this module
//!   buildable without waiting on an unmerged branch. The edges are spelled
//!   out in one `match` instead of the upstream dict plus the loop that
//!   copies the `mcp` rows onto `plugin`/`skill`, so the copy rule is visible
//!   at each edge. Unify with `connectors_contract` when it lands.
//! - `on_change` is a per-operation hook, not the upstream class-global.
//!   One process serves many sessions and profiles, so a process-global
//!   emitter would fan one operation's frames into every session. The
//!   default is `None` (the upstream default, and what `DetachedOperation`
//!   pins); the gateway installs its `connection.update` emitter per
//!   operation via [`ConnectionOperation::set_on_change`].
//! - `op_id` is 12 lowercase hex chars from time plus a process counter
//!   (same shape as `uuid.uuid4().hex[:12]`), keeping this module
//!   standard-library-only. Uniqueness is per process, not global.
//! - [`ConnectionOperation::result`] omits the MCP `tools_listing`
//!   enrichment (`registry.get_definitions` +
//!   `build_catalog_listing_with_form`, operation.py:263-268). That read
//!   belongs to the registry/tool-search lane; this module returns the
//!   model-facing stripped shape (no `connection_id`, `resolved`, `launch`,
//!   and no `instructions` once settled) with the `tools` names intact.
//! - The wake flag is `std` `Mutex<bool>` plus `Condvar`; the blocking
//!   drive loop (`run_display` / `open_and_drive`) lives with the
//!   operation/session owner. [`ConnectionOperation::wait_wake_timeout`]
//!   is the bounded waiter it calls into.
//! - Log lines carry op id, target, states, and actor only, never `detail`,
//!   links, or account ids (RULES section 8).

use std::fmt;
use std::str::FromStr;
use std::sync::{Condvar, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

/// As long as a connect link lives: a slow authorization settles connected,
/// not failed. Upstream `OPERATION_DEADLINE_SECONDS`; not a config key.
pub const OPERATION_DEADLINE_SECONDS: f64 = 600.0;

/// Connector kinds the contract knows, upstream `KINDS`.
pub const KINDS: [&str; 4] = ["connector", "mcp", "plugin", "skill"];

/// Raised when a transition names an unknown target or the contract gives the
/// actor no edge. Upstream `IllegalTransition(ValueError)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IllegalTransition(pub String);

impl fmt::Display for IllegalTransition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for IllegalTransition {}

/// A target's lifecycle state. `NotConnected` is stamped by `settle` on
/// every unresolved target; it is never a transition target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetState {
    Pending,
    Initiated,
    Connected,
    Skipped,
    Failed,
    Expired,
    NotConnected,
}

impl TargetState {
    /// The bare wire value (`TargetState.pending.value` upstream).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Initiated => "initiated",
            Self::Connected => "connected",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
            Self::Expired => "expired",
            Self::NotConnected => "not_connected",
        }
    }
}

impl fmt::Display for TargetState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TargetState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "pending" => Ok(Self::Pending),
            "initiated" => Ok(Self::Initiated),
            "connected" => Ok(Self::Connected),
            "skipped" => Ok(Self::Skipped),
            "failed" => Ok(Self::Failed),
            "expired" => Ok(Self::Expired),
            "not_connected" => Ok(Self::NotConnected),
            _ => Err(format!("unknown target state '{s}'")),
        }
    }
}

/// Who may cause a transition: the user (card), the backend watcher
/// (account list, install/enable/OAuth worker), or the clock (deadline).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Actor {
    User,
    BackendWatcher,
    Clock,
}

impl Actor {
    /// The bare wire value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::BackendWatcher => "backend_watcher",
            Self::Clock => "clock",
        }
    }
}

impl fmt::Display for Actor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Actor {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "user" => Ok(Self::User),
            "backend_watcher" => Ok(Self::BackendWatcher),
            "clock" => Ok(Self::Clock),
            _ => Err(format!("unknown actor '{s}'")),
        }
    }
}

/// Why an operation settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettleReason {
    AllResolved,
    Continue,
    Deadline,
    Interrupt,
}

impl SettleReason {
    /// The bare wire value (`continue_` upstream: `continue` is a keyword).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AllResolved => "all_resolved",
            Self::Continue => "continue",
            Self::Deadline => "deadline",
            Self::Interrupt => "interrupt",
        }
    }
}

impl fmt::Display for SettleReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SettleReason {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "all_resolved" => Ok(Self::AllResolved),
            "continue" => Ok(Self::Continue),
            "deadline" => Ok(Self::Deadline),
            "interrupt" => Ok(Self::Interrupt),
            _ => Err(format!("unknown settle reason '{s}'")),
        }
    }
}

/// Whether a target in `state` counts as done. A failed catalog row (plugin,
/// skill) is done too: the host already ran the install and the row carries
/// the reason; holding the model's turn until the deadline helped nobody.
pub fn resolves(kind: &str, state: TargetState) -> bool {
    match kind {
        "plugin" | "skill" => matches!(
            state,
            TargetState::Connected | TargetState::Skipped | TargetState::Failed
        ),
        _ => matches!(state, TargetState::Connected | TargetState::Skipped),
    }
}

/// The only actor allowed to move `(kind, current)` to `to`, or `None`
/// where the contract has no edge. Every `connected` is witnessed by the
/// backend; the card can only skip a target or ask for a failed one to run
/// again. The `plugin`/`skill` rows repeat the `mcp` rows exactly.
pub fn allowed(kind: &str, current: TargetState, to: TargetState) -> Option<Actor> {
    use Actor as A;
    use TargetState as S;
    match (kind, current, to) {
        ("connector", S::Pending, S::Initiated) => Some(A::BackendWatcher),
        ("connector", S::Pending, S::Failed) => Some(A::BackendWatcher),
        ("connector", S::Pending, S::Skipped) => Some(A::User),
        ("connector", S::Initiated, S::Connected) => Some(A::BackendWatcher),
        ("connector", S::Initiated, S::Failed) => Some(A::BackendWatcher),
        ("connector", S::Initiated, S::Expired) => Some(A::Clock),
        ("connector", S::Initiated, S::Skipped) => Some(A::User),
        ("connector", S::Failed, S::Initiated) => Some(A::User),
        ("connector", S::Failed, S::Skipped) => Some(A::User),
        ("connector", S::Expired, S::Initiated) => Some(A::User),
        ("connector", S::Expired, S::Skipped) => Some(A::User),
        ("mcp", S::Pending, S::Initiated)
        | ("plugin", S::Pending, S::Initiated)
        | ("skill", S::Pending, S::Initiated) => Some(A::BackendWatcher),
        ("mcp", S::Pending, S::Failed)
        | ("plugin", S::Pending, S::Failed)
        | ("skill", S::Pending, S::Failed) => Some(A::BackendWatcher),
        ("mcp", S::Pending, S::Skipped)
        | ("plugin", S::Pending, S::Skipped)
        | ("skill", S::Pending, S::Skipped) => Some(A::User),
        ("mcp", S::Initiated, S::Connected)
        | ("plugin", S::Initiated, S::Connected)
        | ("skill", S::Initiated, S::Connected) => Some(A::BackendWatcher),
        ("mcp", S::Initiated, S::Failed)
        | ("plugin", S::Initiated, S::Failed)
        | ("skill", S::Initiated, S::Failed) => Some(A::BackendWatcher),
        ("mcp", S::Initiated, S::Skipped)
        | ("plugin", S::Initiated, S::Skipped)
        | ("skill", S::Initiated, S::Skipped) => Some(A::User),
        ("mcp", S::Failed, S::Initiated)
        | ("plugin", S::Failed, S::Initiated)
        | ("skill", S::Failed, S::Initiated) => Some(A::User),
        ("mcp", S::Failed, S::Skipped)
        | ("plugin", S::Failed, S::Skipped)
        | ("skill", S::Failed, S::Skipped) => Some(A::User),
        _ => None,
    }
}

/// One row the operation connects or repairs. `next_read_at` and `repair_id`
/// ride along for the watcher/account matcher but never appear in snapshots.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub name: String,
    pub kind: String,
    pub action: String,
    pub state: TargetState,
    pub detail: String,
    pub instructions: String,
    pub connect_url: Option<String>,
    pub connection_id: Option<String>,
    pub attempt: Option<String>,
    pub next_read_at: f64,
    pub required_env: Vec<Value>,
    pub extra: Map<String, Value>,
    pub phase: Option<String>,
    pub alias: Option<String>,
    pub repair_id: Option<String>,
    pub launch: Option<Map<String, Value>>,
}

impl Target {
    /// A fresh `pending` row with every optional field empty.
    pub fn new(
        name: impl Into<String>,
        kind: impl Into<String>,
        action: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            kind: kind.into(),
            action: action.into(),
            state: TargetState::Pending,
            detail: String::new(),
            instructions: String::new(),
            connect_url: None,
            connection_id: None,
            attempt: None,
            next_read_at: 0.0,
            required_env: Vec::new(),
            extra: Map::new(),
            phase: None,
            alias: None,
            repair_id: None,
            launch: None,
        }
    }

    /// Upstream `Target.resolved`.
    pub fn resolved(&self) -> bool {
        resolves(&self.kind, self.state)
    }

    /// The card/model snapshot. Key order matches upstream: core fields,
    /// then set optionals (`alias`, `phase` only while `initiated`,
    /// `detail`, `instructions`, `connect_url`, `connection_id`,
    /// `attempt`, `required_env`, `launch`), then `extra` flattened over it.
    pub fn snapshot(&self, with_url: bool) -> Map<String, Value> {
        let mut out = Map::new();
        out.insert("name".to_string(), Value::String(self.name.clone()));
        out.insert("kind".to_string(), Value::String(self.kind.clone()));
        out.insert(
            "action".to_string(),
            Value::String(self.action.clone()),
        );
        out.insert(
            "state".to_string(),
            Value::String(self.state.as_str().to_string()),
        );
        out.insert("resolved".to_string(), Value::Bool(self.resolved()));
        if let Some(alias) = &self.alias {
            if !alias.is_empty() {
                out.insert("alias".to_string(), Value::String(alias.clone()));
            }
        }
        if let Some(phase) = &self.phase {
            if self.state == TargetState::Initiated {
                out.insert("phase".to_string(), Value::String(phase.clone()));
            }
        }
        if !self.detail.is_empty() {
            out.insert("detail".to_string(), Value::String(self.detail.clone()));
        }
        if !self.instructions.is_empty() {
            out.insert(
                "instructions".to_string(),
                Value::String(self.instructions.clone()),
            );
        }
        if with_url {
            if let Some(url) = &self.connect_url {
                if !url.is_empty() {
                    out.insert("connect_url".to_string(), Value::String(url.clone()));
                }
            }
        }
        if let Some(id) = &self.connection_id {
            if !id.is_empty() {
                out.insert("connection_id".to_string(), Value::String(id.clone()));
            }
        }
        if let Some(attempt) = &self.attempt {
            if !attempt.is_empty() {
                out.insert("attempt".to_string(), Value::String(attempt.clone()));
            }
        }
        if !self.required_env.is_empty() {
            out.insert(
                "required_env".to_string(),
                Value::Array(self.required_env.clone()),
            );
        }
        if let Some(launch) = &self.launch {
            out.insert("launch".to_string(), Value::Object(launch.clone()));
        }
        for (k, v) in &self.extra {
            out.insert(k.clone(), v.clone());
        }
        out
    }
}

/// Per-transition update. `None` leaves the field alone (only `refresh`
/// clears the link); a non-empty `extra` replaces the target's map wholesale.
#[derive(Debug, Clone, Default)]
pub struct TransitionOptions {
    pub detail: Option<String>,
    pub connect_url: Option<String>,
    pub connection_id: Option<String>,
    pub attempt: Option<String>,
    pub extra: Map<String, Value>,
}

/// The `connection.update` emitter the gateway installs. Called with the
/// change (`None` on settle) and the frame the write produced, after the
/// lock is released.
pub type ChangeHook =
    std::sync::Arc<dyn Fn(Option<Map<String, Value>>, Value) + Send + Sync>;

struct Inner {
    targets: Vec<Target>,
    session_key: String,
    profile_key: String,
    tool_call_id: Option<String>,
    call: Option<Value>,
    op_id: String,
    created_at: f64,
    deadline_at: f64,
    seq: u64,
    settled_at: Option<f64>,
    settled_by: Option<SettleReason>,
    settled_snapshot: Option<Value>,
    on_change: Option<ChangeHook>,
}

/// One backend-owned connection operation. All mutating methods take `&self`;
/// the lock makes concurrent watcher/clock/user writes safe.
pub struct ConnectionOperation {
    inner: Mutex<Inner>,
    wake_state: Mutex<bool>,
    wake_cvar: Condvar,
}

/// `DetachedOperation` upstream: an operation with no emitter. The default
/// hook is already `None`, so this is the same type under its upstream name.
pub type DetachedOperation = ConnectionOperation;

/// Mint a detached operation (no emitter), upstream `DetachedOperation(...)`.
pub fn detached_operation(targets: Vec<Target>) -> DetachedOperation {
    ConnectionOperation::new(targets)
}

fn now_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn number_from_f64(v: f64) -> Value {
    serde_json::Number::from_f64(v)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

static OP_ID_COUNTER: AtomicU64 = AtomicU64::new(0);

fn generate_op_id() -> String {
    // PARITY: `uuid.uuid4().hex[:12]`. Time folded with a process counter
    // keeps the 12-hex-char shape without a uuid dependency.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = OP_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mixed = now
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(seq);
    format!("{:012x}", (mixed ^ (now >> 17)) & 0x0000_FFFF_FFFF_FFFF)
}

impl ConnectionOperation {
    /// A fresh operation: `created_at` now, `deadline_at` one link lifetime
    /// later, no emitter.
    pub fn new(targets: Vec<Target>) -> Self {
        let created = now_seconds();
        Self::with_times(
            targets,
            generate_op_id(),
            created,
            created + OPERATION_DEADLINE_SECONDS,
        )
    }

    fn with_times(
        targets: Vec<Target>,
        op_id: String,
        created_at: f64,
        deadline_at: f64,
    ) -> Self {
        let deadline = if deadline_at == 0.0 {
            created_at + OPERATION_DEADLINE_SECONDS
        } else {
            deadline_at
        };
        Self {
            inner: Mutex::new(Inner {
                targets,
                session_key: String::new(),
                profile_key: String::new(),
                tool_call_id: None,
                call: None,
                op_id,
                created_at,
                deadline_at: deadline,
                seq: 0,
                settled_at: None,
                settled_by: None,
                settled_snapshot: None,
                on_change: None,
            }),
            wake_state: Mutex::new(false),
            wake_cvar: Condvar::new(),
        }
    }

    /// Deterministic clock/ids for tests: mirrors the dataclass defaults
    /// (`op_id` factory, `created_at` now, `deadline_at` unset means
    /// `created_at + 600`).
    pub fn with_test_times(
        targets: Vec<Target>,
        op_id: impl Into<String>,
        created_at: f64,
        deadline_at: f64,
    ) -> Self {
        Self::with_times(targets, op_id.into(), created_at, deadline_at)
    }

    pub fn with_session_key(mut self, v: impl Into<String>) -> Self {
        self.inner.get_mut().unwrap().session_key = v.into();
        self
    }

    pub fn with_profile_key(mut self, v: impl Into<String>) -> Self {
        self.inner.get_mut().unwrap().profile_key = v.into();
        self
    }

    pub fn with_tool_call_id(mut self, v: impl Into<String>) -> Self {
        self.inner.get_mut().unwrap().tool_call_id = Some(v.into());
        self
    }

    /// The opening call's ids, carried opaquely for the Try again path.
    pub fn with_call(mut self, v: Value) -> Self {
        self.inner.get_mut().unwrap().call = Some(v);
        self
    }

    /// Install (or clear) the `connection.update` emitter.
    pub fn set_on_change(&self, hook: Option<ChangeHook>) {
        self.inner.lock().unwrap().on_change = hook;
    }

    pub fn op_id(&self) -> String {
        self.inner.lock().unwrap().op_id.clone()
    }

    pub fn created_at(&self) -> f64 {
        self.inner.lock().unwrap().created_at
    }

    pub fn deadline_at(&self) -> f64 {
        self.inner.lock().unwrap().deadline_at
    }

    pub fn session_key(&self) -> String {
        self.inner.lock().unwrap().session_key.clone()
    }

    pub fn profile_key(&self) -> String {
        self.inner.lock().unwrap().profile_key.clone()
    }

    pub fn tool_call_id(&self) -> Option<String> {
        self.inner.lock().unwrap().tool_call_id.clone()
    }

    pub fn call(&self) -> Option<Value> {
        self.inner.lock().unwrap().call.clone()
    }

    pub fn seq(&self) -> u64 {
        self.inner.lock().unwrap().seq
    }

    pub fn settled_at(&self) -> Option<f64> {
        self.inner.lock().unwrap().settled_at
    }

    pub fn settled_by(&self) -> Option<SettleReason> {
        self.inner.lock().unwrap().settled_by
    }

    /// Upstream `operation.wake.is_set()`.
    pub fn wake_is_set(&self) -> bool {
        *self.wake_state.lock().unwrap()
    }

    /// Upstream `operation.wake.clear()`.
    pub fn wake_clear(&self) {
        *self.wake_state.lock().unwrap() = false;
    }

    fn wake_set(&self) {
        *self.wake_state.lock().unwrap() = true;
        self.wake_cvar.notify_all();
    }

    /// Bounded wait for the next transition/settle; true when the flag was
    /// (or became) set. The drive loop calls this, not the transition path.
    pub fn wait_wake_timeout(&self, timeout: Duration) -> bool {
        let guard = self.wake_state.lock().unwrap();
        if *guard {
            return true;
        }
        let (guard, _) = self.wake_cvar.wait_timeout(guard, timeout).unwrap();
        *guard
    }

    /// A clone of the named target, or `None`.
    pub fn target(&self, name: &str) -> Option<Target> {
        self.inner
            .lock()
            .unwrap()
            .targets
            .iter()
            .find(|t| t.name == name)
            .cloned()
    }

    /// Move one target; the contract decides whether `actor` may. Returns
    /// the change, or `None` when the target is already in `to`. Allowed
    /// after settlement: the frozen result stays.
    pub fn transition(
        &self,
        name: &str,
        to: TargetState,
        actor: Actor,
        opts: TransitionOptions,
    ) -> Result<Option<Map<String, Value>>, IllegalTransition> {
        let (op_id, change, snapshot, hook) = {
            let mut inner = self.inner.lock().unwrap();
            let idx = inner
                .targets
                .iter()
                .position(|t| t.name == name)
                .ok_or_else(|| IllegalTransition(format!("unknown target '{name}'")))?;
            if inner.targets[idx].state == to {
                return Ok(None);
            }
            let kind = inner.targets[idx].kind.clone();
            let from = inner.targets[idx].state;
            match allowed(&kind, from, to) {
                Some(a) if a == actor => {}
                _ => {
                    return Err(IllegalTransition(format!(
                        "{kind} {name}: {} -> {} by {}",
                        from.as_str(),
                        to.as_str(),
                        actor.as_str()
                    )));
                }
            }
            {
                let target = &mut inner.targets[idx];
                target.state = to;
                if let Some(detail) = opts.detail {
                    target.detail = detail;
                }
                if let Some(url) = opts.connect_url {
                    target.connect_url = Some(url);
                }
                if let Some(id) = opts.connection_id {
                    target.connection_id = Some(id);
                }
                if let Some(attempt) = opts.attempt {
                    target.attempt = Some(attempt);
                }
                if !opts.extra.is_empty() {
                    target.extra = opts.extra;
                }
            }
            let mut change = Map::new();
            change.insert("target".to_string(), Value::String(name.to_string()));
            change.insert(
                "from".to_string(),
                Value::String(from.as_str().to_string()),
            );
            change.insert("to".to_string(), Value::String(to.as_str().to_string()));
            change.insert(
                "actor".to_string(),
                Value::String(actor.as_str().to_string()),
            );
            change.insert(
                "detail".to_string(),
                Value::String(inner.targets[idx].detail.clone()),
            );
            let snapshot = Self::bump_locked(&mut inner);
            let hook = inner.on_change.clone();
            (inner.op_id.clone(), change, snapshot, hook)
        };
        log::info!(
            "connection op {}: {} {} -> {} by {}",
            op_id,
            name,
            change
                .get("from")
                .and_then(|v| v.as_str())
                .unwrap_or("?"),
            to.as_str(),
            actor.as_str()
        );
        self.wake_set();
        if let Some(hook) = hook {
            hook(Some(change.clone()), snapshot);
        }
        Ok(Some(change))
    }

    /// Replace a target's link, detail, and install phase without a state
    /// change (a repeated failure, or the next step of an install). `actor`
    /// says who produced the new text: a second failure of a backend
    /// attempt is the backend's report, not the user's move, and the frame
    /// must not claim otherwise.
    pub fn refresh(
        &self,
        name: &str,
        connect_url: Option<String>,
        detail: String,
        actor: Actor,
        phase: Option<String>,
    ) -> Result<(), IllegalTransition> {
        let (change, snapshot, hook) = {
            let mut inner = self.inner.lock().unwrap();
            let idx = inner
                .targets
                .iter()
                .position(|t| t.name == name)
                .ok_or_else(|| IllegalTransition(format!("unknown target '{name}'")))?;
            let state = inner.targets[idx].state;
            {
                let target = &mut inner.targets[idx];
                target.connect_url = connect_url;
                target.detail = detail.clone();
                target.phase = phase;
            }
            let mut change = Map::new();
            change.insert("target".to_string(), Value::String(name.to_string()));
            change.insert(
                "from".to_string(),
                Value::String(state.as_str().to_string()),
            );
            change.insert("to".to_string(), Value::String(state.as_str().to_string()));
            change.insert(
                "actor".to_string(),
                Value::String(actor.as_str().to_string()),
            );
            change.insert("detail".to_string(), Value::String(detail));
            let snapshot = Self::bump_locked(&mut inner);
            let hook = inner.on_change.clone();
            (change, snapshot, hook)
        };
        self.wake_set();
        if let Some(hook) = hook {
            hook(Some(change), snapshot);
        }
        Ok(())
    }

    fn fresh_snapshot(inner: &Inner, with_urls: bool) -> Value {
        let targets: Vec<Value> = inner
            .targets
            .iter()
            .map(|t| Value::Object(t.snapshot(with_urls)))
            .collect();
        let mut out = Map::new();
        out.insert("op_id".to_string(), Value::String(inner.op_id.clone()));
        out.insert("seq".to_string(), Value::from(inner.seq));
        out.insert(
            "deadline_at".to_string(),
            number_from_f64(inner.deadline_at),
        );
        out.insert(
            "settled_at".to_string(),
            inner.settled_at.map(number_from_f64).unwrap_or(Value::Null),
        );
        out.insert(
            "settled_by".to_string(),
            inner
                .settled_by
                .map(|b| Value::String(b.as_str().to_string()))
                .unwrap_or(Value::Null),
        );
        out.insert("targets".to_string(), Value::Array(targets));
        Value::Object(out)
    }

    fn result_locked(inner: &Inner, with_urls: bool) -> Value {
        if let Some(frozen) = &inner.settled_snapshot {
            if with_urls {
                return frozen.clone();
            }
            let mut out = frozen.clone();
            if let Some(obj) = out.as_object_mut() {
                if let Some(targets) = obj.get_mut("targets").and_then(|v| v.as_array_mut())
                {
                    for t in targets {
                        if let Some(o) = t.as_object_mut() {
                            o.remove("connect_url");
                        }
                    }
                }
            }
            return out;
        }
        Self::fresh_snapshot(inner, with_urls)
    }

    /// Advance the write counter and take the snapshot that frame carries.
    /// After settlement the frozen snapshot is the frame, seq included: a
    /// later write changes nothing the renderer can see.
    fn bump_locked(inner: &mut Inner) -> Value {
        if inner.settled_snapshot.is_none() {
            inner.seq += 1;
        }
        Self::result_locked(inner, true)
    }

    /// Upstream `all_resolved`.
    pub fn all_resolved(&self) -> bool {
        let inner = self.inner.lock().unwrap();
        !inner.targets.is_empty()
            && inner.targets.iter().all(|t| t.resolved())
    }

    /// Upstream `settled`.
    pub fn settled(&self) -> bool {
        self.inner.lock().unwrap().settled_at.is_some()
    }

    /// Seconds until the server-owned deadline, floored at zero.
    pub fn remaining_seconds(&self, now: Option<f64>) -> f64 {
        let deadline = self.inner.lock().unwrap().deadline_at;
        (deadline - now.unwrap_or_else(now_seconds)).max(0.0)
    }

    /// Compare-and-set: the first caller freezes the result.
    pub fn settle(&self, by: SettleReason, now: Option<f64>) -> bool {
        let (op_id, snapshot, hook, outcomes) = {
            let mut inner = self.inner.lock().unwrap();
            if inner.settled_at.is_some() {
                return false;
            }
            inner.settled_at = Some(now.unwrap_or_else(now_seconds));
            inner.settled_by = Some(by);
            for target in inner.targets.iter_mut() {
                if !target.resolved() {
                    target.state = TargetState::NotConnected;
                }
            }
            let snapshot = Self::bump_locked(&mut inner);
            inner.settled_snapshot = Some(snapshot.clone());
            let hook = inner.on_change.clone();
            let outcomes = inner
                .targets
                .iter()
                .map(|t| format!("{}={}", t.name, t.state.as_str()))
                .collect::<Vec<_>>()
                .join(", ");
            (inner.op_id.clone(), snapshot, hook, outcomes)
        };
        log::info!("connection op {op_id} settled by {}: {outcomes}", by.as_str());
        self.wake_set();
        if let Some(hook) = hook {
            hook(None, snapshot);
        }
        true
    }

    /// Upstream `settle_if_all_resolved`.
    pub fn settle_if_all_resolved(&self) -> bool {
        if !self.all_resolved() {
            return false;
        }
        self.settle(SettleReason::AllResolved, None)
    }

    /// The renderer frame: identity, server-owned deadline, live target
    /// snapshots (links included, the panel owns them).
    pub fn snapshot(&self, with_urls: bool) -> Value {
        let inner = self.inner.lock().unwrap();
        Self::result_locked(&inner, with_urls)
    }

    /// The model-facing result: cards-only fields stripped. `instructions`
    /// are the card's text for the user and stay until settlement; the
    /// model reads `state`, never `resolved` or `launch`.
    pub fn result(&self, with_urls: bool) -> Value {
        let mut out = {
            let inner = self.inner.lock().unwrap();
            Self::result_locked(&inner, with_urls)
        };
        if let Some(obj) = out.as_object_mut() {
            if let Some(targets) = obj.get_mut("targets").and_then(|v| v.as_array_mut()) {
                for t in targets {
                    if let Some(o) = t.as_object_mut() {
                        o.remove("connection_id");
                        o.remove("resolved");
                        o.remove("launch");
                    }
                }
            }
            let settled = obj
                .get("settled_at")
                .is_some_and(|v| !v.is_null());
            if settled {
                if let Some(targets) = obj.get_mut("targets").and_then(|v| v.as_array_mut())
                {
                    for t in targets {
                        if let Some(o) = t.as_object_mut() {
                            o.remove("instructions");
                        }
                    }
                }
            }
        }
        out
    }

    /// The `connection.request` payload and the resume snapshot: identity,
    /// live target snapshots (links included), server-owned deadline.
    pub fn request_payload(&self) -> Value {
        let inner = self.inner.lock().unwrap();
        let targets: Vec<Value> = inner
            .targets
            .iter()
            .map(|t| Value::Object(t.snapshot(true)))
            .collect();
        let seq = inner.seq;
        let mut out = Map::new();
        out.insert("op_id".to_string(), Value::String(inner.op_id.clone()));
        out.insert("seq".to_string(), Value::from(seq));
        out.insert(
            "deadline_at".to_string(),
            number_from_f64(inner.deadline_at),
        );
        out.insert(
            "timeout_seconds".to_string(),
            number_from_f64(OPERATION_DEADLINE_SECONDS),
        );
        out.insert("targets".to_string(), Value::Array(targets));
        if let Some(id) = &inner.tool_call_id {
            out.insert("tool_call_id".to_string(), Value::String(id.clone()));
        }
        Value::Object(out)
    }
}
