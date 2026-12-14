//! Admission-owned production exec; observers never own the worker lifetime.
//!
//! PARITY: `gateway/session_managed_worker.py` @ a6d60ed (whole module, 801
//! LOC). Frame encoding and the `ACTIVITY_FRAME` contract come from
//! `agent/managed_worker.py` at the same pin, which is this module's wire
//! dependency.
//!
//! TRANSLATION NOTE: the owner loop, persistence, policy construction,
//! credentials, and the profile secret scope are separate ledger rows and are
//! not ported. Their outcomes enter this module as explicit arguments (parsed
//! policy values, frozen config, reservation scope, session usage rows);
//! everything this module decides — admission selection, turn flags, control
//! backpressure, stop deadlines, frame validity, prompt fences, loss
//! settlement, and usage lineage — is implemented, not stubbed. The full
//! `execute_managed` coroutine cannot run until those lanes merge; its
//! per-frame decisions are exposed as `classify_frame` and the state helpers
//! below so callers compose the same sequence without a Python runtime.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

/// PARITY: `HELLO_SECONDS`, `STOP_ACK_SECONDS`, `LOSS_RECORD_WAIT_S`,
/// `agent.managed_worker.MAX_FRAME`, and the 16-slot control queue.
pub const HELLO_SECONDS: f64 = 60.0;
pub const STOP_ACK_SECONDS: f64 = 30.0;
pub const LOSS_RECORD_WAIT_S: f64 = 10.0;
pub const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;
pub const CONTROL_QUEUE: usize = 16;

/// PARITY: `ACTIVITY_FRAME` — `{'type': 'activity'}`.
pub const ACTIVITY_FRAME_TYPE: &str = "activity";

/// PARITY: `AuthorityRefusal.reason` values and `ManagedExecutionUnknown`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManagedWorkerError {
    Refusal(&'static str),
    InvalidBootstrap,
    Unknown,
    Io(String),
}

impl ManagedWorkerError {
    pub fn reason(&self) -> &str {
        match self {
            Self::Refusal(reason) => reason,
            Self::InvalidBootstrap => "invalid_managed_worker_bootstrap",
            Self::Unknown => "managed_worker_unknown",
            Self::Io(_) => "managed_worker_lost",
        }
    }
}

impl fmt::Display for ManagedWorkerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason())
    }
}

impl std::error::Error for ManagedWorkerError {}

fn refused(reason: &'static str) -> ManagedWorkerError {
    ManagedWorkerError::Refusal(reason)
}

fn io_error(err: io::Error) -> ManagedWorkerError {
    ManagedWorkerError::Io(err.to_string())
}

fn serde_error(err: serde_json::Error) -> ManagedWorkerError {
    ManagedWorkerError::Io(err.to_string())
}

// ── wire frames ───────────────────────────────────────────────────────────────

/// PARITY: `agent.managed_worker.encode_frame`: compact JSON, one line, and a
/// hard 4 MiB cap. `serde_json` emits UTF-8 rather than Python's
/// `ensure_ascii=True`; the parsed frame is identical.
pub fn encode_frame(frame: &Map<String, Value>) -> Result<Vec<u8>, ManagedWorkerError> {
    let mut data = serde_json::to_vec(frame).map_err(serde_error)?;
    data.push(b'\n');
    if data.len() > MAX_FRAME_BYTES {
        return Err(refused("managed_worker_frame_too_large"));
    }
    Ok(data)
}

/// PARITY: `agent.managed_worker.read_frame`: EOF, missing trailing newline,
/// oversized line, and non-object JSON each have their upstream error. Reading
/// is capped at `MAX_FRAME_BYTES + 1` so a flooding child cannot grow memory.
pub fn read_frame<R: Read>(reader: &mut R) -> Result<Map<String, Value>, ManagedWorkerError> {
    let mut line = Vec::with_capacity(256);
    let mut buf = [0u8; 4096];
    loop {
        let n = reader.read(&mut buf).map_err(io_error)?;
        if n == 0 {
            if line.is_empty() {
                return Err(refused("managed_worker_pipe_closed"));
            }
            return Err(refused("managed_worker_frame_too_large"));
        }
        if let Some(pos) = buf[..n].iter().position(|byte| *byte == b'\n') {
            line.extend_from_slice(&buf[..=pos]);
            break;
        }
        line.extend_from_slice(&buf[..n]);
        if line.len() > MAX_FRAME_BYTES {
            return Err(refused("managed_worker_frame_too_large"));
        }
    }
    if line.len() > MAX_FRAME_BYTES {
        return Err(refused("managed_worker_frame_too_large"));
    }
    match serde_json::from_slice::<Value>(&line) {
        Ok(Value::Object(frame)) => Ok(frame),
        Ok(_) => Err(refused("invalid_managed_worker_frame")),
        Err(_) => Err(refused("invalid_managed_worker_frame")),
    }
}

pub fn is_activity_frame(frame: &Map<String, Value>) -> bool {
    frame.len() == 1 && frame.get("type").and_then(Value::as_str) == Some(ACTIVITY_FRAME_TYPE)
}

// ── admission policy ──────────────────────────────────────────────────────────

/// PARITY: the fields `policy_if_managed` reads from a frozen session policy.
/// The frozen creation snapshot, not current profile config, chooses execution.
pub struct ManagedPolicy {
    pub ignore_user_config: bool,
    pub kanban_json: Option<String>,
    pub config: Value,
    pub request: Value,
    pub platform: String,
}

