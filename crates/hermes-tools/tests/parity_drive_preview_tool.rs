//! Parity oracles for the GUI-surface `drive_preview` tool, mirroring
//! upstream tests/tools/test_drive_preview_tool.py @ a6d60ed.
//! Evidence tier: unit (registry + injected callback seam; no external
//! subsystems). Vault-secret redaction (`test_browser_vault_preview.py`)
//! is owned by `agent/redact` outside this crate and is not asserted here.

use std::collections::HashMap;
use std::sync::Arc;

use hermes_tools::drive_preview_tool::{
    clear_drive_preview_callback, drive_preview_tool, passthrough_json, register_drive_preview,
    set_drive_preview_callback, DrivePreviewCallback, ACTIONS, SCROLL_TO,
};
use hermes_tools::registry::registry;
use serde_json::{json, Value};

fn parse(s: &str) -> Value {
    serde_json::from_str(s).expect("json output")
}

fn cb<F>(f: F) -> Arc<DrivePreviewCallback>
where
    F: Fn(&HashMap<String, Value>) -> String + Send + Sync + 'static,
{
    Arc::new(f)
}

fn none() -> Option<Value> {
    None
}

fn s(v: &str) -> Option<Value> {
    Some(json!(v))
}

#[test]
fn lives_in_the_gui_surface_toolset() {
    register_drive_preview();
    let entry = registry().get_entry("drive_preview").expect("registered");
    assert_eq!(entry.toolset, "desktop_ui");
    assert!(entry.check_fn.is_none());
    assert_eq!(entry.schema["name"], "drive_preview");
    assert!(entry.schema["parameters"]["required"].as_array().unwrap().contains(&json!("action")));
}

#[test]
fn action_and_scroll_enums_match_upstream() {
    assert_eq!(
        ACTIONS,
        [
            "elements", "click", "hover", "type", "scroll", "press", "strobe", "back",
            "forward", "reload"
        ]
    );
    assert_eq!(SCROLL_TO, ["top", "bottom"]);
    let schema = hermes_tools::drive_preview_tool::DRIVE_PREVIEW_SCHEMA.clone();
    assert_eq!(schema["parameters"]["properties"]["action"]["enum"], json!(ACTIONS));
    assert_eq!(schema["parameters"]["properties"]["to"]["enum"], json!(SCROLL_TO));
}

#[test]
fn requires_callback() {
    let result = parse(&drive_preview_tool("elements", none(), none(), none(), none(), none(), none(), none(), none(), none(), none(), None));
    assert!(result["error"].as_str().unwrap().contains("desktop"));
}

#[test]
fn rejects_an_unknown_action() {
    let result = parse(&drive_preview_tool(
        "teleport", none(), none(), none(), none(), none(), none(), none(), none(), none(), none(),
        Some(cb(|_| "{}".to_string())),
    ));
    assert!(result["error"].as_str().unwrap().contains("action must be one of"));
}

#[test]
fn interaction_verbs_need_a_target() {
    for verb in ["click", "type", "press"] {
        let (text, key) = match verb {
            "type" => (s("x"), none()),
            "press" => (none(), s("Enter")),
            _ => (s("x"), s("Enter")),
        };
        let result = parse(&drive_preview_tool(
            verb, none(), none(), text, key, none(), none(), none(), none(), none(), none(),
            Some(cb(|_| "{}".to_string())),
        ));
        assert!(result["error"].as_str().unwrap().contains("ref"), "{verb}");
    }
}

