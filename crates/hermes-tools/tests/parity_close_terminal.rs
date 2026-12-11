//! Parity tests for `tools/close_terminal_tool.py` + the
//! `request_close_terminal` contract @ a6d60ed. Upstream has no dedicated
//! test file (missing-test gap); cases derive from
//! the upstream code as oracle plus `test_process_registry.py` and
//! `test_gui_surface_toolsets.py`.

use std::sync::{Arc, Mutex};

use serde_json::Value;

use hermes_tools::close_terminal_tool::{
    close_terminal_tool, register_close_terminal, request_close_terminal, set_close_terminal_sink,
};
use hermes_tools::registry::registry;

#[test]
fn lives_in_the_desktop_ui_toolset() {
    register_close_terminal();
    let entry = registry().get_entry("close_terminal").unwrap();
    assert_eq!(entry.toolset, "desktop_ui");
}

#[test]
fn no_sink_yields_the_desktop_only_error() {
    set_close_terminal_sink(None);
    let result = close_terminal_tool("sess-1");
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["status"], "error");
    assert_eq!(
        parsed["error"],
        "close_terminal is only available in the Hermes desktop app."
    );
}

#[test]
fn empty_process_id_is_required_error() {
    set_close_terminal_sink(None);
    // The required-process_id error fires BEFORE the sink lookup — the
    // CLI (never-desktop) caller still gets the argument error.
    let result = close_terminal_tool("  ");
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(
        parsed["error"],
        "process_id is required (the background process whose tab to close)."
    );
    let result = close_terminal_tool("");
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(
        parsed["error"],
        "process_id is required (the background process whose tab to close)."
    );
}

#[test]
fn successful_close_carries_id_and_reassurance_note() {
    set_close_terminal_sink(None);
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen_cb = Arc::clone(&seen);
    set_close_terminal_sink(Some(Arc::new(move |session_id: &str| {
        seen_cb.lock().unwrap().push(session_id.to_string());
        Ok(())
    })));
    let result = close_terminal_tool("sess-9");
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["status"], "ok");
    assert_eq!(parsed["closed"], "sess-9");
    assert!(parsed["note"]
        .as_str()
        .unwrap()
        .starts_with("Closed the read-only terminal tab"));
    // The id was forwarded verbatim to the sink.
    assert_eq!(
        seen.lock().unwrap().last().map(String::as_str),
        Some("sess-9")
    );
}

#[test]
fn sink_error_string_becomes_the_error_field() {
    set_close_terminal_sink(Some(Arc::new(|_: &str| Err("renderer gone".to_string()))));
    let result = close_terminal_tool("sess-1");
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["status"], "error");
    assert_eq!(parsed["error"], "renderer gone");
}

#[test]
fn panicking_sink_is_caught_as_error() {
    set_close_terminal_sink(Some(Arc::new(|_: &str| {
        panic!("websocket write failed");
    })));
    let result = close_terminal_tool("sess-1");
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["status"], "error");
    assert_eq!(parsed["error"], "websocket write failed");
}

#[test]
fn request_close_terminal_direct_contract() {
    set_close_terminal_sink(None);
    let parsed = request_close_terminal("any");
    assert_eq!(parsed["status"], "error");
}

#[test]
fn trims_whitespace_before_forwarding_to_sink() {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen_cb = Arc::clone(&seen);
    set_close_terminal_sink(Some(Arc::new(move |session_id: &str| {
        seen_cb.lock().unwrap().push(session_id.to_string());
        Ok(())
    })));
    let result = close_terminal_tool("  sess-trim  ");
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["status"], "ok");
    assert_eq!(parsed["closed"], "sess-trim");
    assert_eq!(
        seen.lock().unwrap().last().map(String::as_str),
        Some("sess-trim")
    );
}

#[test]
fn missing_session_still_invokes_sink_without_error() {
    // Upstream: a finished/pruned session is NOT an error — the tab can
    // still linger, so `on_close` runs regardless. The port holds no
    // session store, so any id must reach the sink.
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen_cb = Arc::clone(&seen);
    set_close_terminal_sink(Some(Arc::new(move |session_id: &str| {
        seen_cb.lock().unwrap().push(session_id.to_string());
        Ok(())
    })));
    let parsed = request_close_terminal("proc_close_live");
    assert_eq!(parsed["status"], "ok");
    assert_eq!(parsed["closed"], "proc_close_live");
    assert_eq!(
        seen.lock().unwrap().last().map(String::as_str),
        Some("proc_close_live")
    );
}

#[test]
fn schema_matches_upstream_contract() {
    use hermes_tools::close_terminal_tool::CLOSE_TERMINAL_SCHEMA;
    register_close_terminal();
    let entry = registry().get_entry("close_terminal").unwrap();
    assert_eq!(entry.emoji, "🖥️");
    let schema = &*CLOSE_TERMINAL_SCHEMA;
    assert_eq!(schema["name"], "close_terminal");
    assert_eq!(schema["required"], serde_json::json!(["process_id"]));
    let desc = schema["description"].as_str().unwrap();
    assert!(desc.starts_with(
        "Hide a background process's desktop terminal tab; the process keeps running."
    ));
    assert!(desc.contains("does NOT kill the process"));
    assert!(desc.contains("process(action='kill')"));
    assert_eq!(entry.schema["name"], "close_terminal");
}

#[test]
fn registry_dispatch_routes_process_id_arg() {
    use serde_json::json;
    register_close_terminal();
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen_cb = Arc::clone(&seen);
    set_close_terminal_sink(Some(Arc::new(move |session_id: &str| {
        seen_cb.lock().unwrap().push(session_id.to_string());
        Ok(())
    })));
    let out = registry().dispatch("close_terminal", json!({"process_id": "sess-x"}), None, None);
    // dispatch wraps the handler's JSON string: parse the inner payload.
    let inner: Value = serde_json::from_str(out.as_str().unwrap()).unwrap();
    assert_eq!(inner["status"], "ok");
    assert_eq!(inner["closed"], "sess-x");
}

#[test]
fn registry_dispatch_missing_arg_yields_required_error() {
    use serde_json::json;
    register_close_terminal();
    set_close_terminal_sink(Some(Arc::new(|_: &str| Ok(()))));
    let out = registry().dispatch("close_terminal", json!({}), None, None);
    let inner: Value = serde_json::from_str(out.as_str().unwrap()).unwrap();
    assert_eq!(
        inner["error"],
        "process_id is required (the background process whose tab to close)."
    );
}

#[test]
fn string_panic_payload_is_caught_as_error() {
    set_close_terminal_sink(Some(Arc::new(|_: &str| {
        panic!("{}", String::from("renderer dropped"));
    })));
    let result = close_terminal_tool("sess-1");
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["status"], "error");
    assert_eq!(parsed["error"], "renderer dropped");
}
