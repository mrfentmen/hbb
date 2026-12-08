//! Inbound Telegram dice (`🎲 🎯 🏀 ⚽ 🎳 🎰`).
//!
//! PARITY: `plugins/platforms/telegram/telegram_dice.py` @ a6d60ed. A dice
//! message carries no text or media, so it needs its own intake handler:
//! authorized throws follow the group gate and reach the agent with the
//! server-rolled value in the event text; an unmentioned group throw that
//! the gate only observes keeps the same text in the observation store,
//! without starting a turn.

/// Server-rolled animated emoji carried by a Telegram dice message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dice {
    pub emoji: String,
    pub value: u8,
}

/// The update slice the handler reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiceUpdate {
    pub update_id: u64,
    pub dice: Option<Dice>,
}

/// Verdicts the adapter supplies: user authorization, the normal message
/// gate, and whether unmentioned group chatter is stored for observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiceGate {
    pub authorized: bool,
    pub proceed: bool,
    pub observe_unmentioned: bool,
}

/// Observable outcome of one dice update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiceOutcome {
    NoDice,
    Blocked,
    Dropped,
    Delivered { update_id: u64, text: String },
    Observed { update_id: u64, text: String },
}

impl DiceOutcome {
    /// Text that would be forwarded or stored, if any.
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Delivered { text, .. } | Self::Observed { text, .. } => Some(text),
            _ => None,
        }
    }
}

/// Event text upstream assigns to the dice message (no text of its own).
pub fn dice_event_text(dice: &Dice) -> String {
    format!(
        "[The user sent a Telegram dice: {} rolled {}.]",
        dice.emoji, dice.value
    )
}

pub fn handle_dice_message(update: &DiceUpdate, gate: DiceGate) -> DiceOutcome {
    let Some(dice) = update.dice.as_ref() else {
        return DiceOutcome::NoDice;
    };
    if !gate.authorized {
        return DiceOutcome::Blocked;
    }
    let text = dice_event_text(dice);
    if gate.proceed {
        return DiceOutcome::Delivered {
            update_id: update.update_id,
            text,
        };
    }
    if gate.observe_unmentioned {
        return DiceOutcome::Observed {
            update_id: update.update_id,
            text,
        };
    }
    DiceOutcome::Dropped
}
