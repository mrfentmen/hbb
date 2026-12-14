//! Rust port of `terminal_backends.process_registry` @ a6d60ed (2190 LOC).
//!
//! Ported behavior: session state, rolling 200k-char output buffer with total
//! count and completion tail/cut, real local spawn with its own process group,
//! reader threads, first-exit-wins finalization, poll/wait/read_log/kill,
//! ownership and task/session queries, and TTL/LRU pruning.
//!
//! Documented blockers (not stubbed): crash checkpoints, gateway watch and
//! heartbeat notices, hosted/sandbox backends, PTY/WSL/systemd scopes,
//! durable result files, exact-value secret scrubbing, and completion notices.
//!
//! checks deferred to CI — agent execution disabled (RULES §0.1).

use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Rolling output cap, in characters (PARITY: MAX_OUTPUT_CHARS).
pub const MAX_OUTPUT_CHARS: usize = 200_000;
/// Default completion tail (PARITY: COMPLETION_OUTPUT_CHARS).
pub const COMPLETION_OUTPUT_CHARS: usize = 2000;
/// Finished-session retention (PARITY: FINISHED_TTL_SECONDS).
pub const FINISHED_TTL_SECONDS: f64 = 1800.0;
/// tracked-session cap (PARITY: MAX_PROCESSES).
pub const MAX_PROCESSES: usize = 64;
/// Default wait window when no timeout is given.
pub const DEFAULT_WAIT: Duration = Duration::from_secs(30);

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

fn new_id() -> String {
    let stamp = ((now() * 1_000_000.0) as u64) & 0xffff_ffff;
    let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("proc_{stamp:08x}{seq:08x}")
}

/// PARITY: `format_uptime_short` (lines 98-106).
pub fn format_uptime_short(seconds: i64) -> String {
    let s = seconds.max(0);
    if s < 60 {
        return format!("{s}s");
    }
    let (mins, secs) = (s / 60, s % 60);
    if mins < 60 {
        return format!("{mins}m {secs}s");
    }
    let (hours, mins) = (mins / 60, mins % 60);
    format!("{hours}h {mins}m")
}

/// Last `limit` characters of `text` (PARITY: `output_tail`).
pub fn output_tail(text: &str, limit: usize) -> String {
    text.chars()
        .rev()
        .take(limit)
        .collect::<Vec<char>>()
        .into_iter()
        .rev()
        .collect()
}

/// Typed spawn failures; no output bytes or environment values are carried.
#[derive(Debug)]
pub enum RegistryError {
    EmptyArgv,
    Spawn(String),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyArgv => write!(f, "process registry: empty argv"),
            Self::Spawn(kind) => write!(f, "process registry: spawn failed: {kind}"),
        }
    }
}

impl std::error::Error for RegistryError {}

/// Inputs for a local background spawn. The caller supplies the environment;
/// nothing is inherited implicitly.
#[derive(Clone, Debug, Default)]
pub struct SpawnOptions {
    pub task_id: String,
    pub owner_task_id: String,
    pub session_key: String,
    pub completion_output_chars: usize,
    pub env: Vec<(String, String)>,
}

/// Observable session state (PARITY: `ProcessSession` fields used by the port).
#[derive(Clone, Debug)]
pub struct SessionData {
    pub id: String,
    pub command: String,
    pub task_id: String,
    pub owner_task_id: String,
    pub session_key: String,
    pub cwd: Option<String>,
    pub pid: Option<u32>,
    pub started_at: f64,
    pub exited: bool,
    pub exited_at: f64,
    pub exit_code: Option<i32>,
    pub completion_reason: String,
    pub termination_source: String,
    pub output_buffer: String,
    pub max_output_chars: usize,
    pub completion_output_chars: usize,
    pub total_output_chars: usize,
    pub notify_on_complete: bool,
    pub handoff_note: String,
}

struct SessionCore {
    data: Mutex<SessionData>,
    done: Condvar,
}

/// A tracked background process. Clones share one locked state.
pub struct ProcessSession {
    id: String,
    core: Arc<SessionCore>,
    child: Arc<Mutex<Option<Child>>>,
}

