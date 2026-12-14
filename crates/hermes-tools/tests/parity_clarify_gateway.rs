//! Parity oracles for `approval/clarify_gateway.py` @ a6d60ed, reached via
//! the `tools/clarify_gateway.py` shim (34 LOC, generated re-export — the real
//! behavior lives in `approval/clarify_gateway.py`).
//! Mirrors `tests/approval/test_clarify_gateway.py`: register/wait/resolve,
//! text-intercept coercion, skip/cancel sentinels, session cleanup, timeout
//! resolution. Each test uses a unique session key — the registry is
//! process-global and tests run in parallel, so no test clears another's
//! state; each test retires its own session.

use std::time::Duration;

use serde_json::json;

use hermes_tools::clarify_gateway as cg;
use hermes_tools::interrupt::set_interrupt;

fn choices(items: &[&str]) -> Option<Vec<String>> {
    Some(items.iter().map(|s| s.to_string()).collect())
}

// ── register / wait / resolve ──────────────────────────────────────────

#[test]
fn button_choice_resolves_wait() {
    let id = "cg-btn-id1";
    let sess = "cg-btn-sess";
    cg::register(id, sess, "Pick one", choices(&["A", "B", "C"]), false, None);
    let handle = std::thread::spawn(move || cg::wait_for_response(id, 10.0));
    std::thread::sleep(Duration::from_millis(50));
    assert!(cg::resolve_gateway_clarify(id, "B"));
    assert_eq!(handle.join().unwrap().as_deref(), Some("B"));
    cg::clear_session(sess);
}

#[test]
fn first_resolution_wins() {
    let id = "cg-race-id";
    let sess = "cg-race-sess";
    let entry = cg::register(id, sess, "Pick one", choices(&["A", "B"]), false, None);
    assert!(!entry.resolved);
    assert!(cg::resolve_gateway_clarify(id, "A"));
    assert!(!cg::resolve_gateway_clarify(id, ""));
    assert_eq!(cg::get_pending(id), None);
    assert_eq!(cg::clear_session(sess), 0);
}

#[test]
fn get_pending_tracks_lifecycle() {
    let id = "cg-pend-id";
    let sess = "cg-pend-sess";
    let entry = cg::register(id, sess, "Pick", choices(&["A", "B"]), false, None);
    assert_eq!(cg::get_pending(id).as_ref().map(|e| &e.clarify_id), Some(&entry.clarify_id));
    assert!(cg::resolve_gateway_clarify(id, "A"));
    assert_eq!(cg::get_pending(id), None);
    assert_eq!(cg::get_pending("cg-pend-never-registered"), None);
    cg::clear_session(sess);
}

#[test]
fn open_ended_auto_awaits_text() {
    let id = "cg-open-id";
    let sess = "cg-open-sess";
    let entry = cg::register(id, sess, "Free form?", None, false, None);
    assert!(entry.awaiting_text);
    assert!(!entry.multi_select);
    let pending = cg::get_pending_for_session(sess, false).expect("open-ended is text pending");
    assert_eq!(pending.clarify_id, id);
    cg::clear_session(sess);
}

#[test]
fn include_choice_prompts_returns_multi_choice_entry() {
    let id = "cg-inc-id";
    let sess = "cg-inc-sess";
    cg::register(id, sess, "Pick", choices(&["X", "Y"]), false, None);
    assert_eq!(cg::get_pending_for_session(sess, false), None);
    let pending = cg::get_pending_for_session(sess, true).expect("choice prompt with flag");
    assert_eq!(pending.clarify_id, id);
    cg::clear_session(sess);
}

#[test]
fn multi_select_without_choices_is_ignored() {
    let sess = "cg-msopen-sess";
    let entry = cg::register("cg-msopen-id", sess, "Q?", None, true, None);
    assert!(!entry.multi_select);
    cg::clear_session(sess);
}

#[test]
fn session_index_isolation() {
    cg::register("cg-iso-a", "cg-iso-alpha", "Q?", None, false, None);
    cg::register("cg-iso-b", "cg-iso-beta", "Q?", None, false, None);
    assert_eq!(
        cg::get_pending_for_session("cg-iso-alpha", false)
            .expect("alpha pending")
            .clarify_id,
        "cg-iso-a"
    );
    assert_eq!(
        cg::get_pending_for_session("cg-iso-beta", false)
            .expect("beta pending")
            .clarify_id,
        "cg-iso-b"
    );
    cg::clear_session("cg-iso-alpha");
    cg::clear_session("cg-iso-beta");
}

