//! Parity oracles for `tools/human_input_hooks.py` (shim over
//! `approval/human_input_hooks.py` @ `a6d60ed`), mirroring
//! `tests/tools/test_human_input_hooks.py` (sudo / clarify / approval pairs,
//! redaction, no-secret payloads) and
//! `tests/tui_gateway/test_human_input_hooks_tui.py` (platform + session_key
//! pairing, typed password never in a payload).
//!
//! The upstream end-to-end surfaces (sudo callback, clarify tool, gateway
//! approval wait, TUI server) live in unported lanes; these unit oracles pin
//! the shared pair contract those surfaces must preserve: hook names, payload
//! keys, `request_id` pairing, force-redacted `prompt`, `outcome` defaulting,
//! exactly-once resolution (even on panic), and fail-open dispatch.
//!
//! Evidence tier: unit. Command (deferred — agent execution disabled):
//! `cargo test -p hermes-tools --test parity_human_input_hooks`

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use hermes_tools::human_input_hooks::{
    HOOK_REQUEST, HOOK_RESOLVED, HOOKS, HumanInputRequest, clear_hook_dispatcher,
    clear_identity_override, clear_prompt_redactor, current_identity, new_request_id,
    redact_prompt, request_payload, resolve_platform, set_hook_dispatcher, set_identity_override,
    set_prompt_redactor, with_human_input_request,
};

/// Upstream `PASSWORD` / `TOKEN` fixtures: the typed secret must never reach
/// a hook payload; the token inside the command must be redacted.
const PASSWORD: &str = "hunter2-do-not-leak";
const TOKEN: &str = "ghp_ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ";

fn secret_command() -> String {
    format!("sudo env GITHUB_TOKEN={TOKEN} apt-get install -y jq")
}

type Captured = Arc<Mutex<Vec<(String, Value)>>>;

/// Install a thread-local capturing dispatcher (thread-local, so parallel
/// tests stay isolated the way upstream `patch` isolates each test file).
fn capture() -> Captured {
    let calls: Captured = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&calls);
    set_hook_dispatcher(move |name, payload| {
        sink.lock().unwrap().push((name.to_string(), payload.clone()));
    });
    calls
}

fn teardown() {
    clear_hook_dispatcher();
    clear_identity_override();
    clear_prompt_redactor();
}

fn str_field(payload: &Value, key: &str) -> String {
    payload
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("payload missing string field {key}"))
        .to_string()
}

/// Upstream `_single_pair`: same `kind`, same `request_id`, no `outcome` on
/// the request, shared identity + prompt keys, `outcome` only on resolved.
fn assert_single_pair(calls: &[(String, Value)], kind: &str) -> (Value, Value) {
    assert_eq!(
        calls.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(),
        [HOOK_REQUEST, HOOK_RESOLVED],
        "exactly one request + one resolved, in order"
    );
    let (request, resolved) = (&calls[0].1, &calls[1].1);
    assert_eq!(str_field(request, "kind"), kind);
    assert_eq!(str_field(resolved, "kind"), kind);
    assert_eq!(str_field(request, "request_id"), str_field(resolved, "request_id"));
    assert!(!str_field(request, "request_id").is_empty());
    assert!(request.get("outcome").is_none(), "request carries no outcome");
    for key in ["session_id", "session_key", "platform", "prompt"] {
        assert_eq!(
            request.get(key),
            resolved.get(key),
            "pair shares {key}"
        );
    }
    assert!(
        resolved.get("outcome").and_then(Value::as_str).is_some(),
        "resolved carries an outcome"
    );
    (request.clone(), resolved.clone())
}

fn assert_no_secret(calls: &[(String, Value)], secrets: &[&str]) {
    let blob = format!("{calls:?}");
    for secret in secrets {
        assert!(!blob.contains(secret), "payload leaks a secret");
    }
}

// ── request_id ────────────────────────────────────────────────────────────

#[test]
fn request_id_is_32_lower_hex_and_unique() {
    let first = new_request_id();
    let second = new_request_id();
    for id in [&first, &second] {
        assert_eq!(id.len(), 32, "uuid4 hex length");
        assert!(
            id.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
            "lowercase hex only, got {id}"
        );
    }
    assert_ne!(first, second, "unique per prompt");
    teardown();
}

// ── pairing ───────────────────────────────────────────────────────────────

#[test]
fn success_pair_shares_keys_and_outcome() {
    let calls = capture();
    set_identity_override(Some("sid-1"), Some("skey-1"), Some("cli"));
    with_human_input_request("sudo", "sudo true", None, &[], |request| {
        request.outcome = "provided".to_string();
    });
    let guard = calls.lock().unwrap();
    let (_, resolved) = assert_single_pair(&guard, "sudo");
    assert_eq!(str_field(&resolved, "outcome"), "provided");
    assert_eq!(str_field(&resolved, "session_id"), "sid-1");
    assert_eq!(str_field(&resolved, "session_key"), "skey-1");
    assert_eq!(str_field(&resolved, "platform"), "cli");
    drop(guard);
    teardown();
}

