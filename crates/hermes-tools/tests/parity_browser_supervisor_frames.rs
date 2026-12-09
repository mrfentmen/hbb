//! Parity tests for `browser/supervisor_frames.py` @ a6d60ed (170 LOC).
//!
//! Upstream has no dedicated unit file: frame behavior is covered only by
//! real-Chrome integration tests (`tests/browser/test_browser_supervisor.py`,
//! which needs `HERMES_E2E_BROWSER=1` + a Chrome binary). These tests replay
//! the module's pure state transitions from recorded CDP-shaped payloads —
//! no browser, no socket, no network.

use serde_json::{json, Value};

use hermes_tools::browser_supervisor_frames::{
    auto_attach_params, enable_page_domain_calls, is_frame_event, FrameEventEffect, FrameInfo,
    FrameTracker, CHILD_DOMAIN_TIMEOUT_SECS, FRAME_EVENT_METHODS, FRAME_TREE_MAX_ENTRIES,
    FRAME_TREE_MAX_OOPIF_DEPTH, SUPERVISOR_LOGGER,
};

fn attached(frame_id: &str, parent: Option<&str>) -> Value {
    let mut p = json!({"frameId": frame_id});
    if let Some(parent) = parent {
        p["parentFrameId"] = Value::String(parent.to_string());
    }
    p
}

fn navigated(id: &str, url: &str, origin: &str, parent: Option<&str>, name: &str) -> Value {
    let mut frame = json!({"id": id, "url": url, "securityOrigin": origin, "name": name});
    if let Some(parent) = parent {
        frame["parentId"] = Value::String(parent.to_string());
    }
    json!({"frame": frame})
}

fn target_attached(session: &str, target_id: &str, kind: &str, url: &str, title: &str) -> Value {
    json!({
        "sessionId": session,
        "targetInfo": {"targetId": target_id, "type": kind, "url": url, "title": title},
    })
}

// Oracle: module caps and logger identity (upstream lines 17-21).
#[test]
fn caps_and_logger_match_upstream() {
    assert_eq!(FRAME_TREE_MAX_ENTRIES, 30);
    assert_eq!(FRAME_TREE_MAX_OOPIF_DEPTH, 2);
    assert_eq!(SUPERVISOR_LOGGER, "browser.supervisor");
    assert_eq!(CHILD_DOMAIN_TIMEOUT_SECS, 3.0);
}

// Oracle: `_AUTO_ATTACH_PARAMS` (upstream line 23).
#[test]
fn auto_attach_params_are_exact() {
    assert_eq!(
        auto_attach_params(),
        json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true})
    );
}

// Oracle: `FrameInfo.to_dict` (upstream lines 41-44) — base keys always,
// `cdp_session_id` renames to `session_id`, empty optionals are omitted.
#[test]
fn frame_info_to_dict_omits_empty_optionals() {
    let bare = FrameInfo {
        frame_id: "f1".to_string(),
        url: "https://x.test/".to_string(),
        origin: "https://x.test".to_string(),
        parent_frame_id: None,
        is_oopif: false,
        cdp_session_id: None,
        name: String::new(),
    };
    assert_eq!(
        bare.to_dict(),
        json!({"frame_id": "f1", "url": "https://x.test/", "origin": "https://x.test", "is_oopif": false})
    );
    let full = FrameInfo {
        parent_frame_id: Some("top".to_string()),
        cdp_session_id: Some("child-sid".to_string()),
        name: "inner".to_string(),
        ..bare
    };
    let d = full.to_dict();
    assert_eq!(d["session_id"], "child-sid");
    assert_eq!(d["parent_frame_id"], "top");
    assert_eq!(d["name"], "inner");
    // Empty-but-present optionals stay omitted.
    let empty_opt = FrameInfo {
        parent_frame_id: Some(String::new()),
        cdp_session_id: Some(String::new()),
        ..full
    };
    assert!(empty_opt.to_dict().get("parent_frame_id").is_none());
    assert!(empty_opt.to_dict().get("session_id").is_none());
}

// Oracle: `_on_frame_attached` (upstream lines 56-60).
#[test]
fn frame_attached_records_blank_frame_with_session() {
    let mut t = FrameTracker::new();
    t.on_frame_attached(&attached("f1", None), Some("page-sid"));
    let f = t.frame("f1").unwrap();
    assert_eq!(f.url, "");
    assert_eq!(f.origin, "");
    assert!(!f.is_oopif);
    assert_eq!(f.cdp_session_id.as_deref(), Some("page-sid"));
    // Missing frameId is ignored.
    t.on_frame_attached(&json!({}), Some("page-sid"));
    assert_eq!(t.frames().len(), 1);
}

