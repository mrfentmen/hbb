//! Parity oracles for `approval/human_input_hooks.py` @ a6d60ed (72 LOC).
//! Mirrors the request/resolved pairing, outcome, redaction, and no-secret
//! rules exercised in `tests/tools/test_human_input_hooks.py` (sudo,
//! clarify, approval surfaces) and
//! `tests/tui_gateway/test_human_input_hooks_tui.py` (pair shares
//! `request_id`, typed password never in payloads).
//!
//! Only one test touches process-global hooks; the rest use pure builders
//! so parallel tests never observe a half-installed hook.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use hermes_tools::human_input_hooks::{
    build_request_payload, build_resolved_payload, default_identity, default_redact_prompt,
    dispatch_with, escape_hidden_for_display, new_request_id_hex, resolve_outcome,
    HumanInputIdentity, HumanInputRequest, ERROR_OUTCOME, FALLBACK_PLATFORM, HUMAN_INPUT_HOOKS,
    ON_HUMAN_INPUT_REQUEST, ON_HUMAN_INPUT_RESOLVED,
};

const TOKEN: &str = "ghp_ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ";
const PASSWORD: &str = "hunter2-do-not-leak";

fn identity() -> HumanInputIdentity {
    HumanInputIdentity {
        session_id: "sess-1".to_string(),
        session_key: "key-1".to_string(),
        platform: "cli".to_string(),
    }
}

fn extra() -> BTreeMap<String, Value> {
    let mut map = BTreeMap::new();
    map.insert("surface".to_string(), json!("cli"));
    map
}

#[test]
fn hook_names_match_upstream_valid_hooks() {
    assert_eq!(ON_HUMAN_INPUT_REQUEST, "on_human_input_request");
    assert_eq!(ON_HUMAN_INPUT_RESOLVED, "on_human_input_resolved");
    assert_eq!(
        HUMAN_INPUT_HOOKS,
        [ON_HUMAN_INPUT_REQUEST, ON_HUMAN_INPUT_RESOLVED]
    );
}

#[test]
fn request_id_is_uuid4_hex_shape() {
    let id = new_request_id_hex();
    assert_eq!(id.len(), 32);
    assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(id.chars().all(|c| !c.is_ascii_uppercase()));
    assert_ne!(new_request_id_hex(), new_request_id_hex());
}

#[test]
fn request_handle_defaults_to_empty_outcome_resolving_as_error() {
    let req = HumanInputRequest::new("abc123");
    assert_eq!(req.request_id, "abc123");
    assert_eq!(req.outcome, "");
    assert_eq!(req.resolved_outcome(), "error");
    assert_eq!(resolve_outcome(""), ERROR_OUTCOME);
}

#[test]
fn set_outcome_passes_values_through_verbatim() {
    let mut req = HumanInputRequest::new("r");
    for outcome in [
        "provided",
        "skipped",
        "timeout",
        "submitted",
        "timed_out",
        "cancelled",
        "once",
        "session",
        "deny",
        "notify_failed",
    ] {
        req.set_outcome(outcome);
        assert_eq!(req.resolved_outcome(), outcome);
        assert_eq!(resolve_outcome(outcome), outcome);
    }
    // Python truthiness: only "" is falsy; whitespace passes through.
    assert_eq!(resolve_outcome("   "), "   ");
}

#[test]
fn request_carries_no_outcome_and_resolved_adds_it() {
    let req_payload = build_request_payload(
        "sudo",
        "sudo true",
        &identity(),
        "abc123",
        None,
        extra(),
    );
    assert_eq!(req_payload.outcome, None);
    let resolved = build_resolved_payload(&req_payload, "provided");
    assert_eq!(resolved.kind, "sudo");
    assert_eq!(resolved.request_id, "abc123");
    assert_eq!(resolved.session_id, "sess-1");
    assert_eq!(resolved.session_key, "key-1");
    assert_eq!(resolved.platform, "cli");
    assert_eq!(resolved.prompt, "sudo true");
    assert_eq!(resolved.extra, extra());
    assert_eq!(resolved.outcome.as_deref(), Some("provided"));
}

