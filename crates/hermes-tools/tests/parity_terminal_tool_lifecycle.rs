//! Parity oracles for `terminal_backends/lifecycle.py` @ a6d60ed (reached via
//! the `tools/terminal_tool_lifecycle.py` shim, which only forwards).
//!
//! Upstream oracles mirrored here:
//! - `tests/tools/test_ensure_task_env.py` — local no-op, create-and-reuse,
//!   failure caches nothing;
//! - `tests/tools/test_terminal_inflight_reap_guard.py` — a foreground call
//!   holds its env past the lifetime, overlapping holds share the refcount,
//!   exit restamps, a raising call still releases;
//! - `tests/tools/test_terminal_reaper_env_processes.py` — the reaper keeps an
//!   env hosting a running process; teardown of such an env settles it;
//! - key/teardown/error classification from `lifecycle.py` itself
//!   (`_is_sandbox_key`, `_is_workspace_key`, `_suspends_when_idle`,
//!   `_cleanup_env`, `_teardown_env`, `cleanup_vm`, `_evict_environment_for_task`,
//!   `is_persistent_env`, `cleanup_all_environments`).
//!
//! Test doubles live in this file (never in production code): [`FakeEnv`]
//! stands in for backend environments, [`RecordingHost`] for the process
//! registry and file tools.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use hermes_tools::terminal_tool_lifecycle::{
    CleanupVmOutcome, EnsureRequest, EnvLifecycle, LifecycleEnv, LifecycleHost, NoopHost,
    TeardownKind, TeardownOutcome, TeardownReason, cleanup_env, is_not_found_error,
    is_sandbox_key, is_workspace_key, suspends_when_idle, teardown_registered_env,
    DEFAULT_LIFETIME_SECS,
};

#[derive(Debug)]
struct FakeEnv {
    kind: TeardownKind,
    cleanup_fail: Option<String>,
    stop_idle_fail: Option<String>,
    cleanup_calls: Vec<Option<bool>>,
    stop_calls: u32,
    terminate_calls: u32,
    stop_idle_calls: u32,
    can_stop_idle: bool,
    session_scoped: bool,
    persistent: bool,
}

impl FakeEnv {
    fn ok() -> Self {
        Self {
            kind: TeardownKind::Cleanup {
                accepts_force_remove: true,
            },
            cleanup_fail: None,
            stop_idle_fail: None,
            cleanup_calls: Vec::new(),
            stop_calls: 0,
            terminate_calls: 0,
            stop_idle_calls: 0,
            can_stop_idle: false,
            session_scoped: false,
            persistent: false,
        }
    }
}

impl LifecycleEnv for FakeEnv {
    fn teardown_kind(&self) -> TeardownKind {
        self.kind
    }

    fn cleanup(&mut self, force_remove: Option<bool>) -> Result<(), String> {
        self.cleanup_calls.push(force_remove);
        match &self.cleanup_fail {
            Some(e) => Err(e.clone()),
            None => Ok(()),
        }
    }

    fn stop(&mut self) -> Result<(), String> {
        self.stop_calls += 1;
        Ok(())
    }

    fn terminate(&mut self) -> Result<(), String> {
        self.terminate_calls += 1;
        Ok(())
    }

    fn supports_stop_idle(&self) -> bool {
        self.can_stop_idle
    }

    fn stop_idle(&mut self) -> Result<(), String> {
        self.stop_idle_calls += 1;
        match &self.stop_idle_fail {
            Some(e) => Err(e.clone()),
            None => Ok(()),
        }
    }

    fn is_session_scoped(&self) -> bool {
        self.session_scoped
    }

    fn is_persistent(&self) -> bool {
        self.persistent
    }
}

#[derive(Debug, Default)]
struct RecordingHost {
    running: Mutex<Vec<String>>,
    settled: Mutex<u32>,
    cleared: Mutex<Vec<String>>,
}

