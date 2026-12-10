//! Parity tests for `browser/session_lifecycle.py` @ a6d60ed, derived from
//! `tests/browser/test_browser_cleanup.py`,
//! `tests/browser/test_browser_cleanup_owner_scope.py`, and the expiry
//! contract in `tests/tools/test_browser_use_session_expiry.py`.
//!
//! The store is per-test (`LifecycleState::new`); no janitor thread runs.
//! Backend seams are scripted fakes: no browser, no network.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use hermes_constants::{reset_hermes_home_override, set_hermes_home_override};
use hermes_tools::browser_session_lifecycle::{
    best_effort, is_local_sidecar_key, join_swallowing_panic, owner_task_id,
    reap_every_cycles, session_expiry_timestamp, session_has_expired_at, LifecycleBackends,
    LifecycleState, JANITOR_POLL_SECS, MAX_INACTIVITY_CLEANUP_FAILURES,
    ORPHAN_REAP_INTERVAL_SECS,
};
use serde_json::{json, Value};

#[derive(Default)]
struct Calls {
    stop_cdp: Vec<String>,
    close_cloud: Vec<String>,
    stop_lightpanda: Vec<String>,
    stop_sandbox: Vec<Value>,
    stop_browser: Vec<String>,
    stop_home: Vec<String>,
    stop_all_supervisors: usize,
    harness: Vec<Option<String>>,
    stop_all_browsers: usize,
    stop_all_lightpanda: usize,
    reset: Vec<Option<String>>,
    owner_scopes: Vec<Option<String>>,
    reaped_lightpanda: usize,
    reaped_chromium: usize,
}

struct Fake {
    calls: Mutex<Calls>,
    /// Panic the next `fail_cdp` `stop_cdp_supervisor` calls (janitor
    /// failure-budget probe).
    fail_cdp: AtomicUsize,
    /// Homes observed via `get_hermes_home()` inside `stop_browser`.
    browser_homes: Mutex<Vec<String>>,
    human_holds: Mutex<HashMap<String, bool>>,
    fixed_reap_lightpanda: usize,
    fixed_reap_chromium: usize,
}

impl Fake {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Calls::default()),
            fail_cdp: AtomicUsize::new(0),
            browser_homes: Mutex::new(Vec::new()),
            human_holds: Mutex::new(HashMap::new()),
            fixed_reap_lightpanda: 0,
            fixed_reap_chromium: 0,
        }
    }

    fn stop_browser_calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().stop_browser.clone()
    }
}

impl LifecycleBackends for Fake {
    fn stop_cdp_supervisor(&self, cache_key: &str) {
        let remaining = self.fail_cdp.load(Ordering::SeqCst);
        if remaining > 0 {
            self.fail_cdp.store(remaining - 1, Ordering::SeqCst);
            panic!("boom");
        }
        self.calls
            .lock()
            .unwrap()
            .stop_cdp
            .push(cache_key.to_string());
    }

    fn close_cloud_session(&self, bb_session_id: &str) {
        self.calls
            .lock()
            .unwrap()
            .close_cloud
            .push(bb_session_id.to_string());
    }

    fn stop_lightpanda(&self, session_name: &str) {
        self.calls
            .lock()
            .unwrap()
            .stop_lightpanda
            .push(session_name.to_string());
    }

    fn stop_sandbox_browser(&self, session_info: &Value) {
        self.calls
            .lock()
            .unwrap()
            .stop_sandbox
            .push(session_info.clone());
    }

    fn stop_browser(&self, launcher_key: &str) {
        self.browser_homes.lock().unwrap().push(
            hermes_constants::get_hermes_home()
                .to_string_lossy()
                .into_owned(),
        );
        self.calls
            .lock()
            .unwrap()
            .stop_browser
            .push(launcher_key.to_string());
    }

    fn stop_home_supervisors(&self, home_key: &str) {
        self.calls
            .lock()
            .unwrap()
            .stop_home
            .push(home_key.to_string());
    }

    fn stop_all_supervisors(&self) {
        self.calls.lock().unwrap().stop_all_supervisors += 1;
    }

    fn stop_harness_daemons(&self, home_key: Option<&str>) {
        self.calls
            .lock()
            .unwrap()
            .harness
            .push(home_key.map(str::to_string));
    }

    fn stop_all_browsers(&self) {
        self.calls.lock().unwrap().stop_all_browsers += 1;
    }

