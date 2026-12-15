//! Parity tests for `gateway/run_turn_runner_approval_transport.py` @ a6d60ed,
//! mirroring `tests/gateway/test_background_approval_transport.py` and the
//! surface/local-viewer cases in `test_background_child_approval_after_turn.py`.
//! The runner seams are recorded here; production delivery stays in the runner.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Map, Value};

use hermes_gateway::run_turn_runner_approval_transport::{
    approval_transport, is_local_viewer_turn, is_messaging_surface, AdapterHandle, ApprovalError,
    ApprovalNotifier, ApprovalOrigin, ApprovalRenderer, ApprovalTurn,
    NON_MESSAGING_SESSION_SURFACES,
};

type Call = (ApprovalOrigin, Value, bool, Option<AdapterHandle>);

#[derive(Default)]
struct RecordingNotifier {
    calls: Mutex<Vec<Value>>,
}

impl ApprovalNotifier for RecordingNotifier {
    fn notify_sync(&self, data: &Value) -> Result<(), ApprovalError> {
        self.calls.lock().unwrap().push(data.clone());
        Ok(())
    }
}

#[derive(Default)]
struct RecordingRenderer {
    calls: Mutex<Vec<Call>>,
}

impl ApprovalRenderer for RecordingRenderer {
    fn render_approval_sync(
        &self,
        origin: &ApprovalOrigin,
        data: &Value,
        background: bool,
    ) -> Result<(), ApprovalError> {
        self.calls.lock().unwrap().push((
            origin.clone(),
            data.clone(),
            background,
            origin.status_adapter(),
        ));
        Ok(())
    }
}

struct DeclinedRenderer;

impl ApprovalRenderer for DeclinedRenderer {
    fn render_approval_sync(
        &self,
        _origin: &ApprovalOrigin,
        _data: &Value,
        _background: bool,
    ) -> Result<(), ApprovalError> {
        Err(ApprovalError::Delivery("declined".to_string()))
    }
}

fn sample_turn(platform: &str) -> (ApprovalTurn, Arc<RecordingNotifier>, Arc<RecordingRenderer>) {
    let notifier = Arc::new(RecordingNotifier::default());
    let renderer = Arc::new(RecordingRenderer::default());
    let pinned: AdapterHandle = Arc::new(1u8);
    let turn = ApprovalTurn {
        session_key: "chat-a".to_string(),
        session_id: "s1".to_string(),
        platform: platform.to_string(),
        detached_route: false,
        has_approval_owner: true,
        status_chat_id: "a".to_string(),
        status_thread_metadata: Map::new(),
        pinned_adapter: Some(pinned),
        adapter_resolver: None,
        notifier: notifier.clone(),
        runner: renderer.clone(),
    };
    (turn, notifier, renderer)
}

#[test]
fn background_prompt_uses_the_frozen_chat_not_the_finished_turn() {
    let (mut turn, notifier, renderer) = sample_turn("telegram");
    turn.status_thread_metadata
        .insert("thread_id".to_string(), json!("t"));
    let data = json!({"command": "print(1)", "description": "test"});

    let transport = approval_transport(&turn);
    turn.status_chat_id = "new-chat".to_string();
    turn.status_thread_metadata
        .insert("thread_id".to_string(), json!("changed"));
    transport.background_notify(&data).unwrap();

    let calls = renderer.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    let (origin, delivered, background, adapter) = &calls[0];
    assert!(background);
    assert_eq!(delivered, &data);
    assert_eq!(origin.status_chat_id, "a");
    assert_eq!(origin.session_key, "chat-a");
    assert_eq!(origin.session_id, "s1");
    assert_eq!(origin.platform, "telegram");
    assert_eq!(
        origin.status_thread_metadata.get("thread_id"),
        Some(&json!("t"))
    );
    assert!(origin.is_run_current());
    assert!(Arc::ptr_eq(
        adapter.as_ref().unwrap(),
        turn.pinned_adapter.as_ref().unwrap()
    ));
    drop(calls);
    assert!(notifier.calls.lock().unwrap().is_empty());
}

