//! Parity oracles for `approval/clarify_gateway.py` @ a6d60ed, mirroring
//! `tests/approval/test_clarify_gateway.py` (register/wait/resolve, text
//! intercept, multi-select fallback, reject classification, timeout
//! resolution, unlimited wait + interrupt).
//!
//! Adapter notes: Python `entry.event.is_set()` is `entry.is_set()`;
//! `entry.awaiting_text` / `entry.response` / `entry.multi_select` are read
//! via methods/fields of the same names; the CLI-defaults test exercises the
//! resolver contract directly (CLI defaults live in another crate).

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use once_cell::sync::Lazy;
use serde_json::json;

use hermes_tools::clarify_gateway::{
    attempt_text_response, clear_session, clear_state, coerce_multi_select_text,
    coerce_text_response_detailed, get_clarify_timeout, get_pending,
    get_pending_for_session, has_pending, is_int, mark_awaiting_text, match_label,
    register, resolve_clarify_timeout, resolve_gateway_clarify, selection_attempt_tokens,
    set_config_loader, split_tokens, wait_for_response, CANCELLED, SKIPPED,
    TEXT_NO_PENDING, TEXT_REJECTED_PROSE, TEXT_REJECTED_SELECTION, TEXT_RESOLVED,
};
use hermes_tools::interrupt::set_interrupt;

static SERIAL: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

fn setup() -> std::sync::MutexGuard<'static, ()> {
    let guard = SERIAL.lock().unwrap();
    clear_state();
    set_config_loader(None);
    hermes_tools::clarify_gateway::set_prompt_authority_factory(None);
    hermes_tools::clarify_gateway::set_touch_activity_hook(None);
    set_interrupt(false, None);
    guard
}

// ── core register/wait/resolve ──────────────────────────────────────────

#[test]
fn button_choice_resolves_wait() {
    let _guard = setup();
    register("id1", "sk1", "Pick one", Some(vec!["A".into(), "B".into(), "C".into()]), false, None);
    let handle = thread::spawn(|| {
        thread::sleep(Duration::from_millis(50));
        resolve_gateway_clarify("id1", "B");
    });
    let result = wait_for_response("id1", 10.0);
    let _ = handle.join();
    assert_eq!(result.as_deref(), Some("B"));
}

#[test]
fn first_resolution_wins() {
    let _guard = setup();
    let entry = register("id-race", "sk-race", "Pick one", Some(vec!["A".into(), "B".into()]), false, None);
    assert!(resolve_gateway_clarify("id-race", "A"));
    assert!(!resolve_gateway_clarify("id-race", ""));
    assert_eq!(entry.response().as_deref(), Some("A"));
}

#[test]
fn get_pending_tracks_lifecycle() {
    let _guard = setup();
    let entry = register("id-pend", "sk-pend", "Pick", Some(vec!["A".into(), "B".into()]), false, None);
    assert!(get_pending("id-pend").map(|e| Arc::ptr_eq(&e, &entry)).unwrap_or(false));
    resolve_gateway_clarify("id-pend", "A");
    assert!(get_pending("id-pend").is_none());
    assert!(get_pending("never-registered").is_none());
}

#[test]
fn open_ended_auto_awaits_text() {
    let _guard = setup();
    let entry = register("id2", "sk2", "Free form?", None, false, None);
    assert!(entry.awaiting_text());
    let pending = get_pending_for_session("sk2", false);
    assert!(pending.is_some());
    assert_eq!(pending.unwrap().clarify_id, "id2");
}

#[test]
fn include_choice_prompts_returns_multi_choice_entry() {
    let _guard = setup();
    register("id3b", "sk3b", "Pick", Some(vec!["X".into(), "Y".into()]), false, None);
    let pending = get_pending_for_session("sk3b", true);
    assert!(pending.is_some());
    assert_eq!(pending.unwrap().clarify_id, "id3b");
}

