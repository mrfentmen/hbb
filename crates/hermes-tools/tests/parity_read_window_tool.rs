//! Parity oracles for the `read_window_below` GUI-surface tool, mirroring
//! upstream tests/tools/test_read_window_tool.py @ a6d60ed.
//! Evidence tier: unit (registry + injected callback seam; no external
//! subsystems).

use std::sync::Arc;

use hermes_tools::read_window_tool::{
    clear_read_window_below_callback, read_window_below_tool, register_read_window_below,
    set_read_window_below_callback, ReadWindowBelowCallback,
};
use hermes_tools::registry::registry;
use serde_json::{json, Value};

fn parse(s: &str) -> Value {
    serde_json::from_str(s).expect("json output")
}

fn cb<F>(f: F) -> Arc<ReadWindowBelowCallback>
where
    F: Fn() -> String + Send + Sync + 'static,
{
    Arc::new(f)
}

#[test]
fn lives_in_the_gui_surface_toolset() {
    // Scoped by toolset, not by the backend's env.
    register_read_window_below();
    let entry = registry()
        .get_entry("read_window_below")
        .expect("registered entry");
    assert_eq!(entry.toolset, "desktop_ui");
    assert!(entry.check_fn.is_none());
}

#[test]
fn requires_callback() {
    // Outside the desktop GUI there is no bridge — a clear error, no crash.
    let result = parse(&read_window_below_tool(None));
    assert!(result["error"].as_str().is_some(), "{result}");
    assert!(result["error"].as_str().unwrap().contains("desktop"));
}

#[test]
fn empty_answer_means_unavailable() {
    let result = parse(&read_window_below_tool(Some(cb(|| String::new()))));
    assert!(result.get("error").is_some());
}

#[test]
fn passes_json_through() {
    let payload = json!({
        "window": {"app": "Figma", "title": "", "bounds": {"x": 0, "y": 38, "width": 1470, "height": 870}, "id": 13937},
        "frontmost": {"app": "Figma", "title": ""},
        "platform": "darwin",
    });
    let payload_str = payload.to_string();
    let result = parse(&read_window_below_tool(Some(cb(move || payload_str.clone()))));
    assert_eq!(result, payload);
}

#[test]
fn wraps_non_json_text() {
    let result = parse(&read_window_below_tool(Some(cb(|| {
        "plain words".to_string()
    }))));
    assert_eq!(result, json!({"text": "plain words"}));
}

#[test]
fn callback_failure_is_reported() {
    let result = parse(&read_window_below_tool(Some(cb(|| -> String {
        panic!("renderer went away")
    }))));
    assert!(result["error"].as_str().is_some());
    assert!(result["error"]
        .as_str()
        .unwrap()
        .contains("renderer went away"));
}

#[test]
fn dispatch_path_uses_thread_local_callback() {
    // The registry handler pulls the callback from the thread-local slot
    // (mirrors Python `kw.get("callback")`).
    register_read_window_below();
    set_read_window_below_callback(|| json!({"platform": "darwin"}).to_string());
    let out = registry().dispatch("read_window_below", json!({}), None, None);
    let parsed = parse(out.as_str().unwrap_or(""));
    assert_eq!(parsed, json!({"platform": "darwin"}));
    clear_read_window_below_callback();

    // Without a wired callback the dispatch reports desktop-only.
    let out = registry().dispatch("read_window_below", json!({}), None, None);
    let parsed = parse(out.as_str().unwrap_or(""));
    assert!(parsed["error"].as_str().unwrap().contains("desktop"));
}
