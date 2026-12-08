//! One per-chat budget for Telegram draft frames and typing actions.
//!
//! PARITY: `plugins/platforms/telegram/telegram_draft_budget.py` @ `a6d60ed`.
//!
//! Telegram meters `sendMessageDraft` and `sendChatAction` together, per peer:
//! at most 20 calls in 5 seconds and 40 in 30 seconds. A frame or typing tick
//! that would exceed either window is skipped locally instead of being sent
//! into a FLOOD_WAIT; the next frame or the final send supersedes it. The slot
//! is claimed before the request goes out.
//!
//! Divergences: upstream reads `asyncio.get_running_loop().time()`; here the
//! caller supplies monotonic seconds on one clock. Upstream stores the state
//! on the adapter dict; here it lives in this value, whose `&mut self` claim
//! gives the same one-claim-at-a-time guarantee across concurrent topics.

use std::collections::{HashMap, VecDeque};

/// (seconds, max calls) per peer; the longest window prunes old calls.
const WINDOWS: [(f64, usize); 2] = [(5.0, 20), (30.0, 40)];
const LONGEST_WINDOW_SECS: f64 = 30.0;

/// Shared draft/typing budget, keyed by normalized Telegram chat id.
#[derive(Debug, Default)]
pub struct TelegramDraftBudget {
    calls_by_chat: HashMap<String, VecDeque<f64>>,
}

impl TelegramDraftBudget {
    /// Reserve one draft/typing request for `chat_id` at `now_secs`.
    ///
    /// Returns `0.0` when claimed, otherwise the seconds until a slot frees;
    /// nothing is reserved on a refusal.
    pub fn claim_ai_action(&mut self, chat_id: &str, now_secs: f64) -> f64 {
        let key = normalize_telegram_chat_id(chat_id);
        {
            let calls = self.calls_by_chat.entry(key).or_default();
            while calls
                .front()
                .is_some_and(|&first| now_secs - first >= LONGEST_WINDOW_SECS)
            {
                calls.pop_front();
            }

            let mut delay = 0.0;
            for &(seconds, limit) in &WINDOWS {
                if calls.len() >= limit {
                    delay = delay.max(calls[calls.len() - limit] + seconds - now_secs);
                }
            }
            if delay > 0.0 {
                return delay;
            }
            calls.push_back(now_secs);
        }

        // Bounded dict: drop chats with no recent call.
        self.calls_by_chat.retain(|_, calls| {
            calls
                .back()
                .is_some_and(|&last| now_secs - last < LONGEST_WINDOW_SECS)
        });
        0.0
    }
}

/// Bot API-compatible key: numeric ids (incl. negative and zero-padded) become
/// canonical decimal strings; anything else (e.g. `@username`) is trimmed text.
fn normalize_telegram_chat_id(chat_id: &str) -> String {
    let trimmed = chat_id.trim();
    match trimmed.parse::<i128>() {
        Ok(id) => id.to_string(),
        Err(_) => trimmed.to_string(),
    }
}
