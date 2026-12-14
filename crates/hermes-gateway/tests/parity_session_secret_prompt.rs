//! Parity tests for `gateway/session_secret_prompt.py` @ a6d60ed, mirroring
//! `tests/gateway/test_local_viewer_secret_prompt.py`: the local viewer's masked
//! prompt, a skipped answer, and the messaging-surface hint path.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Map, Value};

use hermes_gateway::session_secret_prompt::{
    bind_turn_secret_capture, current_secret_capture, is_local_viewer_turn, secret_prompt_scope,
    SecretCapture, SecretCaptureScope, SecretEnvSaver, SecretPromptTurn, SessionAuthority,
    ViewerRequester, ViewerRequest, SECRET_TIMEOUT_S, SKIPPED_MESSAGE, STORED_MESSAGE,
};

struct LiveAuthority;

impl SessionAuthority for LiveAuthority {
    fn has_live_session(&self, session_id: &str) -> bool {
        session_id == "s1"
    }
}

struct GoneAuthority;

impl SessionAuthority for GoneAuthority {
    fn has_live_session(&self, _session_id: &str) -> bool {
        false
    }
}

struct AnyAuthority;

impl SessionAuthority for AnyAuthority {
    fn has_live_session(&self, _session_id: &str) -> bool {
        true
    }
}

struct RecordingViewer {
    answer: String,
    respect_cancelled: bool,
    requests: Mutex<Vec<ViewerRequest>>,
}

impl RecordingViewer {
    fn new(answer: &str, respect_cancelled: bool) -> Self {
        Self {
            answer: answer.to_string(),
            respect_cancelled,
            requests: Mutex::new(Vec::new()),
        }
    }
}

impl ViewerRequester for RecordingViewer {
    fn ask(&self, request: &ViewerRequest, cancelled: &dyn Fn() -> bool) -> String {
        self.requests.lock().unwrap().push(request.clone());
        if self.respect_cancelled && cancelled() {
            return String::new();
        }
        self.answer.clone()
    }
}

#[derive(Default)]
struct RecordingSaver {
    saves: Mutex<Vec<(String, String)>>,
}

impl SecretEnvSaver for RecordingSaver {
    fn save_env_value_secure(&self, var_name: &str, value: &str) -> Map<String, Value> {
        self.saves.lock().unwrap().push((var_name.to_string(), value.to_string()));
        Map::from([
            ("success".to_string(), Value::Bool(true)),
            ("stored_as".to_string(), Value::String(var_name.to_string())),
            ("validated".to_string(), Value::Bool(false)),
        ])
    }
}

fn capture(
    authority: Arc<dyn SessionAuthority>,
    session_id: &str,
    viewer: Arc<dyn ViewerRequester>,
    saver: Arc<dyn SecretEnvSaver>,
    interrupt: &Arc<AtomicBool>,
) -> Arc<SecretCapture> {
    let flag = Arc::clone(interrupt);
    Arc::new(SecretCapture::new(
        authority,
        session_id,
        viewer,
        saver,
        Arc::new(move || flag.load(Ordering::SeqCst)),
    ))
}

fn local_turn() -> SecretPromptTurn {
    SecretPromptTurn {
        platform: "local".to_string(),
        detached_route: false,
        has_approval_owner: true,
    }
}