#[test]
fn clear_session_cancels_pending_entries() {
    let _guard = setup();
    register("id7", "sk7", "Q?", Some(vec!["A".into()]), false, None);
    let handle = thread::spawn(|| wait_for_response("id7", 10.0));
    thread::sleep(Duration::from_millis(50));
    let cancelled = clear_session("sk7");
    assert_eq!(cancelled, 1);
    let result = handle.join().unwrap();
    assert_eq!(result.as_deref(), Some(CANCELLED));
}

#[test]
fn clear_session_preserves_resolved_response() {
    let _guard = setup();
    register("id-race", "sk-race", "Pick one", Some(vec!["A".into(), "B".into()]), false, None);
    let handle = thread::spawn(|| wait_for_response("id-race", 10.0));
    thread::sleep(Duration::from_millis(50));
    assert!(resolve_gateway_clarify("id-race", "B"));
    let cancelled = clear_session("sk-race");
    assert_eq!(cancelled, 0);
    let result = handle.join().unwrap();
    assert_eq!(result.as_deref(), Some("B"));
}

#[test]
fn session_index_isolation() {
    let _guard = setup();
    register("idA", "alpha", "Q?", None, false, None);
    register("idB", "beta", "Q?", None, false, None);
    let a = get_pending_for_session("alpha", false).unwrap();
    let b = get_pending_for_session("beta", false).unwrap();
    assert_eq!(a.clarify_id, "idA");
    assert_eq!(b.clarify_id, "idB");
}

// ── gateway text intercept ──────────────────────────────────────────────

#[test]
fn get_pending_for_session_returns_oldest_text_awaiting() {
    let _guard = setup();
    register("first", "sk", "Q1?", Some(vec!["A".into()]), false, None);
    register("second", "sk", "Q2?", None, false, None);
    let pending = get_pending_for_session("sk", false).unwrap();
    assert_eq!(pending.clarify_id, "second");
    mark_awaiting_text("first");
    let pending2 = get_pending_for_session("sk", false).unwrap();
    assert_eq!(pending2.clarify_id, "first");
}

#[test]
fn text_fallback_enables_awaiting_text_for_multi_choice() {
    let _guard = setup();
    let entry = register("id-tf", "sk-tf", "Pick one", Some(vec!["A".into(), "B".into(), "C".into()]), false, None);
    assert!(!entry.awaiting_text());
    assert!(mark_awaiting_text("id-tf"));
    let pending = get_pending_for_session("sk-tf", false).unwrap();
    assert_eq!(pending.clarify_id, "id-tf");
    clear_session("sk-tf");
}

// ── coverage gaps ───────────────────────────────────────────────────────

#[test]
fn wait_for_response_unknown_id_returns_none() {
    let _guard = setup();
    assert!(wait_for_response("nonexistent-id", 0.1).is_none());
}

#[test]
fn get_clarify_timeout_exception_returns_default() {
    let _guard = setup();
    set_config_loader(Some(Arc::new(|| -> Option<serde_json::Value> { panic!("boom") })));
    assert_eq!(get_clarify_timeout(), 90);
    set_config_loader(None);
}

// ── timeout resolution ──────────────────────────────────────────────────

#[test]
fn cli_defaults_do_not_shadow_agent_clarify_timeout() {
    let _guard = setup();
    // The classic CLI builds defaults with no legacy `clarify.timeout` set;
    // the resolver contract is tested here (CLI defaults live elsewhere).
    let defaults = json!({"clarify": {"timeout": null}});
    assert_eq!(resolve_clarify_timeout(&defaults), 90);
    let mut merged = defaults;
    merged["agent"] = json!({"clarify_timeout": 900});
    assert_eq!(resolve_clarify_timeout(&merged), 900);
}

#[test]
fn non_positive_preserved_as_unlimited_sentinel() {
    let _guard = setup();
    assert_eq!(resolve_clarify_timeout(&json!({"agent": {"clarify_timeout": 0}})), 0);
    assert_eq!(resolve_clarify_timeout(&json!({"clarify": {"timeout": -1}})), -1);
}

// ── unlimited wait ──────────────────────────────────────────────────────

