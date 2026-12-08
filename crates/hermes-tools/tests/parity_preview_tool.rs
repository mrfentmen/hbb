//! Parity tests for `tools/preview_tool.py` @ a6d60ed, mirroring upstream
//! `tests/tools/test_preview_close.py` (close arm) plus source-derived cases
//! for the open/read/dispatch arms (no dedicated upstream test file — gap).

use serde_json::{json, Value};

use hermes_tools::desktop_ui;
use hermes_tools::preview_tool::{
    handle_preview, preview_close, register_preview_tool, PREVIEW_SCHEMA, PREVIEW_TOOLSET,
};

// One lock per binary; every test in this file takes it, standing in for the
// upstream autouse `_reset_emitter` fixture (each test controls the emitter;
// never leak one across tests).
static EMITTER_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn with_emitter_reset<F: FnOnce()>(f: F) {
    let _guard = EMITTER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    desktop_ui::set_emitter(None);
    f();
    desktop_ui::set_emitter(None);
}

fn parse(s: &str) -> Value {
    serde_json::from_str(s).expect("json output")
}

#[test]
fn lives_in_the_gui_surface_toolset() {
    with_emitter_reset(|| {
        register_preview_tool();
        let entry = hermes_tools::registry::registry()
            .get_entry("desktop_preview")
            .expect("desktop_preview registered");
        assert_eq!(entry.toolset, PREVIEW_TOOLSET);
        assert_eq!(entry.toolset, "desktop_ui");
        assert!(entry.check_fn.is_none());
        assert_eq!(entry.emoji, "🖼️");
    });
}

#[test]
fn schema_names_the_action_enum() {
    let schema = PREVIEW_SCHEMA.clone();
    assert_eq!(schema["name"], "desktop_preview");
    assert_eq!(schema["parameters"]["required"], json!(["action"]));
    assert_eq!(
        schema["parameters"]["properties"]["action"]["enum"],
        json!(["open", "close", "read"])
    );
}

#[test]
fn emits_preview_close_for_the_whole_pane() {
    with_emitter_reset(|| {
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = sent.clone();
        desktop_ui::set_emitter(Some(Box::new(move |_sid, event, payload| {
            sink.lock().unwrap().push((event, payload));
        })));
        let result = parse(&preview_close(""));
        assert_eq!(result, json!({ "success": true, "closed": "all" }));
        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, "preview.close");
        assert_eq!(sent[0].1, json!({ "url": "" }));
    });
}

#[test]
fn close_normalizes_a_bare_domain_like_open() {
    with_emitter_reset(|| {
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = sent.clone();
        desktop_ui::set_emitter(Some(Box::new(move |_sid, event, payload| {
            sink.lock().unwrap().push((event, payload));
        })));
        let result = parse(&preview_close("www.cnn.com"));
        assert_eq!(
            result,
            json!({ "success": true, "closed": "https://www.cnn.com" })
        );
        let sent = sent.lock().unwrap();
        assert_eq!(sent[0].0, "preview.close");
        assert_eq!(sent[0].1, json!({ "url": "https://www.cnn.com" }));
    });
}

#[test]
fn close_reports_desktop_only_without_emitter() {
    with_emitter_reset(|| {
        let result = parse(&preview_close(""));
        assert!(result["error"].as_str().unwrap().contains("desktop app"));
    });
}

#[test]
fn close_emitter_failure_is_reported() {
    with_emitter_reset(|| {
        desktop_ui::set_emitter(Some(Box::new(|_, _, _| panic!("no window"))));
        let result = parse(&preview_close("https://x.example"));
        assert!(
            result["error"].as_str().unwrap().contains("no window"),
            "{result}"
        );
        assert!(
            result["error"]
                .as_str()
                .unwrap()
                .starts_with("Failed to close the preview: "),
            "{result}"
        );
    });
}

#[test]
fn dispatch_close_reaches_the_emitter() {
    with_emitter_reset(|| {
        register_preview_tool();
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = sent.clone();
        desktop_ui::set_emitter(Some(Box::new(move |_sid, event, payload| {
            sink.lock().unwrap().push((event, payload));
        })));
        let out = hermes_tools::registry::registry().dispatch(
            "desktop_preview",
            json!({ "action": "close" }),
            None,
            None,
        );
        let parsed = parse(out.as_str().unwrap_or(""));
        assert_eq!(parsed, json!({ "success": true, "closed": "all" }));
    });
}

#[test]
fn dispatch_open_delegates_to_open_preview() {
    with_emitter_reset(|| {
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = sent.clone();
        desktop_ui::set_emitter(Some(Box::new(move |_sid, event, payload| {
            sink.lock().unwrap().push((event, payload));
        })));
        let result = parse(&handle_preview(
            json!({ "action": "open", "url": "www.cnn.com", "label": "News" }),
        ));
        assert_eq!(result["success"], true);
        assert_eq!(result["url"], "https://www.cnn.com");
        assert_eq!(result["label"], "News");
        let sent = sent.lock().unwrap();
        assert_eq!(sent[0].0, "preview.open");
    });
}

#[test]
fn dispatch_read_needs_a_desktop_session() {
    with_emitter_reset(|| {
        let result = parse(&handle_preview(json!({ "action": "read" })));
        assert!(
            result["error"]
                .as_str()
                .unwrap()
                .contains("desktop session"),
            "{result}"
        );
    });
}

#[test]
fn dispatch_rejects_unknown_and_missing_actions() {
    with_emitter_reset(|| {
        for args in [
            json!({ "action": "zoom" }),
            json!({}),
            json!({ "action": "" }),
        ] {
            let result = parse(&handle_preview(args.clone()));
            assert_eq!(
                result["error"],
                "action must be one of: open, close, read.",
                "{args}"
            );
        }
        // Non-string action fail-closes with the same error (upstream would raise).
        let result = parse(&handle_preview(json!({ "action": 3 })));
        assert_eq!(result["error"], "action must be one of: open, close, read.");
    });
}

#[test]
fn dispatch_trims_the_action_name() {
    with_emitter_reset(|| {
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = sent.clone();
        desktop_ui::set_emitter(Some(Box::new(move |_sid, event, payload| {
            sink.lock().unwrap().push((event, payload));
        })));
        let result = parse(&handle_preview(json!({ "action": " close " })));
        assert_eq!(result, json!({ "success": true, "closed": "all" }));
    });
}
