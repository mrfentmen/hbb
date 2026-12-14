//! Parity oracles for the `annotate_preview` GUI-surface tool, mirroring
//! upstream `tests/tools/test_annotate_preview_tool.py` @ a6d60ed plus
//! source-derived bridge edges (the upstream file has no dedicated
//! failure-path tests — gaps noted here, not weakened).
//! Evidence tier: unit (registry + injected callback seam; no external
//! subsystems).

use std::sync::Arc;

use hermes_tools::annotate_preview_tool::{
    clear_annotate_preview_callback, register_annotate_preview, set_annotate_preview_callback,
    ANNOTATE_PREVIEW_SCHEMA, ACTIONS,
};
use hermes_tools::registry::registry;
use serde_json::{json, Value};

fn parse(s: &str) -> Value {
    serde_json::from_str(s).expect("json output")
}

fn cb<F>(f: F) -> Arc<hermes_tools::annotate_preview_tool::AnnotatePreviewCallback>
where
    F: Fn(&Value) -> String + Send + Sync + 'static,
{
    Arc::new(f)
}

#[test]
fn lives_in_the_gui_surface_toolset() {
    // Mirrors test_lives_in_the_gui_surface_toolset: scoped by toolset, not
    // by the backend's env.
    register_annotate_preview();
    let entry = registry()
        .get_entry("annotate_preview")
        .expect("registered entry");
    assert_eq!(entry.toolset, "desktop_ui");
    assert!(entry.check_fn.is_none());
}

#[test]
fn requires_callback() {
    // Mirrors test_requires_callback.
    let result = parse(&hermes_tools::annotate_preview_tool::annotate_preview_tool(
        "add",
        Some("@e1"),
        None,
        None,
        None,
    ));
    assert!(result["error"].as_str().is_some(), "{result}");
    assert!(result["error"].as_str().unwrap().contains("desktop"));
}

#[test]
fn marking_one_thing_needs_a_target() {
    // Mirrors test_marking_one_thing_needs_a_target (both verbs).
    for verb in ["add", "remove"] {
        let result = parse(&hermes_tools::annotate_preview_tool::annotate_preview_tool(
            verb,
            None,
            None,
            None,
            Some(cb(|_| "{}".to_string())),
        ));
        assert!(
            result["error"].as_str().unwrap().contains("ref"),
            "{verb}: {result}"
        );
    }
}

#[test]
fn speaks_the_renderers_verbs() {
    // Mirrors test_speaks_the_renderer_s_verbs.
    let seen: Arc<std::sync::Mutex<Vec<Value>>> = Arc::new(std::sync::Mutex::new(vec![]));
    let seen2 = seen.clone();
    let callback = cb(move |payload: &Value| {
        seen2.lock().unwrap().push(payload.clone());
        json!({"acted": "pinned", "success": true}).to_string()
    });
    let out = hermes_tools::annotate_preview_tool::annotate_preview_tool(
        "add",
        Some("@e4"),
        None,
        Some("cheapest"),
        Some(callback.clone()),
    );
    assert_eq!(parse(&out)["success"], true);
    let out = hermes_tools::annotate_preview_tool::annotate_preview_tool(
        "remove",
        Some("@e4"),
        None,
        None,
        Some(callback),
    );
    assert_eq!(parse(&out)["success"], true);
    let sent = seen.lock().unwrap();
    assert_eq!(sent[0], json!({"action": "pin", "ref": "@e4", "text": "cheapest"}));
    assert_eq!(sent[1], json!({"action": "unpin", "ref": "@e4"}));
}

#[test]
fn clear_sends_no_target_so_the_overlay_drops_them_all() {
    // Mirrors test_clear_sends_no_target_so_the_overlay_drops_them_all.
    let seen: Arc<std::sync::Mutex<Vec<Value>>> = Arc::new(std::sync::Mutex::new(vec![]));
    let seen2 = seen.clone();
    let out = hermes_tools::annotate_preview_tool::annotate_preview_tool(
        "clear",
        Some("@e4"),
        Some("a"),
        None,
        Some(cb(move |payload: &Value| {
            seen2.lock().unwrap().push(payload.clone());
            json!({"acted": "cleared every pin", "success": true}).to_string()
        })),
    );
    assert_eq!(parse(&out)["success"], true);
    assert_eq!(*seen.lock().unwrap(), vec![json!({"action": "unpin"})]);
}

#[test]
fn defaults_to_adding() {
    // Mirrors test_defaults_to_adding.
    let seen: Arc<std::sync::Mutex<Vec<Value>>> = Arc::new(std::sync::Mutex::new(vec![]));
    let seen2 = seen.clone();
    let out = hermes_tools::annotate_preview_tool::annotate_preview_tool(
        "",
        Some("@e2"),
        None,
        None,
        Some(cb(move |payload: &Value| {
            seen2.lock().unwrap().push(payload.clone());
            json!({"success": true}).to_string()
        })),
    );
    assert_eq!(parse(&out)["success"], true);
    assert_eq!(seen.lock().unwrap()[0]["action"], "pin");
}

#[test]
fn unknown_verb_names_the_allowed_verbs() {
    let result = parse(&hermes_tools::annotate_preview_tool::annotate_preview_tool(
        "highlight",
        Some("@e1"),
        None,
        None,
        Some(cb(|_| "{}".to_string())),
    ));
    let err = result["error"].as_str().expect("error");
    for verb in ACTIONS {
        assert!(err.contains(verb), "{err}");
    }
}

