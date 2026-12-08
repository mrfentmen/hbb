//! Parity for `plugins.platforms.telegram.telegram_flood_window` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_telegram_draft_delete_flood_window.py` and
//! `tests/gateway/test_telegram_flood_window_delete_waits.py`: a 429 arms the
//! chat's window, draft frames skip it, deletes wait it out or defer past the
//! inline cap, and a window extended mid-wait is re-checked, never slept inline.
//!
//! Checks deferred to CI (agent execution disabled per RULES §0.1).

use std::cell::RefCell;
use std::collections::VecDeque;

use hermes_platforms::telegram_flood_window::{
    chat_id_value, delete_message, delete_message_confirmed, delete_outside_flood_window,
    fit_prefix, flood_wait_seconds, note_flood, send_draft, skipped_draft, utf16_len, DeleteBot,
    DeleteDisposition, DraftBot, FloodError, FloodState, FloodWindows, FLOOD_INLINE_WAIT_CAP_SECS,
    MAX_WINDOW_WAITS,
};
use serde_json::{json, Map, Value};

#[derive(Default)]
struct FakeBot {
    connected: bool,
    supports_draft: bool,
    max_len: usize,
    plain_drafts: bool,
    rich_attempt: bool,
    rich_ok: bool,
    budget: f64,
    bad_request: bool,
    draft_outcomes: VecDeque<Result<bool, FloodError>>,
    delete_outcomes: VecDeque<Result<(), FloodError>>,
    draft_calls: Vec<Map<String, Value>>,
    delete_calls: Vec<(String, i64)>,
}

impl FakeBot {
    fn bot() -> Self {
        Self {
            connected: true,
            supports_draft: true,
            max_len: 4096,
            ..Self::default()
        }
    }
}

impl DraftBot for FakeBot {
    fn connected(&self) -> bool {
        self.connected
    }

    fn supports_message_draft(&self) -> bool {
        self.supports_draft
    }

    fn max_message_length(&self) -> usize {
        self.max_len
    }

    fn plain_drafts(&self) -> bool {
        self.plain_drafts
    }

    fn should_attempt_rich_draft(&self, _content: &str) -> bool {
        self.rich_attempt
    }

    fn rich_messages_enabled(&self) -> bool {
        false
    }

    fn rich_drafts_enabled(&self) -> bool {
        false
    }

    fn needs_rich_rendering(&self, _text: &str) -> bool {
        false
    }

    fn format_message(&self, text: &str) -> String {
        text.to_owned()
    }

    fn truncate_message(&self, content: &str, max: usize) -> String {
        fit_prefix(content, max)
    }

    fn thread_kwargs(&self, _chat_id: &str, _metadata: Option<&Value>) -> Map<String, Value> {
        Map::new()
    }

    fn claim_ai_action(&mut self, _chat_id: &str) -> f64 {
        self.budget
    }

    fn try_send_rich_draft(
        &mut self,
        _chat_id: &str,
        _draft_id: i64,
        _content: &str,
        _metadata: Option<&Value>,
    ) -> bool {
        self.rich_ok
    }

    fn send_message_draft(&mut self, kwargs: Map<String, Value>) -> Result<bool, FloodError> {
        self.draft_calls.push(kwargs);
        self.draft_outcomes.pop_front().unwrap_or(Ok(true))
    }

    fn is_bad_request_error(&self, error: &FloodError) -> bool {
        self.bad_request && error.text.contains("Bad Request")
    }
}

impl DeleteBot for FakeBot {
    fn delete_message(&mut self, chat_id: &str, message_id: i64) -> Result<(), FloodError> {
        self.delete_calls.push((chat_id.to_owned(), message_id));
        self.delete_outcomes.pop_front().unwrap_or(Ok(()))
    }
}

