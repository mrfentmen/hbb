//! Parity oracles for the `read_window_below` GUI-surface tool.
//!
//! Upstream oracle: tests/tools/test_read_window_tool.py @ a6d60ed (5 tests,
//! ported 1:1) plus the registration shape from tools/read_window_tool.py
//! itself. Evidence tier: unit.

use std::sync::Arc;

use hermes_tools::read_window_tool::{
    clear_read_window_callback, read_window_below_tool, register_read_window_below,
    set_read_window_callback, ReadWindowCallback, READ_WINDOW_BELOW_SCHEMA,
};
use hermes_tools::registry::registry;
use serde_json::{json, Value};

fn parse(s: &str) -> Value {
    serde_json::from_str(s).expect("json output")
}

fn cb<F>(f: F) -> Arc<ReadWindowCallback>
where
    F: Fn() -> String + Send + Sync + 'static,
{
    Arc::new(f)
}

#[test]
fn lives_in_the_gui_surface_toolset() {
    register_read_window_below();
    let entry = registry()
        .get_entry("read_window_below")
        .expect("registered entry");
    assert_eq!(entry.toolset, "desktop_ui");
    assert!(entry.check_fn.is_none());
    assert_eq!(registry().get_emoji("read_window_below", ""), "🪟");
}

#[test]
fn schema_matches_upstream() {
    let schema = &*READ_WINDOW_BELOW_SCHEMA;
    assert_eq!(schema["name"], json!("read_window_below"));
    assert_eq!(
        schema["description"],
        json!("Identify the app window behind the Hermes desktop window (what the user is in). JSON: {window: {app, title, bounds, id}, frontmost, platform}. title may be empty when the OS withholds it (noted in `note`); where windows cannot be enumerated at all, {error, platform} says what would fix it — relay that instead of retrying. Metadata only; never captures pixels.")
    );
    assert_eq!(schema["parameters"], json!({"type": "object", "properties": {}}));
}

#[test]
fn requires_callback() {
    let result = parse(&read_window_below_tool(None));
    let error = result["error"].as_str().expect("error");
    assert!(error.contains("desktop"), "{error}");
}

#[test]
fn empty_answer_means_unavailable() {
    let result = parse(&read_window_below_tool(Some(cb(|| String::new()))));
    assert!(result.get("error").is_some());
    assert!(
        result["error"]
            .as_str()
            .unwrap()
            .contains("Could not determine the window underneath"),
        "{}",
        result["error"]
    );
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
    let error = result["error"].as_str().expect("error");
    assert!(error.contains("renderer went away"), "{error}");
    assert!(
        error.contains("Failed to read the window below: "),
        "{error}"
    );
}

#[test]
fn dispatch_path_uses_thread_local_callback() {
    register_read_window_below();
    set_read_window_callback(|| {
        json!({
            "window": {"app": "Figma", "title": ""},
            "frontmost": {"app": "Figma", "title": ""},
            "platform": "darwin",
        })
        .to_string()
    });
    let out = registry().dispatch("read_window_below", json!({}), None, None);
    let parsed = parse(out.as_str().unwrap_or(""));
    assert_eq!(
        parsed,
        json!({
            "window": {"app": "Figma", "title": ""},
            "frontmost": {"app": "Figma", "title": ""},
            "platform": "darwin",
        })
    );
    clear_read_window_callback();

    let out = registry().dispatch("read_window_below", json!({}), None, None);
    let parsed = parse(out.as_str().unwrap_or(""));
    assert!(parsed["error"].as_str().unwrap().contains("desktop"));
}
