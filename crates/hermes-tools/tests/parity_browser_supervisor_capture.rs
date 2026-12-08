//! Parity tests for `browser/supervisor_capture.py` @ a6d60ed, reached via the
//! `tools/browser_supervisor_capture.py` shim (generated shim; real behavior
//! lives in `browser/supervisor_capture.py`).
//!
//! The upstream suite drives a real CDP supervisor against a local fake
//! WebSocket server (`tests/browser/test_browser_supervisor_capture*.py`).
//! Here the supervisor loop/socket is the unported seam, so each test pins a
//! `CapturedCDP` over an in-memory `SupervisorConnection` fake that replays
//! the same observable contract: echo replies, error replies, hangs,
//! reconnects (connection-id bump), replacement, stop, and deadline/refusal
//! gates. No network, no browser.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use hermes_tools::browser_supervisor_capture::{
    capture, validate_timeout, CaptureError, CapturedCDP, CapturedCDPInvalid, DispatchError,
    SupervisorConnection, SupervisorRegistry,
};

#[derive(Debug)]
struct FakeState {
    active: bool,
    stop_requested: bool,
    loop_running: bool,
    connection_id: Option<u64>,
    page_session: Option<String>,
    log: Vec<(String, Option<String>)>,
    hang_mode: HangMode,
    drop_transport: bool,
    on_loop: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HangMode {
    /// Reply at once (echo).
    Off,
    /// Never reply within `timeout`: report `DispatchError::Timeout`.
    Timeout,
    /// Block in 10ms slices until `drop_transport` flips, then report it.
    UntilDropped,
}

impl Default for FakeState {
    fn default() -> Self {
        Self {
            active: true,
            stop_requested: false,
            loop_running: true,
            connection_id: Some(1),
            page_session: Some("S1".to_string()),
            log: Vec::new(),
            hang_mode: HangMode::Off,
            drop_transport: false,
            on_loop: false,
        }
    }
}

struct FakeSupervisor {
    task_id: String,
    cdp_url: String,
    state: Mutex<FakeState>,
    attach_delay: Option<Duration>,
}

impl FakeSupervisor {
    fn new(task_id: &str) -> Self {
        Self {
            task_id: task_id.to_string(),
            cdp_url: "ws://127.0.0.1:0/devtools/browser/x".to_string(),
            state: Mutex::new(FakeState::default()),
            attach_delay: None,
        }
    }

    fn with_slow_attach(mut self) -> Self {
        self.attach_delay = Some(Duration::from_millis(200));
        self
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn methods(&self) -> Vec<String> {
        self.lock().log.iter().map(|(m, _)| m.clone()).collect()
    }
}

impl SupervisorConnection for FakeSupervisor {
    fn task_id(&self) -> &str {
        &self.task_id
    }

    fn cdp_url(&self) -> &str {
        &self.cdp_url
    }

    fn is_active(&self) -> bool {
        self.lock().active
    }

    fn stop_requested(&self) -> bool {
        self.lock().stop_requested
    }

    fn loop_running(&self) -> bool {
        self.lock().loop_running
    }

    fn connection_id(&self) -> Option<u64> {
        self.lock().connection_id
    }

    fn page_session_id(&self) -> Option<String> {
        self.lock().page_session.clone()
    }

    fn runs_on_supervisor_loop(&self) -> bool {
        self.lock().on_loop
    }

