//! Parity oracles for the desktop renderer-event bridge, mirroring upstream
//! tests/tools/test_desktop_ui.py @ a6d60ed plus the display-toggle contract
//! in tests/tools/test_display_toggles.py @ a6d60ed.

use hermes_tools::desktop_ui::{
    available, clear_display_config_loader, emit, emit_or_error, is_session_scoped,
    passthrough_json, set_display_config_loader, set_emitter, set_session_sid_provider,
    set_sid_provider, user_enabled,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

// The upstream emitter slot is process-global; serialize tests that mutate it.
static TEST_LOCK: Mutex<()> = Mutex::new(());

// Loader seam: the config crate owns the real reader; tests stage a config
// mapping here and the loader below hands it out (fn pointer, no captures).
static TEST_DISPLAY_CONFIG: Mutex<Option<Value>> = Mutex::new(None);

fn test_display_loader() -> Option<Value> {
    TEST_DISPLAY_CONFIG.lock().unwrap().clone()
}

fn panicking_display_loader() -> Option<Value> {
    panic!("config boom")
}

fn reset_bridge() {
    set_emitter(None);
    set_sid_provider(None);
    set_session_sid_provider(None);
    clear_display_config_loader();
    *TEST_DISPLAY_CONFIG.lock().unwrap() = None;
}

#[test]
fn unavailable_without_emitter() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_bridge();
    assert!(!available());
    assert!(!emit("preview.open", json!({"url": "x"})));
    reset_bridge();
}

#[test]
fn routes_event_to_owning_window() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_bridge();
    set_sid_provider(Some(|| "win-7".to_string()));
    let seen: std::sync::Mutex<Vec<(String, String, serde_json::Value)>> =
        std::sync::Mutex::new(Vec::new());
    // The emitter is a plain fn pointer in the thread-local slot; capture via
    // a leaked Box so the closure has no lifetime issues.
    let captured: &'static std::sync::Mutex<Vec<(String, String, serde_json::Value)>> =
        Box::leak(Box::new(seen));
    set_emitter(Some(Box::new(move |sid, event, payload| {
        captured.lock().unwrap().push((sid, event, payload));
    })));
    assert!(available());
    let ok = emit("pane.reveal", json!({"pane": "terminal"}));
    assert!(ok);
    let v = captured.lock().unwrap();
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].0, "win-7");
    assert_eq!(v[0].1, "pane.reveal");
    assert_eq!(v[0].2, json!({"pane": "terminal"}));
    reset_bridge();
}

#[test]
fn session_scoped_event_uses_session_id() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_bridge();
    fn ui() -> String {
        "win-3".to_string()
    }
    fn sess() -> String {
        "sess-9".to_string()
    }
    set_sid_provider(Some(ui));
    set_session_sid_provider(Some(sess));
    assert!(is_session_scoped("message.reaction"));
    assert!(!is_session_scoped("pane.reveal"));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let capture = Arc::clone(&seen);
    set_emitter(Some(Box::new(move |sid: String, event: String, payload: Value| {
        capture.lock().unwrap().push((sid, event, payload));
    })));
    let ok = emit(
        "message.reaction",
        json!({"row_id": 42, "reactions": ["❤️"]}),
    );
    assert!(ok);
    let v = seen.lock().unwrap();
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].0, "sess-9");
    assert_eq!(v[0].1, "message.reaction");
    assert_eq!(v[0].2, json!({"row_id": 42, "reactions": ["❤️"]}));
    reset_bridge();
}

#[test]
fn session_scoped_event_falls_back_to_window_id() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_bridge();
    fn ui() -> String {
        "win-5".to_string()
    }
    set_sid_provider(Some(ui));
    set_session_sid_provider(None);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let capture = Arc::clone(&seen);
    set_emitter(Some(Box::new(move |sid: String, event: String, payload: Value| {
        capture.lock().unwrap().push((sid, event, payload));
    })));
    let ok = emit("message.reaction", json!({"row_id": 1, "reactions": ["👍"]}));
    assert!(ok);
    let v = seen.lock().unwrap();
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].0, "win-5");
    assert_eq!(v[0].1, "message.reaction");
    reset_bridge();
}