    fn stop_all_lightpanda(&self) {
        self.calls.lock().unwrap().stop_all_lightpanda += 1;
    }

    fn reset_caches(&self, home_key: Option<&str>) {
        self.calls
            .lock()
            .unwrap()
            .reset
            .push(home_key.map(str::to_string));
    }

    fn reap_lightpanda(&self) -> usize {
        self.fixed_reap_lightpanda
    }

    fn reap_chromium(&self, _session_homes: &[String]) -> usize {
        self.fixed_reap_chromium
    }

    fn human_holds_shared_browser(&self, session_info: &Value) -> bool {
        let name = session_info
            .get("session_name")
            .and_then(Value::as_str)
            .unwrap_or("");
        *self.human_holds.lock().unwrap().get(name).unwrap_or(&false)
    }

    fn with_owner_scope(&self, owner_home: Option<&str>, run: &dyn Fn()) {
        self.calls
            .lock()
            .unwrap()
            .owner_scopes
            .push(owner_home.map(str::to_string));
        match owner_home {
            Some(home) => {
                let token = set_hermes_home_override(Some(home));
                run();
                reset_hermes_home_override(token);
            }
            None => run(),
        }
    }
}

// Oracle: `session_has_expired` / `test_browser_use_session_expiry.py` — a
// live cloud session is reused, an expired one is replaced.
#[test]
fn expiry_numeric_and_string_forms() {
    assert_eq!(
        session_expiry_timestamp(&json!({"expires_at": 1700000000})),
        Some(1700000000.0)
    );
    assert_eq!(
        session_expiry_timestamp(&json!({"expires_at": 1700000000.5})),
        Some(1700000000.5)
    );
    // Bool is not a number upstream (`isinstance(value, (int, float)) and
    // not isinstance(value, bool)`).
    assert_eq!(session_expiry_timestamp(&json!({"expires_at": true})), None);
    assert_eq!(session_expiry_timestamp(&json!({})), None);
    assert_eq!(session_expiry_timestamp(&json!({"expires_at": ""})), None);
    assert_eq!(session_expiry_timestamp(&json!({"expires_at": "   "})), None);
    assert_eq!(
        session_expiry_timestamp(&json!({"expires_at": "not-a-date"})),
        None
    );
}

#[test]
fn expiry_z_suffix_and_naive_assume_utc() {
    let z = session_expiry_timestamp(&json!({"expires_at": "2030-01-01T00:05:00Z"})).unwrap();
    let offset =
        session_expiry_timestamp(&json!({"expires_at": "2030-01-01T00:05:00+00:00"})).unwrap();
    let lower =
        session_expiry_timestamp(&json!({"expires_at": "2030-01-01T00:05:00z"})).unwrap();
    let naive =
        session_expiry_timestamp(&json!({"expires_at": "2030-01-01T00:05:00"})).unwrap();
    assert_eq!(z, offset);
    assert_eq!(z, lower);
    assert_eq!(z, naive);
    assert!(!session_has_expired_at(&json!({"expires_at": "2999-01-01T00:05:00Z"}), z));
    assert!(session_has_expired_at(&json!({"expires_at": "2020-01-01T00:05:00Z"}), z));
    assert!(session_has_expired_at(&json!({"expires_at": "2030-01-01T00:05:00Z"}), z));
    assert!(!session_has_expired_at(
        &json!({"expires_at": "2030-01-01T00:05:00Z"}),
        z - 1.0
    ));
}

#[test]
fn sidecar_and_owner_task_id_match_upstream() {
    assert!(is_local_sidecar_key("task-1::local"));
    assert!(!is_local_sidecar_key("task-1"));
    assert!(!is_local_sidecar_key("task-1@/home/x"));
    assert_eq!(owner_task_id("task-1"), "task-1");
    assert_eq!(owner_task_id("task-1::local"), "task-1");
    assert_eq!(owner_task_id("task-1@/home/x"), "task-1");
    assert_eq!(owner_task_id("default"), "default");
}

#[test]
fn reap_cadence_matches_upstream_rounding() {
    assert_eq!(
        reap_every_cycles(ORPHAN_REAP_INTERVAL_SECS, JANITOR_POLL_SECS),
        10
    );
    assert_eq!(reap_every_cycles(0, JANITOR_POLL_SECS), 1);
}