/// PARITY: `policy_if_managed` (upstream lines 45-60). Bypass (safe/config-only/
/// kanban) sessions always execute out of process; ordinary local sessions only
/// under the explicit custom-provider opt-in. An opted-in policy that cannot
/// supply a custom CLI route is refused, never silently run in process.
pub fn policy_if_managed(policy: &ManagedPolicy) -> Result<bool, ManagedWorkerError> {
    if policy.ignore_user_config || policy.kanban_json.is_some() {
        return Ok(true);
    }
    let enabled = policy
        .config
        .get("gateway")
        .and_then(|gateway| gateway.get("managed_workers"))
        == Some(&Value::Bool(true));
    if !enabled {
        return Ok(false);
    }
    let provider = policy.request.get("provider").and_then(Value::as_str);
    let base_url = policy
        .request
        .get("base_url")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if policy.platform != "cli" || provider != Some("custom") || base_url.is_empty() {
        return Err(refused("unsupported_managed_policy"));
    }
    Ok(true)
}

// ── turn flags / bootstrap ────────────────────────────────────────────────────

/// PARITY: the `turn_v1` object `_bootstrap` writes into the hydrated request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnV1 {
    pub finite: bool,
    pub unattended: bool,
    pub yolo: bool,
    pub surface: Option<Value>,
    pub display: Option<Value>,
}

impl TurnV1 {
    /// PARITY: the `turn_v1` arm of `_bootstrap` (upstream lines 76-80).
    pub fn from_payload(payload: &Map<String, Value>, yolo: bool) -> Self {
        let surface = payload
            .get("surface_v1")
            .filter(|value| !value.is_null())
            .cloned();
        let display = payload
            .get("display_v1")
            .filter(|value| !value.is_null())
            .cloned();
        Self {
            finite: payload.get("finite").and_then(Value::as_bool).unwrap_or(false),
            unattended: payload.get("unattended") == Some(&Value::Bool(true)),
            yolo,
            surface,
            display,
        }
    }

    pub fn to_value(&self) -> Value {
        let mut turn = Map::new();
        turn.insert("finite".into(), Value::Bool(self.finite));
        turn.insert("unattended".into(), Value::Bool(self.unattended));
        turn.insert("yolo".into(), Value::Bool(self.yolo));
        if let Some(surface) = &self.surface {
            turn.insert("surface_v1".into(), surface.clone());
        }
        if let Some(display) = &self.display {
            turn.insert("display_v1".into(), display.clone());
        }
        Value::Object(turn)
    }

    /// PARITY: `worker_turn_scope` (upstream lines 136-148) plus the child-side
    /// bootstrap check. The three flags must be exactly the closed set, all
    /// booleans, `unattended` implies `finite`, and restored surface/display
    /// values are refused here as `invalid_managed_worker_bootstrap`.
    pub fn validate(value: &Value) -> Result<Self, ManagedWorkerError> {
        let object = value.as_object().ok_or(ManagedWorkerError::InvalidBootstrap)?;
        let flags = ["finite", "unattended", "yolo"];
        if object.len() != flags.len() + usize::from(object.contains_key("surface_v1"))
            + usize::from(object.contains_key("display_v1"))
            || !flags.iter().all(|key| object.get(*key).is_some_and(Value::is_boolean))
            || !object
                .keys()
                .all(|key| flags.contains(&key.as_str()) || key == "surface_v1" || key == "display_v1")
        {
            return Err(ManagedWorkerError::InvalidBootstrap);
        }
        let finite = object["finite"].as_bool().unwrap_or(false);
        let unattended = object["unattended"].as_bool().unwrap_or(false);
        if unattended && !finite {
            return Err(ManagedWorkerError::InvalidBootstrap);
        }
        let surface = match object.get("surface_v1") {
            Some(value) if !value.is_object() => return Err(ManagedWorkerError::InvalidBootstrap),
            other => other.cloned(),
        };
        let display = match object.get("display_v1") {
            Some(value) if !value.is_object() => return Err(ManagedWorkerError::InvalidBootstrap),
            other => other.cloned(),
        };
        Ok(Self {
            finite,
            unattended,
            yolo: object["yolo"].as_bool().unwrap_or(false),
            surface,
            display,
        })
    }
}

/// PARITY: `activity_interval` — wedge detection off keeps the 30 s cadence;
/// otherwise one quarter of the timeout, clamped to [0.05, 30] seconds.
pub fn activity_interval(wedge_timeout: f64) -> f64 {
    if wedge_timeout <= 0.0 {
        30.0
    } else {
        (wedge_timeout / 4.0).clamp(0.05, 30.0)
    }
}

/// Inputs `_bootstrap` hydrates. Values produced by unported lanes (`construct_v1`,
/// recovered secrets, the frozen config, the reservation scope) are supplied by
/// the caller; the hydration, turn flags and frame shape are implemented here.
pub struct BootstrapParts<'a> {
    pub home: &'a str,
    pub scope: &'a Map<String, Value>,
    pub policy: &'a Map<String, Value>,
    pub config: Value,
    pub terminal: Value,
    pub request: Value,
    pub construct: Value,
    pub api_key: Option<&'a str>,
    pub text: &'a str,
    pub route: &'a str,
    pub user_id: &'a str,
    pub chat_id: &'a str,
    pub turn_author: Value,
    pub safe_mode: bool,
    pub ignore_user_config: bool,
    pub payload: &'a Map<String, Value>,
    pub yolo: bool,
    pub wedge_timeout: f64,
}