    fn dispatch(
        &self,
        method: &str,
        params: Option<Value>,
        session_id: Option<&str>,
        timeout: Option<f64>,
    ) -> Result<Value, DispatchError> {
        self.lock()
            .log
            .push((method.to_string(), session_id.map(str::to_string)));
        if self.lock().drop_transport {
            return Err(DispatchError::Transport("socket closed".to_string()));
        }
        if method == "Test.error" {
            return Err(DispatchError::Cdp("CDP error on id=1: boom".to_string()));
        }
        if method == "Test.hang" {
            match self.lock().hang_mode {
                HangMode::Off => {}
                HangMode::Timeout => return Err(DispatchError::Timeout),
                HangMode::UntilDropped => {
                    let deadline = timeout.map(deadline_at);
                    loop {
                        std::thread::sleep(Duration::from_millis(10));
                        if self.lock().drop_transport {
                            return Err(DispatchError::Transport("socket closed".to_string()));
                        }
                        if deadline.map(|d| std::time::Instant::now() >= d).unwrap_or(false) {
                            return Err(DispatchError::Timeout);
                        }
                    }
                }
            }
        }
        if method == "Target.attachToTarget" {
            if let Some(delay) = self.attach_delay {
                std::thread::sleep(delay);
                if self.lock().drop_transport {
                    return Err(DispatchError::Transport("socket closed".to_string()));
                }
                return Ok(json!({"id": 1, "result": {"sessionId": "late-owned-session"}}));
            }
            return Ok(json!({"id": 1, "result": {"sessionId": "S1"}}));
        }
        if method == "Target.getTargets" {
            return Ok(json!({"id": 1, "result": {"targetInfos": [{"targetId": "T1"}]}}));
        }
        Ok(json!({"id": 1, "result": {"echo": method, "sessionId": session_id, "params": params}}))
    }
}

fn setup(task_id: &str) -> (Arc<SupervisorRegistry>, Arc<FakeSupervisor>) {
    let registry = Arc::new(SupervisorRegistry::new());
    let supervisor = Arc::new(FakeSupervisor::new(task_id));
    registry.insert(task_id, supervisor.clone() as Arc<dyn SupervisorConnection>);
    (registry, supervisor)
}

fn pinned(registry: &Arc<SupervisorRegistry>, task_id: &str) -> CapturedCDP {
    capture(registry, task_id, 10.0).expect("capture running supervisor")
}

fn deadline_at(timeout_secs: f64) -> std::time::Instant {
    std::time::Instant::now() + Duration::from_secs_f64(timeout_secs)
}

#[test]
fn call_round_trips_on_captured_connection() {
    let (registry, _) = setup("t");
    let handle = pinned(&registry, "t");
    assert!(handle.is_valid());
    assert_eq!(handle.page_session_id(), "S1");

    let reply = {
        let session = handle.page_session_id().to_string();
        handle
            .call(
                "Runtime.evaluate",
                Some(json!({"expression": "1"})),
                Some(session.as_str()),
                Some(10.0),
                None,
            )
            .unwrap()
    };
    assert_eq!(reply["result"]["echo"], "Runtime.evaluate");
    assert_eq!(reply["result"]["sessionId"], "S1");

    let targets = handle.call("Target.getTargets", None, None, Some(10.0), None).unwrap();
    assert_eq!(targets["result"]["targetInfos"][0]["targetId"], "T1");
}

#[test]
fn cdp_error_passes_through_and_handle_stays_valid() {
    let (registry, _) = setup("t");
    let handle = pinned(&registry, "t");
    let err = handle.call("Test.error", None, None, Some(10.0), None).unwrap_err();
    assert!(matches!(err, CaptureError::Cdp(_)));
    assert!(err.to_string().contains("boom"));
    assert!(handle.is_valid());
}

#[test]
fn reply_timeout_keeps_handle_valid() {
    let (registry, supervisor) = setup("t");
    supervisor.lock().hang_mode = HangMode::Timeout;
    let handle = pinned(&registry, "t");
    let err = handle.call("Test.hang", None, None, Some(0.3), None).unwrap_err();
    assert!(matches!(err, CaptureError::Timeout(_)));
    assert!(handle.is_valid());
}

#[test]
fn capture_unknown_task_is_invalid() {
    let (registry, _) = setup("t");
    let err = capture(&registry, "no-such-task", 10.0).unwrap_err();
    assert_eq!(
        err,
        CapturedCDPInvalid::no_supervisor("no-such-task"),
        "{err}"
    );
}

#[test]
fn capture_without_attached_page_is_invalid() {
    let (registry, supervisor) = setup("t");
    supervisor.lock().page_session = None;
    let err = capture(&registry, "t", 10.0).unwrap_err();
    assert_eq!(err, CapturedCDPInvalid::no_page("t"), "{err}");
}

#[test]
fn stopped_loop_cannot_be_captured() {
    let (registry, supervisor) = setup("t");
    supervisor.lock().loop_running = false;
    let err = capture(&registry, "t", 10.0).unwrap_err();
    assert_eq!(err, CapturedCDPInvalid::no_supervisor("t"), "{err}");
}

#[test]
fn handle_never_follows_reconnect_or_replacement() {
    let (registry, supervisor) = setup("t");
    let old = pinned(&registry, "t");

    // Reconnect: same supervisor object, new socket identity, new page session.
    supervisor.lock().connection_id = Some(2);
    supervisor.lock().page_session = Some("S2".to_string());
    assert!(!old.is_valid());
    let err = old.call("Probe.afterReconnect", Some(old.page_session_id()), Some(5.0), None);
    assert!(matches!(err, Err(CaptureError::Invalid(_))));
    assert!(!supervisor.methods().contains(&"Probe.afterReconnect".to_string()));

    // Fresh capture pins the new connection and session.
    let fresh = pinned(&registry, "t");
    assert_eq!(fresh.page_session_id(), "S2");
    let reply = fresh
        .call("Probe.fresh", None, Some("S2"), Some(5.0), None)
        .unwrap();
    assert_eq!(reply["result"]["sessionId"], "S2");

    // Registry replacement invalidates the fresh handle too.
    let replacement = Arc::new(FakeSupervisor::new("t"));
    registry.insert("t", replacement as Arc<dyn SupervisorConnection>);
    assert!(!fresh.is_valid());
    assert!(matches!(
        fresh.call("Probe.afterStop", None, None, Some(5.0), None),
        Err(CaptureError::Invalid(_))
    ));
}

#[test]
fn stop_invalidates_handle() {
    let (registry, supervisor) = setup("t");
    let handle = pinned(&registry, "t");
    supervisor.lock().active = false;
    assert!(!handle.is_valid());
    assert!(matches!(
        handle.call("Probe.afterStop", None, None, Some(5.0), None),
        Err(CaptureError::Invalid(_))
    ));
}

#[test]
fn in_flight_call_fails_promptly_as_invalid_on_socket_drop() {
    let (registry, supervisor) = setup("t");
    supervisor.lock().hang_mode = HangMode::UntilDropped;
    let handle = pinned(&registry, "t");
    let worker =
        std::thread::spawn(move || handle.call("Test.hang", None, None, Some(30.0), None));
    while !supervisor.methods().contains(&"Test.hang".to_string()) {
        std::thread::sleep(Duration::from_millis(5));
    }
    supervisor.lock().drop_transport = true;
    supervisor.lock().connection_id = Some(2);
    let err = worker.join().expect("worker joined").unwrap_err();
    assert!(matches!(err, CaptureError::Invalid(_)), "{err}");
}

#[test]
fn unbounded_reply_retains_late_attachment_for_consumer_cleanup() {
    let registry = Arc::new(SupervisorRegistry::new());
    let supervisor = Arc::new(FakeSupervisor::new("fixture").with_slow_attach());
    registry.insert(
        "fixture",
        supervisor.clone() as Arc<dyn SupervisorConnection>,
    );
    let handle = pinned(&registry, "fixture");
    let reply = handle
        .call(
            "Target.attachToTarget",
            Some(json!({"targetId": "late-child", "flatten": true})),
            None,
            None,
            None,
        )
        .unwrap();
    assert_eq!(reply["result"]["sessionId"], "late-owned-session");
    let detached = handle.call("Target.detachFromTarget", None, None, Some(5.0), None);
    assert!(detached.is_ok());
    assert_eq!(
        supervisor
            .methods()
            .iter()
            .filter(|m| m.as_str() == "Target.detachFromTarget")
            .count(),
        1
    );
}

#[test]
fn dispatch_deadline_refuses_queued_command_after_timeout() {
    let (registry, _) = setup("fixture");
    let handle = pinned(&registry, "fixture");
    let err = handle
        .call(
            "Probe.expired",
            None,
            None,
            Some(0.01),
            Some(&|| {
                std::thread::sleep(Duration::from_millis(50));
                Ok(())
            }),
        )
        .unwrap_err();
    assert!(matches!(err, CaptureError::Timeout(_)));
}

#[test]
fn before_send_refusal_passes_through_without_dispatch() {
    let (registry, supervisor) = setup("fixture");
    let handle = pinned(&registry, "fixture");
    let before = supervisor.methods().len();
    let err = handle
        .call(
            "Probe.cancelled",
            None,
            None,
            Some(2.0),
            Some(&|| Err("fixture cancelled".to_string())),
        )
        .unwrap_err();
    assert!(matches!(err, CaptureError::Refused(_)));
    assert_eq!(err.to_string(), "fixture cancelled");
    assert_eq!(supervisor.methods().len(), before);
}

#[test]
fn stop_racing_call_invalidates_without_dispatch() {
    let (registry, supervisor) = setup("fixture");
    let handle = pinned(&registry, "fixture");
    let before = supervisor.methods().len();
    let err = handle
        .call(
            "Probe.dropped",
            None,
            None,
            None,
            Some(&|| {
                supervisor.remove_after_capture(&registry);
                Ok(())
            }),
        )
        .unwrap_err();
    assert!(matches!(err, CaptureError::Invalid(_)), "{err}");
    assert_eq!(supervisor.methods().len(), before);
}

trait RemoveAfterCapture {
    fn remove_after_capture(&self, registry: &Arc<SupervisorRegistry>);
}

impl RemoveAfterCapture for FakeSupervisor {
    fn remove_after_capture(&self, registry: &Arc<SupervisorRegistry>) {
        registry.remove(&self.task_id);
    }
}

#[test]
fn invalid_timeouts_are_rejected_without_dispatch() {
    let (registry, supervisor) = setup("t");
    let handle = pinned(&registry, "t");
    for timeout in [0.0, -1.0, f64::INFINITY, f64::NAN, 1.0e300] {
        let before = supervisor.methods().len();
        let err = handle
            .call("Probe.invalid", None, None, Some(timeout), None)
            .unwrap_err();
        assert!(matches!(err, CaptureError::InvalidTimeout(_)), "{timeout}: {err}");
        assert_eq!(supervisor.methods().len(), before);
    }
    assert!(validate_timeout(Some(30.0)).is_ok());
    assert!(validate_timeout(None).is_ok());
}

#[test]
fn call_on_supervisor_loop_is_refused() {
    let (registry, supervisor) = setup("t");
    supervisor.lock().on_loop = true;
    let handle = pinned(&registry, "t");
    let err = handle.call("Probe.loop", None, None, Some(5.0), None).unwrap_err();
    assert!(matches!(err, CaptureError::OnSupervisorLoop));
}

#[test]
fn captured_page_session_does_not_follow_focus_page() {
    let (registry, supervisor) = setup("t");
    let old = pinned(&registry, "t");
    supervisor.lock().page_session = Some("S2".to_string());
    assert_eq!(old.page_session_id(), "S1");
    let fresh = pinned(&registry, "t");
    assert_eq!(fresh.page_session_id(), "S2");
}
