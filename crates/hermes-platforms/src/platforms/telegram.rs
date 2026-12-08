//! Telegram platform package entry (P4).
//!
//! PARITY: `plugins/platforms/telegram/__init__.py` @ 5d59366 (whole module):
//! `from .adapter import register` + `__all__ = ["register"]`. Values are
//! independent literals from the adapter's `register()`.
//! Adapter body is a separate missing row; `register` records the entry
//! contract only.

use crate::{PlatformRegistration, PluginCtx};

/// Upstream `register_platform(name="telegram", …)`.
pub const PLATFORM_NAME: &str = "telegram";

// PARITY: `register(ctx)` entry point.
/// Package entry point — registers Telegram with the plugin system.
pub fn register(ctx: &dyn PluginCtx) {
    ctx.register_platform(PlatformRegistration {
        name: PLATFORM_NAME.to_string(),
        label: "Telegram".to_string(),
        required_env: vec!["TELEGRAM_BOT_TOKEN".to_string()],
        install_hint: "Run `hermes setup` to install Telegram support.".to_string(),
    });
}

/// Inbound Telegram dice (P4).
///
/// PARITY: `plugins/platforms/telegram/telegram_dice.py` @ a6d60ed (28 LOC)
/// and `tests/gateway/test_telegram_dice.py` @ a6d60ed. Keeps the upstream
/// gate order and short circuits, the exact dice sentence, the TEXT event,
/// and the observe-without-a-turn path that preserves the roll.
///
/// Divergence: upstream awaits the adapter's gates and `handle_message`; this
/// crate does not own the gateway adapter, so those calls are a synchronous
/// [`DiceAdapter`] seam implemented by the real caller. No environment read
/// or network access happens here.
pub mod telegram_dice {
    /// Upstream `MessageType.TEXT` for the dice event.
    pub const MESSAGE_TYPE: &str = "TEXT";

    /// `msg.dice`: the animated emoji and its server-rolled value.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Dice {
        pub emoji: String,
        pub value: i64,
    }

    /// Sender fields the observe tag reads.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Sender {
        pub id: String,
        pub display_name: String,
    }

    /// Message fields the handler and the adapter gates read.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Message {
        pub dice: Option<Dice>,
        pub sender: Option<Sender>,
        pub message_id: Option<String>,
        pub chat_id: String,
        pub chat_type: String,
    }

    /// `update.message` / `update.effective_message` and the update id.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Update {
        pub update_id: u64,
        pub message: Option<Message>,
        pub effective_message: Option<Message>,
    }

    /// Upstream `effective_update_message`: prefer the effective message,
    /// fall back to the plain one.
    pub fn effective_update_message(update: &Update) -> Option<&Message> {
        update.effective_message.as_ref().or(update.message.as_ref())
    }

    /// Event source built from the inbound message.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct EventSource {
        pub chat_id: String,
        pub chat_type: String,
        pub user_id: Option<String>,
        pub user_name: Option<String>,
    }

    /// The event whose text the handler rewrites.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct MessageEvent {
        pub text: String,
        pub message_type: &'static str,
        pub update_id: u64,
        pub message_id: Option<String>,
        pub source: EventSource,
    }

    /// One transcript row written by the observe path.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ObservedMessage {
        pub content: String,
        pub observed: bool,
        pub message_id: Option<String>,
    }

    /// Upstream `tag_safe_display_name` plus
    /// `_telegram_group_observe_attributed_text`: collapse the sender name
    /// to one line, drop tag delimiters, then tag the event text.
    pub fn attributed_text(event: &MessageEvent) -> String {
        let user_id = event.source.user_id.as_deref().unwrap_or("unknown");
        let name = event.source.user_name.as_deref().unwrap_or(user_id);
        let one_line: String = name
            .chars()
            .map(|ch| if ch.is_control() { ' ' } else { ch })
            .collect();
        let safe: String = one_line
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .filter(|&ch| !matches!(ch, '[' | ']' | '|'))
            .collect();
        format!("[{safe}|{user_id}]\n{}", event.text)
    }

    /// Upstream `_build_message_event`: a dice message carries no text, so
    /// the handler overwrites `text` after construction.
    pub fn build_message_event(message: &Message, update_id: u64) -> MessageEvent {
        MessageEvent {
            text: String::new(),
            message_type: MESSAGE_TYPE,
            update_id,
            message_id: message.message_id.clone(),
            source: EventSource {
                chat_id: message.chat_id.clone(),
                chat_type: message.chat_type.clone(),
                user_id: message.sender.as_ref().map(|s| s.id.clone()),
                user_name: message.sender.as_ref().map(|s| s.display_name.clone()),
            },
        }
    }

    /// The owner's gates and sinks, called in upstream order. Implement over
    /// the real adapter; the crate's tests use a local in-test double.
    pub trait DiceAdapter {
        fn is_user_authorized_from_message(&self, message: &Message) -> bool;
        fn log_blocked_user(&self, message: &Message);
        fn should_process_message(&self, message: &Message) -> bool;
        fn should_observe_unmentioned_group_message(&self, message: &Message) -> bool;
        fn apply_telegram_group_observe_attribution(&self, event: MessageEvent) -> MessageEvent;
        fn observe_unmentioned_group_message(&self, message: &Message, event: &MessageEvent);
        fn handle_message(&self, event: MessageEvent);
    }

    /// Upstream `handle_dice_message`: drop without dice, authorization or
    /// either gate; otherwise dispatch the attributed TEXT event, or keep
    /// the roll as observed context without a turn.
    pub fn handle_dice_message<A: DiceAdapter>(adapter: &A, update: &Update) {
        let Some(message) = effective_update_message(update) else {
            return;
        };
        let Some(dice) = message.dice.as_ref() else {
            return;
        };
        if !adapter.is_user_authorized_from_message(message) {
            adapter.log_blocked_user(message);
            return;
        }
        let proceed = adapter.should_process_message(message);
        if !proceed && !adapter.should_observe_unmentioned_group_message(message) {
            return;
        }
        let mut event = build_message_event(message, update.update_id);
        event.text = format!(
            "[The user sent a Telegram dice: {} rolled {}.]",
            dice.emoji, dice.value
        );
        if !proceed {
            adapter.observe_unmentioned_group_message(message, &event);
            return;
        }
        adapter.handle_message(adapter.apply_telegram_group_observe_attribution(event));
    }
}