#[test]
fn local_viewer_turn_prompts_and_saves_the_secret() {
    let viewer = Arc::new(RecordingViewer::new("sekrit", false));
    let saver = Arc::new(RecordingSaver::default());
    let interrupt = Arc::new(AtomicBool::new(false));
    let turn = local_turn();
    let bound = capture(
        Arc::new(LiveAuthority),
        "s1",
        viewer.clone(),
        saver.clone(),
        &interrupt,
    );
    let scope = secret_prompt_scope(&turn, bound.clone()).expect("local viewer binds a callback");
    assert!(is_local_viewer_turn(&turn));

    let metadata = json!({"skill_name": "hab-skill"}).as_object().unwrap().clone();
    let result = current_secret_capture()
        .expect("capture bound on this thread")
        .capture("HAB_KEY", "Enter the key", Some(&metadata));

    let requests = viewer.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.session_id, "s1");
    assert_eq!(request.timeout_s, SECRET_TIMEOUT_S);
    assert_eq!(request.params.get("env_var"), Some(&json!("HAB_KEY")));
    assert_eq!(request.params.get("prompt"), Some(&json!("Enter the key")));
    assert_eq!(request.params.get("metadata"), Some(&json!({"skill_name": "hab-skill"})));
    drop(requests);

    assert_eq!(*saver.saves.lock().unwrap(), vec![("HAB_KEY".to_string(), "sekrit".to_string())]);
    assert_eq!(result.get("success"), Some(&Value::Bool(true)));
    assert_eq!(result.get("stored_as"), Some(&json!("HAB_KEY")));
    assert_eq!(result.get("validated"), Some(&Value::Bool(false)));
    assert_eq!(result.get("skipped"), Some(&Value::Bool(false)));
    assert_eq!(result.get("message"), Some(&Value::String(STORED_MESSAGE.to_string())));
    assert!(!result.to_string().contains("sekrit"));

    drop(scope);
    assert!(current_secret_capture().is_none(), "scope restores the binding");
}

#[test]
fn skipped_secret_stays_missing() {
    let viewer = Arc::new(RecordingViewer::new("", false));
    let saver = Arc::new(RecordingSaver::default());
    let interrupt = Arc::new(AtomicBool::new(false));
    let _scope = secret_prompt_scope(
        &local_turn(),
        capture(
            Arc::new(LiveAuthority),
            "s1",
            viewer.clone(),
            saver.clone(),
            &interrupt,
        ),
    )
    .unwrap();

    let result = current_secret_capture().unwrap().capture("HAB_KEY", "Enter the key", None);

    assert_eq!(viewer.requests.lock().unwrap().len(), 1);
    assert!(saver.saves.lock().unwrap().is_empty());
    assert_eq!(result.get("success"), Some(&Value::Bool(true)));
    assert_eq!(result.get("reason"), Some(&json!("cancelled")));
    assert_eq!(result.get("stored_as"), Some(&json!("HAB_KEY")));
    assert_eq!(result.get("validated"), Some(&Value::Bool(false)));
    assert_eq!(result.get("skipped"), Some(&Value::Bool(true)));
    assert_eq!(result.get("message"), Some(&Value::String(SKIPPED_MESSAGE.to_string())));
}

#[test]
fn messaging_turn_keeps_the_unsupported_hint() {
    let turn = SecretPromptTurn {
        platform: "telegram".to_string(),
        detached_route: false,
        has_approval_owner: true,
    };
    assert!(!is_local_viewer_turn(&turn));
    let scope: Option<SecretCaptureScope> = secret_prompt_scope(
        &turn,
        capture(
            Arc::new(LiveAuthority),
            "s1",
            Arc::new(RecordingViewer::new("sekrit", false)),
            Arc::new(RecordingSaver::default()),
            &Arc::new(AtomicBool::new(false)),
        ),
    );
    assert!(scope.is_none());
    assert!(current_secret_capture().is_none());
}

#[test]
fn detached_route_binds_even_on_a_messaging_platform() {
    let turn = SecretPromptTurn {
        platform: "telegram".to_string(),
        detached_route: true,
        has_approval_owner: true,
    };
    let _scope = secret_prompt_scope(
        &turn,
        capture(
            Arc::new(LiveAuthority),
            "s1",
            Arc::new(RecordingViewer::new("", false)),
            Arc::new(RecordingSaver::default()),
            &Arc::new(AtomicBool::new(false)),
        ),
    )
    .unwrap();
    assert!(current_secret_capture().is_some());
}

