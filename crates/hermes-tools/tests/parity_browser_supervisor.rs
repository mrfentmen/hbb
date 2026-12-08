//! Parity oracles for `tools/browser_supervisor.py` @ a6d60ed (shim onto
//! `browser/supervisor.py`, `browser/supervisor_dialogs.py`,
//! `browser/supervisor_frames.py`).
//!
//! Every assertion pins a transport-free rule: dialog-policy/action checks,
//! pending-dialog selection, evaluate/insert guards, ring trim, frame-tree
//! caps, snapshot shape, evaluate-result parsing, bridge-URL gate, redaction
//! subset, and registry replacement. No browser, no network, no threads.

use serde_json::json;

use hermes_tools::browser_supervisor::{
    build_frame_tree, check_document, check_evaluate, check_insert_session, effective_task_id,
    err_from, fail, fail_code, is_bridge_url, parse_evaluate_result, redact_cdp_error_text,
    select_pending_dialog, trim_ring, validate_dialog_action, validate_dialog_policy,
    DialogRecord, FrameInfo, PendingDialog, SupervisorRegistry, SupervisorSnapshot,
    DIALOG_BRIDGE_HOST, FRAME_TREE_MAX_ENTRIES, MAX_POST_ATTACH_RECONNECT_FAILURES,
    RECENT_DIALOGS_MAX, SESSION_CHANGED_ERROR,
};

fn pending(id: &str) -> PendingDialog {
    PendingDialog {
        id: id.to_string(),
        dialog_type: "alert".to_string(),
        message: "hi".to_string(),
        default_prompt: String::new(),
        opened_at: 1.0,
        cdp_session_id: "S1".to_string(),
        frame_id: None,
        bridge_request_id: None,
    }
}

#[test]
fn dialog_policy_accepts_the_three_upstream_values() {
    assert!(validate_dialog_policy("must_respond").is_ok());
    assert!(validate_dialog_policy("auto_dismiss").is_ok());
    assert!(validate_dialog_policy("auto_accept").is_ok());
    let err = validate_dialog_policy("ignore").unwrap_err();
    assert!(err.contains("Invalid dialog_policy 'ignore'"), "{err}");
    assert!(err.contains("must_respond"), "{err}");
}

#[test]
fn dialog_action_maps_accept_dismiss_and_rejects_other() {
    assert_eq!(validate_dialog_action("accept").unwrap(), true);
    assert_eq!(validate_dialog_action("dismiss").unwrap(), false);
    let err = validate_dialog_action("maybe").unwrap_err();
    assert_eq!(
        err.to_value(),
        json!({"ok": false, "error": "action must be 'accept' or 'dismiss', got 'maybe'"})
    );
}

#[test]
fn pending_selection_covers_inactive_empty_unknown_and_ambiguous() {
    assert_eq!(
        select_pending_dialog(false, &["d-1".to_string()], None)
            .unwrap_err()
            .to_value(),
        json!({"ok": false, "error": "supervisor is not active"})
    );
    assert_eq!(
        select_pending_dialog(true, &[], None).unwrap_err().to_value(),
        json!({"ok": false, "error": "no dialog is currently open"})
    );
    assert_eq!(
        select_pending_dialog(true, &["d-1".to_string()], None).unwrap(),
        "d-1"
    );
    let err = select_pending_dialog(true, &["d-1".to_string()], Some("d-9"))
        .unwrap_err()
        .to_value();
    assert_eq!(
        err,
        json!({"ok": false, "error": "dialog_id 'd-9' not found (known: ['d-1'])"})
    );
    let err = select_pending_dialog(
        true,
        &["d-1".to_string(), "d-2".to_string()],
        None,
    )
    .unwrap_err()
    .to_value();
    assert_eq!(
        err,
        json!({"ok": false, "error": "2 pending dialogs; specify dialog_id. Candidates: ['d-1', 'd-2']"})
    );
}

#[test]
fn evaluate_guards_match_upstream_order() {
    assert_eq!(
        check_evaluate(false, true, Some("S1"), None)
            .unwrap_err()
            .to_value(),
        json!({"ok": false, "error": "supervisor loop is not running"})
    );
    assert_eq!(
        check_evaluate(true, false, Some("S1"), None)
            .unwrap_err()
            .to_value(),
        json!({"ok": false, "error": "supervisor is not active"})
    );
    assert_eq!(
        check_evaluate(true, true, None, None).unwrap_err().to_value(),
        json!({"ok": false, "error": "supervisor has no attached page session"})
    );
    let err = check_evaluate(true, true, Some("S1"), Some("S2"))
        .unwrap_err()
        .to_value();
    assert_eq!(
        err,
        json!({"ok": false, "error": SESSION_CHANGED_ERROR, "code": "session_changed"})
    );
    assert_eq!(check_evaluate(true, true, Some("S1"), Some("S1")).unwrap(), "S1");
    assert_eq!(check_evaluate(true, true, Some("S1"), None).unwrap(), "S1");
}

