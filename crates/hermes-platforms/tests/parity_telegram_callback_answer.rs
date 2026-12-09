//! Parity for `plugins/platforms/telegram/callback_answer.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_telegram_stale_callback.py`: a refused stale answer is reported as
//! `false` and re-posted as a chat note in the tapped card's topic; other answer errors still
//! raise. Test doubles stand in for the PTB query and the adapter control-send seam.

use std::cell::RefCell;

use hermes_platforms::callback_answer::{
    answer_callback, answer_or_note, is_stale_query_error, refuse_tap, CallbackMessage,
    CallbackQuery, ControlMessageSender, TOAST_LIMIT,
};

const STALE: &str =
    "Bad Request: Query is too old and response timeout expired or query id is invalid";
const EDIT_GONE: &str = "Bad Request: message to edit not found";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Answer {
    text: Option<String>,
    show_alert: bool,
}

struct Query {
    error: Option<String>,
    answers: RefCell<Vec<Answer>>,
    message: Option<CallbackMessage>,
}

impl Query {
    fn new(error: Option<&str>, thread_id: Option<&str>, is_topic_message: bool) -> Self {
        Self {
            error: error.map(str::to_string),
            answers: RefCell::new(Vec::new()),
            message: Some(CallbackMessage {
                chat_id: Some("12345".into()),
                message_thread_id: thread_id.map(str::to_string),
                is_topic_message,
            }),
        }
    }
}

impl CallbackQuery for Query {
    type Error = String;

    fn answer(&self, text: Option<&str>, show_alert: bool) -> Result<(), Self::Error> {
        self.answers.borrow_mut().push(Answer {
            text: text.map(str::to_string),
            show_alert,
        });
        match &self.error {
            Some(err) => Err(err.clone()),
            None => Ok(()),
        }
    }

    fn message(&self) -> Option<&CallbackMessage> {
        self.message.as_ref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ControlCall {
    chat_id: String,
    text: String,
    parse_mode: Option<String>,
    thread_id: Option<String>,
    metadata_is_none: bool,
}

struct Adapter {
    calls: RefCell<Vec<ControlCall>>,
    fail: bool,
}

impl Adapter {
    fn new() -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            fail: false,
        }
    }
}

impl ControlMessageSender for Adapter {
    type Error = String;

    fn send_control_message(
        &self,
        chat_id: &str,
        text: &str,
        parse_mode: Option<&str>,
        thread_id: Option<&str>,
        metadata: Option<&serde_json::Value>,
    ) -> Result<(), Self::Error> {
        self.calls.borrow_mut().push(ControlCall {
            chat_id: chat_id.into(),
            text: text.into(),
            parse_mode: parse_mode.map(str::to_string),
            thread_id: thread_id.map(str::to_string),
            metadata_is_none: metadata.is_none(),
        });
        if self.fail {
            return Err("send failed".into());
        }
        Ok(())
    }
}

#[test]
fn stale_wording_is_detected_but_unrelated_errors_are_not() {
    for text in [
        STALE,
        "Bad Request: Query is too old and response timeout expired",
        "Bad Request: query id is invalid",
        "Bad Request: RESPONSE TIMEOUT EXPIRED",
    ] {
        assert!(is_stale_query_error(text), "{text}");
    }
    assert!(!is_stale_query_error(EDIT_GONE));
    assert!(!is_stale_query_error("boom"));
}

#[test]
fn answer_callback_reports_whether_the_answer_landed() {
    let successful = Query::new(None, None, false);
    assert!(answer_callback(&successful, Some("hi"), false).unwrap());
    assert_eq!(
        *successful.answers.borrow(),
        vec![Answer {
            text: Some("hi".into()),
            show_alert: false
        }]
    );

    let refused = Query::new(Some(STALE), None, false);
    assert!(!answer_callback(&refused, Some("hi"), false).unwrap());
    assert_eq!(refused.answers.borrow().len(), 1);

    let bare = Query::new(None, None, false);
    assert!(answer_callback(&bare, None, true).unwrap());
    assert_eq!(
        *bare.answers.borrow(),
        vec![Answer {
            text: None,
            show_alert: false
        }]
    );
}