impl LifecycleHost<FakeEnv> for RecordingHost {
    fn has_running_process(&self, key: &str, _env: &FakeEnv) -> bool {
        self.running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&key.to_string())
    }

    fn settle_env_closed(&self, _env: &mut FakeEnv) -> usize {
        *self.settled.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        1
    }

    fn clear_file_ops(&self, task_id: &str) {
        self.cleared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(task_id.to_string());
    }
}

fn ssh_req(id: &str) -> EnsureRequest {
    EnsureRequest {
        effective_id: id.to_string(),
        env_type: "ssh".to_string(),
        image: "img".to_string(),
        cwd: "/tmp".to_string(),
        timeout_secs: 180,
        host_cwd: None,
    }
}

fn lock<E>(handle: &Arc<Mutex<E>>) -> std::sync::MutexGuard<'_, E> {
    handle.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
fn default_lifetime_matches_upstream_seconds() {
    assert_eq!(DEFAULT_LIFETIME_SECS, 300.0);
}

#[test]
fn sandbox_key_is_the_hosted_prefix() {
    assert!(is_sandbox_key("sandbox:agent-1"));
    assert!(!is_sandbox_key("session:abc"));
    assert!(!is_sandbox_key("default"));
    assert!(!is_sandbox_key(""));
}

#[test]
fn workspace_key_is_the_ws_digest_infix() {
    assert!(is_workspace_key("/repo:ws:abc123"));
    assert!(!is_workspace_key("sandbox:agent-1"));
    assert!(!is_workspace_key("default"));
}

#[test]
fn suspend_routing_prefers_hosted_then_capable_workspace() {
    assert!(suspends_when_idle("sandbox:agent-1", false));
    assert!(suspends_when_idle("/repo:ws:abc", true));
    assert!(!suspends_when_idle("/repo:ws:abc", false));
    assert!(!suspends_when_idle("default", true));
}

#[test]
fn not_found_covers_404_and_case_insensitive_phrase() {
    assert!(is_not_found_error("404 container not found"));
    assert!(is_not_found_error("Not Found"));
    assert!(is_not_found_error("sandbox NOT FOUND"));
    assert!(!is_not_found_error("boom"));
    assert!(!is_not_found_error(""));
}

#[test]
fn cleanup_forwards_force_remove_only_when_accepted() {
    let mut accepting = FakeEnv::ok();
    assert!(cleanup_env(&mut accepting, Some(true)).is_ok());
    assert_eq!(accepting.cleanup_calls, vec![Some(true)]);

    let mut rejecting = FakeEnv {
        kind: TeardownKind::Cleanup {
            accepts_force_remove: false,
        },
        ..FakeEnv::ok()
    };
    assert!(cleanup_env(&mut rejecting, Some(true)).is_ok());
    assert_eq!(rejecting.cleanup_calls, vec![None]);
}

#[test]
fn cleanup_falls_back_to_stop_then_terminate() {
    let mut stopper = FakeEnv {
        kind: TeardownKind::Stop,
        ..FakeEnv::ok()
    };
    assert!(cleanup_env(&mut stopper, None).is_ok());
    assert_eq!(stopper.stop_calls, 1);
    assert!(stopper.cleanup_calls.is_empty());
    assert_eq!(stopper.terminate_calls, 0);

    let mut killer = FakeEnv {
        kind: TeardownKind::Terminate,
        ..FakeEnv::ok()
    };
    assert!(cleanup_env(&mut killer, None).is_ok());
    assert_eq!(killer.terminate_calls, 1);
    assert_eq!(killer.stop_calls, 0);
}

#[test]
fn teardown_success_settles_the_env() {
    let host = RecordingHost::default();
    let env = Arc::new(Mutex::new(FakeEnv::ok()));
    let outcome = teardown_registered_env(
        "default",
        &env,
        false,
        None,
        TeardownReason::Inactive,
        &host,
    );
    assert_eq!(
        outcome,
        TeardownOutcome::Cleaned { suspended: false }
    );
    assert_eq!(*host.settled.lock().unwrap(), 1);
    assert_eq!(lock(&env).cleanup_calls.len(), 1);
}