// Oracle: `TestBrowserCleanup::test_cleanup_browser_clears_tracking_state`.
#[test]
fn cleanup_browser_clears_tracking_state() {
    let state = LifecycleState::new();
    let backends = Fake::new();
    state.insert_session(
        "task-1",
        json!({
            "session_name": "sess-1",
            "bb_session_id": Value::Null,
            "launcher_key": "task-1",
            "features": {"local": true},
        }),
    );
    state.set_last_activity("task-1", 123.0);

    state.cleanup_browser(&backends, Some("task-1"));

    assert!(!state.has_session("task-1"));
    assert!(!state.has_activity("task-1"));
    assert_eq!(backends.stop_browser_calls(), vec!["task-1".to_string()]);
}

// Oracle: `TestBrowserCleanup::test_emergency_cleanup_clears_all_tracking_state`.
#[test]
fn emergency_cleanup_clears_all_tracking_state() {
    let state = LifecycleState::new();
    let backends = Fake::new();
    state.insert_session("task-1", json!({"session_name": "sess-1"}));
    state.insert_session("task-2", json!({"session_name": "sess-2"}));
    state.set_last_activity("task-1", 1.0);
    state.set_last_activity("task-2", 2.0);

    state.emergency_cleanup_all_sessions(&backends);

    let calls = backends.calls.lock().unwrap();
    assert_eq!(calls.stop_all_supervisors, 1);
    // Harness stop-all runs once with `None` (all homes).
    assert_eq!(calls.harness, vec![None]);
    drop(calls);
    assert!(!state.has_session("task-1"));
    assert!(!state.has_session("task-2"));
    assert!(state.is_cleanup_done());
    // Idempotent: a second sweep is a no-op.
    state.emergency_cleanup_all_sessions(&backends);
    assert_eq!(backends.calls.lock().unwrap().stop_all_supervisors, 1);
}

// Oracle: `TestInactivityJanitorMultiplex::
// test_janitor_tears_down_under_owner_profile_scope`.
#[test]
fn janitor_tears_down_under_owner_profile_scope() {
    let state = LifecycleState::new();
    state.set_inactivity_timeout_secs(0);
    let backends = Fake::new();
    let home = "/tmp/hbb-p1-scope";
    let token = set_hermes_home_override(Some(home));
    state.update_session_activity("t1");
    state.insert_session(
        "t1",
        json!({"session_name": "s1", "bb_session_id": Value::Null,
               "launcher_key": "t1", "features": {"local": true}}),
    );
    reset_hermes_home_override(token);
    state.set_last_activity("t1", 1.0);

    state.cleanup_inactive_sessions(&backends);

    assert_eq!(
        *backends.browser_homes.lock().unwrap(),
        vec![home.to_string()]
    );
    assert!(!state.has_session("t1"));
    assert!(!state.has_activity("t1"));
    assert_eq!(state.owner_home_of("t1"), None);
}

// Oracle: `TestInactivityJanitorMultiplex::
// test_repeated_failures_force_reap_and_close_cloud_session`.
#[test]
fn repeated_failures_force_reap_and_close_cloud_session() {
    let state = LifecycleState::new();
    state.set_inactivity_timeout_secs(0);
    let backends = Fake::new();
    // Fail the `stop_cdp_supervisor` inside `cleanup_single_session` for the
    // three cleanup attempts; the force-reap stop then succeeds and the
    // cloud session closes.
    backends
        .fail_cdp
        .store(MAX_INACTIVITY_CLEANUP_FAILURES as usize, Ordering::SeqCst);
    state.insert_session(
        "t1",
        json!({"session_name": "s1", "bb_session_id": "bb-1"}),
    );
    state.set_last_activity("t1", 1.0);

    for _ in 0..MAX_INACTIVITY_CLEANUP_FAILURES - 1 {
        state.cleanup_inactive_sessions(&backends);
    }
    // An activity touch must NOT reset the failure budget.
    state.update_session_activity("t1");
    state.set_last_activity("t1", 1.0);
    assert_eq!(
        state.failure_count("t1"),
        MAX_INACTIVITY_CLEANUP_FAILURES - 1
    );
    assert!(state.has_session("t1"));
    assert!(backends.calls.lock().unwrap().close_cloud.is_empty());

    state.cleanup_inactive_sessions(&backends);

    assert_eq!(
        backends.calls.lock().unwrap().close_cloud,
        vec!["bb-1".to_string()]
    );
    assert!(!state.has_session("t1"));
    assert!(!state.has_activity("t1"));
    assert_eq!(state.failure_count("t1"), 0);
}

