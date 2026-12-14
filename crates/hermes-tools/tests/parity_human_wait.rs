//! Parity oracles for human-wait accounting, mirroring upstream
//! `tests/agent/test_authorization_gate.py::TestHumanWaitTracker` (6 cases),
//! `tests/approval/test_approval_timeout_overflow.py::
//! test_human_wait_ceiling_inherits_clamp`, and the sudo-wait accrual shape of
//! `tests/tools/test_approval_outcome_parity.py` @ a6d60ed.
//!
//! Excluded upstream cases (deferred subsystems — noted, not skipped):
//!  * `TestAuthorizationGate` serialization/lock-timeout cases — need
//!    `agent/tool_executor.py::_ConcurrentToolAuthorizationGate`
//!    (agent crate not ported).
//!  * `test_authorization_gate_timeout_safe_and_extends_with_config` — needs
//!    the gate bound (same agent seam).
//!  * Sudo-prompt accrual through `terminal_tool_sudo` — needs the terminal
//!    backend; covered here as direct window accrual over sleep.
//!
//! Evidence tier: unit. Command (deferred — agent execution disabled):
//! `cargo test -p hermes-tools --test parity_human_wait`

use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

use hermes_tools::human_wait::{
    activity_heartbeat, approval_timeout, contains_for_test, human_wait_ceiling,
    human_wait_seconds, human_wait_window, pending_for_test, reset_for_test,
    resolve_session_key, set_activity_hook_for_test, set_approval_timeout_override_for_test,
    set_session_key_override_for_test, table_len_for_test, HUMAN_WAIT_MARGIN_S,
    HUMAN_WAIT_MAX_SESSIONS, MAX_SAFE_TIMEOUT_S,
};

// The wait table and seams are process-global; serialize the tests so
// threads racing the shared table cannot see each other's state (cargo runs
// tests in the same binary concurrently).
static TEST_LOCK: Mutex<()> = Mutex::new(());

const SESSION: &str = "test-session-79719";

fn clean() {
    reset_for_test();
}

#[test]
fn open_window_counts_and_freezes_on_close() {
    let _guard = TEST_LOCK.lock().unwrap();
    clean();
    let (opened_tx, opened_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let t = std::thread::spawn(move || {
        let _window = human_wait_window(Some(SESSION));
        opened_tx.send(()).unwrap();
        release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    });
    opened_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert!(human_wait_seconds(Some(SESSION)) > 0.0);
    release_tx.send(()).unwrap();
    t.join().unwrap();
    // Window closed: total is frozen (completed_seconds), not still growing.
    let first = human_wait_seconds(Some(SESSION));
    std::thread::sleep(Duration::from_millis(50));
    assert!((human_wait_seconds(Some(SESSION)) - first).abs() < f64::EPSILON);
}

#[test]
fn overlapping_windows_coalesce() {
    // Two concurrent windows on one session must not double-count wall clock.
    let _guard = TEST_LOCK.lock().unwrap();
    clean();
    let barrier = Arc::new(Barrier::new(3));
    let start = Instant::now();
    let threads: Vec<_> = (0..2)
        .map(|_| {
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                let _window = human_wait_window(Some(SESSION));
                barrier.wait();
                std::thread::sleep(Duration::from_millis(100));
            })
        })
        .collect();
    barrier.wait();
    for t in threads {
        t.join().unwrap();
    }
    let elapsed = start.elapsed().as_secs_f64();
    // Coalesced: recorded <= wall clock (a double count would be ~2x).
    assert!(human_wait_seconds(Some(SESSION)) <= elapsed + 0.05);
}

#[test]
fn sessions_are_isolated() {
    let _guard = TEST_LOCK.lock().unwrap();
    clean();
    {
        let _window = human_wait_window(Some("other-session"));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(human_wait_seconds(Some(SESSION)), 0.0);
    }
    assert!(human_wait_seconds(Some("other-session")) > 0.0);
}

#[test]
fn open_window_clamped_to_approval_timeout() {
    // A window that overstays approvals.timeout is itself wedged and must
    // stop extending the exclusion (belt-and-braces for #79719).
    let _guard = TEST_LOCK.lock().unwrap();
    clean();
    set_approval_timeout_override_for_test(Some(300.0));
    let _window = human_wait_window(Some(SESSION));
    assert!(hermes_tools::human_wait::rewind_window_for_test(
        SESSION, 86_400.0
    ));
    assert!(human_wait_seconds(Some(SESSION)) <= 300.0 + HUMAN_WAIT_MARGIN_S);
}

