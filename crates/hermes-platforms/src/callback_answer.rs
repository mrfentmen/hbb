//! Callback-query answers that survive a tap on an expired Telegram card.
//!
//! PARITY: `plugins/platforms/telegram/callback_answer.py` @ `a6d60ed`.
//! Telegram refuses `answerCallbackQuery` once the query is too old, so a stale toast is reported
//! as `false` instead of raising out of the button handler. [`answer_or_note`] re-posts the toast
//! as a normal control message in the tapped card's chat and forum topic; every other answer
//! error still propagates.
//!
//! Divergences: upstream is async and narrows a phrase match to PTB's `BadRequest` when that
//! library is importable. This crate has no PTB: the query seam hands the helpers an error and
//! detection reads its text. `gateway.approval_actor.refusal_text` belongs to the gateway lane,
//! so [`refuse_tap`] takes the already-localized text and only does the toast truncation. Debug
//! logging for refused answers and failed chat notes stays with the host.

use std::fmt::Display;

/// Telegram truncates `answerCallbackQuery` text at 200 chars.
pub const TOAST_LIMIT: usize = 200;

/// Wording Telegram uses when the callback query has expired.
const STALE_QUERY_PHRASES: [&str; 3] = [
    "query is too old",
    "query id is invalid",
    "response timeout expired",
];

/// True when the error text is Telegram refusing an answer because the query expired.
pub fn is_stale_query_error(error: &str) -> bool {
    let text = error.to_lowercase();
    STALE_QUERY_PHRASES
        .iter()
        .any(|phrase| text.contains(phrase))
}

/// The callback-query surface the answer helpers touch. A bare `answer()` carries no text.
pub trait CallbackQuery {
    type Error: Display;

    /// Upstream `query.answer(text=..., show_alert=...)`.
    fn answer(&self, text: Option<&str>, show_alert: bool) -> Result<(), Self::Error>;

    /// Upstream `query.message`, used only when the toast could not land.
    fn message(&self) -> Option<&CallbackMessage>;
}

/// Observable subset of PTB's `query.message` used for the fallback chat note.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CallbackMessage {
    /// Upstream `message.chat_id`, stringified for the control send.
    pub chat_id: Option<String>,
    /// Upstream `message.message_thread_id`, stringified only for a topic message.
    pub message_thread_id: Option<String>,
    /// Upstream `message.is_topic_message`.
    pub is_topic_message: bool,
}

/// Adapter seam for upstream `adapter._send_control_message(..., parse_mode=None, metadata=None)`.
pub trait ControlMessageSender {
    type Error;

    fn send_control_message(
        &self,
        chat_id: &str,
        text: &str,
        parse_mode: Option<&str>,
        thread_id: Option<&str>,
        metadata: Option<&serde_json::Value>,
    ) -> Result<(), Self::Error>;
}

/// Ack a button tap; `false` when Telegram refused it because the query expired.
pub fn answer_callback<Q: CallbackQuery>(
    query: &Q,
    text: Option<&str>,
    show_alert: bool,
) -> Result<bool, Q::Error> {
    match query.answer(text, show_alert && text.is_some()) {
        Ok(()) => Ok(true),
        Err(err) if is_stale_query_error(&err.to_string()) => Ok(false),
        Err(err) => Err(err),
    }
}

/// Answer an expired-menu tap; when the toast was refused, post *text* as a normal message in the
/// tapped card's chat and forum topic. A failed chat note is logged at debug level upstream and is
/// not an error here; a non-stale answer error still propagates.
pub fn answer_or_note<Q: CallbackQuery, A: ControlMessageSender>(
    adapter: &A,
    query: &Q,
    text: &str,
) -> Result<(), Q::Error> {
    let answered = answer_callback(query, Some(text), false)?;
    let Some(message) = query.message() else {
        return Ok(());
    };
    let Some(chat_id) = message.chat_id.as_deref() else {
        return Ok(());
    };
    if answered {
        return Ok(());
    }
    let in_topic = message.message_thread_id.is_some() && message.is_topic_message;
    let thread_id = if in_topic {
        message.message_thread_id.as_deref()
    } else {
        None
    };
    let _ = adapter.send_control_message(chat_id, text, None, thread_id, None);
    Ok(())
}

/// Answer a tap on someone else's prompt with the localized "only X can answer" alert, leaving the
/// card open for its requester. An absent requester is not refused.
pub fn refuse_tap<Q: CallbackQuery>(
    query: &Q,
    requester: Option<&str>,
    refusal_text: &str,
) -> Result<bool, Q::Error> {
    if requester.is_none_or(|name| name.is_empty()) {
        return Ok(false);
    }
    let toast: String = refusal_text.chars().take(TOAST_LIMIT).collect();
    answer_callback(query, Some(&toast), true)?;
    Ok(true)
}