#[test]
fn a_retry_after_refusal_arms_only_its_own_chat() {
    let mut windows = FloodWindows::default();
    assert_eq!(
        flood_wait_seconds(&FloodError::with_retry_after(30.0)),
        Some(30.0)
    );
    assert_eq!(
        flood_wait_seconds(&FloodError::new("Flood control exceeded. Retry in 30 seconds")),
        Some(30.0)
    );
    assert_eq!(
        flood_wait_seconds(&FloodError::new("retry AFTER 1.5 seconds")),
        Some(1.5)
    );
    assert_eq!(flood_wait_seconds(&FloodError::new("no wait here")), None);
    assert_eq!(flood_wait_seconds(&FloodError::new("retry in seconds")), None);

    assert!(note_flood(
        &mut windows,
        " 4242 ",
        &FloodError::with_retry_after(0.1)
    ));
    assert_eq!(windows.remaining("4242"), Some(1.0)); // clamped to the 1s floor
    assert!(windows.remaining("+4242").is_some()); // numeric ids canonicalize
    assert!(!note_flood(
        &mut windows,
        "777",
        &FloodError::new("plain failure")
    ));
    assert_eq!(windows.remaining("777"), None);
    assert_eq!(chat_id_value("4242"), json!(4242));
    assert_eq!(chat_id_value("@channel"), json!("@channel"));
}

#[test]
fn a_refused_draft_skips_later_frames_but_not_other_chats() {
    let mut bot = FakeBot::bot();
    bot.draft_outcomes
        .push_back(Err(FloodError::with_retry_after(30.0)));
    bot.draft_outcomes.push_back(Ok(true));
    let mut windows = FloodWindows::default();

    let refused = send_draft(&mut bot, &mut windows, "4242", 7, "frame 1", None);
    assert!(refused.success);
    assert_eq!(refused.raw_response, Some(json!({"skipped": true})));
    assert_eq!(refused.retry_after, Some(30.0));

    for n in 2..=3 {
        let later = send_draft(&mut bot, &mut windows, "4242", 7, &format!("frame {n}"), None);
        assert!(later.success);
        assert_eq!(later.raw_response, Some(json!({"skipped": true})));
    }
    assert_eq!(bot.draft_calls.len(), 1); // the refusal fired nothing more

    assert!(skipped_draft(&mut windows, "4242").is_some()); // send() fails locally too
    let other = send_draft(&mut bot, &mut windows, "777", 1, "other chat", None);
    assert!(other.success);
    assert_eq!(other.raw_response, None);
    assert_eq!(bot.draft_calls.len(), 2);
}

#[test]
fn delete_waits_out_a_short_window_then_deletes() {
    let mut bot = FakeBot::bot();
    let mut state = FloodState::default();
    state.windows.record("4242", 1.0);
    let slept = RefCell::new(Vec::new());

    let outcome = delete_message(
        &mut state,
        Some(&mut bot),
        "4242",
        "55",
        false,
        |seconds, windows| {
            slept.borrow_mut().push(seconds);
            windows.advance(seconds);
        },
    );

    assert_eq!(outcome, DeleteDisposition::Done(true));
    assert_eq!(*slept.borrow(), vec![1.0]);
    assert_eq!(bot.delete_calls, vec![("4242".to_owned(), 55)]);
}

#[test]
fn a_refused_delete_arms_the_window_and_a_long_window_defers() {
    let mut bot = FakeBot::bot();
    bot.delete_outcomes
        .push_back(Err(FloodError::with_retry_after(60.0)));
    let mut state = FloodState::default();

    let refused = delete_message(&mut state, Some(&mut bot), "4242", "55", false, |_, _| {});
    assert_eq!(refused, DeleteDisposition::Done(false));
    assert!(state.windows.remaining("4242").is_some());
    assert_eq!(bot.delete_calls.len(), 1);

    let deferred = delete_message(&mut state, Some(&mut bot), "4242", "56", false, |_, _| {});
    assert_eq!(deferred, DeleteDisposition::Deferred);
    assert!(deferred.as_bool()); // a caller retry-on-False must not fire twice
    assert_eq!(bot.delete_calls.len(), 1); // caller was not parked
    assert_eq!(state.pending().len(), 1);
    state.cancel_background_tasks();
    assert!(state.pending().is_empty());
}

