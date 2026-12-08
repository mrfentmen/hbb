//! Parity tests for `plugins.platforms.telegram.telegram_clarify_binding` @ a6d60ed.
//!
//! A `cl:<id>:<idx>` tap is accepted only from the exact `(chat_id, message_id)` the clarify was
//! rendered on. Chat-level authorization cannot distinguish a deliberate tap from a callback that
//! arrived on another message, so a mismatch leaves the entry pending and answers the denial.

use hermes_platforms::telegram::{
    log_resolved, tap_matches_prompt, ClarifyCallbackQuery, ClarifyMessage, ClarifyPrompt,
};
use std::cell::{Cell, RefCell};

fn bound_prompt() -> ClarifyPrompt {
    ClarifyPrompt::from_sent(
        "sk-bind",
        &ClarifyMessage::new(Some(12_345_i64), Some(100_i64), None::<i64>),
    )
}

fn tap(
    chat_id: Option<i64>,
    message_id: Option<i64>,
    thread_id: Option<i64>,
) -> ClarifyCallbackQuery {
    ClarifyCallbackQuery::new(
        Some("cbq-1"),
        Some(ClarifyMessage::new(chat_id, message_id, thread_id)),
        Some(777_i64),
    )
}

fn no_answer(_text: &str) -> Result<(), ()> {
    Ok(())
}

#[test]
fn from_sent_normalizes_wire_ids_for_state_comparison() {
    let prompt = bound_prompt();
    assert_eq!(
        prompt,
        ClarifyPrompt {
            session_key: "sk-bind".into(),
            chat_id: Some("12345".into()),
            message_id: Some("100".into()),
            thread_id: None,
        }
    );

    let string_ids = ClarifyPrompt::from_sent(
        "sk-string",
        &ClarifyMessage::new(Some("12345"), Some("100"), Some("topic")),
    );
    assert_eq!(string_ids.chat_id.as_deref(), Some("12345"));
    assert_eq!(string_ids.message_id.as_deref(), Some("100"));
    assert_eq!(string_ids.thread_id.as_deref(), Some("topic"));
}

#[test]
fn a_tap_on_the_prompt_message_matches_without_a_denial() {
    let prompt = bound_prompt();
    let query = tap(Some(12_345), Some(100), None);
    let answers = Cell::new(0);

    let matched = tap_matches_prompt(&query, "cid-bind", &prompt, "invalid choice", |_text| {
        answers.set(answers.get() + 1);
        Ok::<(), ()>(())
    });

    assert!(matched);
    assert_eq!(answers.get(), 0);
}

#[test]
fn a_tap_from_another_message_is_denied_and_the_prompt_stays_bound() {
    let prompt = bound_prompt();
    let query = tap(Some(12_345), Some(999), None);
    let denial = RefCell::new(String::new());

    let matched = tap_matches_prompt(&query, "cid-bind", &prompt, "invalid choice", |text| {
        *denial.borrow_mut() = text.to_string();
        Ok::<(), ()>(())
    });

    assert!(!matched);
    assert_eq!(denial.borrow().as_str(), "invalid choice");
    assert_eq!(prompt.message_id.as_deref(), Some("100"));
    assert_eq!(prompt.session_key, "sk-bind");
}

#[test]
fn a_tap_from_another_chat_is_denied_once() {
    let prompt = bound_prompt();
    let query = tap(Some(67_890), Some(555), None);
    let answers = Cell::new(0);

    let matched = tap_matches_prompt(&query, "cid-bind", &prompt, "denial", |_text| {
        answers.set(answers.get() + 1);
        Ok::<(), ()>(())
    });

    assert!(!matched);
    assert_eq!(answers.get(), 1);
}

#[test]
fn thread_id_is_audit_only_not_a_gate() {
    let prompt = bound_prompt();
    let query = tap(Some(12_345), Some(100), Some(7));

    assert!(tap_matches_prompt(
        &query,
        "cid-bind",
        &prompt,
        "denial",
        no_answer
    ));
}

#[test]
fn a_prompt_without_a_bound_message_stays_answerable() {
    let unbound = ClarifyPrompt {
        session_key: "sk-unbound".into(),
        chat_id: Some("12345".into()),
        message_id: None,
        thread_id: None,
    };
    let query = tap(Some(12_345), Some(100), None);
    let answers = Cell::new(0);

    let matched = tap_matches_prompt(&query, "cid-unbound", &unbound, "denial", |_text| {
        answers.set(answers.get() + 1);
        Ok::<(), ()>(())
    });

    assert!(matched);
    assert_eq!(answers.get(), 0);
}

#[test]
fn a_failed_denial_answer_does_not_flip_the_verdict() {
    let prompt = bound_prompt();
    let query = tap(Some(12_345), Some(999), None);

    let matched = tap_matches_prompt(&query, "cid-bind", &prompt, "denial", |_text| {
        Err::<(), ()>(())
    });

    assert!(!matched);
}

#[test]
fn log_resolved_accepts_a_long_choice_and_leaves_the_prompt_untouched() {
    let prompt = bound_prompt();
    let query = tap(Some(12_345), Some(100), None);
    let choice = "x".repeat(120);

    log_resolved(&query, "cid-bind", &prompt, &choice, "Tester");

    assert_eq!(prompt.message_id.as_deref(), Some("100"));
}