#[test]
fn unset_outcome_resolves_as_error() {
    let req_payload = build_request_payload(
        "clarify",
        "Which database?",
        &identity(),
        "r1",
        None,
        BTreeMap::new(),
    );
    let resolved = build_resolved_payload(&req_payload, "");
    assert_eq!(resolved.outcome.as_deref(), Some("error"));
}

#[test]
fn session_key_override_wins_and_none_keeps_identity() {
    let overridden = build_request_payload(
        "approval",
        "rm -rf build",
        &identity(),
        "r2",
        Some("human-input-gateway"),
        BTreeMap::new(),
    );
    assert_eq!(overridden.session_key, "human-input-gateway");
    let kept = build_request_payload(
        "approval",
        "rm -rf build",
        &identity(),
        "r2",
        None,
        BTreeMap::new(),
    );
    assert_eq!(kept.session_key, "key-1");
}

#[test]
fn extra_fields_ride_both_payloads() {
    let mut fields = BTreeMap::new();
    fields.insert("pattern_key".to_string(), json!("sudo"));
    fields.insert("surface".to_string(), json!("cli"));
    let req_payload =
        build_request_payload("approval", "sudo true", &identity(), "r3", None, fields.clone());
    assert_eq!(req_payload.extra, fields);
    let resolved = build_resolved_payload(&req_payload, "once");
    assert_eq!(resolved.extra, fields);
}

#[test]
fn default_redact_removes_shaped_secrets_but_keeps_clean_text() {
    let secret_command = format!("sudo env GITHUB_TOKEN={TOKEN} apt-get install -y jq");
    let redacted = default_redact_prompt(&secret_command);
    assert!(!redacted.contains(TOKEN));
    assert!(redacted.contains("apt-get install"));
    assert_eq!(default_redact_prompt("Which database?"), "Which database?");
}

#[test]
fn hidden_controls_become_visible_and_tabs_survive() {
    assert_eq!(escape_hidden_for_display("a\x00b"), "a\\u{0}b");
    assert_eq!(escape_hidden_for_display("a\x1bb"), "a\\u{1b}b");
    assert_eq!(escape_hidden_for_display("a\tb\nc"), "a\tb\nc");
    assert_eq!(escape_hidden_for_display("Which database?"), "Which database?");
}

#[test]
fn observer_panic_is_swallowed_and_none_hook_is_noop() {
    use hermes_tools::human_input_hooks::HumanInputPayload;
    let payload = HumanInputPayload {
        kind: "sudo".to_string(),
        request_id: "r".to_string(),
        session_id: String::new(),
        session_key: String::new(),
        platform: "cli".to_string(),
        prompt: "sudo true".to_string(),
        outcome: None,
        extra: BTreeMap::new(),
    };
    let panicking: Arc<hermes_tools::human_input_hooks::InvokeHook> =
        Arc::new(|_, _| panic!("plugin crashed"));
    dispatch_with(ON_HUMAN_INPUT_REQUEST, &payload, Some(&panicking));
    dispatch_with(ON_HUMAN_INPUT_REQUEST, &payload, None);
}

#[test]
fn default_identity_falls_back_to_cli_platform() {
    let id = default_identity();
    let expected = std::env::var("HERMES_PLATFORM")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| FALLBACK_PLATFORM.to_string());
    assert_eq!(id.platform, expected);
    assert_eq!(id.session_id, "");
    assert_eq!(id.session_key, "");
}