#[test]
fn adapter_resolver_wins_over_the_pinned_adapter_after_reconnect() {
    let (mut turn, _, renderer) = sample_turn("telegram");
    let pinned: AdapterHandle = Arc::new(1u8);
    let live: AdapterHandle = Arc::new(2u8);
    turn.pinned_adapter = Some(pinned.clone());
    let use_live = Arc::new(AtomicBool::new(false));
    let resolver_flag = use_live.clone();
    let resolver_live = live.clone();
    turn.adapter_resolver = Some(Arc::new(move || {
        if resolver_flag.load(Ordering::SeqCst) {
            Some(resolver_live.clone())
        } else {
            None
        }
    }));

    let transport = approval_transport(&turn);
    transport.background_notify(&json!({})).unwrap();
    use_live.store(true, Ordering::SeqCst);
    transport.background_notify(&json!({})).unwrap();

    let calls = renderer.calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert!(Arc::ptr_eq(calls[0].3.as_ref().unwrap(), &pinned));
    assert!(Arc::ptr_eq(calls[1].3.as_ref().unwrap(), &live));
}

#[test]
fn no_chat_fails_closed_before_rendering() {
    let (mut turn, _, renderer) = sample_turn("telegram");
    turn.pinned_adapter = None;
    let transport = approval_transport(&turn);

    let err = transport.background_notify(&json!({})).unwrap_err();
    assert_eq!(err, ApprovalError::NoChat);
    assert_eq!(
        err.to_string(),
        "Approval notification unavailable: no chat can show this prompt"
    );
    assert!(renderer.calls.lock().unwrap().is_empty());
}

#[test]
fn non_messaging_surfaces_publish_no_background_transport() {
    for platform in NON_MESSAGING_SESSION_SURFACES {
        let (turn, _, _) = sample_turn(platform);
        let transport = approval_transport(&turn);
        assert!(transport.background_notify.is_none(), "{platform}");
        assert_eq!(
            transport.background_notify(&json!({})),
            Err(ApprovalError::NoChat)
        );
        assert!(!is_messaging_surface(platform));
    }

    let (turn, _, _) = sample_turn("telegram");
    assert!(is_messaging_surface("telegram"));
    assert!(approval_transport(&turn).background_notify.is_some());
}

#[test]
fn local_viewer_turns_publish_no_background_transport() {
    let (mut turn, _, _) = sample_turn("telegram");
    turn.has_approval_owner = false;
    turn.detached_route = true;
    assert!(!is_local_viewer_turn(&turn));
    assert!(approval_transport(&turn).background_notify.is_some());

    turn.has_approval_owner = true;
    assert!(is_local_viewer_turn(&turn));
    assert!(approval_transport(&turn).background_notify.is_none());

    let (mut turn, _, _) = sample_turn("telegram");
    turn.platform = "local".to_string();
    assert!(is_local_viewer_turn(&turn));
    assert!(approval_transport(&turn).background_notify.is_none());

    turn.has_approval_owner = false;
    assert!(!is_local_viewer_turn(&turn));
}

#[test]
fn foreground_notify_delegates_only_to_the_turn() {
    let (turn, notifier, renderer) = sample_turn("telegram");
    let transport = approval_transport(&turn);
    let data = json!({"command": "print(1)"});

    transport.notify(&data).unwrap();

    assert_eq!(*notifier.calls.lock().unwrap(), vec![data]);
    assert!(renderer.calls.lock().unwrap().is_empty());
}

#[test]
fn renderer_failure_reaches_the_caller() {
    let mut turn = sample_turn("telegram").0;
    turn.runner = Arc::new(DeclinedRenderer);
    let transport = approval_transport(&turn);

    assert_eq!(
        transport.background_notify(&json!({})),
        Err(ApprovalError::Delivery("declined".to_string()))
    );
}
