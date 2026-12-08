//! One policy for runtime-written notices to the author of an inbound message.
//!
//! PARITY: `gateway/bot_peer_notices.py` @ a6d60ed (`automatic_notices_allowed`,
//! lines 1-17).
//!
//! A bot peer reads every runtime notice in its chat as a new inbound turn, so
//! every automatic-notice egress asks this one rule instead of re-deriving it:
//! only a source flagged as a known bot is denied. The model's own reply is
//! unaffected.

/// PARITY: `automatic_notices_allowed` (upstream line 14-17).
///
/// `is_bot` is the source's bot flag (`SessionSource.is_bot`, a bool: the
/// platform flag or the adapter's `bot_users` opt-in). `None` models a source
/// with no such flag. Only a real `true` marks a known bot; anything else is
/// allowed, matching upstream's `getattr(source, "is_bot", False) is not True`.
pub fn automatic_notices_allowed(is_bot: Option<bool>) -> bool {
    is_bot != Some(true)
}