#[test]
fn zero_timeout_waits_until_resolved() {
    let _guard = setup();
    register("u1", "sk", "Q?", Some(vec!["A".into(), "B".into()]), false, None);
    let handle = thread::spawn(|| wait_for_response("u1", 0.0));
    thread::sleep(Duration::from_millis(300));
    // An unlimited wait cannot finish while nothing resolves it.
    // `is_finished` is the stable equivalent of `is_alive` negation.
    assert!(!handle.is_finished());
    resolve_gateway_clarify("u1", "B");
    let result = handle.join().unwrap();
    assert_eq!(result.as_deref(), Some("B"));
}

#[test]
fn interrupt_on_waiting_thread_withdraws_unlimited_wait() {
    let _guard = setup();
    register("u2", "sk", "Q?", Some(vec!["A".into(), "B".into()]), false, None);
    let (tx, rx) = std::sync::mpsc::channel::<std::thread::ThreadId>();
    let handle = thread::spawn(move || {
        tx.send(thread::current().id()).unwrap();
        wait_for_response("u2", 0.0)
    });
    let tid = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    thread::sleep(Duration::from_millis(50));
    set_interrupt(true, Some(tid));
    let result = handle.join().unwrap();
    set_interrupt(false, Some(tid));
    assert_eq!(result.as_deref(), Some(CANCELLED));
    assert!(!has_pending("sk"));
    assert!(!resolve_gateway_clarify("u2", "late"));
}

// ── multi-select text fallback ──────────────────────────────────────────

fn register_multi(cid: &str) -> Arc<hermes_tools::clarify_gateway::ClarifyEntry> {
    let entry = register(cid, "sk", "Pick some", Some(vec!["A".into(), "B".into(), "C".into()]), true, None);
    mark_awaiting_text(cid);
    entry
}

#[test]
fn multi_select_without_choices_is_ignored() {
    let _guard = setup();
    let entry = register("s2", "sk", "Q?", None, true, None);
    assert!(!entry.multi_select);
}

#[test]
fn duplicate_selections_deduped() {
    let _guard = setup();
    let entry = register_multi("m1");
    let (coerced, _) = coerce_text_response_detailed(&entry, "1, 1, 2");
    let parsed: Vec<String> = serde_json::from_str(coerced.unwrap().as_str()).unwrap();
    assert_eq!(parsed, vec!["A".to_string(), "B".to_string()]);
}

#[test]
fn resolve_text_response_end_to_end() {
    let _guard = setup();
    register_multi("m3");
    let handle = thread::spawn(|| wait_for_response("m3", 5.0));
    thread::sleep(Duration::from_millis(50));
    assert_eq!(attempt_text_response("m3", "1,2"), TEXT_RESOLVED);
    let result = handle.join().unwrap().unwrap();
    let parsed: Vec<String> = serde_json::from_str(result.as_str()).unwrap();
    assert_eq!(parsed, vec!["A".to_string(), "B".to_string()]);
}

#[test]
fn single_select_regression_numeric() {
    let _guard = setup();
    let entry = register("s3", "sk", "Q?", Some(vec!["A".into(), "B".into(), "C".into()]), false, None);
    assert_eq!(coerce_text_response_detailed(&entry, "2"), (Some("B".to_string()), None));
}

#[test]
fn single_select_regression_label() {
    let _guard = setup();
    let entry = register("s4", "sk", "Q?", Some(vec!["A".into(), "B".into()]), false, None);
    assert_eq!(coerce_text_response_detailed(&entry, "b"), (Some("B".to_string()), None));
}

// ── native reject classification ────────────────────────────────────────

#[test]
fn multi_select_out_of_range_is_invalid_selection() {
    let _guard = setup();
    let entry = register("ms-oor", "sk-ms", "Pick some", Some(vec!["A".into(), "B".into(), "C".into()]), true, None);
    assert!(!entry.awaiting_text());
    assert_eq!(
        coerce_text_response_detailed(&entry, "99"),
        (None, Some("invalid_selection".to_string()))
    );
    assert_eq!(attempt_text_response("ms-oor", "99"), TEXT_REJECTED_SELECTION);
    let pending = get_pending_for_session("sk-ms", true).unwrap();
    assert!(!pending.is_set());
}

