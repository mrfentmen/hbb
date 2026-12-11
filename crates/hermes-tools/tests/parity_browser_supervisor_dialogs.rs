//! Parity tests for `browser/supervisor_dialogs.py` @ a6d60ed (307 lines).
//!
//! The upstream module has no dedicated test file; these cases are derived
//! from the module itself plus its two consumers: `browser/supervisor.py`
//! (`CDPSupervisor.__init__` policy gate, `respond_to_dialog` selection,
//! `snapshot()` recent cap) and `tests/tools/test_browser_secret_exfil.py`
//! (dialog snapshot redaction). No browser, no network: the CDP transport,
//! watchdog timers, and supervisor loop live in `browser/supervisor.py`
//! (PENDING) and are represented here by the [`DialogState`] queue plus
//! param builders.

use hermes_tools::browser_supervisor_dialogs::{
    base64_encode, bridge_prompt_text, continue_request_params, fetch_fulfill_params,
    handle_dialog_params, install_dialog_bridge_calls, is_bridge_url, is_valid_dialog_policy,
    now_seconds, redact_supervisor_text, timeout_warning, trim_ring, validate_dialog_action,
    validate_dialog_policy, AdmitOutcome, BridgeQuery, DialogRecord, DialogState, PendingDialog,
    DIALOG_BRIDGE_HOST, DIALOG_BRIDGE_SCRIPT, DIALOG_BRIDGE_URL_PATTERN,
    DIALOG_POLICY_AUTO_ACCEPT, DIALOG_POLICY_AUTO_DISMISS, DIALOG_POLICY_MUST_RESPOND,
    DEFAULT_DIALOG_POLICY, DEFAULT_DIALOG_TIMEOUT_S, EVENT_HANDLER_NAMES, RECENT_DIALOGS_MAX,
};
use serde_json::Value;

// ── Constants / policy ────────────────────────────────────────────────────

#[test]
fn policy_constants_match_upstream() {
    assert_eq!(DIALOG_POLICY_MUST_RESPOND, "must_respond");
    assert_eq!(DIALOG_POLICY_AUTO_DISMISS, "auto_dismiss");
    assert_eq!(DIALOG_POLICY_AUTO_ACCEPT, "auto_accept");
    assert_eq!(DEFAULT_DIALOG_POLICY, "must_respond");
    assert_eq!(DEFAULT_DIALOG_TIMEOUT_S, 300.0);
    assert_eq!(RECENT_DIALOGS_MAX, 20);
    assert_eq!(DIALOG_BRIDGE_HOST, "hermes-dialog-bridge.invalid");
    assert_eq!(
        DIALOG_BRIDGE_URL_PATTERN,
        "http://hermes-dialog-bridge.invalid/*"
    );
}

#[test]
fn valid_policies_accepted_invalid_rejected() {
    for policy in ["must_respond", "auto_dismiss", "auto_accept"] {
        assert!(is_valid_dialog_policy(policy), "{policy}");
        assert!(validate_dialog_policy(policy).is_ok());
    }
    assert!(!is_valid_dialog_policy(""));
    assert!(!is_valid_dialog_policy("Must_Respond"));
    assert!(!is_valid_dialog_policy("ignore"));
    let err = validate_dialog_policy("ignore").unwrap_err();
    assert_eq!(
        err,
        "Invalid dialog_policy 'ignore'; must be one of ['auto_accept', 'auto_dismiss', 'must_respond']"
    );
}

#[test]
fn action_gate_matches_respond_to_dialog() {
    assert_eq!(validate_dialog_action("accept"), Ok(true));
    assert_eq!(validate_dialog_action("dismiss"), Ok(false));
    assert_eq!(
        validate_dialog_action("maybe"),
        Err("action must be 'accept' or 'dismiss', got 'maybe'".to_string())
    );
}

// ── trim_ring ─────────────────────────────────────────────────────────────

#[test]
fn trim_ring_keeps_everything_below_2x() {
    assert_eq!(trim_ring(vec![1, 2, 3], 20), vec![1, 2, 3]);
    // At exactly 2x there is no overflow yet.
    let full: Vec<u32> = (0..40).collect();
    assert_eq!(trim_ring(full.clone(), 20), full);
}

#[test]
fn trim_ring_caps_at_keep_once_past_2x() {
    let events: Vec<u32> = (0..41).collect();
    let trimmed = trim_ring(events, 20);
    assert_eq!(trimmed, (21..41).collect::<Vec<_>>());
}

// ── Bridge script ─────────────────────────────────────────────────────────

