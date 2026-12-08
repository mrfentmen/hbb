//! Running-process checkpoint persistence and PID-safe recovery.
//!
//! PARITY: `terminal_backends.process_registry_checkpoint` @ a6d60ed (176 LOC).
//! The on-disk shape is `~/.hermes/processes.json`: a JSON array of session
//! records keyed by `session_id`, with one `owner_pid` per writing interpreter.
//!
//! Seams the upstream mixin takes from `ProcessRegistry` (not ported) are a
//! [`CheckpointPolicy`] supplied by the caller; [`CheckpointEnv`] carries the
//! per-call scope that upstream reads from `hosted_scope()` / worker detection.
//! Nothing here invents a PID decision or a systemd result.
//!
//! DIVERGENCES:
//! - `output_dir` is explicit; production callers pass the resolved profile
//!   home via [`output_dir`], rather than this module reading the env itself.
//! - Write errors propagate; upstream debug-logs and swallows them.
//! - Log messages name session ids and PIDs, never commands (RULES §8).
//! - On non-Unix hosts there is no advisory file lock; Unix uses `flock`
//!   on `<checkpoint>.lock`, matching `_FileLock`.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

/// Gateway watcher routing keys, in the event-dict key order upstream uses.
pub const WATCHER_ROUTE_KEYS: [&str; 6] = [
    "platform",
    "chat_id",
    "user_id",
    "user_name",
    "thread_id",
    "message_id",
];

/// Session fields persisted verbatim (plus `session_id`, `owner_pid`, and the
/// redacted `command`).
pub const CHECKPOINT_FIELDS: [&str; 25] = [
    "command",
    "pid",
    "pid_scope",
    "host_start_time",
    "systemd_unit",
    "wsl_chain",
    "cwd",
    "started_at",
    "task_id",
    "owner_task_id",
    "session_key",
    "watcher_platform",
    "watcher_chat_id",
    "watcher_user_id",
    "watcher_user_name",
    "watcher_thread_id",
    "watcher_message_id",
    "watcher_interval",
    "parent_session_id",
    "notify_on_complete",
    "completion_output_chars",
    "watch_patterns",
    "heartbeat_seconds",
    "persist_on_release",
    "output_log",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostFate {
    Running,
    Reused,
    Gone,
}

/// The three decisions `ProcessRegistry` supplied to the upstream mixin.
/// Implement with the real registry probe; tests script the answers.
pub trait CheckpointPolicy {
    fn safe_host_start_time(&self, pid: u64) -> Option<i64>;
    fn detached_host_fate(&self, pid: Option<u64>, expected_start: Option<i64>) -> HostFate;
    fn stop_systemd_unit(&self, unit: &str) -> bool;
}

/// Per-call scope: skipped entirely for a hosted caller; `owner_pid` is the
/// parent for a managed worker, otherwise the writing interpreter's PID.
pub struct CheckpointEnv {
    pub path: PathBuf,
    pub output_dir: PathBuf,
    pub hosted: bool,
    pub owner_pid: u64,
}

/// Profile-scoped output directory for worker-backed process logs.
pub fn output_dir() -> PathBuf {
    hermes_constants::get_hermes_home()
        .join("logs")
        .join("process-output")
}

/// A checkpointed log path is adoptable only inside this profile's output dir.
pub fn adoptable_log(path: Option<&str>, output_dir: &Path) -> Option<PathBuf> {
    let raw = path.unwrap_or("");
    if raw.is_empty() {
        return None;
    }
    let log = PathBuf::from(raw);
    if log.parent() == Some(output_dir) && log.extension().and_then(|e| e.to_str()) == Some("log") {
        Some(log)
    } else {
        None
    }
}

fn defaults() -> Map<String, Value> {
    let mut fields = Map::new();
    for (name, value) in [
        ("command", json!("")),
        ("pid", Value::Null),
        ("pid_scope", json!("host")),
        ("host_start_time", Value::Null),
        ("systemd_unit", json!("")),
        ("wsl_chain", json!(false)),
        ("cwd", Value::Null),
        ("started_at", json!(0.0)),
        ("task_id", json!("")),
        ("owner_task_id", json!("")),
        ("session_key", json!("")),
        ("watcher_platform", json!("")),
        ("watcher_chat_id", json!("")),
        ("watcher_user_id", json!("")),
        ("watcher_user_name", json!("")),
        ("watcher_thread_id", json!("")),
        ("watcher_message_id", json!("")),
        ("watcher_interval", json!(0)),
        ("parent_session_id", json!("")),
        ("notify_on_complete", json!(false)),
        ("completion_output_chars", json!(0)),
        ("watch_patterns", json!([])),
        ("heartbeat_seconds", json!(0)),
        ("persist_on_release", json!(false)),
        ("output_log", json!("")),
    ] {
        fields.insert(name.to_string(), value);
    }
    fields
}

fn session_id(entry: &Value) -> Option<&str> {
    entry
        .get("session_id")
        .or_else(|| entry.get("id"))
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
}

fn pid_of(value: Option<&Value>) -> Option<u64> {
    value?.as_u64().filter(|pid| *pid > 0)
}

fn now_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

struct FileLock(std::fs::File);

impl Drop for FileLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            // SAFETY: the file owns a valid descriptor until this guard drops.
            unsafe {
                libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
            }
        }
    }
}

