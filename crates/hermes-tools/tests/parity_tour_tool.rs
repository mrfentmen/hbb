//! Parity tests for `tools/tour_tool.py` @ a6d60ed.
//! Upstream: `tests/tools/test_tour_tool.py` (10 tests) plus the registry
//! entry (toolset, check_fn gate, schema shape).

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use hermes_tools::registry::registry;
use hermes_tools::tour_tool::{
    clear_tour_callback, register_gui_tour, set_tour_callback, tour_tool, ToursCheck,
    CHECK_TOURS_ENABLED_DEFAULT, TOUR_SCHEMA, TOUR_TOOLSET, ACTIONS, SIDES, SURFACES,
};
use hermes_tools::registry::CheckFn;

fn parse(s: &str) -> Value {
    serde_json::from_str(s).expect("json output")
}

fn success_cb() -> Arc<hermes_tools::tour_tool::TourCallback> {
    Arc::new(|_: Value| json!({"success": true}).to_string())
}

fn recording_cb(seen: Arc<Mutex<Value>>) -> Arc<hermes_tools::tour_tool::TourCallback> {
    Arc::new(move |payload: Value| {
        *seen.lock().unwrap() = payload;
        json!({"success": true}).to_string()
    })
}

#[test]
fn requires_callback() {
    let out = parse(&tour_tool("targets", None, None, None, None, None, None, None, None, None));
    assert!(out["error"].as_str().unwrap().contains("desktop"), "{out}");
}

#[test]
fn rejects_unknown_action_and_surface() {
    let out = parse(&tour_tool(
        "dance",
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(success_cb()),
    ));
    assert!(
        out["error"].as_str().unwrap().contains("action must be one of"),
        "{out}"
    );
    let out = parse(&tour_tool(
        "targets",
        Some("hologram"),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(success_cb()),
    ));
    assert!(
        out["error"].as_str().unwrap().contains("surface must be one of"),
        "{out}"
    );
    let out = parse(&tour_tool(
        "show",
        None,
        Some("#a"),
        None,
        None,
        Some("diagonal"),
        None,
        None,
        None,
        Some(success_cb()),
    ));
    assert!(
        out["error"].as_str().unwrap().contains("side must be one of"),
        "{out}"
    );
}

#[test]
fn show_needs_something_to_point_at_or_say() {
    let out = parse(&tour_tool(
        "show",
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(success_cb()),
    ));
    assert!(
        out["error"].as_str().unwrap().contains("show needs"),
        "{out}"
    );
    let out = parse(&tour_tool(
        "show",
        None,
        None,
        None,
        Some("just narration"),
        None,
        None,
        None,
        None,
        Some(success_cb()),
    ));
    assert!(out.get("error").is_none(), "{out}");
}

#[test]
fn start_validates_its_steps() {
    let out = parse(&tour_tool(
        "start",
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(success_cb()),
    ));
    assert!(out.get("error").is_none(), "{out}");
    let out = parse(&tour_tool(
        "start",
        Some("preview"),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(success_cb()),
    ));
    assert!(
        out["error"].as_str().unwrap().contains("surface='app'"),
        "{out}"
    );
    let out = parse(&tour_tool(
        "start",
        None,
        None,
        None,
        None,
        None,
        Some(&json!([])),
        None,
        None,
        Some(success_cb()),
    ));
    assert!(
        out["error"].as_str().unwrap().contains("non-empty steps"),
        "{out}"
    );
    let out = parse(&tour_tool(
        "start",
        None,
        None,
        None,
        None,
        None,
        Some(&json!([{"selector": "#a"}, "nope"])),
        None,
        None,
        Some(success_cb()),
    ));
    assert_eq!(
        out["error"],
        json!("steps[1] must be an object."),
        "{out}"
    );
    let out = parse(&tour_tool(
        "start",
        None,
        None,
        None,
        None,
        None,
        Some(&json!([{"selector": "#a"}, {}])),
        None,
        None,
        Some(success_cb()),
    ));
    assert!(
        out["error"].as_str().unwrap().contains("steps[1] needs"),
        "{out}"
    );
}