#[test]
fn bridge_script_rewrites_all_three_dialog_kinds() {
    assert!(DIALOG_BRIDGE_SCRIPT.contains("window.__hermesDialogBridgeInstalled"));
    assert!(DIALOG_BRIDGE_SCRIPT.contains("http://hermes-dialog-bridge.invalid/"));
    assert!(DIALOG_BRIDGE_SCRIPT.contains("window.alert"));
    assert!(DIALOG_BRIDGE_SCRIPT.contains("window.confirm"));
    assert!(DIALOG_BRIDGE_SCRIPT.contains("window.prompt"));
    // Sync XHR so the Fetch interceptor answers before the page proceeds.
    assert!(DIALOG_BRIDGE_SCRIPT.contains("false);  // sync"));
    // onbeforeunload stays native by design.
    assert!(!DIALOG_BRIDGE_SCRIPT.contains("onbeforeunload"));
}

// ── Bridge URL helpers ────────────────────────────────────────────────────

#[test]
fn bridge_host_detection() {
    assert!(is_bridge_url(
        "http://hermes-dialog-bridge.invalid/?kind=alert&message=hi"
    ));
    assert!(!is_bridge_url("https://example.com/?kind=alert"));
    assert!(!is_bridge_url(""));
}

#[test]
fn bridge_query_parses_all_fields() {
    let q = BridgeQuery::parse(
        "http://hermes-dialog-bridge.invalid/?kind=prompt&message=Your+name&default_prompt=Anon",
    );
    assert_eq!(
        q,
        BridgeQuery {
            kind: "prompt".to_string(),
            message: "Your name".to_string(),
            default_prompt: "Anon".to_string(),
        }
    );
}

#[test]
fn bridge_query_defaults_and_first_wins() {
    // Missing kind falls back to alert; missing fields to "".
    let q = BridgeQuery::parse("http://hermes-dialog-bridge.invalid/?message=hi");
    assert_eq!(q.kind, "alert");
    assert_eq!(q.message, "hi");
    assert_eq!(q.default_prompt, "");
    // Empty kind also falls back to alert (`q.get("kind") or "alert"`).
    let q = BridgeQuery::parse("http://hermes-dialog-bridge.invalid/?kind=&message=hi");
    assert_eq!(q.kind, "alert");
    // Duplicate keys: parse_qs order, first value wins.
    let q = BridgeQuery::parse(
        "http://hermes-dialog-bridge.invalid/?kind=confirm&kind=alert&message=a",
    );
    assert_eq!(q.kind, "confirm");
    // Percent-decoding incl. multibyte.
    let q = BridgeQuery::parse(
        "http://hermes-dialog-bridge.invalid/?kind=alert&message=%41%42+Caf%C3%A9",
    );
    assert_eq!(q.message, "AB Café");
}

#[test]
fn continue_request_carries_request_id() {
    assert_eq!(
        continue_request_params("req-1"),
        serde_json::json!({"requestId": "req-1"})
    );
}

// ── Snapshot dicts + redaction ────────────────────────────────────────────

fn pending_fixture() -> PendingDialog {
    PendingDialog {
        id: "d-1".to_string(),
        dialog_type: "prompt".to_string(),
        message: "plain question".to_string(),
        default_prompt: "plain default".to_string(),
        opened_at: 1.5,
        cdp_session_id: "session-1".to_string(),
        frame_id: Some("frame-9".to_string()),
        bridge_request_id: None,
    }
}

#[test]
fn pending_to_dict_keys_match_upstream_snapshot() {
    let dict = pending_fixture().to_dict();
    let mut keys: Vec<&str> = dict.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "default_prompt",
            "frame_id",
            "id",
            "message",
            "opened_at",
            "type"
        ]
    );
    assert_eq!(dict["id"], "d-1");
    assert_eq!(dict["type"], "prompt");
    assert_eq!(dict["message"], "plain question");
    assert_eq!(dict["default_prompt"], "plain default");
    assert_eq!(dict["frame_id"], "frame-9");
    // Transport-only fields never leak into snapshots.
    assert!(dict.get("cdp_session_id").is_none());
    assert!(dict.get("bridge_request_id").is_none());
}

#[test]
fn pending_to_dict_null_frame_and_bridge_hidden() {
    let mut dialog = pending_fixture();
    dialog.frame_id = None;
    dialog.bridge_request_id = Some("req-7".to_string());
    let dict = dialog.to_dict();
    assert_eq!(dict["frame_id"], Value::Null);
    assert!(dict.get("bridge_request_id").is_none());
}