#[test]
fn late_close_of_wedged_window_is_clamped() {
    // A wedged window that eventually CLOSES must not retroactively inject
    // its full overstay into completed_seconds (close-side clamp).
    let _guard = TEST_LOCK.lock().unwrap();
    clean();
    set_approval_timeout_override_for_test(Some(300.0));
    {
        let _window = human_wait_window(Some(SESSION));
        assert!(hermes_tools::human_wait::rewind_window_for_test(
            SESSION, 86_400.0
        ));
    }
    assert!(human_wait_seconds(Some(SESSION)) <= 300.0 + HUMAN_WAIT_MARGIN_S);
}

#[test]
fn eviction_keeps_pending_sessions() {
    let _guard = TEST_LOCK.lock().unwrap();
    clean();
    let _window = human_wait_window(Some(SESSION));
    for i in 0..HUMAN_WAIT_MAX_SESSIONS + 8 {
        let _burst = human_wait_window(Some(&format!("burst-{i}")));
    }
    // The active session survived the eviction pressure and the table stayed
    // at (or under) its cap.
    assert!(contains_for_test(SESSION));
    assert_eq!(pending_for_test(SESSION), 1);
    assert!(table_len_for_test() <= HUMAN_WAIT_MAX_SESSIONS);
}

#[test]
fn ceiling_default_is_timeout_plus_margin() {
    let _guard = TEST_LOCK.lock().unwrap();
    clean();
    assert_eq!(approval_timeout(), 300.0);
    assert_eq!(human_wait_ceiling(), 360.0);
}

#[test]
fn ceiling_inherits_platform_safe_clamp() {
    // The margin must not push the clamped timeout back past the safe cap.
    let _guard = TEST_LOCK.lock().unwrap();
    clean();
    set_approval_timeout_override_for_test(Some(1e18));
    let ceiling = human_wait_ceiling();
    assert!((MAX_SAFE_TIMEOUT_S as i64) as f64 <= ceiling);
    assert!(ceiling <= MAX_SAFE_TIMEOUT_S);
}

#[test]
fn window_accrues_over_sleep() {
    // Shape of the sudo-callback parity test: time parked in the window
    // accrues human-wait seconds, so it stops counting against tool deadlines.
    let _guard = TEST_LOCK.lock().unwrap();
    clean();
    let session = "sudo-test-session";
    let before = human_wait_seconds(Some(session));
    {
        let _window = human_wait_window(Some(session));
        std::thread::sleep(Duration::from_millis(50));
    }
    let after = human_wait_seconds(Some(session));
    assert!(
        after > before,
        "window did not accrue human-wait time ({before} -> {after})"
    );
}

#[test]
fn unknown_session_reads_zero() {
    let _guard = TEST_LOCK.lock().unwrap();
    clean();
    assert_eq!(human_wait_seconds(Some("never-opened")), 0.0);
    assert_eq!(pending_for_test("never-opened"), 0);
}

#[test]
fn session_key_resolution_prefers_explicit_then_override() {
    let _guard = TEST_LOCK.lock().unwrap();
    clean();
    set_session_key_override_for_test(Some("override-key".to_string()));
    assert_eq!(resolve_session_key(None), "override-key");
    assert_eq!(resolve_session_key(Some("explicit")), "explicit");
}

#[test]
fn heartbeat_is_noop_without_hook() {
    let _guard = TEST_LOCK.lock().unwrap();
    clean();
    let mut beat = activity_heartbeat("gateway-wait");
    beat.rewind_for_test(30.0);
    beat.ping(); // must not panic with no hook installed
}

#[test]
fn heartbeat_throttles_and_formats() {
    let _guard = TEST_LOCK.lock().unwrap();
    clean();
    let calls: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&calls);
    set_activity_hook_for_test(Some(Arc::new(move |msg: String| {
        sink.lock().unwrap().push(msg);
    })));
    let mut beat = activity_heartbeat("gateway-wait");
    beat.ping(); // within the ~10s throttle: no call
    assert!(calls.lock().unwrap().is_empty());
    beat.rewind_for_test(11.0);
    beat.ping();
    assert_eq!(
        calls.lock().unwrap().as_slice(),
        ["gateway-wait (0s elapsed)"]
    );
    beat.ping(); // throttled again immediately after the touch
    assert_eq!(calls.lock().unwrap().len(), 1);
}