#[test]
fn user_enabled_without_config_returns_default() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_bridge();
    assert!(user_enabled("in_app_tips", true));
    assert!(!user_enabled("message_reactions", false));
    reset_bridge();
}

#[test]
fn user_enabled_reads_display_in_both_directions() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_bridge();
    *TEST_DISPLAY_CONFIG.lock().unwrap() = Some(json!({
        "display": {"in_app_tips": false, "message_reactions": true}
    }));
    set_display_config_loader(test_display_loader);
    assert!(!user_enabled("in_app_tips", true));
    assert!(user_enabled("message_reactions", false));
    reset_bridge();
}

#[test]
fn user_enabled_missing_or_nondict_display_returns_default() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_bridge();
    *TEST_DISPLAY_CONFIG.lock().unwrap() = Some(json!({"other": 1}));
    set_display_config_loader(test_display_loader);
    assert!(user_enabled("in_app_tips", true));
    assert!(!user_enabled("in_app_tips", false));
    *TEST_DISPLAY_CONFIG.lock().unwrap() = Some(json!({"display": "nope"}));
    assert!(user_enabled("in_app_tips", true));
    *TEST_DISPLAY_CONFIG.lock().unwrap() = Some(json!({"display": {}}));
    assert!(user_enabled("in_app_tips", true));
    assert!(!user_enabled("message_reactions", false));
    *TEST_DISPLAY_CONFIG.lock().unwrap() = None;
    assert!(user_enabled("in_app_tips", true));
    reset_bridge();
}

#[test]
fn user_enabled_loader_failure_returns_default() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_bridge();
    set_display_config_loader(panicking_display_loader);
    assert!(user_enabled("in_app_tips", true));
    assert!(!user_enabled("message_reactions", false));
    reset_bridge();
}

#[test]
fn emit_or_error_returns_result_when_wired() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_bridge();
    fn ui() -> String {
        "win-7".to_string()
    }
    set_sid_provider(Some(ui));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let capture = Arc::clone(&seen);
    set_emitter(Some(Box::new(move |sid: String, event: String, payload: Value| {
        capture.lock().unwrap().push((sid, event, payload));
    })));
    let out = emit_or_error(
        "pane.reveal",
        json!({"pane": "terminal"}),
        "Failed to focus the terminal pane: ",
        "Pane focus is only available in the Hermes desktop app.",
        json!({"success": true, "pane": "terminal"}),
    );
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({"success": true, "pane": "terminal"})
    );
    let v = seen.lock().unwrap();
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].0, "win-7");
    assert_eq!(v[0].1, "pane.reveal");
    reset_bridge();
}

#[test]
fn emit_or_error_without_emitter_reports_desktop_only() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_bridge();
    let out = emit_or_error(
        "pane.reveal",
        json!({"pane": "terminal"}),
        "Failed to focus the terminal pane: ",
        "Pane focus is only available in the Hermes desktop app.",
        json!({"success": true, "pane": "terminal"}),
    );
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({"error": "Pane focus is only available in the Hermes desktop app."})
    );
    reset_bridge();
}

#[test]
fn emit_or_error_panicking_sink_reports_fail_prefix() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_bridge();
    fn ui() -> String {
        "win-7".to_string()
    }
    set_sid_provider(Some(ui));
    set_emitter(Some(Box::new(|_, _, _: Value| {
        panic!("boom")
    })));
    let out = emit_or_error(
        "pane.reveal",
        json!({"pane": "terminal"}),
        "Failed to focus the terminal pane: ",
        "Pane focus is only available in the Hermes desktop app.",
        json!({"success": true, "pane": "terminal"}),
    );
    let parsed: Value = serde_json::from_str(&out).unwrap();
    let err = parsed.get("error").and_then(Value::as_str).unwrap();
    assert!(err.starts_with("Failed to focus the terminal pane: "));
    assert!(err.contains("boom"));
    reset_bridge();
}

#[test]
fn passthrough_json_round_trips_objects_and_wraps_text() {
    let _guard = TEST_LOCK.lock().unwrap();
    let out = passthrough_json(r#"{"total_lines": 3, "text": "hi"}"#);
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({"total_lines": 3, "text": "hi"})
    );
    let out = passthrough_json("just some text");
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({"text": "just some text"})
    );
    let out = passthrough_json("[1, 2]");
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!([1, 2])
    );
}