#[test]
fn a_window_extended_during_an_inline_wait_moves_to_the_background() {
    let mut bot = FakeBot::bot();
    let mut state = FloodState::default();
    state.windows.record("4242", 1.0);
    let slept = RefCell::new(Vec::new());

    let outcome = delete_message(
        &mut state,
        Some(&mut bot),
        "4242",
        "55",
        false,
        |seconds, windows| {
            slept.borrow_mut().push(seconds);
            windows.advance(seconds);
            windows.record("4242", 240.0); // sibling request extended it
        },
    );

    assert_eq!(outcome, DeleteDisposition::Deferred);
    assert_eq!(*slept.borrow(), vec![1.0]);
    assert!(slept.borrow()[0] <= FLOOD_INLINE_WAIT_CAP_SECS);
    assert!(bot.delete_calls.is_empty());
    assert_eq!(state.pending().len(), 1);

    let id = state.pending()[0].id;
    assert!(state.run_pending(id, &mut bot, |seconds, windows| windows.advance(seconds)));
    assert_eq!(bot.delete_calls, vec![("4242".to_owned(), 55)]);
    assert!(state.pending().is_empty());
}

#[test]
fn a_window_closing_during_the_last_allowed_wait_still_deletes() {
    let mut bot = FakeBot::bot();
    let mut state = FloodState::default();
    state.windows.record("4242", 1.0);
    let slept: RefCell<Vec<f64>> = RefCell::new(Vec::new());

    let outcome = delete_message(
        &mut state,
        Some(&mut bot),
        "4242",
        "55",
        false,
        |seconds, windows| {
            let wakes = {
                let mut seen = slept.borrow_mut();
                seen.push(seconds);
                seen.len()
            };
            windows.advance(seconds);
            if wakes <= MAX_WINDOW_WAITS {
                windows.record("4242", 1.0); // re-armed by a sibling request
            }
        },
    );

    assert_eq!(outcome, DeleteDisposition::Done(true));
    assert_eq!(slept.borrow().len(), MAX_WINDOW_WAITS + 1);
    assert_eq!(bot.delete_calls, vec![("4242".to_owned(), 55)]);
}

#[test]
fn a_confirmed_delete_never_reports_a_queued_delete_as_gone() {
    let mut bot = FakeBot::bot();
    let mut state = FloodState::default();
    state.windows.record("4242", 60.0);

    let outcome = delete_message_confirmed(&mut state, Some(&mut bot), "4242", "55", |_, _| {});

    assert_eq!(outcome, DeleteDisposition::Dropped);
    assert!(!outcome.as_bool());
    assert!(state.pending().is_empty());
    assert!(bot.delete_calls.is_empty());
}

#[test]
fn delete_outside_window_runs_the_callback_once_the_window_closes() {
    let mut windows = FloodWindows::default();
    windows.record("@channel", 1.0);
    let ran = RefCell::new(false);

    let outcome = delete_outside_flood_window(
        &mut windows,
        "@channel",
        |seconds, windows| windows.advance(seconds),
        || {
            *ran.borrow_mut() = true;
            true
        },
    );

    assert_eq!(outcome, DeleteDisposition::Done(true));
    assert!(*ran.borrow());
}

#[test]
fn draft_markdown_v2_falls_back_to_plain_and_a_spent_budget_skips_a_frame() {
    let mut bot = FakeBot::bot();
    bot.bad_request = true;
    bot.draft_outcomes
        .push_back(Err(FloodError::new("Bad Request: can't parse entities")));
    bot.draft_outcomes.push_back(Ok(true));
    let mut windows = FloodWindows::default();

    let result = send_draft(&mut bot, &mut windows, "@channel", 7, "**bold**", None);

    assert!(result.success);
    assert_eq!(bot.draft_calls.len(), 2);
    assert_eq!(bot.draft_calls[0]["chat_id"], json!("@channel"));
    assert_eq!(bot.draft_calls[0]["parse_mode"], json!("MarkdownV2"));
    assert_eq!(bot.draft_calls[1].get("parse_mode"), None);
    assert_eq!(bot.draft_calls[1]["draft_id"], json!(7));

    bot.budget = 2.5;
    let skipped = send_draft(&mut bot, &mut windows, "777", 8, "next", None);
    assert_eq!(skipped.retry_after, Some(2.5));
    assert_eq!(bot.draft_calls.len(), 2);
}

#[test]
fn draft_frames_fit_telegram_s_utf16_limit_without_splitting_a_pair() {
    assert_eq!(utf16_len("a😀"), 3);
    assert_eq!(fit_prefix("a😀b", 2), "a");
    assert_eq!(fit_prefix("a😀b", 3), "a😀");
    assert_eq!(fit_prefix("abc", 5), "abc");
}