#[test]
fn pending_and_recent_messages_redact_page_secrets() {
    // Mirrors tests/tools/test_browser_secret_exfil.py shape with a token
    // shape this crate's boundary redactor covers.
    let key = "AKIAIOSFODNN7EXAMPLE";
    assert_eq!(redact_supervisor_text(key), "[REDACTED]");
    let pending = PendingDialog {
        message: format!("Enter API key {key}"),
        default_prompt: key.to_string(),
        ..pending_fixture()
    };
    let dict = pending.to_dict();
    let serialized = dict.to_string();
    assert!(!serialized.contains(key), "{serialized}");
    assert!(dict["message"].as_str().unwrap().starts_with("Enter API key "));
    let record = DialogRecord {
        id: "d-2".to_string(),
        dialog_type: "alert".to_string(),
        message: format!("Recent key {key}"),
        opened_at: 1.0,
        closed_at: 2.0,
        closed_by: "agent".to_string(),
        frame_id: None,
    };
    let dict = record.to_dict();
    assert!(!dict.to_string().contains(key));
    assert!(dict["message"].as_str().unwrap().starts_with("Recent key "));
    assert_eq!(dict["closed_by"], "agent");
    assert_eq!(dict["closed_at"], 2.0);
}

#[test]
fn record_to_dict_keys_match_upstream() {
    let record = DialogRecord {
        id: "d-2".to_string(),
        dialog_type: "alert".to_string(),
        message: "m".to_string(),
        opened_at: 1.0,
        closed_at: 2.0,
        closed_by: "remote".to_string(),
        frame_id: Some("f".to_string()),
    };
    let dict = record.to_dict();
    let mut keys: Vec<&str> = dict.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "closed_at",
            "closed_by",
            "frame_id",
            "id",
            "message",
            "opened_at",
            "type"
        ]
    );
}

// ── Admit / retire / timeout / closed ─────────────────────────────────────

fn must_respond_state() -> DialogState {
    DialogState::new("must_respond", 300.0, Some("page-session")).unwrap()
}

#[test]
fn state_rejects_invalid_policy_like_supervisor_init() {
    assert!(DialogState::new("ignore", 300.0, None).is_err());
}

#[test]
fn admit_queues_with_sequence_id_and_session_fallback() {
    let mut state = must_respond_state();
    assert_eq!(state.timeout_s(), 300.0);
    let outcome = state.admit_dialog("alert", "hi", "", Some("sess-a"), None, None, 10.0);
    assert_eq!(outcome, AdmitOutcome::Queued { id: "d-1".to_string() });
    assert_eq!(state.pending_len(), 1);
    assert_eq!(state.get_pending("d-1").unwrap().cdp_session_id, "sess-a");
    // Empty session falls back to the page session id.
    let outcome = state.admit_dialog("alert", "hi", "", Some(""), None, None, 11.0);
    assert_eq!(outcome, AdmitOutcome::Queued { id: "d-2".to_string() });
    assert_eq!(
        state.get_pending("d-2").unwrap().cdp_session_id,
        "page-session"
    );
    // Missing bridge id stays native.
    assert_eq!(
        state.get_pending("d-2").unwrap().bridge_request_id,
        None
    );
}

#[test]
fn auto_dismiss_archives_first_and_answers_no() {
    let mut state = DialogState::new("auto_dismiss", 300.0, None).unwrap();
    let outcome = state.admit_dialog("confirm", "sure?", "", Some("s"), None, None, 5.0);
    assert_eq!(
        outcome,
        AdmitOutcome::AutoRespond {
            id: "d-1".to_string(),
            accept: false,
            prompt_text: String::new(),
        }
    );
    // Archived FIRST so a later `closed` event is never re-archived.
    assert_eq!(state.pending_len(), 0);
    assert_eq!(state.recent().len(), 1);
    assert_eq!(state.recent()[0].closed_by, "auto_policy");
    assert_eq!(state.recent()[0].id, "d-1");
}

#[test]
fn auto_accept_answers_yes_with_default_prompt() {
    let mut state = DialogState::new("auto_accept", 300.0, None).unwrap();
    let outcome = state.admit_dialog("prompt", "name?", "Anon", Some("s"), None, None, 5.0);
    assert_eq!(
        outcome,
        AdmitOutcome::AutoRespond {
            id: "d-1".to_string(),
            accept: true,
            prompt_text: "Anon".to_string(),
        }
    );
    assert_eq!(state.pending_len(), 0);
    assert_eq!(state.recent()[0].closed_by, "auto_policy");
}