// ── text intercept ordering ────────────────────────────────────────────

#[test]
fn oldest_awaiting_text_wins_fifo() {
    let sess = "cg-fifo-sess";
    cg::register("cg-fifo-first", sess, "Q1?", choices(&["A"]), false, None);
    cg::register("cg-fifo-second", sess, "Q2?", None, false, None);
    let pending = cg::get_pending_for_session(sess, false).expect("second awaits text");
    assert_eq!(pending.clarify_id, "cg-fifo-second");
    assert!(cg::mark_awaiting_text("cg-fifo-first"));
    let pending2 = cg::get_pending_for_session(sess, false).expect("both await text");
    assert_eq!(pending2.clarify_id, "cg-fifo-first");
    cg::clear_session(sess);
}

#[test]
fn text_fallback_flips_multi_choice_to_awaiting() {
    let id = "cg-tf-id";
    let sess = "cg-tf-sess";
    let entry = cg::register(id, sess, "Pick one", choices(&["A", "B", "C"]), false, None);
    assert!(!entry.awaiting_text);
    assert!(cg::mark_awaiting_text(id));
    let pending = cg::get_pending_for_session(sess, false).expect("flipped entry found");
    assert_eq!(pending.clarify_id, id);
    assert!(!cg::mark_awaiting_text("cg-tf-missing"));
    cg::clear_session(sess);
}

// ── session cleanup ────────────────────────────────────────────────────

#[test]
fn clear_session_cancels_pending_entries() {
    let id = "cg-clear-id";
    let sess = "cg-clear-sess";
    cg::register(id, sess, "Q?", choices(&["A"]), false, None);
    let handle = std::thread::spawn(move || cg::wait_for_response(id, 10.0));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(cg::clear_session(sess), 1);
    assert_eq!(handle.join().unwrap().as_deref(), Some(cg::CANCELLED));
}

#[test]
fn clear_session_preserves_resolved_response() {
    let id = "cg-keep-id";
    let sess = "cg-keep-sess";
    cg::register(id, sess, "Pick one", choices(&["A", "B"]), false, None);
    let handle = std::thread::spawn(move || cg::wait_for_response(id, 10.0));
    std::thread::sleep(Duration::from_millis(50));
    assert!(cg::resolve_gateway_clarify(id, "B"));
    assert_eq!(cg::clear_session(sess), 0);
    assert_eq!(handle.join().unwrap().as_deref(), Some("B"));
}

#[test]
fn has_pending_tracks_session() {
    let sess = "cg-has-sess";
    assert!(!cg::has_pending(sess));
    cg::register("cg-has-id", sess, "Q?", choices(&["A"]), false, None);
    assert!(cg::has_pending(sess));
    cg::clear_session(sess);
    assert!(!cg::has_pending(sess));
    assert_eq!(cg::clear_session("cg-has-missing-sess"), 0);
}

// ── wait semantics ─────────────────────────────────────────────────────

#[test]
fn wait_unknown_id_returns_none() {
    assert_eq!(cg::wait_for_response("cg-never-registered-id", 0.1), None);
}

#[test]
fn wait_timeout_expires_and_retires() {
    let id = "cg-exp-id";
    let sess = "cg-exp-sess";
    cg::register(id, sess, "Q?", choices(&["A", "B"]), false, None);
    assert_eq!(cg::wait_for_response(id, 0.2), None);
    assert_eq!(cg::get_pending(id), None);
    assert!(!cg::resolve_gateway_clarify(id, "late"));
    cg::clear_session(sess);
}

#[test]
fn zero_timeout_waits_until_resolved() {
    let id = "cg-unlim-id";
    let sess = "cg-unlim-sess";
    cg::register(id, sess, "Q?", choices(&["A", "B"]), false, None);
    let handle = std::thread::spawn(move || cg::wait_for_response(id, 0.0));
    std::thread::sleep(Duration::from_millis(300));
    assert!(cg::get_pending(id).is_some(), "unlimited wait still pending");
    assert!(cg::resolve_gateway_clarify(id, "B"));
    assert_eq!(handle.join().unwrap().as_deref(), Some("B"));
    cg::clear_session(sess);
}