#[test]
fn preset_is_validated_and_reaches_the_request() {
    let seen: Arc<Mutex<Value>> = Arc::new(Mutex::new(json!({})));
    let seen2 = seen.clone();
    let cb = Arc::new(move |payload: Value| {
        *seen2.lock().unwrap() = payload;
        json!({"success": true}).to_string()
    });
    *seen.lock().unwrap() = json!({"untouched": true});
    let out = parse(&tour_tool(
        "start",
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some("medium"),
        Some(cb.clone()),
    ));
    assert!(
        out["error"].as_str().unwrap().contains("preset must be one of"),
        "{out}"
    );
    assert_eq!(*seen.lock().unwrap(), json!({"untouched": true}));
    let out = parse(&tour_tool(
        "start",
        None,
        None,
        None,
        None,
        None,
        Some(&json!([{"text": "hi"}])),
        None,
        Some("quick"),
        Some(cb.clone()),
    ));
    assert!(
        out["error"].as_str().unwrap().contains("not both"),
        "{out}"
    );
    assert_eq!(*seen.lock().unwrap(), json!({"untouched": true}));
    let out = parse(&tour_tool(
        "start",
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some("quick"),
        Some(cb),
    ));
    assert!(out.get("error").is_none(), "{out}");
    assert_eq!(
        *seen.lock().unwrap(),
        json!({"action": "start", "surface": "app", "preset": "quick"}),
    );
}

#[test]
fn payload_omits_unset_fields_and_defaults_the_surface() {
    let seen: Arc<Mutex<Value>> = Arc::new(Mutex::new(Value::Null));
    let cb = recording_cb(seen.clone());
    let out = parse(&tour_tool(
        "show",
        None,
        Some("#composer"),
        Some("Composer"),
        None,
        None,
        None,
        None,
        None,
        Some(cb),
    ));
    assert!(out.get("error").is_none(), "{out}");
    assert_eq!(
        *seen.lock().unwrap(),
        json!({
            "action": "show",
            "surface": "app",
            "selector": "#composer",
            "title": "Composer",
        }),
    );
}

#[test]
fn unanswered_bridge_is_reported_rather_than_faked_as_success() {
    let out = parse(&tour_tool(
        "targets",
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(Arc::new(|_: Value| String::new())),
    ));
    assert!(out.get("error").is_some(), "{out}");
}

#[test]
fn passes_renderer_json_through() {
    let payload = json!({"success": true, "matched": true, "step": 2});
    let payload_str = payload.to_string();
    let out = parse(&tour_tool(
        "next",
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(Arc::new(move |_: Value| payload_str.clone())),
    ));
    assert_eq!(out, payload);
}

#[test]
fn wraps_non_json_text() {
    let out = parse(&tour_tool(
        "stop",
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(Arc::new(|_: Value| "stopped".to_string())),
    ));
    assert_eq!(out, json!({"text": "stopped"}));
}

#[test]
fn callback_failure_is_reported() {
    let out = parse(&tour_tool(
        "stop",
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(Arc::new(|_: Value| -> String {
            panic!("renderer went away")
        })),
    ));
    assert!(
        out["error"].as_str().unwrap().contains("renderer went away"),
        "{out}"
    );
}

#[test]
fn registration_lives_in_the_gui_surface_toolset() {
    register_gui_tour();
    let entry = registry().get_entry("gui_tour").expect("registered entry");
    assert_eq!(entry.toolset, TOUR_TOOLSET);
    assert_eq!(entry.toolset, "desktop_ui");
    assert!(entry.check_fn.is_some());
    assert!(ToursCheck.check());
    assert!(CHECK_TOURS_ENABLED_DEFAULT);
    assert_eq!(TOUR_SCHEMA["name"], json!("gui_tour"));
    assert_eq!(TOUR_SCHEMA["parameters"]["required"], json!(["action"]));
    assert_eq!(TOUR_SCHEMA["parameters"]["properties"]["action"]["enum"], json!(ACTIONS));
    assert_eq!(
        TOUR_SCHEMA["parameters"]["properties"]["surface"]["enum"],
        json!(SURFACES)
    );
    assert_eq!(
        TOUR_SCHEMA["parameters"]["properties"]["side"]["enum"],
        json!(SIDES)
    );
    assert_eq!(
        TOUR_SCHEMA["parameters"]["properties"]["preset"]["enum"],
        json!(["quick", "full"])
    );
    assert_eq!(entry.emoji, "🧭");
}

#[test]
fn dispatch_path_uses_thread_local_callback() {
    register_gui_tour();
    set_tour_callback(|_: Value| json!({"text": "from slot"}).to_string());
    let out = registry().dispatch("gui_tour", json!({"action": "stop"}), None, None);
    let parsed = parse(out.as_str().unwrap_or(""));
    assert_eq!(parsed, json!({"text": "from slot"}));
    clear_tour_callback();
    let out = registry().dispatch("gui_tour", json!({"action": "stop"}), None, None);
    let parsed = parse(out.as_str().unwrap_or(""));
    assert!(parsed["error"].as_str().unwrap().contains("desktop"));
}