#[test]
fn insert_guards_split_session_from_document() {
    assert_eq!(
        check_insert_session(true, true, Some("S1"), "S2")
            .unwrap_err()
            .to_value(),
        json!({"ok": false, "error": SESSION_CHANGED_ERROR, "code": "session_changed"})
    );
    assert_eq!(check_insert_session(true, true, Some("S1"), "S1").unwrap(), "S1");
    assert_eq!(
        check_document(3, 2).unwrap_err().to_value(),
        json!({"ok": false, "error": "the page navigated or moved since it was checked", "code": "document_changed"})
    );
    assert!(check_document(2, 2).is_ok());
}

#[test]
fn fail_shapes_match_fail_and_err_helpers() {
    assert_eq!(fail("boom"), json!({"ok": false, "error": "boom"}));
    assert_eq!(
        fail_code("moved", "document_changed"),
        json!({"ok": false, "error": "moved", "code": "document_changed"})
    );
    assert_eq!(
        err_from("RuntimeError", "gone"),
        json!({"ok": false, "error": "RuntimeError: gone"})
    );
}

#[test]
fn ring_keeps_slack_until_double_overflow() {
    assert_eq!(trim_ring(vec![1, 2, 3], 20), vec![1, 2, 3]);
    let events: Vec<u32> = (0..45).collect();
    assert_eq!(trim_ring(events, 20), (25..45).collect::<Vec<_>>());
    assert_eq!(RECENT_DIALOGS_MAX, 20);
}

#[test]
fn frame_tree_prefers_non_oopif_top_and_caps_entries() {
    assert_eq!(
        build_frame_tree(&[]),
        json!({"top": null, "children": [], "truncated": false})
    );
    let top = FrameInfo {
        frame_id: "main".to_string(),
        url: "https://example.com/".to_string(),
        origin: "https://example.com".to_string(),
        parent_frame_id: None,
        is_oopif: false,
        cdp_session_id: Some("S1".to_string()),
        name: String::new(),
    };
    let child = FrameInfo {
        frame_id: "f1".to_string(),
        url: "https://ads.test/".to_string(),
        origin: "https://ads.test".to_string(),
        parent_frame_id: Some("main".to_string()),
        is_oopif: false,
        cdp_session_id: None,
        name: "ad".to_string(),
    };
    let tree = build_frame_tree(&[child.clone(), top.clone()]);
    assert_eq!(tree["top"]["frame_id"], json!("main"));
    assert_eq!(tree["children"].as_array().unwrap().len(), 1);
    assert_eq!(tree["truncated"], json!(false));
    assert_eq!(tree["children"][0]["name"], json!("ad"));

    let mut frames = vec![top];
    for i in 0..(FRAME_TREE_MAX_ENTRIES + 5) {
        frames.push(FrameInfo {
            frame_id: format!("f{i}"),
            url: "https://ads.test/".to_string(),
            origin: "https://ads.test".to_string(),
            parent_frame_id: Some("main".to_string()),
            is_oopif: false,
            cdp_session_id: None,
            name: String::new(),
        });
    }
    let capped = build_frame_tree(&frames);
    assert_eq!(
        capped["children"].as_array().unwrap().len(),
        FRAME_TREE_MAX_ENTRIES
    );
    assert_eq!(capped["truncated"], json!(true));
}