/// Single test that touches process-global hooks (all other tests use pure
/// builders only). Covers the real begin/finish path, the `with_` closure
/// variant, panic-block error resolution, redact/identity/dispatch
/// fail-closed rules, and that typed secrets never enter a payload.
#[test]
fn global_wiring_pairs_request_and_resolved_and_fails_closed() {
    use hermes_tools::human_input_hooks::{
        begin_request, finish_request, fire, redact_prompt, resolve_identity, set_identity_hook,
        set_invoke_hook, set_redact_hook, with_human_input_request,
    };

    let captured: Arc<Mutex<Vec<(String, hermes_tools::human_input_hooks::HumanInputPayload)>>> =
        Arc::new(Mutex::new(Vec::new()));
    let capture = Arc::clone(&captured);
    set_invoke_hook(Some(Arc::new(move |name, payload| {
        capture.lock().unwrap().push((name.to_string(), payload.clone()));
    })));
    set_redact_hook(None);
    set_identity_hook(Some(Arc::new(|| HumanInputIdentity {
        session_id: "sess-g".to_string(),
        session_key: "key-g".to_string(),
        platform: "desktop".to_string(),
    })));

    // Normal block sets its outcome; prompt keeps visible text.
    let (req_payload, mut req) =
        begin_request("clarify", "Which database?", None, BTreeMap::new());
    assert_eq!(req_payload.outcome, None);
    assert_eq!(req_payload.platform, "desktop");
    req.set_outcome("submitted");
    let resolved = finish_request(&req_payload, &req);
    assert_eq!(resolved.outcome.as_deref(), Some("submitted"));

    // with_* variant: same request_id, shared fields, outcome added.
    let (answer, resolved) = with_human_input_request(
        "sudo",
        "sudo systemctl restart nginx",
        Some("human-input-conversation"),
        BTreeMap::new(),
        |req| {
            req.set_outcome("provided");
            PASSWORD.to_string()
        },
    );
    assert_eq!(answer, PASSWORD);
    assert_eq!(resolved.outcome.as_deref(), Some("provided"));
    assert_eq!(resolved.session_key, "human-input-conversation");
    assert_eq!(resolved.platform, "desktop");
    assert!(resolved.prompt.contains("systemctl restart nginx"));

    // Panicking block still resolves exactly once as error, then resumes.
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        with_human_input_request("approval", "rm -rf build", None, BTreeMap::new(), |_| {
            panic!("ui gone");
        })
    }));
    assert!(panicked.is_err());

    // Fail-closed: redact error yields "", identity panic yields empties,
    // dispatch panic never propagates.
    set_redact_hook(Some(Arc::new(|_| Err("redactor down".to_string()))));
    assert_eq!(redact_prompt("sudo true"), "");
    set_redact_hook(Some(Arc::new(|_| panic!("redactor crashed"))));
    assert_eq!(redact_prompt("sudo true"), "");
    set_redact_hook(None);
    set_identity_hook(Some(Arc::new(|| panic!("lookup down"))));
    let empty = resolve_identity();
    assert_eq!(empty.session_id, "");
    assert_eq!(empty.session_key, "");
    assert_eq!(empty.platform, "");
    set_identity_hook(None);
    set_invoke_hook(Some(Arc::new(|_, _| panic!("observer down"))));
    fire(ON_HUMAN_INPUT_REQUEST, &req_payload);

    // Pairing over everything captured above: every request has exactly one
    // resolution with the same id and shared fields, and no typed secret
    // or raw token appears in any payload.
    set_invoke_hook(None);
    let calls = captured.lock().unwrap().clone();
    let names: Vec<&str> = calls.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&ON_HUMAN_INPUT_REQUEST));
    assert!(names.contains(&ON_HUMAN_INPUT_RESOLVED));
    let mut i = 0;
    while i < calls.len() {
        assert_eq!(calls[i].0, ON_HUMAN_INPUT_REQUEST);
        assert_eq!(calls[i + 1].0, ON_HUMAN_INPUT_RESOLVED);
        let (request, resolved) = (&calls[i].1, &calls[i + 1].1);
        assert_eq!(request.request_id, resolved.request_id);
        assert_eq!(request.kind, resolved.kind);
        assert_eq!(request.session_id, resolved.session_id);
        assert_eq!(request.session_key, resolved.session_key);
        assert_eq!(request.platform, resolved.platform);
        assert_eq!(request.prompt, resolved.prompt);
        assert_eq!(request.extra, resolved.extra);
        assert_eq!(request.outcome, None);
        assert!(resolved.outcome.as_deref().is_some());
        i += 2;
    }
    let blob = format!("{calls:?}");
    assert!(!blob.contains(PASSWORD));
    assert!(!blob.contains(TOKEN));
}