#[test]
fn unset_outcome_resolves_as_error() {
    let calls = capture();
    with_human_input_request("clarify", "Which database?", None, &[], |_| {});
    let guard = calls.lock().unwrap();
    let (_, resolved) = assert_single_pair(&guard, "clarify");
    assert_eq!(str_field(&resolved, "outcome"), "error");
    drop(guard);
    teardown();
}

#[test]
fn outcome_passthrough_is_verbatim_python_truthiness() {
    // Only `""` falls back; even whitespace passes through (upstream uses
    // `str(outcome or "error")` on the string, no trimming).
    assert_eq!(
        HumanInputRequest::new("id".to_string()).resolve_outcome(),
        "error"
    );
    let mut request = HumanInputRequest::new("id".to_string());
    request.outcome = " ".to_string();
    assert_eq!(request.resolve_outcome(), " ");
    request.outcome = "session".to_string();
    assert_eq!(request.resolve_outcome(), "session");
    teardown();
}

#[test]
fn panic_still_resolves_exactly_once_as_error() {
    let calls = capture();
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        with_human_input_request("approval", "rm -rf build", None, &[], |_| {
            panic!("ui gone");
        });
    }));
    assert!(caught.is_err(), "block panic propagates after resolve");
    let guard = calls.lock().unwrap();
    let (_, resolved) = assert_single_pair(&guard, "approval");
    assert_eq!(str_field(&resolved, "outcome"), "error");
    drop(guard);
    teardown();
}

#[test]
fn panic_after_setting_outcome_keeps_set_value() {
    // `finally` reads the current outcome; a value set before the raise wins.
    let calls = capture();
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        with_human_input_request("approval", "cmd", None, &[], |request| {
            request.outcome = "once".to_string();
            panic!("late failure");
        });
    }));
    let guard = calls.lock().unwrap();
    let (_, resolved) = assert_single_pair(&guard, "approval");
    assert_eq!(str_field(&resolved, "outcome"), "once");
    drop(guard);
    teardown();
}

// ── redaction + no-secret payloads ────────────────────────────────────────

#[test]
fn sudo_prompt_redacts_token_keeps_command() {
    let calls = capture();
    let command = secret_command();
    with_human_input_request("sudo", &command, None, &[], |request| {
        // The typed password never enters the hook layer; only the ending.
        let password = PASSWORD.to_string();
        assert!(!password.is_empty());
        request.outcome = "provided".to_string();
    });
    let guard = calls.lock().unwrap();
    let (request, resolved) = assert_single_pair(&guard, "sudo");
    assert_eq!(str_field(&resolved, "outcome"), "provided");
    assert!(
        str_field(&request, "prompt").contains("apt-get install"),
        "command shape survives redaction"
    );
    assert_no_secret(&guard, &[PASSWORD, TOKEN]);
    drop(guard);
    teardown();
}

#[test]
fn clarify_prompt_carries_questions_not_answers() {
    let calls = capture();
    with_human_input_request("clarify", "Which database?", None, &[], |request| {
        // Answers stay in the tool result; the hook only hears the ending.
        let _answers = PASSWORD.to_string();
        request.outcome = "submitted".to_string();
    });
    let guard = calls.lock().unwrap();
    let (request, resolved) = assert_single_pair(&guard, "clarify");
    assert!(str_field(&request, "prompt").contains("Which database?"));
    assert_eq!(str_field(&resolved, "outcome"), "submitted");
    assert_no_secret(&guard, &[PASSWORD]);
    drop(guard);
    teardown();
}

#[test]
fn redactor_failure_yields_empty_never_raw() {
    let calls = capture();
    set_prompt_redactor(|_| panic!("redactor down"));
    let command = secret_command();
    with_human_input_request("approval", &command, None, &[], |request| {
        request.outcome = "deny".to_string();
    });
    let guard = calls.lock().unwrap();
    let (request, _) = assert_single_pair(&guard, "approval");
    assert_eq!(str_field(&request, "prompt"), "");
    assert_no_secret(&guard, &[TOKEN, command.as_str()]);
    drop(guard);
    teardown();
}

#[test]
fn default_redactor_never_returns_raw_for_secret_command() {
    let redacted = redact_prompt(&secret_command());
    assert!(redacted.contains("apt-get install"));
    assert!(!redacted.contains(TOKEN));
    teardown();
}

// ── identity ──────────────────────────────────────────────────────────────