#[test]
fn frame_tree_drops_oopif_branches_past_depth_cap() {
    let top = FrameInfo {
        frame_id: "main".to_string(),
        url: "https://example.com/".to_string(),
        origin: "https://example.com".to_string(),
        parent_frame_id: None,
        is_oopif: false,
        cdp_session_id: None,
        name: String::new(),
    };
    // Chain main -> oopif depth1 -> oopif depth2 -> oopif depth3 (dropped).
    let mk = |id: &str, parent: &str| FrameInfo {
        frame_id: id.to_string(),
        url: "https://x.test/".to_string(),
        origin: "https://x.test".to_string(),
        parent_frame_id: Some(parent.to_string()),
        is_oopif: true,
        cdp_session_id: Some("S9".to_string()),
        name: String::new(),
    };
    let tree = build_frame_tree(&[top, mk("a", "main"), mk("b", "a"), mk("c", "b")]);
    let ids: Vec<String> = tree["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["frame_id"].as_str().unwrap().to_string())
        .collect();
    assert!(ids.contains(&"a".to_string()));
    assert!(ids.contains(&"b".to_string()));
    assert!(!ids.contains(&"c".to_string()));
    assert_eq!(tree["truncated"], json!(true));
}

#[test]
fn snapshot_omits_empty_recent_and_keeps_frame_tree() {
    let snap = SupervisorSnapshot {
        pending_dialogs: vec![pending("d-1")],
        recent_dialogs: vec![],
        frame_tree: json!({"top": null, "children": [], "truncated": false}),
        active: true,
        cdp_url: "ws://127.0.0.1:9222".to_string(),
        task_id: "t".to_string(),
    };
    let dict = snap.to_dict();
    assert!(dict.get("recent_dialogs").is_none());
    assert_eq!(dict["pending_dialogs"].as_array().unwrap().len(), 1);
    let with_recent = SupervisorSnapshot {
        recent_dialogs: vec![DialogRecord {
            id: "d-1".to_string(),
            dialog_type: "alert".to_string(),
            message: "hi".to_string(),
            opened_at: 1.0,
            closed_at: 2.0,
            closed_by: "agent".to_string(),
            frame_id: None,
        }],
        ..snap
    };
    assert_eq!(
        with_recent.to_dict()["recent_dialogs"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn evaluate_result_parsing_covers_value_undefined_exception_and_description() {
    let ok = parse_evaluate_result(&json!({"result": {"result": {"type": "string", "value": "ok"}}}), 4);
    assert_eq!(
        ok,
        json!({"ok": true, "result": "ok", "result_type": "string", "document": 4})
    );
    let undef = parse_evaluate_result(&json!({"result": {"result": {"type": "undefined"}}}), 1);
    assert_eq!(
        undef,
        json!({"ok": true, "result": null, "result_type": "undefined", "document": 1})
    );
    let desc = parse_evaluate_result(
        &json!({"result": {"result": {"type": "function", "description": "fn()"}}),
        2,
    );
    assert_eq!(desc["result"], json!("fn()"));
    let exc = parse_evaluate_result(
        &json!({"result": {"exceptionDetails": {"text": "Uncaught", "exception": {"description": "Error: x"}}}}),
        0,
    );
    assert_eq!(exc, json!({"ok": false, "error": "Uncaught: Error: x"}));
}

#[test]
fn bridge_gate_and_task_default_match_upstream() {
    assert!(is_bridge_url(&format!("http://{DIALOG_BRIDGE_HOST}/?kind=alert")));
    assert!(!is_bridge_url("https://example.com/"));
    assert_eq!(effective_task_id(None), "default");
    assert_eq!(effective_task_id(Some("")), "default");
    assert_eq!(effective_task_id(Some("t-1")), "t-1");
}

#[test]
fn redaction_masks_secrets_and_keeps_devtools_ids() {
    let masked = redact_cdp_error_text("connect ws://127.0.0.1:9222 failed?token=abc123: xyz");
    assert!(!masked.contains("abc123"), "{masked}");
    assert!(masked.contains("token=***"), "{masked}");
    let userinfo = redact_cdp_error_text("CDP ws://user:s3cret@host:9222/json failed");
    assert!(!userinfo.contains("s3cret"), "{userinfo}");
    assert!(userinfo.contains("user:***@"), "{userinfo}");
    let long_token = "x".repeat(40);
    let masked_path = redact_cdp_error_text(&format!("with url: /{long_token}/json/version"));
    assert!(!masked_path.contains(&long_token), "{masked_path}");
    assert!(masked_path.contains("/***/json/version"), "{masked_path}");
    let devtools = "ws://127.0.0.1:9222/devtools/page/123E4567-E89B-12D3-A456-426614174000";
    assert_eq!(redact_cdp_error_text(devtools), devtools);
}

#[test]
fn registry_reuses_healthy_same_url_and_replaces_otherwise() {
    assert!(!SupervisorRegistry::should_replace(Some("ws://a"), true, "ws://a"));
    assert!(SupervisorRegistry::should_replace(Some("ws://a"), true, "ws://b"));
    assert!(SupervisorRegistry::should_replace(Some("ws://a"), false, "ws://a"));
    assert!(SupervisorRegistry::should_replace(None, true, "ws://a"));

    let mut reg = SupervisorRegistry::new();
    reg.insert("t1", "ws://a", "home-1");
    reg.insert("t2", "ws://a", "home-2");
    assert_eq!(reg.get("t1"), Some("ws://a"));
    let stopped = reg.stop_home("home-1");
    assert_eq!(stopped, vec!["t1".to_string()]);
    assert!(reg.get("t1").is_none());
    assert!(SupervisorRegistry::reconnect_budget_spent(
        MAX_POST_ATTACH_RECONNECT_FAILURES
    ));
    assert!(!SupervisorRegistry::reconnect_budget_spent(
        MAX_POST_ATTACH_RECONNECT_FAILURES - 1
    ));
}