#[test]
fn teardown_not_found_settles_as_already_gone() {
    let host = RecordingHost::default();
    let mut gone = FakeEnv::ok();
    gone.cleanup_fail = Some("404 container not found".to_string());
    let env = Arc::new(Mutex::new(gone));
    let outcome = teardown_registered_env(
        "default",
        &env,
        false,
        None,
        TeardownReason::Manual,
        &host,
    );
    assert_eq!(outcome, TeardownOutcome::AlreadyGone);
    assert_eq!(*host.settled.lock().unwrap(), 1);
}

#[test]
fn teardown_error_fails_without_settling() {
    let host = RecordingHost::default();
    let mut broken = FakeEnv::ok();
    broken.cleanup_fail = Some("boom".to_string());
    let env = Arc::new(Mutex::new(broken));
    let outcome = teardown_registered_env(
        "default",
        &env,
        false,
        None,
        TeardownReason::Evicted,
        &host,
    );
    assert_eq!(outcome, TeardownOutcome::Failed);
    assert_eq!(*host.settled.lock().unwrap(), 0);
}

#[test]
fn inflight_guard_holds_past_lifetime_then_restamps_on_exit() {
    let mut lc: EnvLifecycle<FakeEnv> = EnvLifecycle::new();
    let clock = Rc::new(Cell::new(1000.0));
    let tick = Rc::clone(&clock);
    lc.set_clock(Arc::new(move || tick.get()));
    lc.insert("default", FakeEnv::ok(), 0.0);
    let host = RecordingHost::default();

    let guard = lc.hold_calls(&["default"]);
    // Stale stamp but a foreground call is in flight: kept.
    assert!(lc.reap_inactive(300.0, 900.0, &host).is_empty());
    drop(guard); // exit restamps at the clock (1000.0).
    // Fresh again: kept.
    assert!(lc.reap_inactive(300.0, 1200.0, &host).is_empty());
    // Idle a full lifetime past the call end: reaped.
    let reaped = lc.reap_inactive(300.0, 1301.0, &host);
    assert_eq!(
        reaped,
        vec![(
            "default".to_string(),
            TeardownOutcome::Cleaned { suspended: false }
        )]
    );
    assert!(lc.get_active("default", "default").is_none());
}

#[test]
fn overlapping_holds_share_one_refcount() {
    let mut lc: EnvLifecycle<FakeEnv> = EnvLifecycle::new();
    let clock = Rc::new(Cell::new(1000.0));
    let tick = Rc::clone(&clock);
    lc.set_clock(Arc::new(move || tick.get()));
    lc.insert("default", FakeEnv::ok(), 1000.0);
    let host = RecordingHost::default();

    let outer = lc.hold_calls(&["default", "default"]);
    let inner = lc.hold_calls(&["default"]);
    drop(inner);
    // Still held by the outer call: a sweep keeps it.
    assert!(lc.reap_inactive(300.0, 2000.0, &host).is_empty());
    drop(outer); // last exit restamps at 1000.0.
    assert!(lc.reap_inactive(300.0, 1200.0, &host).is_empty());
    assert_eq!(lc.reap_inactive(300.0, 1301.0, &host).len(), 1);
}

#[test]
fn reaper_suspends_sandbox_instead_of_destroying() {
    let lc: EnvLifecycle<FakeEnv> = EnvLifecycle::new();
    let mut suspended = FakeEnv::ok();
    suspended.can_stop_idle = true;
    lc.insert("sandbox:agent-1", suspended, 0.0);
    let host = RecordingHost::default();

    let reaped = lc.reap_inactive(300.0, 1000.0, &host);
    assert_eq!(
        reaped,
        vec![(
            "sandbox:agent-1".to_string(),
            TeardownOutcome::Cleaned { suspended: true }
        )]
    );
}