/// PARITY: `_bootstrap` (upstream lines 63-95). Secret refs are cleared after
/// hydration (set to `None` in the dataclass), never left pointing at a source
/// the child cannot read.
pub fn build_bootstrap(parts: &BootstrapParts<'_>) -> Result<Map<String, Value>, ManagedWorkerError> {
    let mut request = parts.request.clone();
    let request_object = request
        .as_object_mut()
        .ok_or(ManagedWorkerError::InvalidBootstrap)?;
    request_object.insert("turn_v1".into(), TurnV1::from_payload(parts.payload, parts.yolo).to_value());
    request_object.insert("construct_v1".into(), parts.construct.clone());
    request_object.insert(
        "activity_frames_v1".into(),
        json!({ "interval": activity_interval(parts.wedge_timeout) }),
    );

    let mut policy = parts.policy.clone();
    policy.insert(
        "config_json".into(),
        Value::String(serde_json::to_string(&parts.config).map_err(serde_error)?),
    );
    policy.insert(
        "request_json".into(),
        Value::String(serde_json::to_string(&request).map_err(serde_error)?),
    );
    policy.insert(
        "terminal_json".into(),
        Value::String(serde_json::to_string(&parts.terminal).map_err(serde_error)?),
    );
    policy.insert("credential_ref".into(), Value::Null);
    policy.insert("config_secret_ref".into(), Value::Null);

    let mut frame = json!({
        "version": 1,
        "home": parts.home,
        "scope": parts.scope,
        "policy": policy,
        "api_key": parts.api_key.map(Value::String).unwrap_or(Value::Null),
        "text": parts.text,
        "route": parts.route,
        "user_id": parts.user_id,
        "chat_id": parts.chat_id,
        "turn_author": parts.turn_author,
        "safe_mode": parts.safe_mode,
        "ignore_user_config": parts.ignore_user_config,
    });
    if let Some(attachments) = parts.payload.get("attachments_v1") {
        frame
            .as_object_mut()
            .expect("json! object")
            .insert("attachments_v1".into(), attachments.clone());
    }
    Ok(frame)
}

/// PARITY: the read side of `worker_turn_scope`: `None` when the frame binds
/// nothing, `Some` when the child must apply one turn's flags.
pub fn turn_scope_from_frame(frame: &Map<String, Value>) -> Result<Option<TurnV1>, ManagedWorkerError> {
    let request = frame
        .get("policy")
        .and_then(|policy| policy.get("request_json"))
        .and_then(Value::as_str)
        .unwrap_or("{}");
    let request: Value = serde_json::from_str(request).map_err(|_| ManagedWorkerError::InvalidBootstrap)?;
    match request.get("turn_v1") {
        None | Some(Value::Null) => Ok(None),
        Some(turn) => TurnV1::validate(turn).map(Some),
    }
}

// ── frozen config ─────────────────────────────────────────────────────────────

/// PARITY: `_worker_config` (upstream lines 98-113). `command_allowlist` is
/// approval state: a bypass session never reads the live profile, and a
/// relative profile id never resolves to a home.
pub fn frozen_worker_config(
    mut config: Value,
    ignore_user_config: bool,
    home: &Path,
    live_config: Option<&Value>,
) -> Value {
    if ignore_user_config || !home.is_absolute() {
        return config;
    }
    if let Some(object) = config.as_object_mut() {
        object.remove("command_allowlist");
        if let Some(allowlist) = live_config
            .and_then(|live| live.get("command_allowlist"))
            .filter(|value| !value.is_null())
        {
            object.insert("command_allowlist".into(), allowlist.clone());
        }
    }
    config
}

/// PARITY: `bootstrapped config.yaml` read used by `_worker_config`: a missing
/// or malformed file is an absent live config, not a fabricated allowlist.
pub fn read_live_config(path: &Path) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    serde_yaml::from_str(&text).ok()
}

// ── managed worker supervision ────────────────────────────────────────────────

#[derive(Debug)]
struct WorkerShared {
    frames: VecDeque<Result<Map<String, Value>, ManagedWorkerError>>,
    demand: u64,
    requested: bool,
    last_frame_at: Instant,
    stop: bool,
    stopped_at: Option<Instant>,
    closed: bool,
}

/// PARITY: `ManagedWorker` (upstream lines 157-368). Control frames run through
/// a bounded channel on a dedicated writer thread; a dedicated reader thread
/// owns stdout so a parked pipe read never blocks another worker. Both threads
/// are real OS threads, not an async executor.
pub struct ManagedWorker {
    process: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    commands: SyncSender<Map<String, Value>>,
    writer: Option<JoinHandle<()>>,
    reader: Option<JoinHandle<()>>,
    shared: Arc<Mutex<WorkerShared>>,
    arrived: Arc<Condvar>,
    demand_changed: Arc<Condvar>,
    verified_pid: Option<i32>,
    stop_cause: Option<String>,
}

fn write_control(stdin: &Mutex<ChildStdin>, frame: &Map<String, Value>) -> Result<(), ManagedWorkerError> {
    let data = encode_frame(frame)?;
    let mut stdin = stdin.lock().map_err(|_| refused("managed_worker_lost"))?;
    stdin.write_all(&data).map_err(io_error)?;
    stdin.flush().map_err(io_error)
}