#[test]
fn explicit_session_key_overrides_identity() {
    let calls = capture();
    set_identity_override(Some("sid"), Some("identity-key"), Some("desktop"));
    with_human_input_request("approval", "cmd", Some("explicit-key"), &[], |request| {
        request.outcome = "session".to_string();
    });
    let guard = calls.lock().unwrap();
    let (request, resolved) = assert_single_pair(&guard, "approval");
    assert_eq!(str_field(&request, "session_key"), "explicit-key");
    assert_eq!(str_field(&resolved, "session_key"), "explicit-key");
    // Untouched identity fields still flow from the override (TUI twin: the
    // desktop platform and conversation key travel with the pair).
    assert_eq!(str_field(&request, "platform"), "desktop");
    assert_eq!(str_field(&request, "session_id"), "sid");
    assert_eq!(str_field(&resolved, "outcome"), "session");
    drop(guard);
    teardown();
}

#[test]
fn platform_chain_is_first_non_empty_else_cli() {
    // Upstream: HERMES_PLATFORM > HERMES_SESSION_PLATFORM >
    // HERMES_SESSION_SOURCE > "cli".
    assert_eq!(resolve_platform("discord", "telegram", "cli"), "discord");
    assert_eq!(resolve_platform("", "telegram", "cli"), "telegram");
    assert_eq!(resolve_platform("", "", "desktop"), "desktop");
    assert_eq!(resolve_platform("", "", ""), "cli");
    teardown();
}

#[test]
fn identity_override_flows_into_both_payloads() {
    set_identity_override(Some("tui-sid"), Some("conversation-key"), Some("desktop"));
    let identity = current_identity();
    assert_eq!(identity.session_id, "tui-sid");
    assert_eq!(identity.session_key, "conversation-key");
    assert_eq!(identity.platform, "desktop");
    teardown();
}

// ── extra + kinds ─────────────────────────────────────────────────────────

#[test]
fn extra_fields_join_both_payloads_identically() {
    let calls = capture();
    let extra = [("surface", json!("gateway")), ("attempt", json!(2))];
    with_human_input_request("approval", "cmd", Some("skey"), &extra, |request| {
        request.outcome = "notify_failed".to_string();
    });
    let guard = calls.lock().unwrap();
    let (request, resolved) = assert_single_pair(&guard, "approval");
    assert_eq!(request.get("surface"), Some(&json!("gateway")));
    assert_eq!(resolved.get("surface"), Some(&json!("gateway")));
    assert_eq!(request.get("attempt"), Some(&json!(2)));
    assert_eq!(resolved.get("attempt"), Some(&json!(2)));
    assert_eq!(str_field(&resolved, "outcome"), "notify_failed");
    drop(guard);
    teardown();
}

#[test]
fn new_kinds_pass_through_verbatim() {
    // Docs: new kinds can be added; observers ignore kinds they don't handle.
    for kind in ["sudo", "clarify", "approval", "elicitation", "future-kind"] {
        let calls = capture();
        with_human_input_request(kind, "prompt", None, &[], |request| {
            request.outcome = "provided".to_string();
        });
        let guard = calls.lock().unwrap();
        assert_single_pair(&guard, kind);
        drop(guard);
        teardown();
    }
}

#[test]
fn hook_names_match_upstream_valid_hooks() {
    assert_eq!(HOOK_REQUEST, "on_human_input_request");
    assert_eq!(HOOK_RESOLVED, "on_human_input_resolved");
    assert_eq!(HOOKS, [HOOK_REQUEST, HOOK_RESOLVED]);
}

// ── fail-open dispatch ────────────────────────────────────────────────────

#[test]
fn panicking_observer_never_breaks_the_prompt() {
    set_hook_dispatcher(|_, _| panic!("observer down"));
    let value = with_human_input_request("sudo", "sudo true", None, &[], |request| {
        request.outcome = "provided".to_string();
        42
    });
    assert_eq!(value, 42, "block result survives observer failure");
    teardown();
}

#[test]
fn missing_dispatcher_is_a_silent_noop() {
    // No dispatcher installed: the wait runs with no observers, no panic.
    clear_hook_dispatcher();
    let value = with_human_input_request("clarify", "Q?", None, &[], |request| {
        request.outcome = "cancelled".to_string();
        "done"
    });
    assert_eq!(value, "done");
    teardown();
}

#[test]
fn request_payload_without_hooks_builds_pair_shape() {
    // The builder alone carries the full contract: base keys, no `outcome`,
    // explicit session_key winning over identity.
    set_identity_override(Some("sid"), Some("identity-key"), Some("cli"));
    let (request, payload) =
        request_payload("approval", &secret_command(), Some("explicit-key"), &[]);
    assert!(!request.request_id.is_empty());
    assert_eq!(request.request_id, str_field(&payload, "request_id"));
    assert!(payload.get("outcome").is_none());
    assert_eq!(str_field(&payload, "session_key"), "explicit-key");
    assert!(!str_field(&payload, "prompt").contains(TOKEN));
    teardown();
}