fn lock_file(path: &Path) -> io::Result<FileLock> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        // The lock file is only a flock handle; do not rewrite its contents.
        .truncate(false)
        .open(path.with_file_name(format!("{name}.lock")))?;
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        // SAFETY: the file owns a valid descriptor until the guard drops.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(FileLock(lock))
}

fn read_entries(path: &Path) -> io::Result<Vec<Value>> {
    let raw = std::fs::read_to_string(path)?;
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let parsed: Value = serde_json::from_str(text)?;
    Ok(match parsed {
        Value::Array(entries) => entries,
        _ => Vec::new(),
    })
}

fn foreign_handoffs(
    path: &Path,
    known: &HashSet<String>,
    policy: &impl CheckpointPolicy,
    output_dir: &Path,
) -> Vec<Value> {
    let on_disk = match read_entries(path) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    on_disk
        .into_iter()
        .filter(|entry| {
            let obj = match entry.as_object() {
                Some(obj) => obj,
                None => return false,
            };
            let id = obj.get("session_id").and_then(Value::as_str);
            if id.is_some_and(|id| known.contains(id)) {
                return false;
            }
            let Some(log) =
                adoptable_log(obj.get("output_log").and_then(Value::as_str), output_dir)
            else {
                return false;
            };
            if !log.exists() {
                return false;
            }
            if log.with_extension("exit").exists() {
                return true;
            }
            let expected_start = obj.get("host_start_time").and_then(Value::as_i64);
            policy.detached_host_fate(pid_of(obj.get("pid")), expected_start) == HostFate::Running
        })
        .collect()
}

/// A session adopted from the checkpoint: no `Popen` handle, but status and
/// kill are available to the registry, and a log-backed one needs a reader.
pub struct RecoveredSession {
    pub entry: Value,
}

impl RecoveredSession {
    pub fn id(&self) -> &str {
        session_id(&self.entry).unwrap_or("")
    }

    pub fn needs_log_reader(&self) -> bool {
        !self
            .entry
            .get("output_log")
            .and_then(Value::as_str)
            .unwrap_or("")
            .is_empty()
    }

