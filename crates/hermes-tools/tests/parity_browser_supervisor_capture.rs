// Tier: unit — mirrors `tests/browser/test_browser_supervisor_capture.py`
// plus `tests/browser/test_browser_supervisor_capture_dispatch.py` @
// a6d60ed, against an in-memory supervisor/registry (no browser, no
// network). Each connection gets its own page session id (`S1`, `S2`,
// ...) so tests tell which socket a frame travelled on.

use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

use serde_json::{json, Value};

use hermes_tools::browser_supervisor_capture::{
    capture, validate_capture_timeout, CaptureError, CaptureRegistry, CapturedCdp, DispatchError,
    SupervisorConnection,
};

struct FakeState {
    active: bool,
    stop_requested: bool,
    connection_id: Option<u64>,
    loop_running: bool,
    page_session: Option<String>,
    calls: Vec<(String, Option<Value>, Option<String>)>,
}

struct FakeSupervisor {
    task_id: String,
    cdp_url: String,
    state: Mutex<FakeState>,
    on_loop: AtomicBool,
}

impl FakeSupervisor {
    fn new(task_id: &str, cdp_url: &str, connection_id: u64, page_session: &str) -> Self {
        Self {
            task_id: task_id.to_string(),
            cdp_url: cdp_url.to_string(),
            state: Mutex::new(FakeState {
                active: true,
                stop_requested: false,
                connection_id: Some(connection_id),
                loop_running: true,
                page_session: Some(page_session.to_string()),
                calls: Vec::new(),
            }),
            on_loop: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn reconnect(&self, connection_id: u64, page_session: &str) {
        let mut state = self.lock();
        state.connection_id = Some(connection_id);
        state.page_session = Some(page_session.to_string());
    }

    fn stop_supervisor(&self) {
        let mut state = self.lock();
        state.active = false;
        state.stop_requested = true;
        state.loop_running = false;
    }

    fn methods(&self) -> Vec<String> {
        self.lock().calls.iter().map(|(m, _, _)| m.clone()).collect()
    }
}

impl SupervisorConnection for FakeSupervisor {
    fn task_id(&self) -> &str {
        &self.task_id
    }

    fn cdp_url(&self) -> &str {
        &self.cdp_url
    }

    fn current_page_session(&self) -> Option<String> {
        self.lock().page_session.clone()
    }

    fn is_active(&self) -> bool {
        self.lock().active
    }

    fn is_stop_requested(&self) -> bool {
        self.lock().stop_requested
    }

    fn connection_id(&self) -> Option<u64> {
        self.lock().connection_id
    }

    fn is_loop_running(&self) -> bool {
        self.lock().loop_running
    }

    fn is_on_loop_thread(&self) -> bool {
        self.on_loop.load(Ordering::SeqCst)
    }

    fn cdp_call(
        &self,
        method: &str,
        params: Option<&Value>,
        session_id: Option<&str>,
        timeout: Option<Duration>,
    ) -> Result<Value, DispatchError> {
        self.lock().calls.push((
            method.to_string(),
            params.cloned(),
            session_id.map(str::to_string),
        ));
        let connection = self.lock().connection_id.unwrap_or(0);
        match method {
            // Oracle: `Test.error` replies with a CDP error (RuntimeError).
            "Test.error" => Err(DispatchError::Cdp("boom".to_string())),
            // Oracle: `Test.hang` never replies. A short finite timeout
            // surfaces as a timeout on a still-live connection; a long or
            // unbounded wait blocked across a reconnect surfaces as a
            // dropped socket.
            "Test.hang" => {
                let short = timeout.is_some_and(|d| d < Duration::from_secs(5));
                if short {
                    let secs = timeout.map(|d| d.as_secs_f64()).unwrap_or(0.3);
                    return Err(DispatchError::Timeout(
                        CapturedCdp::no_reply_message_for_test(method, secs),
                    ));
                }
                std::thread::sleep(Duration::from_millis(150));
                Err(DispatchError::ConnectionClosed(
                    "CDP connection closed before reply".to_string(),
                ))
            }
            "Target.getTargets" => Ok(json!({
                "id": 1,
                "result": {"targetInfos": [{"targetId": "T1", "type": "page", "url": "about:blank"}]}
            })),
            "Target.attachToTarget" => {
                let target = params
                    .and_then(|p| p.get("targetId"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if target == "late-child" {
                    std::thread::sleep(Duration::from_millis(50));
                    return Ok(json!({"id": 1, "result": {"sessionId": "late-owned-session"}}));
                }
                Ok(json!({"id": 1, "result": {"sessionId": format!("S{connection}")}}))
            }
            _ => Ok(json!({
                "id": 1,
                "result": {"echo": method, "sessionId": session_id, "params": params}
            })),
        }
    }
}

struct FakeRegistry {
    supervisors: Mutex<HashMap<String, Arc<FakeSupervisor>>>,
}

impl FakeRegistry {
    fn new() -> Self {
        Self {
            supervisors: Mutex::new(HashMap::new()),
        }
    }

    fn insert(&self, supervisor: Arc<FakeSupervisor>) {
        self.supervisors
            .lock()
            .unwrap()
            .insert(supervisor.task_id.clone(), supervisor);
    }

    fn remove(&self, task_id: &str) {
        self.supervisors.lock().unwrap().remove(task_id);
    }

    fn as_registry(self: &Arc<Self>) -> Arc<dyn CaptureRegistry> {
        Arc::clone(self) as Arc<dyn CaptureRegistry>
    }
}

impl CaptureRegistry for FakeRegistry {
    fn get(&self, task_id: &str) -> Option<Arc<dyn SupervisorConnection>> {
        self.supervisors
            .lock()
            .unwrap()
            .get(task_id)
            .map(|s| Arc::clone(s) as Arc<dyn SupervisorConnection>)
    }
}

fn pair(task: &str) -> (Arc<FakeRegistry>, Arc<FakeSupervisor>, Arc<dyn CaptureRegistry>) {
    let registry = Arc::new(FakeRegistry::new());
    let supervisor = Arc::new(FakeSupervisor::new(task, "ws://127.0.0.1/x", 1, "S1"));
    registry.insert(Arc::clone(&supervisor));
    let view = registry.as_registry();
    (registry, supervisor, view)
}

fn invalid_message(error: &CaptureError) -> &str {
    match error {
        CaptureError::Invalid(message) => message,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

// Oracle: `test_call_round_trips_on_captured_connection` — capture pins the
// page session; echo and browser-level calls round-trip on it.
#[test]
fn call_round_trips_on_captured_connection() {
    let (_registry, _sup, view) = pair("t");
    let handle = capture(&view, "t", 5.0).unwrap();
    assert!(handle.is_valid());
    assert_eq!(handle.page_session_id(), "S1");

    let reply = handle
        .call(
            "Runtime.evaluate",
            Some(&json!({"expression": "1"})),
            Some(handle.page_session_id().to_string().as_str()),
            Some(10.0),
            None,
        )
        .unwrap();
    assert_eq!(
        reply["result"],
        json!({"echo": "Runtime.evaluate", "sessionId": "S1", "params": {"expression": "1"}})
    );
    // `session_id=None` targets the browser endpoint.
    let targets = handle.call("Target.getTargets", None, None, Some(10.0), None).unwrap();
    assert_eq!(targets["result"]["targetInfos"][0]["targetId"], "T1");
}

// Oracle: same test — a CDP error reply and a reply timeout pass through
// without invalidating the handle; unknown tasks never capture.
#[test]
fn error_and_timeout_pass_through_without_invalidating() {
    let (_registry, supervisor, view) = pair("t");
    let handle = capture(&view, "t", 5.0).unwrap();

    let error = handle.call("Test.error", None, None, Some(10.0), None).unwrap_err();
    assert!(matches!(error, CaptureError::Cdp(_)));
    assert!(format!("{error}").contains("boom"));

    let started = std::time::Instant::now();
    let timeout = handle.call("Test.hang", None, None, Some(0.3), None).unwrap_err();
    assert!(matches!(timeout, CaptureError::Timeout(_)));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(handle.is_valid());

    let missing = capture(&view, "no-such-task", 5.0).unwrap_err();
    assert!(matches!(missing, CaptureError::Invalid(_)));
    assert!(invalid_message(&missing).contains("no running browser supervisor"));
    assert!(supervisor.methods().iter().all(|m| m != "Probe.ghost"));
}

// Oracle: `test_handle_never_follows_a_reconnect_or_replacement` — a call in
// flight when the socket drops fails promptly as invalidation, never at its
// 30 s timeout, and the old handle never dispatches to the new connection.
#[test]
fn handle_never_follows_a_reconnect() {
    let (registry, _supervisor, view) = pair("t");
    let old = capture(&view, "t", 5.0).unwrap();

    let caller = std::thread::spawn(move || {
        old.call("Test.hang", None, None, Some(30.0), None)
    });
    std::thread::sleep(Duration::from_millis(20));
    // Reconnect swaps the socket and page session on a new supervisor
    // object (registry replacement, like the supervisor's own reconnect
    // budget path dropping the stale entry).
    let replacement = Arc::new(FakeSupervisor::new("t", "ws://127.0.0.1/x", 2, "S2"));
    registry.insert(Arc::clone(&replacement));
    let outcome = caller.join().unwrap().unwrap_err();
    assert!(matches!(outcome, CaptureError::Invalid(_)));
    assert!(invalid_message(&outcome).contains("is gone"));

    // Old handle stays invalid and never silently retargets.
    let fresh_view = registry.as_registry();
    let old_again = capture(&fresh_view, "t", 5.0).unwrap();
    assert_eq!(old_again.page_session_id(), "S2");
    let fresh = old_again
        .call(
            "Probe.fresh",
            None,
            Some(old_again.page_session_id().to_string().as_str()),
            Some(10.0),
            None,
        )
        .unwrap();
    assert_eq!(fresh["result"]["sessionId"], "S2");
    assert!(!replacement.methods().contains(&"Probe.afterReconnect".to_string()));
}

// Oracle: same test — `stop` invalidates; calls after stop fail.
#[test]
fn stop_invalidates_the_handle() {
    let (_registry, supervisor, view) = pair("t");
    let handle = capture(&view, "t", 5.0).unwrap();
    supervisor.stop_supervisor();
    assert!(!handle.is_valid());
    let error = handle.call("Probe.afterStop", None, None, Some(5.0), None).unwrap_err();
    assert!(matches!(error, CaptureError::Invalid(_)));
}

// Oracle: `capture` pins only a running supervisor with an attached page.
#[test]
fn capture_requires_a_live_supervisor_with_a_page() {
    let (registry, supervisor, view) = pair("t");
    // No attached page.
    supervisor.lock().page_session = None;
    let error = capture(&view, "t", 5.0).unwrap_err();
    assert!(matches!(error, CaptureError::NoPage(_)));
    assert!(format!("{error}").contains("has no attached page"));

    // Stopped loop is not running.
    supervisor.lock().page_session = Some("S1".to_string());
    supervisor.stop_supervisor();
    let error = capture(&view, "t", 5.0).unwrap_err();
    assert!(matches!(error, CaptureError::Invalid(_)));

    // Registry replacement removed.
    registry.remove("t");
    let error = capture(&view, "t", 5.0).unwrap_err();
    assert!(matches!(error, CaptureError::Invalid(_)));
}

// Oracle: dispatch-extension — `timeout=None` retains a late attachment
// reply for consumer-owned cleanup.
#[test]
fn unbounded_reply_retains_late_attachment_for_consumer_cleanup() {
    let (_registry, supervisor, view) = pair("fixture");
    let handle = capture(&view, "fixture", 5.0).unwrap();
    let reply = handle
        .call(
            "Target.attachToTarget",
            Some(&json!({"targetId": "late-child", "flatten": true})),
            None,
            None,
            None,
        )
        .unwrap();
    assert_eq!(reply["result"]["sessionId"], "late-owned-session");
    // Consumer cleans up on its own session id after the wait expires.
    let detach = handle
        .call(
            "Target.detachFromTarget",
            Some(&json!({"sessionId": "late-owned-session"})),
            None,
            Some(10.0),
            None,
        )
        .unwrap();
    assert_eq!(
        detach["result"]["params"],
        json!({"sessionId": "late-owned-session"})
    );
    assert_eq!(
        supervisor.methods().iter().filter(|m| m.as_str() == "Target.attachToTarget").count(),
        1
    );
}

// Oracle: dispatch-extension — a finite timeout fences send admission: the
// queued command expires before dispatch and never reaches the socket.
#[test]
fn dispatch_deadline_refuses_queued_command_after_timeout() {
    let (_registry, supervisor, view) = pair("fixture");
    let handle = capture(&view, "fixture", 5.0).unwrap();
    let before = supervisor.methods().len();
    let slow_check = || {
        std::thread::sleep(Duration::from_millis(400));
        Ok(())
    };
    let error = handle
        .call("Probe.expired", None, None, Some(0.1), Some(&slow_check))
        .unwrap_err();
    assert!(matches!(error, CaptureError::Timeout(_)));
    assert_eq!(format!("{error}"), "Captured CDP dispatch deadline expired");
    assert_eq!(supervisor.methods().len(), before);
    // The connection still works after the expired admission.
    handle.call("Target.getTargets", None, None, Some(2.0), None).unwrap();
}

// Oracle: dispatch-extension — `before_send` runs synchronously before
// dispatch and its refusal blocks the send.
#[test]
fn before_send_refusal_blocks_dispatch() {
    let (_registry, supervisor, view) = pair("fixture");
    let handle = capture(&view, "fixture", 5.0).unwrap();
    let before = supervisor.methods().len();
    let cancelled = || Err::<(), String>("fixture cancelled".to_string());
    let error = handle
        .call("Probe.cancelled", None, None, Some(2.0), Some(&cancelled))
        .unwrap_err();
    assert!(matches!(error, CaptureError::BeforeSend(_)));
    assert_eq!(format!("{error}"), "fixture cancelled");
    assert_eq!(supervisor.methods().len(), before);
}

// Oracle: dispatch-extension — an unbounded wait fails promptly when the
// loop closes with the dispatch queued (scheduler refusal maps to
// invalidation, never a hang).
#[test]
fn unbounded_wait_fails_promptly_when_dispatch_is_refused() {
    struct ClosedSupervisor;
    impl SupervisorConnection for ClosedSupervisor {
        fn task_id(&self) -> &str {
            "t"
        }
        fn cdp_url(&self) -> &str {
            "ws://127.0.0.1/x"
        }
        fn current_page_session(&self) -> Option<String> {
            Some("S1".to_string())
        }
        fn is_active(&self) -> bool {
            true
        }
        fn is_stop_requested(&self) -> bool {
            false
        }
        fn connection_id(&self) -> Option<u64> {
            Some(1)
        }
        fn is_loop_running(&self) -> bool {
            true
        }
        fn cdp_call(
            &self,
            _method: &str,
            _params: Option<&Value>,
            _session_id: Option<&str>,
            _timeout: Option<Duration>,
        ) -> Result<Value, DispatchError> {
            Err(DispatchError::Unavailable("loop closed".to_string()))
        }
    }
    struct OpenRegistry(Arc<ClosedSupervisor>);
    impl CaptureRegistry for OpenRegistry {
        fn get(&self, task_id: &str) -> Option<Arc<dyn SupervisorConnection>> {
            (task_id == "t").then(|| Arc::clone(&self.0) as Arc<dyn SupervisorConnection>)
        }
    }
    let supervisor = Arc::new(ClosedSupervisor);
    let registry: Arc<dyn CaptureRegistry> = Arc::new(OpenRegistry(Arc::clone(&supervisor)));
    let handle = capture(&registry, "t", 5.0).unwrap();
    let error = handle.call("Probe.dropped", None, None, None, None).unwrap_err();
    assert!(matches!(error, CaptureError::Invalid(_)));
}

// Oracle: `test_invalid_timeout` — non-positive, non-finite, and over-max
// timeouts are rejected before dispatch.
#[test]
fn invalid_timeouts_are_rejected_before_dispatch() {
    let (_registry, supervisor, view) = pair("t");
    let handle = capture(&view, "t", 5.0).unwrap();
    for timeout in [0.0, -1.0, f64::INFINITY, f64::NAN, 1e300] {
        let before = supervisor.methods().len();
        let error = handle.call("Probe.invalid", None, None, Some(timeout), None).unwrap_err();
        assert!(matches!(error, CaptureError::InvalidTimeout(_)), "{timeout}");
        assert_eq!(
            format!("{error}"),
            "Captured CDP timeout must be positive and finite, or None"
        );
        assert_eq!(supervisor.methods().len(), before);
    }
    // The validator agrees directly.
    assert!(validate_capture_timeout(Some(0.0)).is_err());
    assert!(validate_capture_timeout(None).unwrap().is_none());
}

// Oracle: `call()` blocks and cannot run on the supervisor loop.
#[test]
fn call_on_the_supervisor_loop_is_refused() {
    let (_registry, supervisor, view) = pair("t");
    supervisor.on_loop.store(true, Ordering::SeqCst);
    let handle = capture(&view, "t", 5.0).unwrap();
    let error = handle.call("Probe.loop", None, None, Some(1.0), None).unwrap_err();
    assert!(matches!(error, CaptureError::OnLoop(_)));
    assert!(format!("{error}").contains("cannot run on the supervisor loop"));
}

// A reply lost to a dropped socket surfaces as invalidation when the
// handle is already dead; a CDP error on a live connection passes through.
#[test]
fn dead_connection_maps_dispatch_loss_to_invalidation() {
    let (_registry, supervisor, view) = pair("t");
    let handle = capture(&view, "t", 5.0).unwrap();
    supervisor.stop_supervisor();
    let error = handle.call("Test.hang", None, None, Some(0.3), None).unwrap_err();
    assert!(matches!(error, CaptureError::Invalid(_)));

    let (_registry, supervisor, view) = pair("t2");
    let live = capture(&view, "t2", 5.0).unwrap();
    let error = live.call("Test.error", None, None, Some(5.0), None).unwrap_err();
    assert!(matches!(error, CaptureError::Cdp(_)));
    assert!(live.is_valid());
    assert!(supervisor.is_active());
}