#[test]
fn verb_normalizes_case_and_whitespace() {
    let seen: Arc<std::sync::Mutex<Vec<Value>>> = Arc::new(std::sync::Mutex::new(vec![]));
    let seen2 = seen.clone();
    let out = hermes_tools::annotate_preview_tool::annotate_preview_tool(
        "  ADD ",
        Some("@e1"),
        None,
        None,
        Some(cb(move |payload: &Value| {
            seen2.lock().unwrap().push(payload.clone());
            json!({"success": true}).to_string()
        })),
    );
    assert_eq!(parse(&out)["success"], true);
    assert_eq!(seen.lock().unwrap()[0]["action"], "pin");
}

#[test]
fn hold_drops_targets_like_clear() {
    let seen: Arc<std::sync::Mutex<Vec<Value>>> = Arc::new(std::sync::Mutex::new(vec![]));
    let seen2 = seen.clone();
    let out = hermes_tools::annotate_preview_tool::annotate_preview_tool(
        "hold",
        Some("@e4"),
        Some("a"),
        None,
        Some(cb(move |payload: &Value| {
            seen2.lock().unwrap().push(payload.clone());
            json!({"success": true}).to_string()
        })),
    );
    assert_eq!(parse(&out)["success"], true);
    assert_eq!(*seen.lock().unwrap(), vec![json!({"action": "hold"})]);
}

#[test]
fn selector_fallback_satisfies_the_target_rule() {
    let seen: Arc<std::sync::Mutex<Vec<Value>>> = Arc::new(std::sync::Mutex::new(vec![]));
    let seen2 = seen.clone();
    let out = hermes_tools::annotate_preview_tool::annotate_preview_tool(
        "add",
        None,
        Some("button.buy"),
        None,
        Some(cb(move |payload: &Value| {
            seen2.lock().unwrap().push(payload.clone());
            json!({"success": true}).to_string()
        })),
    );
    assert_eq!(parse(&out)["success"], true);
    assert_eq!(
        seen.lock().unwrap()[0],
        json!({"action": "pin", "selector": "button.buy"})
    );
}

#[test]
fn callback_panic_is_reported() {
    let result = parse(&hermes_tools::annotate_preview_tool::annotate_preview_tool(
        "add",
        Some("@e1"),
        None,
        None,
        Some(cb(|_| -> String { panic!("renderer went away") })),
    ));
    let err = result["error"].as_str().expect("error");
    assert!(err.contains("renderer went away"), "{err}");
}

#[test]
fn empty_answer_means_nothing_open() {
    let result = parse(&hermes_tools::annotate_preview_tool::annotate_preview_tool(
        "add",
        Some("@e1"),
        None,
        None,
        Some(cb(|_| String::new())),
    ));
    let err = result["error"].as_str().expect("error");
    assert!(err.contains("no preview tab is open"), "{err}");
}

#[test]
fn json_answer_passes_through_and_text_wraps() {
    let payload = json!({"acted": "pinned Buy now", "success": true});
    let payload_str = payload.to_string();
    let result = parse(&hermes_tools::annotate_preview_tool::annotate_preview_tool(
        "add",
        Some("@e4"),
        None,
        None,
        Some(cb(move |_| payload_str.clone())),
    ));
    assert_eq!(result, payload);

    let result = parse(&hermes_tools::annotate_preview_tool::annotate_preview_tool(
        "add",
        Some("@e4"),
        None,
        None,
        Some(cb(|_| "plain words".to_string())),
    ));
    assert_eq!(result, json!({"text": "plain words"}));
}

#[test]
fn schema_names_the_tool_and_lists_all_verbs() {
    assert_eq!(ANNOTATE_PREVIEW_SCHEMA["name"], "annotate_preview");
    let verbs: Vec<String> = ANNOTATE_PREVIEW_SCHEMA["parameters"]["properties"]["action"]["enum"]
        .as_array()
        .expect("enum array")
        .iter()
        .map(|v| v.as_str().expect("str").to_string())
        .collect();
    assert_eq!(verbs, ACTIONS);
    assert_eq!(
        ANNOTATE_PREVIEW_SCHEMA["parameters"]["required"],
        json!([])
    );
}

#[test]
fn dispatch_path_uses_thread_local_callback() {
    // The registry handler pulls the callback from the thread-local slot
    // (mirrors Python `kw.get("callback")`).
    register_annotate_preview();
    set_annotate_preview_callback(|payload: &Value| {
        assert_eq!(payload["action"], "pin");
        json!({"success": true}).to_string()
    });
    let out = registry().dispatch(
        "annotate_preview",
        json!({"action": "add", "ref": "@e9"}),
        None,
        None,
    );
    let inner = out.as_str().expect("text payload serializes as string");
    assert_eq!(parse(inner)["success"], true);
    clear_annotate_preview_callback();

    // Without a wired callback the dispatch reports desktop-only.
    let out = registry().dispatch(
        "annotate_preview",
        json!({"action": "add", "ref": "@e9"}),
        None,
        None,
    );
    let inner = out.as_str().expect("text payload serializes as string");
    assert!(parse(inner)["error"].as_str().unwrap().contains("desktop"));
}