#[test]
fn ended_session_skips_before_asking_the_viewer() {
    let viewer = Arc::new(RecordingViewer::new("sekrit", false));
    let saver = Arc::new(RecordingSaver::default());
    let _scope = secret_prompt_scope(
        &local_turn(),
        capture(
            Arc::new(GoneAuthority),
            "s1",
            viewer.clone(),
            saver.clone(),
            &Arc::new(AtomicBool::new(false)),
        ),
    )
    .unwrap();

    let result = current_secret_capture().unwrap().capture("HAB_KEY", "Enter the key", None);

    assert!(viewer.requests.lock().unwrap().is_empty());
    assert!(saver.saves.lock().unwrap().is_empty());
    assert_eq!(result.get("reason"), Some(&json!("cancelled")));
    assert_eq!(result.get("skipped"), Some(&Value::Bool(true)));
}

#[test]
fn interrupt_cancels_the_pending_prompt() {
    let interrupt = Arc::new(AtomicBool::new(true));
    let viewer = Arc::new(RecordingViewer::new("sekrit", true));
    let saver = Arc::new(RecordingSaver::default());
    let _scope = secret_prompt_scope(
        &local_turn(),
        capture(
            Arc::new(LiveAuthority),
            "s1",
            viewer.clone(),
            saver.clone(),
            &interrupt,
        ),
    )
    .unwrap();

    let result = current_secret_capture().unwrap().capture("HAB_KEY", "Enter the key", None);

    assert_eq!(viewer.requests.lock().unwrap().len(), 1);
    assert!(saver.saves.lock().unwrap().is_empty());
    assert_eq!(result.get("reason"), Some(&json!("cancelled")));
    assert_eq!(result.get("skipped"), Some(&Value::Bool(true)));
}

#[test]
fn nested_scopes_restore_the_outer_binding() {
    let interrupt = Arc::new(AtomicBool::new(false));
    let outer = bind_turn_secret_capture(capture(
        Arc::new(AnyAuthority),
        "s1",
        Arc::new(RecordingViewer::new("", false)),
        Arc::new(RecordingSaver::default()),
        &interrupt,
    ));
    {
        let inner = bind_turn_secret_capture(capture(
            Arc::new(AnyAuthority),
            "s2",
            Arc::new(RecordingViewer::new("", false)),
            Arc::new(RecordingSaver::default()),
            &interrupt,
        ));
        assert_eq!(current_secret_capture().unwrap().session_id(), "s2");
        drop(inner);
    }
    assert_eq!(current_secret_capture().unwrap().session_id(), "s1");
    drop(outer);
    assert!(current_secret_capture().is_none());
}

#[test]
fn tool_worker_gets_the_turn_capture_without_unbinding_the_turn() {
    let viewer = Arc::new(RecordingViewer::new("sekrit", false));
    let saver = Arc::new(RecordingSaver::default());
    let interrupt = Arc::new(AtomicBool::new(false));
    let _scope = secret_prompt_scope(
        &local_turn(),
        capture(
            Arc::new(LiveAuthority),
            "s1",
            viewer.clone(),
            saver.clone(),
            &interrupt,
        ),
    )
    .unwrap();
    let inherited = current_secret_capture().unwrap();

    let worker = std::thread::spawn(move || {
        // Upstream's propagate_context_to_thread carries the ContextVar; here the
        // runner moves the Arc into the worker and binds it on that thread.
        let _worker_scope = bind_turn_secret_capture(inherited);
        current_secret_capture()
            .expect("capture bound in worker")
            .capture("HAB_KEY", "Enter the key", None)
    });
    let result = worker.join().unwrap();

    assert_eq!(current_secret_capture().unwrap().session_id(), "s1");
    assert_eq!(*saver.saves.lock().unwrap(), vec![("HAB_KEY".to_string(), "sekrit".to_string())]);
    assert_eq!(result.get("skipped"), Some(&Value::Bool(false)));
}