#[test]
fn type_needs_text_and_press_needs_a_key() {
    let calls = Arc::new(std::sync::Mutex::new(Vec::<HashMap<String, Value>>::new()));
    let calls2 = calls.clone();
    let callback = cb(move |p| {
        calls2.lock().unwrap().push(p.clone());
        json!({"success": true}).to_string()
    });
    let r1 = parse(&drive_preview_tool("type", s("@e1"), none(), none(), none(), none(), none(), none(), none(), none(), none(), Some(callback.clone())));
    assert!(r1["error"].as_str().unwrap().contains("text"));
    let r2 = parse(&drive_preview_tool("press", s("@e1"), none(), none(), none(), none(), none(), none(), none(), none(), none(), Some(callback.clone())));
    assert!(r2["error"].as_str().unwrap().contains("key"));
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn typing_an_empty_string_is_allowed() {
    let seen = Arc::new(std::sync::Mutex::new(HashMap::new()));
    let seen2 = seen.clone();
    let out = drive_preview_tool(
        "type", s("@e1"), none(), Some(json!("")), none(), none(), none(), none(), none(), none(), none(),
        Some(cb(move |p| {
            *seen2.lock().unwrap() = p.clone();
            "{}".to_string()
        })),
    );
    let _ = parse(&out);
    assert_eq!(seen.lock().unwrap().get("text"), Some(&json!("")));
}

#[test]
fn scroll_needs_no_target_and_validates_its_destination() {
    let seen = Arc::new(std::sync::Mutex::new(HashMap::new()));
    let seen2 = seen.clone();
    let callback = cb(move |p| {
        seen2.lock().unwrap().clear();
        seen2.lock().unwrap().extend(p.clone());
        json!({"success": true}).to_string()
    });
    let _ = drive_preview_tool("scroll", none(), none(), none(), none(), none(), none(), none(), none(), none(), none(), Some(callback.clone()));
    assert_eq!(*seen.lock().unwrap(), HashMap::from([("action".to_string(), json!("scroll"))]));
    let result = parse(&drive_preview_tool(
        "scroll", none(), none(), none(), none(), none(), none(), Some(json!("sideways")), none(), none(), none(),
        Some(callback),
    ));
    assert!(result["error"].as_str().unwrap().contains("to must be one of"));
}

#[test]
fn payload_forwards_only_what_was_given() {
    let seen = Arc::new(std::sync::Mutex::new(HashMap::new()));
    let seen2 = seen.clone();
    let _ = drive_preview_tool(
        "type", s("inp-password"), none(), s("hunter2"), none(), Some(json!(true)), none(), none(), none(), none(), none(),
        Some(cb(move |p| {
            *seen2.lock().unwrap() = p.clone();
            json!({"success": true}).to_string()
        })),
    );
    let got = seen.lock().unwrap().clone();
    assert_eq!(
        got,
        HashMap::from([
            ("action".to_string(), json!("type")),
            ("ref".to_string(), json!("inp-password")),
            ("text".to_string(), json!("hunter2")),
            ("submit".to_string(), json!(true)),
        ])
    );
}

#[test]
fn numeric_arguments_are_validated() {
    let result = parse(&drive_preview_tool(
        "scroll", none(), none(), none(), none(), none(), Some(json!("lots")), none(), none(), none(), none(),
        Some(cb(|_| "{}".to_string())),
    ));
    assert!(result["error"].as_str().unwrap().contains("integers"));
}

#[test]
fn amount_and_max_coerce_like_python_int() {
    let seen = Arc::new(std::sync::Mutex::new(HashMap::new()));
    let seen2 = seen.clone();
    let callback = || {
        let seen3 = seen.clone();
        cb(move |p| {
            *seen3.lock().unwrap() = p.clone();
            json!({"success": true}).to_string()
        })
    };
    let _ = drive_preview_tool("scroll", none(), none(), none(), none(), none(), Some(json!("5")), none(), none(), none(), none(), Some(callback()));
    assert_eq!(seen2.lock().unwrap().get("amount"), Some(&json!(5)));
    let _ = drive_preview_tool("elements", none(), none(), none(), none(), none(), none(), none(), Some(json!(3.9)), none(), none(), Some(callback()));
    assert_eq!(seen2.lock().unwrap().get("max"), Some(&json!(3)));
}

#[test]
fn empty_answer_means_nothing_open() {
    let result = parse(&drive_preview_tool("elements", none(), none(), none(), none(), none(), none(), none(), none(), none(), none(), Some(cb(|_| String::new()))));
    assert!(result["error"].as_str().unwrap().contains("open_preview"));
}

#[test]
fn passes_the_renderer_answer_through() {
    let payload = json!({
        "success": true,
        "acted": "clicked button \"Sign in\"",
        "url": "https://example.com/app",
        "elements": [{"ref": "@e1", "role": "button", "label": "Log out", "selector": "#out"}],
    });
    let payload_str = payload.to_string();
    let result = parse(&drive_preview_tool(
        "click", s("@e2"), none(), none(), none(), none(), none(), none(), none(), none(), none(),
        Some(cb(move |_| payload_str.clone())),
    ));
    assert_eq!(result, payload);
}

#[test]
fn wraps_non_json_text() {
    let result = parse(&drive_preview_tool("elements", none(), none(), none(), none(), none(), none(), none(), none(), none(), none(), Some(cb(|_| "plain words".to_string()))));
    assert_eq!(result, json!({"text": "plain words"}));
}

#[test]
fn passthrough_json_matches_desktop_ui_contract() {
    assert_eq!(passthrough_json("plain words"), json!({"text": "plain words"}).to_string());
    let payload = json!({"success": true});
    assert_eq!(passthrough_json(&payload.to_string()), payload.to_string());
}

#[test]
fn callback_failure_is_reported() {
    let result = parse(&drive_preview_tool(
        "elements", none(), none(), none(), none(), none(), none(), none(), none(), none(), none(),
        Some(cb(|_| -> String { panic!("renderer went away") })),
    ));
    assert!(result["error"].as_str().unwrap().contains("renderer went away"));
}

#[test]
fn empty_answer_distinguishes_no_tab_from_a_stale_app() {
    let result = parse(&drive_preview_tool("elements", none(), none(), none(), none(), none(), none(), none(), none(), none(), none(), Some(cb(|_| String::new()))));
    assert!(result["error"].as_str().unwrap().contains("no preview tab is open"));
    assert!(result["error"].as_str().unwrap().contains("older than this backend"));
}

#[test]
fn dispatch_path_uses_thread_local_callback() {
    register_drive_preview();
    set_drive_preview_callback(|_| json!({"success": true}).to_string());
    let out = registry().dispatch("drive_preview", json!({"action": "elements"}), None, None);
    let parsed = parse(out.as_str().unwrap_or(""));
    assert_eq!(parsed, json!({"success": true}));
    clear_drive_preview_callback();
    let out = registry().dispatch("drive_preview", json!({"action": "elements"}), None, None);
    let parsed = parse(out.as_str().unwrap_or(""));
    assert!(parsed["error"].as_str().unwrap().contains("desktop"));
}