// Oracle: `_on_frame_navigated` (upstream lines 66-82).
#[test]
fn frame_navigated_fills_url_origin_and_bumps_top_level_document() {
    let mut t = FrameTracker::new();
    t.on_frame_attached(&attached("top", None), Some("page-sid"));
    t.on_frame_navigated(
        &navigated("top", "https://x.test/a", "https://x.test", None, ""),
        Some("page-sid"),
    );
    let f = t.frame("top").unwrap();
    assert_eq!(f.url, "https://x.test/a");
    assert_eq!(f.origin, "https://x.test");
    assert_eq!(t.document_of("page-sid"), 1);
    // Child navigation keeps the flag/session and does not bump documents.
    t.on_frame_attached(&attached("kid", Some("top")), Some("page-sid"));
    t.on_frame_navigated(
        &navigated("kid", "https://x.test/k", "https://x.test", Some("top"), "inner"),
        Some("page-sid"),
    );
    assert_eq!(t.document_of("page-sid"), 1);
    assert_eq!(t.frame("kid").unwrap().name, "inner");
    // Missing frame id is ignored.
    t.on_frame_navigated(&json!({"frame": {}}), Some("page-sid"));
    assert_eq!(t.frames().len(), 2);
}

// Oracle: origin falls back to `origin` when `securityOrigin` is absent.
#[test]
fn navigated_origin_falls_back_to_origin_field() {
    let mut t = FrameTracker::new();
    t.on_frame_attached(&attached("top", None), Some("s"));
    t.on_frame_navigated(
        &json!({"frame": {"id": "top", "url": "https://x.test/", "origin": "https://x.test"}}),
        Some("s"),
    );
    assert_eq!(t.frame("top").unwrap().origin, "https://x.test");
}

// Oracle: `_on_frame_detached` (upstream lines 84-95).
#[test]
fn frame_detached_swap_keeps_and_remove_drops_plain_frames() {
    let mut t = FrameTracker::new();
    t.on_frame_attached(&attached("plain", Some("top")), Some("s"));
    t.on_frame_detached(&json!({"frameId": "plain", "reason": "swap"}));
    assert!(t.frame("plain").is_some());
    t.on_frame_detached(&json!({"frameId": "plain", "reason": "remove"}));
    assert!(t.frame("plain").is_none());
    // Default reason is "remove"; missing id is ignored.
    t.on_frame_attached(&attached("p2", Some("top")), Some("s"));
    t.on_frame_detached(&json!({"frameId": "p2"}));
    assert!(t.frame("p2").is_none());
    t.on_frame_detached(&json!({"reason": "remove"}));
}

// Oracle: detached `remove` keeps a frame with a live OOPIF child session.
#[test]
fn frame_detached_remove_keeps_live_oopif_child() {
    let mut t = FrameTracker::new();
    t.on_target_attached(&target_attached("child-sid", "oof", "iframe", "https://ads.test/", "ad"));
    t.on_frame_detached(&json!({"frameId": "oof", "reason": "remove"}));
    assert!(t.frame("oof").is_some());
    // Once the child session detaches, the same event clears it.
    t.on_target_detached(&json!({"sessionId": "child-sid"}));
    assert_eq!(t.frame("oof").unwrap().cdp_session_id, None);
    t.on_frame_detached(&json!({"frameId": "oof", "reason": "remove"}));
    assert!(t.frame("oof").is_none());
}

// Oracle: `_on_target_attached` (upstream lines 97-115).
#[test]
fn target_attached_iframe_records_oopif_and_requests_child_enable() {
    let mut t = FrameTracker::new();
    let effect = t.on_target_attached(&target_attached(
        "child-sid",
        "oof-1",
        "iframe",
        "https://ads.test/frame.html",
        "ad",
    ));
    assert_eq!(
        effect,
        FrameEventEffect::EnableChildDomains("child-sid".to_string())
    );
    let f = t.frame("oof-1").unwrap();
    assert!(f.is_oopif);
    assert_eq!(f.url, "https://ads.test/frame.html");
    assert_eq!(f.cdp_session_id.as_deref(), Some("child-sid"));
    assert_eq!(f.name, "ad");
    assert_eq!(f.origin, "");
}

// Oracle: `worker` targets enable domains without recording a frame;
// anything else (or a missing session) is ignored.
#[test]
fn target_attached_worker_enables_without_frame_others_ignored() {
    let mut t = FrameTracker::new();
    let effect = t.on_target_attached(&target_attached("w-sid", "w1", "worker", "", ""));
    assert_eq!(effect, FrameEventEffect::EnableChildDomains("w-sid".to_string()));
    assert!(t.frame("w1").is_none());
    assert_eq!(
        t.on_target_attached(&target_attached("p-sid", "p1", "page", "https://x.test/", "")),
        FrameEventEffect::None
    );
    assert!(t.frame("p1").is_none());
    assert_eq!(
        t.on_target_attached(&json!({"targetInfo": {"targetId": "z", "type": "iframe"}})),
        FrameEventEffect::None
    );
}

// Oracle: `_enable_page_domains` order (upstream lines 52-54).
#[test]
fn enable_page_domain_calls_match_upstream_order() {
    let calls = enable_page_domain_calls(Some("child-sid"));
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].method, "Page.enable");
    assert_eq!(calls[1].method, "Runtime.enable");
    assert_eq!(calls[2].method, "Target.setAutoAttach");
    assert_eq!(calls[2].params, auto_attach_params());
    for call in &calls {
        assert_eq!(call.session_id.as_deref(), Some("child-sid"));
    }
}