    /// The watcher event the gateway must re-enqueue, if one was configured.
    pub fn watcher_payload(&self) -> Option<Value> {
        let interval = self
            .entry
            .get("watcher_interval")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        if interval <= 0 {
            return None;
        }
        let mut payload = Map::new();
        payload.insert("session_id".to_string(), self.entry["session_id"].clone());
        payload.insert("check_interval".to_string(), json!(interval));
        payload.insert("session_key".to_string(), self.entry["session_key"].clone());
        for key in WATCHER_ROUTE_KEYS {
            payload.insert(
                key.to_string(),
                self.entry
                    .get(format!("watcher_{key}"))
                    .cloned()
                    .unwrap_or(Value::Null),
            );
        }
        payload.insert(
            "notify_on_complete".to_string(),
            self.entry["notify_on_complete"].clone(),
        );
        payload.insert(
            "parent_session_id".to_string(),
            self.entry["parent_session_id"].clone(),
        );
        Some(Value::Object(payload))
    }
}

/// Checkpoint state owned by the process registry: its live/finished tables
/// and the per-call scope. Values are on-disk-shaped session records.
pub struct ProcessCheckpoint {
    env: CheckpointEnv,
    running: Vec<Value>,
    finished: HashSet<String>,
}

impl ProcessCheckpoint {
    pub fn new(env: CheckpointEnv) -> Self {
        Self {
            env,
            running: Vec::new(),
            finished: HashSet::new(),
        }
    }

    pub fn running(&self) -> &[Value] {
        &self.running
    }

    pub fn track_running(&mut self, session: Value) {
        self.running.push(session);
    }

    pub fn mark_finished(&mut self, id: &str) {
        self.finished.insert(id.to_string());
    }