#[test]
fn retire_archives_with_agent_tag() {
    let mut state = must_respond_state();
    state.admit_dialog("alert", "hi", "", Some("s"), None, None, 1.0);
    assert!(state.retire_dialog("d-1", "agent", 2.0));
    assert_eq!(state.pending_len(), 0);
    assert_eq!(state.recent()[0].closed_by, "agent");
    assert_eq!(state.recent()[0].closed_at, 2.0);
    // Unknown id is a no-op.
    assert!(!state.retire_dialog("d-9", "agent", 3.0));
    assert_eq!(state.recent().len(), 1);
}

#[test]
fn timeout_expires_with_watchdog_tag() {
    let mut state = must_respond_state();
    state.admit_dialog("confirm", "hi", "", Some("s"), None, None, 1.0);
    let expired = state.timeout_expired("d-1", 301.0).unwrap();
    assert_eq!(expired.id, "d-1");
    assert_eq!(state.pending_len(), 0);
    assert_eq!(state.recent()[0].closed_by, "watchdog");
    // Already gone: no double-archive.
    assert!(state.timeout_expired("d-1", 302.0).is_none());
    assert_eq!(state.recent().len(), 1);
}

#[test]
fn timeout_warning_message_matches_upstream() {
    assert_eq!(
        timeout_warning("task-1", "d-4", "confirm", 300.0),
        "CDP supervisor task-1: dialog d-4 (confirm) auto-dismissed after 300.0s timeout"
    );
    assert_eq!(
        timeout_warning("task-1", "d-4", "confirm", 2.5),
        "CDP supervisor task-1: dialog d-4 (confirm) auto-dismissed after 2.5s timeout"
    );
}

#[test]
fn remote_close_clears_oldest_native_on_session() {
    let mut state = must_respond_state();
    state.admit_dialog("alert", "first", "", Some("s1"), None, None, 1.0);
    state.admit_dialog(
        "alert",
        "bridge",
        "",
        Some("s1"),
        None,
        Some("req-1"),
        2.0,
    );
    state.admit_dialog("alert", "other", "", Some("s2"), None, None, 3.0);
    // Oldest native dialog on s1 retires as remote; the bridge dialog on the
    // same session is untouched (bridge resolves via Fetch).
    assert_eq!(state.closed_by_remote(Some("s1"), 4.0), Some("d-1".to_string()));
    assert!(state.get_pending("d-2").is_some());
    assert_eq!(state.recent()[0].closed_by, "remote");
    // Unknown session and missing session match nothing.
    assert_eq!(state.closed_by_remote(Some("nope"), 5.0), None);
    assert_eq!(state.closed_by_remote(None, 5.0), None);
}

#[test]
fn recent_ring_caps_at_twenty() {
    let mut state = DialogState::new("auto_dismiss", 300.0, None).unwrap();
    for _ in 0..25 {
        state.admit_dialog("alert", "m", "", Some("s"), None, None, 1.0);
    }
    assert_eq!(state.recent().len(), 20);
    assert_eq!(state.recent()[0].id, "d-6");
    assert_eq!(state.recent()[19].id, "d-25");
    // snapshot() exposes the same trailing window.
    assert_eq!(state.recent_for_snapshot().len(), 20);
}

// ── respond_to_dialog selection ───────────────────────────────────────────

#[test]
fn select_for_response_matches_supervisor_errors() {
    let state = must_respond_state();
    assert_eq!(
        state.select_for_response(None),
        Err("no dialog is currently open".to_string())
    );
    let mut state = must_respond_state();
    state.admit_dialog("alert", "a", "", Some("s"), None, None, 1.0);
    state.admit_dialog("alert", "b", "", Some("s"), None, None, 2.0);
    assert_eq!(
        state.select_for_response(None),
        Err("2 pending dialogs; specify dialog_id. Candidates: ['d-1', 'd-2']".to_string())
    );
    assert_eq!(
        state.select_for_response(Some("d-9")),
        Err("dialog_id 'd-9' not found (known: ['d-1', 'd-2'])".to_string())
    );
    assert_eq!(
        state.select_for_response(Some("d-2")),
        Ok("d-2".to_string())
    );
    let mut solo = must_respond_state();
    solo.admit_dialog("alert", "only", "", Some("s"), None, None, 1.0);
    assert_eq!(solo.select_for_response(None), Ok("d-1".to_string()));
}

// ── Response param builders ───────────────────────────────────────────────

#[test]
fn handle_params_prompt_text_only_for_prompts() {
    assert_eq!(
        handle_dialog_params(true, Some("hi"), "prompt"),
        serde_json::json!({"accept": true, "promptText": "hi"})
    );
    // None prompt text: no promptText key even for prompts.
    assert_eq!(
        handle_dialog_params(false, None, "prompt"),
        serde_json::json!({"accept": false})
    );
    // Non-prompt dialogs ignore prompt text entirely.
    assert_eq!(
        handle_dialog_params(true, Some("hi"), "confirm"),
        serde_json::json!({"accept": true})
    );
    assert_eq!(
        handle_dialog_params(false, Some("hi"), "alert"),
        serde_json::json!({"accept": false})
    );
}