#[test]
fn interrupt_withdraws_waiting_thread_as_cancelled() {
    let id = "cg-int-id";
    let sess = "cg-int-sess";
    cg::register(id, sess, "Q?", choices(&["A", "B"]), false, None);
    let (tx, rx) = std::sync::mpsc::channel::<std::thread::ThreadId>();
    let handle = std::thread::spawn(move || {
        tx.send(std::thread::current().id()).expect("send tid");
        cg::wait_for_response(id, 0.0)
    });
    let tid = rx.recv_timeout(Duration::from_secs(5)).expect("waiter started");
    std::thread::sleep(Duration::from_millis(100));
    set_interrupt(true, Some(tid));
    let result = handle.join().expect("waiter joined");
    set_interrupt(false, Some(tid));
    assert_eq!(result.as_deref(), Some(cg::CANCELLED));
    assert!(!cg::has_pending(sess));
    assert!(!cg::resolve_gateway_clarify(id, "late"));
    cg::clear_session(sess);
}

// ── coercion ───────────────────────────────────────────────────────────

#[test]
fn single_select_numeric_and_label_resolve() {
    let sess = "cg-single-sess";
    let entry = cg::register("cg-single-id", sess, "Q?", choices(&["A", "B", "C"]), false, None);
    assert_eq!(cg::coerce_text_response_detailed(&entry, "2"), (Some("B".to_string()), None));
    assert_eq!(cg::coerce_text_response_detailed(&entry, "b"), (Some("B".to_string()), None));
    cg::clear_session(sess);
}

#[test]
fn recommended_suffix_ignored_when_matching() {
    let sess = "cg-rec-sess";
    let entry = cg::register(
        "cg-rec-id",
        sess,
        "Q?",
        choices(&["Alpha (Recommended)", "Beta"]),
        false,
        None,
    );
    assert_eq!(
        cg::coerce_text_response_detailed(&entry, "alpha"),
        (Some("Alpha (Recommended)".to_string()), None)
    );
    assert_eq!(
        cg::match_label("alpha", &["Alpha (Recommended)".to_string(), "Beta".to_string()]),
        Some("Alpha (Recommended)".to_string())
    );
    cg::clear_session(sess);
}

#[test]
fn multi_select_tokens_resolve_to_json_array() {
    let sess = "cg-multi-sess";
    let entry = cg::register("cg-multi-id", sess, "Pick some", choices(&["A", "B", "C"]), true, None);
    cg::mark_awaiting_text("cg-multi-id");
    let (value, reason) = cg::coerce_text_response_detailed(&entry, "1, 1, 2");
    assert_eq!(reason, None);
    let parsed: Vec<String> = serde_json::from_str(&value.expect("coerced")).expect("json array");
    assert_eq!(parsed, vec!["A".to_string(), "B".to_string()]);
    cg::clear_session(sess);
}

#[test]
fn attempt_text_response_end_to_end_multi() {
    let id = "cg-e2e-id";
    let sess = "cg-e2e-sess";
    cg::register(id, sess, "Pick some", choices(&["A", "B", "C"]), true, None);
    cg::mark_awaiting_text(id);
    let handle = std::thread::spawn(move || cg::wait_for_response(id, 5.0));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(cg::attempt_text_response(id, "1,2"), cg::TEXT_RESOLVED);
    let raw = handle.join().expect("waiter joined").expect("response");
    let parsed: Vec<String> = serde_json::from_str(&raw).expect("json array");
    assert_eq!(parsed, vec!["A".to_string(), "B".to_string()]);
    cg::clear_session(sess);
}

#[test]
fn out_of_range_selection_keeps_clarify_armed() {
    let id = "cg-oor-id";
    let sess = "cg-oor-sess";
    let entry = cg::register(id, sess, "Pick one", choices(&["A", "B"]), false, None);
    assert!(!entry.awaiting_text);
    let (value, reason) = cg::coerce_text_response_detailed(&entry, "9");
    assert_eq!(value, None);
    assert_eq!(reason.as_deref(), Some("invalid_selection"));
    assert_eq!(cg::attempt_text_response(id, "9"), cg::TEXT_REJECTED_SELECTION);
    assert!(cg::get_pending_for_session(sess, true).is_some(), "still armed");
    assert!(cg::get_pending(id).is_some());
    cg::clear_session(sess);
}

#[test]
fn free_prose_on_choice_prompt_is_rejected_prose() {
    let id = "cg-prose-id";
    let sess = "cg-prose-sess";
    cg::register(id, sess, "Pick one", choices(&["A", "B"]), false, None);
    assert_eq!(
        cg::attempt_text_response(id, "one more unrelated thought"),
        cg::TEXT_REJECTED_PROSE
    );
    assert!(cg::get_pending(id).is_some(), "prose does not consume the prompt");
    cg::clear_session(sess);
}

