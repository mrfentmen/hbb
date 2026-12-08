//! Per-chat gate for Telegram typing keep-alives.
//!
//! PARITY: `plugins/platforms/telegram/telegram_typing_gate.py` @ a6d60ed
//! (whole module, 52 LOC).
//!
//! The gate never takes the shared send+edit slot: a held slot makes the
//! stream skip its interim edits, so a typing tick that claimed one froze a
//! group's streamed preview on its first chunk.
//!
//! TRANSLATION NOTE: the upstream adapter's flood-window, outbound-slot and
//! draft/typing-budget checks are supplied by [`TypingGateContext`] (they
//! belong to their own rows); this module owns the two maps upstream keeps on
//! `adapter.__dict__`. The clock is injected in monotonic seconds, matching
//! `asyncio.get_running_loop().time()`.

use std::collections::HashMap;

/// PARITY: `TYPING_CHAT_MIN_INTERVAL_SECS`.
pub const TYPING_CHAT_MIN_INTERVAL_SECS: f64 = 2.0;

/// Adapter conditions a typing tick checks before reserving its per-chat slot.
pub trait TypingGateContext {
    /// PARITY: `adapter._send_flood_cooldown_remaining(chat_id)`. `Some(_)`
    /// blocks even when the remaining time is zero, as upstream's `is not None` does.
    fn send_flood_cooldown_remaining(&self, chat_id: &str) -> Option<f64>;

    /// PARITY: adapter._chat_outbound_slot_remaining(chat_id) > 0.
    fn chat_outbound_slot_remaining(&self, chat_id: &str) -> f64;

    /// PARITY: `claim_ai_action(adapter, chat_id)` — `0.0` reserves one
    /// draft/typing request; a non-zero value is the wait until a slot frees
    /// and reserves nothing.
    fn claim_ai_action(&self, chat_id: &str) -> f64;
}

/// State upstream stores on the adapter: transient typing cooldowns keyed by
/// the raw chat id, last tick keyed by the normalized chat id.
#[derive(Debug, Default)]
pub struct TelegramTypingGate {
    cooldown_until: HashMap<String, f64>,
    last_sent: HashMap<String, f64>,
}

impl TelegramTypingGate {
    /// Writer for the transient-failure map read by [`Self::typing_in_cooldown`]
    /// (upstream `adapter._record_typing_cooldown` stores `str(chat_id)`).
    pub fn record_typing_cooldown_until(&mut self, chat_id: &str, until: f64) {
        self.cooldown_until.insert(chat_id.to_owned(), until);
    }

    /// PARITY: `_typing_in_cooldown(adapter, chat_id)`. An expired entry is
    /// dropped, matching the bounded upstream dict.
    pub fn typing_in_cooldown(&mut self, chat_id: &str, now: f64) -> bool {
        let Some(&until) = self.cooldown_until.get(chat_id) else {
            return false;
        };
        if now < until {
            return true;
        }
        self.cooldown_until.remove(chat_id);
        false
    }

    /// PARITY: `typing_may_fire(adapter, chat_id)` — true when a typing call
    /// may go out now; reserves this chat's typing tick.
    pub fn typing_may_fire(
        &mut self,
        ctx: &dyn TypingGateContext,
        chat_id: &str,
        now: f64,
    ) -> bool {
        if self.typing_in_cooldown(chat_id, now)
            || ctx.send_flood_cooldown_remaining(chat_id).is_some()
            || ctx.chat_outbound_slot_remaining(chat_id) > 0.0
        {
            return false;
        }
        let key = normalize_telegram_chat_id(chat_id);
        let last = self.last_sent.get(&key).copied().unwrap_or(f64::NEG_INFINITY);
        if now - last < TYPING_CHAT_MIN_INTERVAL_SECS {
            return false;
        }
        if ctx.claim_ai_action(chat_id) != 0.0 {
            return false;
        }
        self.last_sent.retain(|_, t| now - *t < TYPING_CHAT_MIN_INTERVAL_SECS);
        self.last_sent.insert(key, now);
        true
    }
}

/// PARITY: `normalize_telegram_chat_id` — numeric ids become canonical int
/// text, anything else is trimmed; never fails.
fn normalize_telegram_chat_id(chat_id: &str) -> String {
    let trimmed = chat_id.trim();
    match trimmed.parse::<i128>() {
        Ok(id) => id.to_string(),
        Err(_) => trimmed.to_owned(),
    }
}