impl ManagedWorker {
    /// Spawn a real child as a new process group (POSIX `start_new_session`),
    /// with piped stdin/stdout and inherited stderr by default.
    pub fn spawn(command: &mut Command) -> Result<Self, ManagedWorkerError> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        #[cfg(unix)]
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
        let child = command.spawn().map_err(io_error)?;
        Self::from_child(child)
    }

    /// Adopt an already spawned child with piped stdin/stdout.
    pub fn from_child(mut child: Child) -> Result<Self, ManagedWorkerError> {
        let stdin = child.stdin.take().ok_or_else(|| refused("managed_worker_lost"))?;
        let stdout = child.stdout.take().ok_or_else(|| refused("managed_worker_lost"))?;
        let shared = Arc::new(Mutex::new(WorkerShared {
            frames: VecDeque::new(),
            demand: 0,
            requested: false,
            last_frame_at: Instant::now(),
            stop: false,
            stopped_at: None,
            closed: false,
        }));
        let arrived = Arc::new(Condvar::new());
        let demand_changed = Arc::new(Condvar::new());
        let stdin = Arc::new(Mutex::new(stdin));
        let (commands, incoming): (SyncSender<Map<String, Value>>, Receiver<Map<String, Value>>) =
            mpsc::sync_channel(CONTROL_QUEUE);

        let writer_shared = Arc::clone(&shared);
        let writer_arrived = Arc::clone(&arrived);
        let writer_stdin = Arc::clone(&stdin);
        let writer = thread::spawn(move || loop {
            if writer_shared.lock().expect("worker state").closed {
                break;
            }
            match incoming.recv_timeout(Duration::from_millis(500)) {
                Ok(frame) => {
                    if write_control(&writer_stdin, &frame).is_err() {
                        writer_shared.lock().expect("worker state").closed = true;
                        writer_arrived.notify_all();
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        });

        let reader_shared = Arc::clone(&shared);
        let reader_arrived = Arc::clone(&arrived);
        let reader_demand = Arc::clone(&demand_changed);
        let mut stdout: ChildStdout = stdout;
        let reader = thread::spawn(move || loop {
            {
                let mut state = reader_shared.lock().expect("worker state");
                while state.demand == 0 && !state.closed {
                    state = reader_demand.wait(state).expect("worker state");
                }
                if state.closed {
                    break;
                }
                state.demand -= 1;
            }
            // One demand reads one TURN frame. Activity frames only refresh the
            // wedge clock, so keep reading on the same demand (upstream
            // `_read_turn_frame`) instead of leaving a parked turn with no read.
            let item = loop {
                match read_frame(&mut stdout) {
                    Ok(frame) if is_activity_frame(&frame) => {
                        reader_shared.lock().expect("worker state").last_frame_at = Instant::now();
                        continue;
                    }
                    Ok(frame) => break Ok(frame),
                    Err(error) => break Err(error),
                }
            };
            match item {
                Ok(frame) => {
                    let mut state = reader_shared.lock().expect("worker state");
                    state.frames.push_back(Ok(frame));
                    reader_arrived.notify_all();
                }
                Err(error) => {
                    let mut state = reader_shared.lock().expect("worker state");
                    if !state.closed {
                        state.frames.push_back(Err(error));
                        reader_arrived.notify_all();
                    }
                    break;
                }
            }
        });

        Ok(Self {
            process: child,
            stdin,
            commands,
            writer: Some(writer),
            reader: Some(reader),
            shared,
            arrived,
            demand_changed,
            verified_pid: None,
            stop_cause: None,
        })
    }

    pub fn pid(&self) -> u32 {
        self.process.id()
    }

    /// The verified interpreter pid from the committed reservation, when it
    /// differs from the launcher handle. Signal both on teardown.
    pub fn set_verified_pid(&mut self, pid: i32) {
        self.verified_pid = Some(pid);
    }

    pub fn stop_cause(&self) -> Option<&str> {
        self.stop_cause.as_deref()
    }

    pub fn set_stop_cause(&mut self, cause: Option<String>) {
        self.stop_cause = cause;
    }

    pub fn is_stopped(&self) -> bool {
        self.shared.lock().map_or(true, |state| state.stop)
    }

    pub fn last_frame_at(&self) -> Instant {
        self.shared
            .lock()
            .map_or_else(|_| Instant::now(), |state| state.last_frame_at)
    }

    /// PARITY: `control` (upstream lines 250-260) and the `stopped_at` latch:
    /// only the FIRST Stop opens the acknowledgment budget; repeats never renew.
    pub fn control(&self, frame: &Map<String, Value>) -> Result<(), ManagedWorkerError> {
        {
            let mut state = self.shared.lock().map_err(|_| refused("managed_worker_lost"))?;
            if state.closed {
                return Err(refused("managed_worker_lost"));
            }
            if is_stop_frame(frame) {
                if state.stopped_at.is_none() {
                    state.stopped_at = Some(Instant::now());
                }
                state.stop = true;
                self.arrived.notify_all();
            }
        }
        match self.commands.try_send(frame.clone()) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err(refused("worker_control_backpressure")),
            Err(TrySendError::Disconnected(_)) => Err(refused("managed_worker_lost")),
        }
    }

    /// PARITY: `interrupt` and `respond` (upstream lines 300-306).
    pub fn interrupt(&self) -> Result<(), ManagedWorkerError> {
        self.control(&json!({ "type": "stop" }).as_object().expect("json! object"))
    }

    pub fn respond(
        &self,
        kind: &str,
        prompt_id: &str,
        value: &Value,
    ) -> Result<(), ManagedWorkerError> {
        self.control(&json!({
            "type": kind, "prompt_id": prompt_id, "value": value,
        }).as_object().expect("json! object"))
    }

    /// PARITY: `send` (upstream lines 308-311). A write holds the stdin mutex,
    /// the same serialization the upstream `write_lock` provides.
    pub fn send(&self, frame: &Map<String, Value>) -> Result<(), ManagedWorkerError> {
        write_control(&self.stdin, frame)?;
        Ok(())
    }

    /// PARITY: `next_frame` (upstream lines 268-299). With no Stop, `timeout`
    /// bounds the hello wait; once a Stop is latched, `ack` is one total budget
    /// from the first Stop, regardless of further frames or repeated Stops.
    pub fn next_frame(
        &mut self,
        timeout: Option<Duration>,
        ack: Duration,
    ) -> Result<Map<String, Value>, ManagedWorkerError> {
        {
            let mut state = self.shared.lock().map_err(|_| refused("managed_worker_lost"))?;
            if state.frames.is_empty() && !state.requested {
                state.requested = true;
                state.demand += 1;
                self.demand_changed.notify_all();
            }
        }
        let started = Instant::now();
        loop {
            let mut state = self.shared.lock().map_err(|_| refused("managed_worker_lost"))?;
            if let Some(item) = state.frames.front() {
                let error = item.clone().err();
                if let Some(error) = error {
                    return Err(error); // stays queued: every later read fails the same way
                }
                let frame = state.frames.pop_front().expect("checked front");
                state.requested = false;
                return Ok(frame);
            }
            if !state.stop {
                match timeout {
                    None => {
                        state = self.arrived.wait(state).map_err(|_| refused("managed_worker_lost"))?;
                    }
                    Some(budget) => {
                        let remaining = budget.saturating_sub(started.elapsed());
                        if remaining.is_zero() {
                            return Err(refused("managed_worker_hello_timeout"));
                        }
                        let (next, _) = self
                            .arrived
                            .wait_timeout(state, remaining)
                            .map_err(|_| refused("managed_worker_lost"))?;
                        state = next;
                    }
                }
                continue;
            }
            let deadline = state
                .stopped_at
                .unwrap_or_else(Instant::now)
                .checked_add(ack)
                .unwrap_or_else(Instant::now);
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(refused("managed_worker_stopped"));
            }
            let (next, _) = self
                .arrived
                .wait_timeout(state, remaining)
                .map_err(|_| refused("managed_worker_lost"))?;
            state = next;
            if state.frames.is_empty() {
                return Err(refused("managed_worker_stopped"));
            }
        }
    }

    /// PARITY: `_signal_worker` / `_signal_group` (upstream lines 313-339).
    /// Verified pid first, then the POSIX process group when this handle still
    /// leads one, then the handle itself. No psutil birth check: that helper is
    /// an unported lane; the owner passes the verified pid after reservation.
    fn signal(&mut self, kill: bool) {
        let signal = if kill { libc::SIGKILL } else { libc::SIGTERM };
        if let Some(pid) = self.verified_pid {
            if pid != self.process.id() as i32 {
                unsafe {
                    libc::kill(pid, signal);
                }
            }
        }
        let pid = self.process.id() as i32;
        #[cfg(unix)]
        {
            let group = unsafe { libc::getpgid(pid) };
            if group == pid {
                unsafe {
                    libc::killpg(pid, signal);
                }
                return;
            }
        }
        unsafe {
            libc::kill(pid, signal);
        }
    }

    /// PARITY: `close` (upstream lines 341-367): graceful signal, bounded wait,
    /// SIGKILL escalation, then join writer/reader and close the pipes.
    pub fn close(mut self) {
        {
            let mut state = self.shared.lock().expect("worker state");
            state.closed = true;
            state.demand += 1; // release a reader parked between frames
            self.demand_changed.notify_all();
            self.arrived.notify_all();
        }
        let mut reaped = matches!(self.process.try_wait(), Ok(Some(_)));
        if !reaped {
            self.signal(false);
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if matches!(self.process.try_wait(), Ok(Some(_))) {
                    reaped = true;
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        if !reaped {
            self.signal(true);
            let _ = self.process.wait();
        }
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
        drop(self.stdin.take()); // EOF for the child and for our own reader
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

pub fn is_stop_frame(frame: &Map<String, Value>) -> bool {
    frame.len() == 1 && frame.get("type").and_then(Value::as_str) == Some("stop")
}

/// PARITY: `interrupt_managed` (upstream lines 370-377) after the authority's
/// authorization and generation checks have succeeded.
pub fn interrupt_registered(worker: &ManagedWorker) -> bool {
    worker.interrupt().is_ok()
}

// ── prompt frames ─────────────────────────────────────────────────────────────

/// PARITY: `live.controls.pending` / `remote_responders` fields `_prompt_frame`
/// reads and writes (upstream lines 380-417).
#[derive(Debug, Default)]
pub struct PromptControls {
    pub pending: HashMap<String, String>,
    pub remote_responders: HashSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptDisposition {
    Ignored,
    Settled {
        prompt_id: String,
        event_type: Option<String>,
    },
    Approval {
        prompt_id: String,
        data: Value,
    },
    Clarify {
        prompt_id: String,
        question: String,
        choices: Vec<String>,
        multi_select: bool,
    },
}

/// PARITY: `_prompt_frame` (upstream lines 380-417). A worker can only settle
/// prompts it opened; a duplicate id, a malformed frame, or a full responder
/// table is refused. The authority's approval/clarify registration consumes the
/// returned disposition on the owner loop.
pub fn apply_prompt_frame(
    controls: &mut PromptControls,
    frame: &Map<String, Value>,
) -> Result<PromptDisposition, ManagedWorkerError> {
    let kind = frame.get("type").and_then(Value::as_str);
    if kind == Some("prompt_settled") && frame.len() == 2 && frame.contains_key("prompt_id") {
        let prompt_id = frame["prompt_id"].as_str().unwrap_or_default().to_string();
        let event_type = controls
            .pending
            .remove(&prompt_id)
            .map(|saved| format!("{saved}.settled"));
        controls.remote_responders.remove(&prompt_id);
        return Ok(PromptDisposition::Settled {
            prompt_id,
            event_type,
        });
    }
    if kind != Some("approval") && kind != Some("clarify") {
        return Ok(PromptDisposition::Ignored);
    }
    if controls.remote_responders.len() >= CONTROL_QUEUE {
        return Err(refused("worker_control_backpressure"));
    }
    let prompt_id = if kind == Some("approval") {
        let fields = [
            "request_id",
            "command",
            "description",
            "allow_session",
            "allow_permanent",
            "smart_denied",
            "edit",
        ];
        let data = frame
            .get("data")
            .and_then(Value::as_object)
            .ok_or_else(|| refused("invalid_worker_frame"))?;
        if frame.len() != 2
            || data
                .keys()
                .any(|key| !fields.contains(&key.as_str()))
        {
            return Err(refused("invalid_worker_frame"));
        }
        let id = data
            .get("request_id")
            .and_then(Value::as_str)
            .ok_or_else(|| refused("invalid_worker_frame"))?;
        id.to_string()
    } else {
        let keys = ["type", "prompt_id", "question", "choices", "multi_select"];
        let choices = frame.get("choices").and_then(Value::as_array);
        if frame.len() != keys.len()
            || keys.iter().any(|key| !frame.contains_key(*key))
            || !frame["question"].is_string()
            || !choices.is_some_and(|choices| choices.iter().all(Value::is_string))
            || !frame["multi_select"].is_boolean()
        {
            return Err(refused("invalid_worker_frame"));
        }
        frame["prompt_id"]
            .as_str()
            .ok_or_else(|| refused("invalid_worker_frame"))?
            .to_string()
    };
    if prompt_id.is_empty()
        || controls.pending.contains_key(&prompt_id)
        || controls.remote_responders.contains(&prompt_id)
    {
        return Err(refused("invalid_worker_frame"));
    }
    controls
        .remote_responders
        .insert(prompt_id.clone());
    if kind == Some("approval") {
        let data = frame["data"].clone();
        controls.pending.insert(prompt_id.clone(), "approval".into());
        Ok(PromptDisposition::Approval { prompt_id, data })
    } else {
        let question = frame["question"].as_str().unwrap_or_default().to_string();
        let choices = frame["choices"]
            .as_array()
            .expect("validated")
            .iter()
            .map(|choice| choice.as_str().unwrap_or_default().to_string())
            .collect();
        let multi_select = frame["multi_select"].as_bool().unwrap_or(false);
        controls.pending.insert(prompt_id.clone(), "clarify".into());
        Ok(PromptDisposition::Clarify {
            prompt_id,
            question,
            choices,
            multi_select,
        })
    }
}

// ── owner-loop frame decisions ────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameAction {
    /// A prompt frame was registered or settled by `PromptControls`.
    Handled,
    Error,
    Ready,
    Delta(String),
    ToolEvent,
    Result(Value),
    Finished,
    Invalid,
}

/// PARITY: the frame fence in `execute_managed` (upstream lines 738-771) plus
/// the exact shape checks of `publish_worker_tool_event`. Prompt frames are
/// handled first, under the session's event-stream lock, as upstream does.
pub fn classify_frame(
    frame: &Map<String, Value>,
    expected_pid: u32,
    accepted_present: bool,
    controls: &mut PromptControls,
) -> Result<FrameAction, ManagedWorkerError> {
    let kind = frame.get("type").and_then(Value::as_str);
    if matches!(kind, Some("prompt_settled" | "approval" | "clarify")) {
        return apply_prompt_frame(controls, frame).map(|_| FrameAction::Handled);
    }
    if frame.len() == 2
        && kind == Some("error")
        && frame.get("reason").and_then(Value::as_str) == Some("managed_worker_failed")
    {
        return Ok(FrameAction::Error);
    }
    if frame.len() == 2
        && kind == Some("ready")
        && frame.get("pid").and_then(Value::as_u64) == Some(u64::from(expected_pid))
    {
        return Ok(FrameAction::Ready);
    }
    if frame.len() == 2 && kind == Some("delta") {
        if let Some(text) = frame.get("text").and_then(Value::as_str) {
            return Ok(FrameAction::Delta(text.to_string()));
        }
    }
    if is_tool_event_frame(frame) {
        return Ok(FrameAction::ToolEvent);
    }
    if frame.len() == 2
        && kind == Some("result")
        && !accepted_present
        && frame.contains_key("result")
    {
        return Ok(FrameAction::Result(frame["result"].clone()));
    }
    if frame.len() == 1 && kind == Some("finished") && accepted_present {
        return Ok(FrameAction::Finished);
    }
    Ok(FrameAction::Invalid)
}

/// PARITY: `publish_worker_tool_event` shape check (upstream lines 129-135).
/// Publishing itself is an unported lane; the decision is exact.
pub fn is_tool_event_frame(frame: &Map<String, Value>) -> bool {
    let kind = frame.get("type").and_then(Value::as_str);
    if kind != Some("tool.start") && kind != Some("tool.complete") {
        return false;
    }
    let mut expected: HashSet<&str> = ["type", "tool_call_id", "name", "args"].into_iter().collect();
    if kind == Some("tool.complete") {
        expected.insert("result");
        expected.insert("is_error");
    }
    frame.len() == expected.len()
        && frame.keys().all(|key| expected.contains(key.as_str()))
        && frame["tool_call_id"].is_string()
        && frame["name"].is_string()
        && frame["args"].is_object()
        && (kind != Some("tool.complete")
            || (frame["result"].is_string() && frame["is_error"].is_boolean()))
}

/// PARITY: the never-run `/moa` result (upstream lines 650-670).
const MOA_MANAGED: &str = "/moa isn't available in this session: safe-mode, config-free, kanban and managed-worker sessions run every turn on their own model. Send the prompt without /moa.";

/// PARITY: `MessageEvent.get_command` + `resolve_command('moa')`, scoped to the
/// one command this module refuses. Other commands are the router's business.
pub fn command_name(text: &str) -> Option<&str> {
    let text = text.trim_start();
    if !text.starts_with('/') {
        return None;
    }
    let raw = text.split_whitespace().next()?[1..].split('@').next()?;
    if raw.is_empty() || raw.contains('/') {
        return None;
    }
    Some(raw)
}

pub fn unsupported_command_result(payload: &Map<String, Value>) -> Option<Value> {
    let text = payload.get("text")?.as_str()?;
    if command_name(text) != Some("moa") {
        return None;
    }
    let mut result = json!({
        "final_response": MOA_MANAGED,
        "messages": [],
    });
    if payload.get("finite") != Some(&Value::Bool(true)) {
        return Some(result);
    }
    let object = result.as_object_mut().expect("json! object");
    object.insert("api_calls".into(), json!(0));
    object.insert("tools".into(), json!([]));
    object.insert("failed".into(), Value::Bool(true));
    object.insert("completed".into(), Value::Bool(false));
    object.insert("error".into(), Value::String(MOA_MANAGED.into()));
    object.insert("failure_reason".into(), Value::String("command_unavailable".into()));
    object.insert("failure_retryable".into(), Value::Bool(false));
    Some(result)
}

// ── generation / loss state ───────────────────────────────────────────────────

/// PARITY: the authority fields the spawn/settlement helpers own:
/// `_managed_spawning`, `pending_stops`, `pending_stop_causes`, `pending_results`.
#[derive(Debug, Default)]
pub struct ManagedAuthorityState {
    pub spawning: HashMap<String, Option<u64>>,
    pub pending_stops: HashMap<String, u64>,
    pub pending_stop_causes: HashMap<String, (u64, String)>,
    pub pending_results: HashMap<String, Value>,
}

impl ManagedAuthorityState {
    /// PARITY: `_mark_spawning` (upstream lines 543-551).
    pub fn mark_spawning(&mut self, session_id: &str, generation: Option<u64>) {
        self.spawning.insert(session_id.to_string(), generation);
    }

    /// PARITY: `_latched_stop_cause` (upstream lines 482-486) — consume once,
    /// and only for the generation that was actually stopped.
    pub fn latched_stop_cause(&mut self, session_id: &str, generation: Option<u64>) -> Option<String> {
        let latched = self.pending_stop_causes.get(session_id)?;
        if Some(latched.0) != generation {
            return None;
        }
        let cause = latched.1.clone();
        self.pending_stop_causes.remove(session_id);
        Some(cause)
    }

    /// PARITY: `_stopped_before_spawn` (upstream lines 554-564).
    pub fn stopped_before_spawn(&mut self, session_id: &str, row: &Map<String, Value>) -> bool {
        let generation = row.get("generation").and_then(Value::as_u64);
        let Some(generation) = generation else {
            return false;
        };
        if self.pending_stops.get(session_id) != Some(&generation) {
            return false;
        }
        self.pending_stops.remove(session_id);
        self.spawning.remove(session_id);
        let cause = self.latched_stop_cause(session_id, Some(generation));
        self.interrupted_before_bootstrap(row, cause.as_deref());
        true
    }

    /// PARITY: `_interrupted_before_bootstrap` (upstream lines 475-479).
    pub fn interrupted_before_bootstrap(&mut self, row: &Map<String, Value>, cause: Option<&str>) {
        let admission_id = row["admission_id"]
            .as_str()
            .expect("admission row");
        let mut result = json!({ "final_response": "", "interrupted": true });
        if let Some(cause) = cause.filter(|cause| !cause.is_empty()) {
            result["interrupt_message"] = Value::String(cause.to_string());
        }
        self.pending_results.insert(
            admission_id.to_string(),
            json!({ "result": result, "usage": {} }),
        );
    }
}

/// PARITY: `_with_stop_cause` (upstream lines 489-494).
pub fn with_stop_cause(
    accepted: &Map<String, Value>,
    stop_cause: Option<&str>,
) -> Map<String, Value> {
    match (accepted.get("interrupted") == Some(&Value::Bool(true)), stop_cause) {
        (true, Some(cause)) => {
            let mut result = accepted.clone();
            result.insert("interrupt_message".into(), Value::String(cause.to_string()));
            result
        }
        _ => accepted.clone(),
    }
}

/// PARITY: `_record_lost_attempt` decision (upstream lines 567-581): a
/// deliberate Stop, a superseded generation, and cancellation are not losses.
pub fn is_recordable_loss(kanban_json: Option<&str>, reason: &str, cancelled: bool) -> bool {
    kanban_json.is_some()
        && !cancelled
        && reason != "managed_worker_stopped"
        && reason != "stale_generation"
}

/// PARITY: the `message.complete` event published for a lost worker (upstream
/// lines 786-798) — outcome `unknown` with the error TurnStatus.
pub fn unknown_completion_event(admission_id: &str) -> Value {
    json!({
        "text": "Worker execution is unknown.",
        "content": "Worker execution is unknown.",
        "admission_id": admission_id,
        "outcome": "unknown",
        "status": "error",
    })
}

// ── settled session usage ─────────────────────────────────────────────────────

/// PARITY: the session row fields used by the usage lineage helpers. Only
/// compression children continue their parent's usage; branches do not.
#[derive(Debug, Clone)]
pub struct SessionUsageRow {
    pub parent_session_id: Option<String>,
    pub compression_child: bool,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub reasoning_tokens: i64,
    pub api_call_count: i64,
    pub model: String,
}

const LINEAGE_LIMIT: usize = 200;

/// PARITY: `_compression_ancestors` (upstream lines 531-540) — root first,
/// excluding the session itself.
pub fn compression_ancestors(
    rows: &HashMap<String, SessionUsageRow>,
    session_id: &str,
) -> Vec<String> {
    let mut ancestors = Vec::new();
    let mut current = rows.get(session_id);
    while let Some(row) = current {
        if !row.compression_child || ancestors.len() >= LINEAGE_LIMIT {
            break;
        }
        let Some(parent) = row.parent_session_id.clone() else {
            break;
        };
        if parent == session_id || ancestors.contains(&parent) {
            break;
        }
        ancestors.push(parent.clone());
        current = rows.get(&parent);
    }
    ancestors.reverse();
    ancestors
}

/// PARITY: `_continuation_path` (upstream lines 519-528) — ids from *start* to
/// *tip* only when *tip* reaches *start* through compression continuations.
pub fn continuation_path(
    rows: &HashMap<String, SessionUsageRow>,
    start: &str,
    tip: &str,
) -> Option<Vec<String>> {
    let mut path = vec![tip.to_string()];
    let mut current = tip.to_string();
    while current != start && path.len() <= LINEAGE_LIMIT {
        let row = rows.get(&current)?;
        if !row.compression_child {
            return None;
        }
        current = row.parent_session_id.clone()?;
        path.push(current.clone());
    }
    (current == start).then(|| {
        path.reverse();
        path
    })
}

/// PARITY: `_settled_session_usage` / lines 496-514. A missing tip means the
/// owner's execution row could not be read; usage is display-only, so the
/// reservation's own row is used and no store failure is fabricated.
pub fn settled_session_usage(
    rows: &HashMap<String, SessionUsageRow>,
    session_id: &str,
    accepted: &Map<String, Value>,
    tip: Option<&str>,
) -> Value {
    let path = tip
        .filter(|tip| *tip != session_id)
        .and_then(|tip| continuation_path(rows, session_id, tip));
    let mut ids = compression_ancestors(rows, session_id);
    ids.extend(path.unwrap_or_else(|| vec![session_id.to_string()]));
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));

    let selected: Vec<&SessionUsageRow> = ids
        .iter()
        .filter_map(|id| rows.get(id))
        .collect();
    let count = |get: fn(&SessionUsageRow) -> i64| -> i64 { selected.iter().map(|row| get(row)).sum() };
    let input = count(|row| row.input_tokens);
    let output = count(|row| row.output_tokens);
    let cache_read = count(|row| row.cache_read_tokens);
    let cache_write = count(|row| row.cache_write_tokens);
    let prompt = input + cache_read + cache_write;
    let model = accepted
        .get("model")
        .and_then(Value::as_str)
        .filter(|model| !model.is_empty())
        .map(str::to_string)
        .or_else(|| selected.last().map(|row| row.model.clone()))
        .unwrap_or_default();
    json!({
        "session_usage": {
            "input_tokens": input,
            "output_tokens": output,
            "cache_read_tokens": cache_read,
            "cache_write_tokens": cache_write,
            "reasoning_tokens": count(|row| row.reasoning_tokens),
            "prompt_tokens": prompt,
            "completion_tokens": output,
            "total_tokens": prompt + output,
            "api_calls": count(|row| row.api_call_count),
            "model": model,
        }
    })
}
