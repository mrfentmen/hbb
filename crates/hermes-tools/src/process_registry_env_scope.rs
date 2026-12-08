//! Environment-scoped queries for background processes of the terminal registry.
//!
//! PARITY: `terminal_backends/process_registry_env_scope.py` @ a6d60ed (whole
//! module, 44 lines). Upstream is a mixin over `ProcessRegistry`, which supplies
//! `_lock`, `_running`, `_any_running`, and `_finish_exited`; the registry itself
//! is still pending, so this module owns the running/finished session state the
//! mixin operates on. No process is spawned or killed here: settlement only
//! records an observed exit, as upstream does.
//!
//! Identity rule: a session spawned through a sandbox carries its `env_ref` and
//! matches only that exact environment object; a handoff changes `task_id`
//! without moving the process. Local and host-recovered sessions have no
//! `env_ref` and fall back to their `task_id` key. `owner_task_id` is the raw
//! spawning id and is never an environment identity.
//!
//! Divergence: upstream `_any_running` also refreshes detached host sessions
//! before applying the predicate. Detached polling belongs to the pending
//! `process_registry`; this module only records observed exits.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// A cached terminal environment. Two values denote the same environment only
/// when they share the same `Arc` (Python's `env_ref is env`).
pub struct Environment {
    cleanup_stops_processes: bool,
}

/// Shared handle to a cached environment.
pub type EnvRef = Arc<Environment>;

impl Environment {
    /// Default backend: cleanup stops the processes spawned through it.
    pub fn new() -> Self {
        Self {
            cleanup_stops_processes: true,
        }
    }

    /// Backends like SSH close a connection on cleanup but leave the remote job
    /// running: their poller must keep collecting the real exit.
    pub fn with_cleanup_stops_processes(cleanup_stops_processes: bool) -> Self {
        Self {
            cleanup_stops_processes,
        }
    }

    /// Duck-typed `getattr(env, "cleanup_stops_processes", True)`.
    pub fn cleanup_stops_processes(&self) -> bool {
        self.cleanup_stops_processes
    }
}

impl Default for Environment {
    fn default() -> Self {
        Self::new()
    }
}

/// Exit fields recorded by `_finish_exited`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExitResult {
    pub exit_code: i32,
    pub completion_reason: String,
    pub termination_source: String,
}

/// One tracked background process. PARITY: the subset of upstream
/// `ProcessSession` this module reads — `task_id`, `owner_task_id`, `env_ref`,
/// `exited`, and the exit fields written by `_finish_exited`.
pub struct ProcessSession {
    id: String,
    task_id: String,
    owner_task_id: String,
    env_ref: Option<EnvRef>,
    result: Mutex<Option<ExitResult>>,
}

impl ProcessSession {
    pub fn new(id: &str, task_id: &str, owner_task_id: &str, env_ref: Option<EnvRef>) -> Self {
        Self {
            id: id.to_string(),
            task_id: task_id.to_string(),
            owner_task_id: owner_task_id.to_string(),
            env_ref,
            result: Mutex::new(None),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn task_id(&self) -> &str {
        &self.task_id
    }

    pub fn owner_task_id(&self) -> &str {
        &self.owner_task_id
    }

    pub fn env_ref(&self) -> Option<&EnvRef> {
        self.env_ref.as_ref()
    }

    /// Recorded exit, or `None` while the process is still running.
    pub fn result(&self) -> Option<ExitResult> {
        self.result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// PARITY: `ProcessSession.mark_exited` — only the first call records.
    fn mark_exited(&self, exit_code: i32, reason: &str, source: &str) -> bool {
        let mut result = self.result.lock().unwrap_or_else(|e| e.into_inner());
        if result.is_some() {
            return false;
        }
        *result = Some(ExitResult {
            exit_code,
            completion_reason: reason.to_string(),
            termination_source: source.to_string(),
        });
        true
    }
}

#[derive(Default)]
struct RegistryState {
    running: HashMap<String, Arc<ProcessSession>>,
    finished: HashMap<String, Arc<ProcessSession>>,
}

/// Environment-scoped half of the process registry.
///
/// PARITY: `ProcessEnvScopeMixin`. Callers register running sessions, then use
/// `has_running_in_env` and `settle_env_closed` as upstream does.
#[derive(Default)]
pub struct ProcessRegistryEnvScope {
    state: Mutex<RegistryState>,
}

impl ProcessRegistryEnvScope {
    pub fn new() -> Self {
        Self::default()
    }

    /// Track a running session. PARITY: writing `registry._running[id]`.
    pub fn register_running(&self, session: ProcessSession) -> Arc<ProcessSession> {
        let session = Arc::new(session);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state
            .running
            .insert(session.id().to_string(), Arc::clone(&session));
        session
    }

    /// Record an observed exit and move the session to finished. Returns
    /// whether this call recorded it; a second call cannot overwrite the first
    /// result. PARITY: `_finish_exited` (upstream lines 1119-1125).
    pub fn finish_exited(
        &self,
        session_id: &str,
        exit_code: i32,
        reason: &str,
        source: &str,
    ) -> bool {
        let session = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.running.remove(session_id)
        };
        let Some(session) = session else {
            return false;
        };
        let recorded = session.mark_exited(exit_code, reason, source);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.finished.insert(session_id.to_string(), session);
        recorded
    }

    /// Whether a still-running process lives in the environment cached under
    /// `key` as `env`. PARITY: `has_running_in_env` / `_in_env` (lines 12-25).
    pub fn has_running_in_env(&self, key: &str, env: Option<&EnvRef>) -> bool {
        let running: Vec<_> = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.running.values().cloned().collect()
        };
        running
            .iter()
            .any(|s| s.result().is_none() && in_env(s, key, env))
    }

    /// Settle every running process polled through `env` as lost. Returns the
    /// number of sessions actually settled. PARITY: `settle_env_closed`
    /// (lines 27-44).
    pub fn settle_env_closed(&self, env: Option<&EnvRef>) -> usize {
        let Some(env) = env else {
            // `None` would match every local session (no env_ref).
            return 0;
        };
        if !env.cleanup_stops_processes() {
            // The poller still reaches these processes; let it collect the
            // real exit instead of publishing a spurious `lost`.
            return 0;
        }
        let sessions: Vec<_> = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state
                .running
                .values()
                .filter(|s| s.result().is_none() && same_env(s, env))
                .cloned()
                .collect()
        };
        sessions
            .iter()
            .filter(|s| self.finish_exited(s.id(), -1, "lost", "env_closed"))
            .count()
    }

    /// Whether the session is still tracked as running.
    pub fn is_running(&self, session_id: &str) -> bool {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.running.contains_key(session_id)
    }
}

/// PARITY: `_in_env` (upstream lines 12-15).
fn in_env(session: &ProcessSession, key: &str, env: Option<&EnvRef>) -> bool {
    match session.env_ref() {
        Some(env_ref) => env.is_some_and(|env| Arc::ptr_eq(env_ref, env)),
        None => session.task_id() == key,
    }
}

fn same_env(session: &ProcessSession, env: &EnvRef) -> bool {
    session
        .env_ref()
        .is_some_and(|env_ref| Arc::ptr_eq(env_ref, env))
}