// Oracle: `_on_target_detached` keeps frames, clears the binding.
#[test]
fn target_detached_clears_binding_but_keeps_frames() {
    let mut t = FrameTracker::new();
    t.on_target_attached(&target_attached("child-sid", "oof-1", "iframe", "https://a.test/", ""));
    t.on_target_detached(&json!({"sessionId": "child-sid"}));
    assert!(t.frame("oof-1").is_some());
    assert_eq!(t.frame("oof-1").unwrap().cdp_session_id, None);
    // Missing session is ignored.
    t.on_target_detached(&json!({}));
}

// Oracle: `_build_frame_tree_locked` empty page (upstream lines 143-144).
#[test]
fn empty_tree_has_null_top() {
    let t = FrameTracker::new();
    assert_eq!(
        t.build_frame_tree(),
        json!({"top": null, "children": [], "truncated": false})
    );
}

// Oracle: top prefers `is_oopif=false` (upstream lines 141-142).
#[test]
fn tree_top_prefers_non_oopif_frame() {
    let mut t = FrameTracker::new();
    // Insert the OOPIF top first so insertion order alone would pick it.
    t.on_target_attached(&target_attached("c1", "oof-top", "iframe", "https://a.test/", ""));
    t.on_frame_attached(&attached("top", None), Some("page-sid"));
    let tree = t.build_frame_tree();
    assert_eq!(tree["top"]["frame_id"], "top");
    assert_eq!(tree["truncated"], false);
}

// Oracle: children cap at 30 with `truncated=true` on ad-heavy pages.
#[test]
fn tree_truncates_children_at_thirty_entries() {
    let mut t = FrameTracker::new();
    t.on_frame_attached(&attached("top", None), Some("s"));
    t.on_frame_navigated(&navigated("top", "https://x.test/", "https://x.test", None, ""), Some("s"));
    for i in 0..40 {
        let id = format!("kid-{i:02}");
        t.on_frame_attached(&attached(&id, Some("top")), Some("s"));
    }
    let tree = t.build_frame_tree();
    assert_eq!(tree["children"].as_array().unwrap().len(), 30);
    assert_eq!(tree["truncated"], true);
}

// Oracle: OOPIF branches stop past depth 2 (upstream lines 155-157).
#[test]
fn tree_skips_oopif_frames_deeper_than_two() {
    let mut t = FrameTracker::new();
    t.on_frame_attached(&attached("top", None), Some("s"));
    t.on_target_attached(&target_attached("c1", "d1", "iframe", "https://a.test/1", ""));
    t.on_frame_navigated(&navigated("d1", "https://a.test/1", "https://a.test", Some("top"), ""), None);
    t.on_target_attached(&target_attached("c2", "d2", "iframe", "https://a.test/2", ""));
    t.on_frame_navigated(&navigated("d2", "https://a.test/2", "https://a.test", Some("d1"), ""), None);
    t.on_target_attached(&target_attached("c3", "d3", "iframe", "https://a.test/3", ""));
    t.on_frame_navigated(&navigated("d3", "https://a.test/3", "https://a.test", Some("d2"), ""), None);
    let tree = t.build_frame_tree();
    let ids: Vec<&str> = tree["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["frame_id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"d1"));
    assert!(ids.contains(&"d2"));
    assert!(!ids.contains(&"d3"));
    assert_eq!(tree["truncated"], true);
}

// Oracle: `EVENT_HANDLERS` keys (upstream lines 164-170).
#[test]
fn event_table_holds_exactly_the_five_upstream_methods() {
    assert_eq!(FRAME_EVENT_METHODS.len(), 5);
    for method in [
        "Page.frameAttached",
        "Page.frameNavigated",
        "Page.frameDetached",
        "Target.attachedToTarget",
        "Target.detachedFromTarget",
    ] {
        assert!(is_frame_event(method), "{method} missing");
    }
    assert!(!is_frame_event("Page.javascriptDialogOpening"));
    assert!(!is_frame_event(""));
}

// Oracle: dispatch routes each method to its handler.
#[test]
fn dispatch_routes_each_event_to_its_handler() {
    let mut t = FrameTracker::new();
    assert_eq!(
        t.dispatch_frame_event("Page.frameAttached", &attached("f1", None), Some("s")),
        FrameEventEffect::None
    );
    assert!(t.frame("f1").is_some());
    assert_eq!(
        t.dispatch_frame_event(
            "Target.attachedToTarget",
            &target_attached("c1", "oof", "iframe", "https://a.test/", ""),
            None,
        ),
        FrameEventEffect::EnableChildDomains("c1".to_string())
    );
    assert_eq!(
        t.dispatch_frame_event("Nope.unknown", &json!({}), None),
        FrameEventEffect::None
    );
}