#[test]
fn reaper_destroys_a_plain_stale_env() {
    let lc: EnvLifecycle<FakeEnv> = EnvLifecycle::new();
    lc.insert("default", FakeEnv::ok(), 0.0);
    lc.insert("fresh", FakeEnv::ok(), 900.0);
    let host = RecordingHost::default();

    let reaped = lc.reap_inactive(300.0, 1000.0, &host);
    assert_eq!(
        reaped,
        vec![(
            "default".to_string(),
            TeardownOutcome::Cleaned { suspended: false }
        )]
    );
    assert!(lc.get_active("fresh", "fresh").is_some());
    assert_eq!(
        *host.cleared.lock().unwrap(),
        vec!["default".to_string()]
    );
}

#[test]
fn reaper_keeps_an_env_with_a_running_process() {
    let lc: EnvLifecycle<FakeEnv> = EnvLifecycle::new();
    lc.insert("session:raw", FakeEnv::ok(), 0.0);
    let host = RecordingHost {
        running: Mutex::new(vec!["session:raw".to_string()]),
        ..RecordingHost::default()
    };

    // Stale stamp but a background process is running: kept, stamp refreshed.
    assert!(lc.reap_inactive(300.0, 1000.0, &host).is_empty());
    // Process ends: the next sweep past the refreshed stamp reaps it.
    host.running.lock().unwrap().clear();
    assert_eq!(lc.reap_inactive(300.0, 1301.0, &host).len(), 1);
}

#[test]
fn get_active_prefers_lookup_falls_back_to_raw() {
    let lc: EnvLifecycle<FakeEnv> = EnvLifecycle::new();
    lc.insert("session:abc", FakeEnv::ok(), 0.0);
    assert!(lc.get_active("session:abc", "raw").is_some());
    assert!(lc.get_active("other", "raw").is_none());
    lc.insert("raw", FakeEnv::ok(), 0.0);
    assert!(lc.get_active("other", "raw").is_some());
    assert!(lc.get_active("missing", "missing").is_none());
}

#[test]
fn ensure_on_local_never_calls_the_factory() {
    let lc: EnvLifecycle<FakeEnv> = EnvLifecycle::new();
    let called = Rc::new(Cell::new(false));
    let flag = Rc::clone(&called);
    let req = EnsureRequest {
        env_type: "local".to_string(),
        ..ssh_req("t-local")
    };
    let out = lc.ensure_task_env(
        &req,
        |_| {
            flag.set(true);
            Ok(FakeEnv::ok())
        },
        0.0,
    );
    assert!(out.is_none());
    assert!(!called.get());
}

#[test]
fn ensure_creates_once_then_reuses_the_cache() {
    let lc: EnvLifecycle<FakeEnv> = EnvLifecycle::new();
    let made = Rc::new(Cell::new(0));
    let factory = |made: Rc<Cell<i32>>| {
        move |_: &EnsureRequest| -> Result<FakeEnv, String> {
            made.set(made.get() + 1);
            Ok(FakeEnv::ok())
        }
    };
    let req = ssh_req("t-ssh");
    let first = lc
        .ensure_task_env(&req, factory(Rc::clone(&made)), 10.0)
        .expect("created");
    assert_eq!(made.get(), 1);
    assert!(lc.get_active("t-ssh", "t-ssh").is_some());
    let second = lc
        .ensure_task_env(&req, factory(Rc::clone(&made)), 20.0)
        .expect("reused");
    assert_eq!(made.get(), 1);
    assert!(Arc::ptr_eq(&first, &second));
}

#[test]
fn ensure_failure_returns_none_and_caches_nothing() {
    let lc: EnvLifecycle<FakeEnv> = EnvLifecycle::new();
    let req = ssh_req("t-ssh-fail");
    let out = lc.ensure_task_env(&req, |_| Err("boom".to_string()), 0.0);
    assert!(out.is_none());
    assert!(lc.get_active("t-ssh-fail", "t-ssh-fail").is_none());
}