#[test]
fn prose_on_awaiting_text_resolves() {
    let id = "cg-await-id";
    let sess = "cg-await-sess";
    cg::register(id, sess, "Pick one", choices(&["A", "B"]), false, None);
    cg::mark_awaiting_text(id);
    assert_eq!(
        cg::attempt_text_response(id, "one more unrelated thought"),
        cg::TEXT_RESOLVED
    );
    cg::clear_session(sess);
}

#[test]
fn multi_select_bad_tokens_are_invalid_selection() {
    let id = "cg-msbad-id";
    let sess = "cg-msbad-sess";
    cg::register(id, sess, "Pick some", choices(&["A", "B", "C"]), true, None);
    assert_eq!(cg::attempt_text_response(id, "1,99"), cg::TEXT_REJECTED_SELECTION);
    assert_eq!(cg::attempt_text_response(id, "nope,nope"), cg::TEXT_REJECTED_SELECTION);
    assert!(cg::get_pending(id).is_some(), "still armed");
    cg::clear_session(sess);
}

#[test]
fn attempt_on_unknown_id_reports_no_pending() {
    assert_eq!(cg::attempt_text_response("cg-missing-id", "1"), cg::TEXT_NO_PENDING);
}

#[test]
fn skip_word_resolves_as_skipped() {
    let open = cg::register("cg-skip-open", "cg-skip-sess-a", "Q?", None, false, None);
    assert_eq!(
        cg::coerce_text_response_detailed(&open, "SKIP"),
        (Some(cg::SKIPPED.to_string()), None)
    );
    cg::clear_session("cg-skip-sess-a");
    let id = "cg-skip-choice";
    let sess = "cg-skip-sess-b";
    let entry = cg::register(id, sess, "Pick?", choices(&["A", "B"]), false, None);
    assert_eq!(
        cg::coerce_text_response_detailed(&entry, "skip"),
        (Some(cg::SKIPPED.to_string()), None)
    );
    assert_eq!(cg::attempt_text_response(id, "skip"), cg::TEXT_RESOLVED);
    cg::clear_session(sess);
}

// ── token helpers ──────────────────────────────────────────────────────

#[test]
fn split_tokens_shapes() {
    assert_eq!(
        cg::split_tokens("1, 2"),
        Some(vec!["1".to_string(), "2".to_string()])
    );
    assert_eq!(
        cg::split_tokens("1 3"),
        Some(vec!["1".to_string(), "3".to_string()])
    );
    assert_eq!(cg::split_tokens("hello"), None);
    assert_eq!(cg::split_tokens(""), None);
    assert!(cg::is_int("  -12 "));
    assert!(!cg::is_int("1.5"));
    assert!(!cg::is_int(""));
}

#[test]
fn selection_attempt_shapes() {
    assert!(cg::selection_attempt_tokens("just some prose", None).is_none());
    assert_eq!(
        cg::selection_attempt_tokens("2", None),
        Some(vec!["2".to_string()])
    );
    assert!(cg::selection_attempt_tokens("1,2", None).is_some());
}

// ── timeout resolution ─────────────────────────────────────────────────

#[test]
fn timeout_defaults_and_legacy_key() {
    assert_eq!(cg::resolve_clarify_timeout(&json!({})), 90);
    assert_eq!(cg::resolve_clarify_timeout(&json!({"agent": {"clarify_timeout": 900}})), 900);
    assert_eq!(cg::resolve_clarify_timeout(&json!({"clarify": {"timeout": 120}})), 120);
    // Explicit legacy key wins over the agent key.
    assert_eq!(
        cg::resolve_clarify_timeout(&json!({"clarify": {"timeout": 120}, "agent": {"clarify_timeout": 900}})),
        120
    );
}

#[test]
fn timeout_non_positive_preserved_as_unlimited() {
    assert_eq!(cg::resolve_clarify_timeout(&json!({"agent": {"clarify_timeout": 0}})), 0);
    assert_eq!(cg::resolve_clarify_timeout(&json!({"clarify": {"timeout": -1}})), -1);
}

#[test]
fn timeout_non_numeric_falls_back_to_default() {
    assert_eq!(cg::resolve_clarify_timeout(&json!({"agent": {"clarify_timeout": "soon"}})), 90);
    assert_eq!(cg::resolve_clarify_timeout(&json!({"clarify": {"timeout": [1]}})), 90);
    assert_eq!(cg::get_clarify_timeout(), 90);
}