#[test]
fn multi_select_bad_comma_list_is_invalid_selection() {
    let _guard = setup();
    let entry = register("ms-bad", "sk-ms2", "Pick some", Some(vec!["A".into(), "B".into(), "C".into()]), true, None);
    assert_eq!(
        coerce_text_response_detailed(&entry, "1,99"),
        (None, Some("invalid_selection".to_string()))
    );
    assert_eq!(attempt_text_response("ms-bad", "nope,nope"), TEXT_REJECTED_SELECTION);
    let pending = get_pending_for_session("sk-ms2", true).unwrap();
    assert!(!pending.is_set());
}

#[test]
fn multi_select_free_prose_is_rejected_prose() {
    let _guard = setup();
    let entry = register("ms-prose", "sk-ms3", "Pick some", Some(vec!["A".into(), "B".into()]), true, None);
    assert_eq!(
        coerce_text_response_detailed(&entry, "just checking the visual UI, no need to pass any data"),
        (None, Some("prose".to_string()))
    );
    assert_eq!(
        attempt_text_response("ms-prose", "just checking the visual UI, no need to pass any data"),
        TEXT_REJECTED_PROSE
    );
}

#[test]
fn single_select_out_of_range_is_invalid_selection() {
    let _guard = setup();
    let entry = register("ss-oor", "sk-ss", "Pick one", Some(vec!["A".into(), "B".into()]), false, None);
    assert_eq!(
        coerce_text_response_detailed(&entry, "9"),
        (None, Some("invalid_selection".to_string()))
    );
    assert_eq!(attempt_text_response("ss-oor", "9"), TEXT_REJECTED_SELECTION);
}

#[test]
fn single_select_prose_is_rejected_prose() {
    let _guard = setup();
    let entry = register("ss-prose", "sk-ss2", "Pick one", Some(vec!["A".into(), "B".into()]), false, None);
    assert_eq!(
        coerce_text_response_detailed(&entry, "one more unrelated thought"),
        (None, Some("prose".to_string()))
    );
    assert_eq!(
        attempt_text_response("ss-prose", "one more unrelated thought"),
        TEXT_REJECTED_PROSE
    );
}

// ── pure helpers (upstream branches) ────────────────────────────────────

#[test]
fn split_tokens_comma_and_numeric_space() {
    let _guard = setup();
    assert_eq!(split_tokens("1, 2"), Some(vec!["1".to_string(), "2".to_string()]));
    assert_eq!(split_tokens("1 3"), Some(vec!["1".to_string(), "3".to_string()]));
    assert!(split_tokens("hello world").is_none());
    assert!(split_tokens("").is_none());
}

#[test]
fn selection_attempt_tokens_prose_is_none() {
    let _guard = setup();
    assert!(selection_attempt_tokens("just checking the UI", None).is_none());
    assert!(selection_attempt_tokens("", None).is_none());
}

#[test]
fn is_int_and_match_label() {
    let _guard = setup();
    assert!(is_int("9"));
    assert!(is_int("-2"));
    assert!(!is_int("nope"));
    assert_eq!(
        match_label("b", &["A".to_string(), "B".to_string()]),
        Some("B".to_string())
    );
    assert_eq!(match_label("zzz", &["A".to_string()]), None);
}

#[test]
fn skipped_and_no_pending_outcomes() {
    let _guard = setup();
    let open = register("skp", "skp", "Free?", None, false, None);
    let (value, _) = coerce_text_response_detailed(&open, "skip");
    assert_eq!(value.as_deref(), Some(SKIPPED));
    assert_eq!(attempt_text_response("missing", "hi"), TEXT_NO_PENDING);
    assert_eq!(coerce_multi_select_text(&open, ""), None);
}