fn append_locked(data: &mut SessionData, text: &str) {
    data.total_output_chars += text.chars().count();
    data.output_buffer.push_str(text);
    if data.output_buffer.chars().count() > data.max_output_chars {
        data.output_buffer = output_tail(&data.output_buffer, data.max_output_chars);
    }
}

impl ProcessSession {
    fn new(command: String, options: &SpawnOptions, cwd: Option<PathBuf>) -> Self {
        let owner = if options.owner_task_id.is_empty() {
            options.task_id.clone()
        } else {
            options.owner_task_id.clone()
        };
        let data = SessionData {
            id: new_id(),
            command,
            task_id: options.task_id.clone(),
            owner_task_id: owner,
            session_key: options.session_key.clone(),
            cwd: cwd.map(|p| p.to_string_lossy().into_owned()),
            pid: None,
            started_at: now(),
            exited: false,
            exited_at: 0.0,
            exit_code: None,
            completion_reason: "exited".to_owned(),
            termination_source: String::new(),
            output_buffer: String::new(),
            max_output_chars: MAX_OUTPUT_CHARS,
            completion_output_chars: options.completion_output_chars,
            total_output_chars: 0,
            notify_on_complete: false,
            handoff_note: String::new(),
        };
        Self {
            id: data.id.clone(),
            core: Arc::new(SessionCore {
                data: Mutex::new(data),
                done: Condvar::new(),
            }),
            child: Arc::new(Mutex::new(None)),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn snapshot(&self) -> SessionData {
        self.core.data.lock().unwrap().clone()
    }

    /// PARITY: `append_output` — append to the rolling tail under the lock.
    pub fn append_output(&self, text: &str) {
        append_locked(&mut self.core.data.lock().unwrap(), text);
    }

    /// PARITY: `append_output_if_running` — a chunk is either in the kill's
    /// receipt or dropped, never added after the first exit.
    pub fn append_output_if_running(&self, text: &str) -> bool {
        let mut data = self.core.data.lock().unwrap();
        if data.exited {
            return false;
        }
        append_locked(&mut data, text);
        true
    }

    /// PARITY: `mark_exited` — first observer wins.
    pub fn mark_exited(&self, exit_code: i32, reason: &str, source: &str) -> bool {
        let mut data = self.core.data.lock().unwrap();
        if data.exited {
            return false;
        }
        data.exited = true;
        data.exited_at = now();
        data.exit_code = Some(exit_code);
        data.completion_reason = reason.to_owned();
        if !source.is_empty() {
            data.termination_source = source.to_owned();
        }
        drop(data);
        self.core.done.notify_all();
        true
    }

    /// PARITY: `_completion_output` — completion-sized tail plus cut marker.
    pub fn completion_output(&self) -> (String, Option<usize>) {
        let data = self.core.data.lock().unwrap();
        let limit = if data.completion_output_chars == 0 {
            COMPLETION_OUTPUT_CHARS
        } else {
            data.completion_output_chars
        };
        let cut = data.total_output_chars.saturating_sub(limit);
        (
            output_tail(&data.output_buffer, limit),
            (cut > 0).then_some(cut),
        )
    }

    fn set_pid(&self, pid: u32) {
        self.core.data.lock().unwrap().pid = Some(pid);
    }

    fn set_routing(&self, owner: &str, task: &str, session_key: &str, note: &str) {
        let mut data = self.core.data.lock().unwrap();
        data.owner_task_id = owner.to_owned();
        data.task_id = task.to_owned();
        data.session_key = session_key.to_owned();
        data.handoff_note = note.to_owned();
    }

    fn set_notify_on_complete(&self, value: bool) {
        self.core.data.lock().unwrap().notify_on_complete = value;
    }

    fn wait_completion(&self, deadline: Instant) -> bool {
        let mut data = self.core.data.lock().unwrap();
        while !data.exited {
            let remaining = deadline.checked_duration_since(Instant::now());
            let Some(remaining) = remaining else {
                return false;
            };
            let (guard, _) = self.core.done.wait_timeout(data, remaining).unwrap();
            data = guard;
        }
        true
    }
}

#[derive(Default)]
struct RegistryState {
    running: BTreeMap<String, Arc<ProcessSession>>,
    finished: BTreeMap<String, Arc<ProcessSession>>,
    consumed: BTreeSet<String>,
    poll_observed: BTreeSet<String>,
}

/// Thread-safe in-memory registry of background processes.
pub struct ProcessRegistry {
    state: Mutex<RegistryState>,
}

impl Default for ProcessRegistry {
    fn default() -> Self {
        Self::new()
    }
}

fn not_found(session_id: &str) -> Value {
    json!({
        "status": "not_found",
        "error": format!("No process with ID {session_id}")
    })
}

fn read_pipe<R: Read>(mut pipe: R, session: Arc<ProcessSession>) {
    let mut buffer = [0u8; 8192];
    loop {
        match pipe.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => session.append_output(&String::from_utf8_lossy(&buffer[..n])),
        }
    }
}

impl ProcessRegistry {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(RegistryState::default()),
        }
    }

    fn prune_locked(&self, state: &mut RegistryState) {
        let now = now();
        let expired: Vec<String> = state
            .finished
            .iter()
            .filter(|(_, s)| now - s.snapshot().started_at > FINISHED_TTL_SECONDS)
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            state.finished.remove(&id);
        }
        let total = state.running.len() + state.finished.len();
        if total > MAX_PROCESSES {
            let mut oldest: Vec<(String, f64)> = state
                .finished
                .iter()
                .map(|(id, s)| (id.clone(), s.snapshot().started_at))
                .collect();
            oldest.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            for (id, _) in oldest.into_iter().take(total - MAX_PROCESSES) {
                state.finished.remove(&id);
            }
        }
        let tracked: BTreeSet<String> = state
            .running
            .keys()
            .chain(state.finished.keys())
            .cloned()
            .collect();
        state.consumed.retain(|id| tracked.contains(id));
        state.poll_observed.retain(|id| tracked.contains(id));
    }

    fn track(&self, session: Arc<ProcessSession>) {
        let mut state = self.state.lock().unwrap();
        state.running.insert(session.id().to_owned(), session);
        self.prune_locked(&mut state);
    }

    fn reconcile(&self, session: &Arc<ProcessSession>) {
        if !session.snapshot().exited {
            return;
        }
        let mut state = self.state.lock().unwrap();
        if state.running.remove(session.id()).is_some() {
            state
                .finished
                .insert(session.id().to_owned(), session.clone());
            self.prune_locked(&mut state);
        }
    }

    /// PARITY: `spawn_local` — real argv spawn, no shell string and no
    /// implicit environment inheritance.
    pub fn spawn_local(
        &self,
        argv: &[String],
        cwd: &Path,
        options: SpawnOptions,
    ) -> Result<Arc<ProcessSession>, RegistryError> {
        let Some((binary, args)) = argv.split_first() else {
            return Err(RegistryError::EmptyArgv);
        };
        let mut command = Command::new(binary);
        command
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_clear();
        for (key, value) in &options.env {
            command.env(key, value);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            unsafe {
                command.pre_exec(|| {
                    libc::setsid();
                    Ok(())
                });
            }
        }
        let mut child = command
            .spawn()
            .map_err(|e| RegistryError::Spawn(format!("{:?}", e.kind())))?;
        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let mut session = ProcessSession::new(argv.join(" "), &options, Some(cwd.to_path_buf()));
        session.set_pid(pid);
        session.child = Arc::new(Mutex::new(Some(child)));
        let session = Arc::new(session);
        let child_handle = session.child.clone();

        let mut readers = Vec::new();
        if let Some(pipe) = stdout {
            let reader_session = session.clone();
            readers.push(std::thread::spawn(move || read_pipe(pipe, reader_session)));
        }
        if let Some(pipe) = stderr {
            let reader_session = session.clone();
            readers.push(std::thread::spawn(move || read_pipe(pipe, reader_session)));
        }
        let monitor_session = session.clone();
        std::thread::spawn(move || {
            for reader in readers {
                let _ = reader.join();
            }
            let code = {
                let mut guard = child_handle.lock().unwrap();
                guard
                    .as_mut()
                    .and_then(|c| c.wait().ok())
                    .map(|status| status.code().unwrap_or(-1))
            };
            monitor_session.mark_exited(code.unwrap_or(-1), "exited", "");
        });

        self.track(session.clone());
        Ok(session)
    }

    /// PARITY: `get` plus unique-prefix resolution.
    pub fn get(&self, session_id: &str) -> Option<Arc<ProcessSession>> {
        let state = self.state.lock().unwrap();
        if let Some(session) = state
            .running
            .get(session_id)
            .or_else(|| state.finished.get(session_id))
        {
            return Some(session.clone());
        }
        let matches: Vec<Arc<ProcessSession>> = state
            .running
            .values()
            .chain(state.finished.values())
            .filter(|s| s.id().starts_with(session_id))
            .cloned()
            .collect();
        (matches.len() == 1).then(|| matches[0].clone())
    }

    /// PARITY: `poll` — status, 1000-char preview, exit metadata and the
    /// completion-sized output on an exited session.
    pub fn poll(&self, session_id: &str, acknowledge: bool) -> Value {
        let Some(session) = self.get(session_id) else {
            return not_found(session_id);
        };
        self.reconcile(&session);
        let data = session.snapshot();
        let mut result = json!({
            "session_id": session.id(),
            "command": data.command.clone(),
            "status": if data.exited { "exited" } else { "running" },
            "pid": data.pid,
            "uptime_seconds": (now() - data.started_at) as i64,
            "output_preview": output_tail(&data.output_buffer, 1000),
        });
        if data.exited {
            let (output, cut) = session.completion_output();
            result["exit_code"] = json!(data.exit_code);
            result["completion_reason"] = json!(data.completion_reason);
            result["output"] = json!(output);
            if let Some(cut) = cut {
                result["output_cut"] = json!(cut);
            }
            let mut state = self.state.lock().unwrap();
            state.poll_observed.insert(session.id().to_owned());
            if acknowledge {
                state.consumed.insert(session.id().to_owned());
            }
        }
        result
    }

    /// PARITY: `wait` — returns `exited`, `timeout`, `error`, or `not_found`.
    pub fn wait(&self, session_id: &str, timeout: Option<Duration>) -> Value {
        let effective = timeout.unwrap_or(DEFAULT_WAIT);
        if effective.is_zero() {
            return json!({"status": "error", "error": "timeout must be positive"});
        }
        let Some(session) = self.get(session_id) else {
            return not_found(session_id);
        };
        if !session.wait_completion(Instant::now() + effective) {
            let data = session.snapshot();
            return json!({
                "status": "timeout",
                "command": data.command.clone(),
                "output": output_tail(&data.output_buffer, 1000),
                "process_running": true,
                "timeout_note": "Wait window elapsed — process still running",
            });
        }
        self.reconcile(&session);
        let data = session.snapshot();
        let (output, cut) = session.completion_output();
        let mut result = json!({
            "status": "exited",
            "command": data.command.clone(),
            "exit_code": data.exit_code,
            "completion_reason": data.completion_reason,
            "output": output,
        });
        if let Some(cut) = cut {
            result["output_cut"] = json!(cut);
        }
        self.state
            .lock()
            .unwrap()
            .consumed
            .insert(session.id().to_owned());
        result
    }

    /// PARITY: `read_log` — ANSI-stripped lines with head/tail pagination.
    pub fn read_log(&self, session_id: &str, offset: Option<usize>, limit: usize) -> Value {
        let Some(session) = self.get(session_id) else {
            return not_found(session_id);
        };
        self.reconcile(&session);
        let data = session.snapshot();
        let cleaned = crate::ansi_strip::strip_ansi(&data.output_buffer);
        let lines: Vec<&str> = cleaned.lines().collect();
        let total_lines = lines.len();
        let selected: Vec<String> = match offset {
            None => lines
                .iter()
                .rev()
                .take(limit)
                .rev()
                .map(|line| (*line).to_owned())
                .collect(),
            Some(start) => lines
                .iter()
                .skip(start)
                .take(limit)
                .map(|line| (*line).to_owned())
                .collect(),
        };
        let stop = offset.unwrap_or(total_lines.saturating_sub(limit)) + selected.len();
        if data.exited && (total_lines == 0 || (!selected.is_empty() && stop >= total_lines)) {
            self.state
                .lock()
                .unwrap()
                .consumed
                .insert(session.id().to_owned());
        }
        json!({
            "session_id": session.id(),
            "command": data.command.clone(),
            "status": if data.exited { "exited" } else { "running" },
            "output": selected.join("\n"),
            "total_lines": total_lines,
            "showing": format!("{} lines", selected.len()),
        })
    }

    /// PARITY: `kill_process` — tree kill, `killed`/`already_exited` receipt,
    /// and optional output consumption.
    pub fn kill_process(&self, session_id: &str, source: &str, consume_output: bool) -> Value {
        let Some(session) = self.get(session_id) else {
            return not_found(session_id);
        };
        let data = session.snapshot();
        if data.exited {
            if consume_output {
                self.state
                    .lock()
                    .unwrap()
                    .consumed
                    .insert(session.id().to_owned());
            }
            return json!({
                "status": "already_exited",
                "session_id": session.id(),
                "exit_code": data.exit_code,
                "output": output_tail(&data.output_buffer, COMPLETION_OUTPUT_CHARS),
            });
        }
        {
            let mut guard = session.child.lock().unwrap();
            if let Some(child) = guard.as_mut() {
                #[cfg(unix)]
                unsafe {
                    libc::killpg(child.id() as i32, libc::SIGKILL);
                }
                let _ = child.kill();
                let _ = child.wait();
            }
            // Hold the child lock while claiming the exit so the monitor
            // cannot publish a signal death as the completion owner.
            session.mark_exited(-15, "killed", source);
        }
        self.reconcile(&session);
        let data = session.snapshot();
        let (output, cut) = session.completion_output();
        if consume_output {
            self.state
                .lock()
                .unwrap()
                .consumed
                .insert(session.id().to_owned());
        }
        let mut result = json!({
            "status": "killed",
            "session_id": session.id(),
            "completion_reason": data.completion_reason,
            "termination_source": data.termination_source,
            "exit_code": -15,
            "output": output,
        });
        if let Some(cut) = cut {
            result["output_cut"] = json!(cut);
        }
        result
    }

    pub fn count_running(&self) -> usize {
        self.state.lock().unwrap().running.len()
    }

    /// PARITY: `list_sessions` with owner-task and gateway-session filters.
    pub fn list_sessions(&self, task_id: Option<&str>, session_key: Option<&str>) -> Vec<Value> {
        let state = self.state.lock().unwrap();
        let mut sessions: Vec<Arc<ProcessSession>> = state
            .running
            .values()
            .chain(state.finished.values())
            .cloned()
            .collect();
        sessions.sort_by_key(|s| s.snapshot().started_at as u64);
        let mut result = Vec::new();
        for session in sessions {
            let data = session.snapshot();
            let owner_match = task_id.is_some_and(|id| data.owner_task_id == id);
            let session_match = session_key.is_some_and(|key| data.session_key == key);
            if (task_id.is_some() || session_key.is_some()) && !owner_match && !session_match {
                continue;
            }
            let mut entry = json!({
                "session_id": session.id(),
                "command": data.command.chars().take(200).collect::<String>(),
                "cwd": data.cwd,
                "pid": data.pid,
                "owner_task_id": data.owner_task_id,
                "started_at": data.started_at,
                "uptime_seconds": (now() - data.started_at) as i64,
                "status": if data.exited { "exited" } else { "running" },
                "output_preview": output_tail(&data.output_buffer, 200),
            });
            if let (Some(id), Some(key)) = (task_id, session_key) {
                if data.owner_task_id != id && data.session_key == key {
                    entry["session_scoped"] = json!(true);
                }
            }
            if data.exited {
                entry["exit_code"] = json!(data.exit_code);
                entry["exited_at"] = json!(data.exited_at);
                entry["completion_reason"] = json!(data.completion_reason);
            }
            result.push(entry);
        }
        result
    }

    pub fn has_active_processes(&self, task_id: &str) -> bool {
        self.state
            .lock()
            .unwrap()
            .running
            .values()
            .any(|s| !s.snapshot().exited && s.snapshot().owner_task_id == task_id)
    }

    pub fn running_owned_by(&self, owner_task_id: &str) -> Vec<Arc<ProcessSession>> {
        self.state
            .lock()
            .unwrap()
            .running
            .values()
            .filter(|s| !s.snapshot().exited && s.snapshot().owner_task_id == owner_task_id)
            .cloned()
            .collect()
    }

    /// Exited notify-on-complete sessions whose result nobody read.
    pub fn unread_completions_owned_by(&self, owner_task_id: &str) -> Vec<Arc<ProcessSession>> {
        let state = self.state.lock().unwrap();
        state
            .finished
            .values()
            .filter(|s| {
                let data = s.snapshot();
                data.owner_task_id == owner_task_id
                    && data.notify_on_complete
                    && data.exit_code.is_some()
                    && !state.consumed.contains(s.id())
                    && !state.poll_observed.contains(s.id())
            })
            .cloned()
            .collect()
    }

    /// PARITY: `transfer_ownership` — only a running, correctly-owned session
    /// moves; returns whether the transfer happened.
    pub fn transfer_ownership(
        &self,
        session_id: &str,
        from_owner: &str,
        to_owner: &str,
        to_task_id: &str,
        to_session_key: &str,
        note: &str,
    ) -> bool {
        let Some(session) = self.get(session_id) else {
            return false;
        };
        let data = session.snapshot();
        if data.exited || data.owner_task_id != from_owner {
            return false;
        }
        session.set_routing(to_owner, to_task_id, to_session_key, note);
        true
    }

    pub fn has_active_for_session(
        &self,
        session_key: &str,
        max_active_age: Option<Duration>,
    ) -> bool {
        let now = now();
        self.state.lock().unwrap().running.values().any(|s| {
            let data = s.snapshot();
            !data.exited
                && data.session_key == session_key
                && max_active_age.is_none_or(|age| now - data.started_at < age.as_secs_f64())
        })
    }

    pub fn has_any_active(&self) -> bool {
        self.state
            .lock()
            .unwrap()
            .running
            .values()
            .any(|s| !s.snapshot().exited)
    }

    /// Turn-boundary marker of running IDs owned by `task_id`.
    pub fn snapshot_running_ids(&self, task_id: &str) -> BTreeSet<String> {
        self.state
            .lock()
            .unwrap()
            .running
            .values()
            .filter(|s| {
                let data = s.snapshot();
                !data.exited && data.owner_task_id == task_id
            })
            .map(|s| s.id().to_owned())
            .collect()
    }

    pub fn set_notify_on_complete(&self, session_id: &str, value: bool) -> bool {
        let Some(session) = self.get(session_id) else {
            return false;
        };
        session.set_notify_on_complete(value);
        true
    }

    /// PARITY: `kill_started_since` — reap processes created after a marker.
    pub fn kill_started_since(
        &self,
        task_id: &str,
        baseline: &BTreeSet<String>,
        source: &str,
    ) -> usize {
        self.kill_all(Some(task_id), baseline, source, true)
    }

    /// PARITY: `kill_all` — returns the count of stopped sessions.
    pub fn kill_all(
        &self,
        task_id: Option<&str>,
        exclude_ids: &BTreeSet<String>,
        source: &str,
        consume_output: bool,
    ) -> usize {
        let targets: Vec<String> = {
            let state = self.state.lock().unwrap();
            state
                .running
                .values()
                .filter(|s| {
                    let data = s.snapshot();
                    task_id.is_none_or(|id| data.owner_task_id == id)
                        && !data.exited
                        && !exclude_ids.contains(s.id())
                })
                .map(|s| s.id().to_owned())
                .collect()
        };
        targets
            .iter()
            .filter(|id| {
                matches!(
                    self.kill_process(id, source, consume_output)["status"].as_str(),
                    Some("killed") | Some("already_exited")
                )
            })
            .count()
    }
}