#[test]
fn cleanup_vm_manual_path_unregisters_and_clears() {
    let lc: EnvLifecycle<FakeEnv> = EnvLifecycle::new();
    let host = RecordingHost::default();
    assert_eq!(
        lc.cleanup_vm("ghost", false, None, &host),
        CleanupVmOutcome::Missing
    );
    lc.insert("task-1", FakeEnv::ok(), 0.0);
    assert_eq!(
        lc.cleanup_vm("task-1", false, None, &host),
        CleanupVmOutcome::Cleaned(TeardownOutcome::Cleaned { suspended: false })
    );
    assert!(lc.get_active("task-1", "task-1").is_none());
    assert_eq!(*host.cleared.lock().unwrap(), vec!["task-1".to_string()]);
}

#[test]
fn cleanup_vm_in_hosted_scope_releases_nothing_without_force() {
    let lc: EnvLifecycle<FakeEnv> = EnvLifecycle::new();
    let host = RecordingHost::default();
    lc.insert("sandbox:agent-9", FakeEnv::ok(), 0.0);
    lc.insert("task-9", FakeEnv::ok(), 0.0);
    assert_eq!(
        lc.cleanup_vm("task-9", false, Some("sandbox:agent-9"), &host),
        CleanupVmOutcome::NoopInHostedScope
    );
    assert!(lc.get_active("sandbox:agent-9", "sandbox:agent-9").is_some());
    // Forced teardown reaches only the agent's own sandbox.
    assert_eq!(
        lc.cleanup_vm("task-9", true, Some("sandbox:agent-9"), &host),
        CleanupVmOutcome::Cleaned(TeardownOutcome::Cleaned { suspended: false })
    );
    assert!(lc.get_active("sandbox:agent-9", "sandbox:agent-9").is_none());
    assert!(lc.get_active("task-9", "task-9").is_some());
}

#[test]
fn evict_drops_the_degraded_key() {
    let lc: EnvLifecycle<FakeEnv> = EnvLifecycle::new();
    let host = RecordingHost::default();
    lc.insert("session:bad", FakeEnv::ok(), 0.0);
    let evicted = lc.evict_degraded(&["session:bad"], &host);
    assert_eq!(
        evicted,
        vec![(
            "session:bad".to_string(),
            TeardownOutcome::Cleaned { suspended: false }
        )]
    );
    assert!(lc.get_active("session:bad", "session:bad").is_none());
}

#[test]
fn is_persistent_reads_session_scoped_or_persistent() {
    let lc: EnvLifecycle<FakeEnv> = EnvLifecycle::new();
    assert!(!lc.is_persistent("ghost", "ghost"));
    lc.insert("ephemeral", FakeEnv::ok(), 0.0);
    assert!(!lc.is_persistent("ephemeral", "ephemeral"));
    let mut scoped = FakeEnv::ok();
    scoped.session_scoped = true;
    lc.insert("scoped", scoped, 0.0);
    assert!(lc.is_persistent("scoped", "scoped"));
    let mut kept = FakeEnv::ok();
    kept.persistent = true;
    lc.insert("kept", kept, 0.0);
    assert!(lc.is_persistent("kept", "kept"));
}

#[test]
fn cleanup_all_drains_every_key_and_counts() {
    let lc: EnvLifecycle<FakeEnv> = EnvLifecycle::new();
    let host = RecordingHost::default();
    lc.insert("a", FakeEnv::ok(), 0.0);
    lc.insert("b", FakeEnv::ok(), 0.0);
    assert_eq!(lc.cleanup_all(&host), 2);
    assert!(lc.get_active("a", "a").is_none());
    assert!(lc.get_active("b", "b").is_none());
    assert_eq!(lc.cleanup_all(&host), 0);
}

#[test]
fn noop_host_covers_every_seam_without_action() {
    let host = NoopHost;
    let env = Arc::new(Mutex::new(FakeEnv::ok()));
    assert!(!host.has_running_process("k", &lock(&env)));
    assert_eq!(host.settle_env_closed(&mut lock(&env)), 0);
    host.clear_file_ops("k");
    host.kill_live_foreground_processes();
    host.stop_foreground_scopes();
    assert!(host.wait_for_finalizers(15.0));
    host.wait_for_docker_teardowns(15.0);
}
