//! Inbound Telegram intake, ported from
//! `plugins/platforms/telegram/telegram_intake.py` @ `a6d60ed`.
//!
//! Business messages are the owner's chats with third parties, relayed because
//! the bot is connected as a Telegram Business chatbot. They are never a DM to
//! the bot: core drops them; a Business plugin claims them in an earlier handler.

/// Message fields of one update, by reference. Upstream identity (`is`) is
/// reference identity here: a distinct message with the same content is not a
/// Business message.
#[derive(Debug)]
pub struct UpdateRefs<'a, M> {
    pub effective_message: Option<&'a M>,
    pub message: Option<&'a M>,
    pub business_message: Option<&'a M>,
    pub edited_business_message: Option<&'a M>,
}

/// Message-like payload for normal messages and channel posts.
pub fn effective_update_message<'a, M>(update: &UpdateRefs<'a, M>) -> Option<&'a M> {
    let message = update.effective_message.or(update.message)?;
    let business = update
        .business_message
        .into_iter()
        .chain(update.edited_business_message)
        .any(|candidate| std::ptr::eq(candidate, message));
    (!business).then_some(message)
}