// Oracle: `TestAtexitStopSwallowsInterrupt` — the stop path never propagates.
#[test]
fn best_effort_and_join_never_propagate() {
    best_effort("boom", || panic!("boom"));
    let handle = std::thread::spawn(|| panic!("second ctrl-c"));
    join_swallowing_panic(handle);
}

// Oracle: `test_shutdown_closes_each_cloud_session_under_its_owning_profile`.
#[test]
fn shutdown_closes_each_cloud_session_under_its_owning_profile() {
    let state = LifecycleState::new();
    let backends = Fake::new();
    state.insert_session(
        "task@routed",
        json!({"session_name": "bb_1", "bb_session_id": "bb-routed",
               "features": {}, "cdp_url": "wss://cloud.example/x"}),
    );
    state.set_owner_home("task@routed", "/tmp/hbb-routed");

    state.cleanup_all_browsers(&backends);

    let calls = backends.calls.lock().unwrap();
    assert_eq!(calls.close_cloud, vec!["bb-routed".to_string()]);
    // The close ran under the owning profile's scope.
    assert!(calls.owner_scopes.contains(&Some("/tmp/hbb-routed".to_string())));
    drop(calls);
    assert!(!state.has_session("task@routed"));
}

#[test]
fn release_backend_decision_tree() {
    let state = LifecycleState::new();
    let backends = Fake::new();

    // Lightpanda stops by session name and has no launcher key to share.
    state.release_session_backend(
        &backends,
        "lp",
        &json!({"session_name": "lp-1", "features": {"lightpanda": true}}),
    );
    // A shared launcher key another live session uses is left alone.
    state.insert_session("a", json!({"launcher_key": "shared"}));
    state.insert_session("b", json!({"launcher_key": "shared"}));
    state.release_session_backend(
        &backends,
        "a",
        &json!({"launcher_key": "shared", "features": {"local": true}}),
    );
    // Sandbox stops inside the sandbox; real profile outlives sessions.
    state.release_session_backend(
        &backends,
        "sb",
        &json!({"launcher_key": "sb", "features": {"sandbox": true}}),
    );
    state.release_session_backend(
        &backends,
        "rp",
        &json!({"launcher_key": "rp", "features": {"real_profile": true}}),
    );
    state.release_session_backend(
        &backends,
        "local",
        &json!({"launcher_key": "local", "features": {"local": true}}),
    );

    let calls = backends.calls.lock().unwrap();
    assert_eq!(calls.stop_lightpanda, vec!["lp-1".to_string()]);
    assert_eq!(calls.stop_sandbox.len(), 1);
    assert_eq!(calls.stop_browser, vec!["local".to_string()]);
}

#[test]
fn cleanup_browser_serves_task_keys_and_sidecar_exactness() {
    let state = LifecycleState::new();
    let backends = Fake::new();
    for key in ["t", "t::local", "t@/h1", "other"] {
        state.insert_session(key, json!({"session_name": key}));
    }
    state.cleanup_browser(&backends, Some("t"));
    assert!(!state.has_session("t"));
    assert!(!state.has_session("t::local"));
    assert!(!state.has_session("t@/h1"));
    assert!(state.has_session("other"));

    // A sidecar task id cleans only its exact key.
    state.insert_session("x::local", json!({"session_name": "x"}));
    state.insert_session("x", json!({"session_name": "x-full"}));
    state.cleanup_browser(&backends, Some("x::local"));
    assert!(!state.has_session("x::local"));
    assert!(state.has_session("x"));

    // Unknown task forgets its own tracking without touching others.
    state.cleanup_browser(&backends, Some("missing"));
    assert!(state.has_session("other"));
    assert!(state.has_session("x"));
}

#[test]
fn human_lease_counts_as_activity() {
    let state = LifecycleState::new();
    state.set_inactivity_timeout_secs(0);
    let backends = Fake::new();
    state.insert_session(
        "t1",
        json!({"session_name": "s1", "launcher_key": "t1", "features": {"local": true}}),
    );
    state.set_last_activity("t1", 1.0);
    backends
        .human_holds
        .lock()
        .unwrap()
        .insert("s1".to_string(), true);

    state.cleanup_inactive_sessions(&backends);

    // Held: session survives and its activity is touched (no longer idle).
    assert!(state.has_session("t1"));
    assert!(backends.stop_browser_calls().is_empty());
}