#[test]
fn non_stale_answer_errors_still_raise() {
    let query = Query::new(Some(EDIT_GONE), None, false);
    let adapter = Adapter::new();
    let err = answer_callback(&query, Some("hi"), false).unwrap_err();
    assert_eq!(err, EDIT_GONE);

    let err = answer_or_note(&adapter, &query, "Picker expired").unwrap_err();
    assert_eq!(err, EDIT_GONE);
    assert!(adapter.calls.borrow().is_empty());
}

#[test]
fn refused_stale_answers_are_reposted_as_a_chat_note() {
    let query = Query::new(Some(STALE), None, false);
    let adapter = Adapter::new();
    let text = "Picker expired — use /model again.";

    answer_or_note(&adapter, &query, text).unwrap();

    assert_eq!(
        *adapter.calls.borrow(),
        vec![ControlCall {
            chat_id: "12345".into(),
            text: text.into(),
            parse_mode: None,
            thread_id: None,
            metadata_is_none: true,
        }]
    );
    assert_eq!(
        *query.answers.borrow(),
        vec![Answer {
            text: Some(text.into()),
            show_alert: false
        }]
    );
}

#[test]
fn a_stale_tap_in_a_forum_topic_posts_the_note_in_that_topic() {
    let in_topic = Query::new(Some(STALE), Some("77"), true);
    let adapter = Adapter::new();

    answer_or_note(&adapter, &in_topic, "Picker expired").unwrap();

    assert_eq!(
        adapter.calls.borrow()[0].thread_id.as_deref(),
        Some("77")
    );

    for query in [
        Query::new(Some(STALE), Some("77"), false),
        Query::new(Some(STALE), None, true),
    ] {
        let adapter = Adapter::new();
        answer_or_note(&adapter, &query, "Picker expired").unwrap();
        assert_eq!(adapter.calls.borrow()[0].thread_id, None);
    }
}

#[test]
fn an_answered_tap_or_a_query_without_a_chat_posts_no_note() {
    let answered = Query::new(None, None, false);
    let adapter = Adapter::new();
    answer_or_note(&adapter, &answered, "hi").unwrap();
    assert!(adapter.calls.borrow().is_empty());

    let mut no_chat = Query::new(Some(STALE), None, false);
    no_chat.message = None;
    let adapter = Adapter::new();
    answer_or_note(&adapter, &no_chat, "hi").unwrap();
    assert!(adapter.calls.borrow().is_empty());
    assert_eq!(no_chat.answers.borrow().len(), 1, "the tap is still acked");

    let mut no_id = Query::new(Some(STALE), None, false);
    no_id.message = Some(CallbackMessage::default());
    let adapter = Adapter::new();
    answer_or_note(&adapter, &no_id, "hi").unwrap();
    assert!(adapter.calls.borrow().is_empty());
}

#[test]
fn a_failed_chat_note_is_swallowed() {
    let query = Query::new(Some(STALE), None, false);
    let mut adapter = Adapter::new();
    adapter.fail = true;

    answer_or_note(&adapter, &query, "Picker expired").unwrap();
    assert_eq!(adapter.calls.borrow().len(), 1);
}

#[test]
fn refuse_tap_alerts_only_for_a_named_requester_and_truncates_the_toast() {
    let nobody = Query::new(None, None, false);
    assert!(!refuse_tap(&nobody, None, "only X can answer").unwrap());
    assert!(!refuse_tap(&nobody, Some(""), "only X can answer").unwrap());
    assert!(nobody.answers.borrow().is_empty());

    let toast = "é".repeat(TOAST_LIMIT + 10);
    let query = Query::new(None, None, false);
    assert!(refuse_tap(&query, Some("Ada"), &toast).unwrap());
    let answer = &query.answers.borrow()[0];
    assert!(answer.show_alert);
    assert_eq!(answer.text.as_deref().unwrap().chars().count(), TOAST_LIMIT);
}

#[test]
fn refuse_tap_keeps_the_card_open_even_when_the_toast_is_stale() {
    let query = Query::new(Some(STALE), None, false);
    assert!(refuse_tap(&query, Some("Ada"), "only Ada can answer").unwrap());
    assert_eq!(query.answers.borrow().len(), 1);
}