#[test]
fn bridge_prompt_text_falls_back_to_empty_for_prompts_only() {
    assert_eq!(bridge_prompt_text(Some("x"), "prompt"), "x");
    assert_eq!(bridge_prompt_text(None, "prompt"), "");
    assert_eq!(bridge_prompt_text(Some("x"), "confirm"), "");
    assert_eq!(bridge_prompt_text(None, "alert"), "");
}

#[test]
fn fetch_fulfill_params_shape_matches_upstream() {
    let dialog = PendingDialog {
        id: "d-3".to_string(),
        dialog_type: "prompt".to_string(),
        message: "name?".to_string(),
        default_prompt: String::new(),
        opened_at: 1.0,
        cdp_session_id: "s".to_string(),
        frame_id: None,
        bridge_request_id: Some("req-3".to_string()),
    };
    let params = fetch_fulfill_params("req-3", &dialog, true, Some("typed"));
    assert_eq!(params["requestId"], "req-3");
    assert_eq!(params["responseCode"], 200);
    assert_eq!(
        params["responseHeaders"],
        serde_json::json!([
            {"name": "Content-Type", "value": "application/json"},
            {"name": "Access-Control-Allow-Origin", "value": "*"},
        ])
    );
    // Body round-trips through the reference base64 decoder.
    use base64::Engine as _;
    let body = params["body"].as_str().unwrap();
    let decoded = base64::engine::general_purpose::STANDARD.decode(body).unwrap();
    let payload: Value = serde_json::from_slice(&decoded).unwrap();
    assert_eq!(
        payload,
        serde_json::json!({"accept": true, "dialog_id": "d-3", "prompt_text": "typed"})
    );
}

#[test]
fn fetch_fulfill_non_prompt_carries_empty_prompt_text() {
    let dialog = PendingDialog {
        dialog_type: "confirm".to_string(),
        bridge_request_id: Some("req-4".to_string()),
        ..pending_fixture()
    };
    let params = fetch_fulfill_params("req-4", &dialog, false, Some("ignored"));
    use base64::Engine as _;
    let body = params["body"].as_str().unwrap();
    let decoded = base64::engine::general_purpose::STANDARD.decode(body).unwrap();
    let payload: Value = serde_json::from_slice(&decoded).unwrap();
    assert_eq!(payload["prompt_text"], "");
    assert_eq!(payload["accept"], false);
}

#[test]
fn base64_encoder_matches_reference_vectors() {
    use base64::Engine as _;
    for input in ["", "f", "fo", "foo", "foobar", "{\"accept\":true}"] {
        let reference =
            base64::engine::general_purpose::STANDARD.encode(input.as_bytes());
        assert_eq!(base64_encode(input.as_bytes()), reference, "{input:?}");
    }
}

// ── Install bridge / events ───────────────────────────────────────────────

#[test]
fn install_bridge_calls_match_upstream_steps() {
    let calls = install_dialog_bridge_calls("session-abcdef-0123456789");
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].method, "Page.addScriptToEvaluateOnNewDocument");
    assert_eq!(calls[0].params["source"], Value::String(DIALOG_BRIDGE_SCRIPT.to_string()));
    assert_eq!(calls[0].params["runImmediately"], true);
    assert_eq!(calls[0].timeout_s, 5.0);
    assert_eq!(calls[0].what, "dialog bridge sid=session-abcdef-0");
    assert_eq!(calls[1].method, "Fetch.enable");
    assert_eq!(
        calls[1].params,
        serde_json::json!({"patterns": [{"urlPattern": DIALOG_BRIDGE_URL_PATTERN, "requestStage": "Request"}],
                           "handleAuthRequests": false})
    );
    assert_eq!(calls[1].timeout_s, 5.0);
    assert_eq!(calls[2].method, "Runtime.evaluate");
    assert_eq!(calls[2].params["expression"], Value::String(DIALOG_BRIDGE_SCRIPT.to_string()));
    assert_eq!(calls[2].timeout_s, 3.0);
}

#[test]
fn event_handler_names_match_upstream_table() {
    assert_eq!(
        EVENT_HANDLER_NAMES,
        [
            "Page.javascriptDialogOpening",
            "Page.javascriptDialogClosed",
            "Fetch.requestPaused",
        ]
    );
}

#[test]
fn clock_moves_forward() {
    assert!(now_seconds() > 0.0);
}