    fn persisted_entry(&self, session: &Value, policy: &impl CheckpointPolicy) -> Option<Value> {
        let obj = session.as_object()?;
        if obj.get("exited").and_then(Value::as_bool).unwrap_or(false)
            || !obj
                .get("sandbox_key")
                .and_then(Value::as_str)
                .unwrap_or("")
                .is_empty()
        {
            return None;
        }
        let mut entry = defaults();
        for field in CHECKPOINT_FIELDS {
            if let Some(value) = obj.get(field) {
                entry.insert(field.to_string(), value.clone());
            }
        }
        entry.insert(
            "session_id".to_string(),
            json!(session_id(session).unwrap_or("")),
        );
        let pid = pid_of(entry.get("pid"));
        if entry.get("host_start_time").is_none_or(Value::is_null)
            && entry.get("pid_scope").and_then(Value::as_str) == Some("host")
            && pid.is_some()
        {
            entry.insert(
                "host_start_time".to_string(),
                pid.and_then(|pid| policy.safe_host_start_time(pid))
                    .map(|start| json!(start))
                    .unwrap_or(Value::Null),
            );
        }
        let command = entry
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        entry.insert(
            "command".to_string(),
            json!(crate::guard::redact_secrets(&command)),
        );
        let owner_task_id = obj
            .get("owner_task_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .or_else(|| obj.get("task_id").and_then(Value::as_str))
            .unwrap_or("");
        entry.insert("owner_task_id".to_string(), json!(owner_task_id));
        entry.insert("owner_pid".to_string(), json!(self.env.owner_pid));
        Some(Value::Object(entry))
    }

    /// Atomically rewrite the checkpoint under the file lock. A hosted caller
    /// neither takes the lock nor rewrites this host's file.
    pub fn write(&self, policy: &impl CheckpointPolicy, extra_entries: &[Value]) -> io::Result<()> {
        if self.env.hosted {
            return Ok(());
        }
        let mut entries: Vec<Value> = self
            .running
            .iter()
            .filter_map(|session| self.persisted_entry(session, policy))
            .collect();
        let mut appended: HashSet<String> = entries
            .iter()
            .filter_map(session_id)
            .map(str::to_owned)
            .collect();
        for extra in extra_entries {
            if let Some(id) = session_id(extra) {
                if !appended.insert(id.to_string()) {
                    continue;
                }
            }
            entries.push(extra.clone());
        }
        let known: HashSet<String> = self
            .running
            .iter()
            .filter_map(session_id)
            .chain(self.finished.iter().map(String::as_str))
            .map(str::to_owned)
            .collect();
        let _lock = lock_file(&self.env.path)?;
        entries.extend(foreign_handoffs(
            &self.env.path,
            &known,
            policy,
            &self.env.output_dir,
        ));
        hermes_utils::atomic::atomic_json_write(&self.env.path, &entries, 2, Some(0o600), false)
    }

    /// Adopt the processes a crashed predecessor left running. The caller is
    /// responsible for the registry's `jobs_outlive_host` flag and for
    /// starting a log reader on sessions where [`RecoveredSession::needs_log_reader`]
    /// is true.
    pub fn recover(&mut self, policy: &impl CheckpointPolicy) -> io::Result<Vec<RecoveredSession>> {
        if !self.env.path.exists() {
            return Ok(Vec::new());
        }
        let entries = match read_entries(&self.env.path) {
            Ok(entries) => entries,
            Err(_) => return Ok(Vec::new()),
        };
        let mut recovered = Vec::new();
        let mut unresolved = Vec::new();
        for entry in entries {
            let Some(obj) = entry.as_object() else {
                continue;
            };
            let Some(pid) = pid_of(obj.get("pid")) else {
                continue;
            };
            let Some(id) = session_id(&entry) else {
                continue;
            };
            if self
                .running
                .iter()
                .any(|session| session_id(session) == Some(id))
            {
                continue;
            }
            let scope = obj
                .get("pid_scope")
                .and_then(Value::as_str)
                .unwrap_or("host");
            if scope != "host" {
                log::info!(
                    "Skipping recovery for non-host process {id} (pid={pid}, scope={scope})"
                );
                continue;
            }
            let expected_start = obj.get("host_start_time").and_then(Value::as_i64);
            let log_path = adoptable_log(
                obj.get("output_log").and_then(Value::as_str),
                &self.env.output_dir,
            );
            // A worker's log and recorded exit outlive the spawner and the PID.
            let fate = if log_path.is_some() {
                HostFate::Running
            } else {
                policy.detached_host_fate(Some(pid), expected_start)
            };
            if fate == HostFate::Reused {
                log::info!("Not recovering session {id}: pid {pid} was recycled");
                continue;
            }
            if fate == HostFate::Gone {
                let unit = obj
                    .get("systemd_unit")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if !unit.is_empty() {
                    // A dead PID with a managed scope is never adopted, reaped or not.
                    if !policy.stop_systemd_unit(unit) {
                        log::warn!(
                            "Could not reap persisted scope {unit} for dead wrapper pid {pid}"
                        );
                        unresolved.push(entry);
                    }
                    continue;
                }
            }
            let mut session = defaults();
            for field in CHECKPOINT_FIELDS {
                if let Some(value) = obj.get(field) {
                    session.insert(field.to_string(), value.clone());
                }
            }
            let command = obj
                .get("command")
                .and_then(Value::as_str)
                .filter(|command| !command.is_empty())
                .unwrap_or("unknown");
            session.insert("command".to_string(), json!(command));
            let owner_task_id = obj
                .get("owner_task_id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .or_else(|| obj.get("task_id").and_then(Value::as_str))
                .unwrap_or("");
            session.insert("owner_task_id".to_string(), json!(owner_task_id));
            session.insert(
                "started_at".to_string(),
                json!(obj
                    .get("started_at")
                    .and_then(Value::as_f64)
                    .unwrap_or_else(now_seconds)),
            );
            session.insert(
                "output_log".to_string(),
                json!(log_path
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default()),
            );
            session.insert("session_id".to_string(), json!(id));
            session.insert("detached".to_string(), json!(true));
            log::info!("Recovered detached process {id} (pid={pid})");
            recovered.push(RecoveredSession {
                entry: Value::Object(session.clone()),
            });
            self.running.push(Value::Object(session));
        }
        self.write(policy, &unresolved)?;
        Ok(recovered)
    }
}
