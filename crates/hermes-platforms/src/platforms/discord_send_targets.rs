//! Discord `send_message` declarations @ `a6d60ed` (whole upstream module
//! `plugins/platforms/discord/send_targets.py`): the native target syntax and
//! the standalone-send policy the platform entry contributes.
//!
//! Upstream's generic id rules and channel-directory resolution live in the
//! outbound resolver, not here: `None` means "this module does not claim the
//! ref", not "the target is invalid".

/// Explicit Discord target: channel snowflake plus optional thread snowflake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendTarget<'a> {
    pub channel_id: &'a str,
    pub thread_id: Option<&'a str>,
}

/// Upstream `_SEND_TARGET_RE`: `^\s*(-?\d+)(?::(\d+))?\s*$`, full match.
/// Digits are ASCII snowflakes; surrounding whitespace is not part of the id.
pub fn parse_send_target(target_ref: &str) -> Option<SendTarget<'_>> {
    let trimmed = target_ref.trim();
    let (channel_id, thread_id) = match trimmed.split_once(':') {
        Some((channel, thread)) => (channel, Some(thread)),
        None => (trimmed, None),
    };
    let digits = channel_id.strip_prefix('-').unwrap_or(channel_id);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if thread_id.is_some_and(|thread| {
        thread.is_empty() || !thread.bytes().all(|b| b.is_ascii_digit())
    }) {
        return None;
    }
    Some(SendTarget {
        channel_id,
        thread_id,
    })
}

/// The upstream `StandaloneSendPolicy` value fields, including the defaults
/// this platform does not opt into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StandaloneSendPolicy {
    pub label: &'static str,
    pub media: bool,
    pub all_sends: bool,
    pub sends_while_disabled: bool,
    pub captionable: bool,
    pub empty_list_between_chunks: bool,
    pub forward_force_document: bool,
    pub mentions: bool,
    pub text_direct: bool,
    pub reply_file_over: u32,
    pub media_via_adapter: bool,
}

/// Upstream `SEND_ENTRY_KWARGS["standalone_send"]`.
pub const STANDALONE_SEND: StandaloneSendPolicy = StandaloneSendPolicy {
    label: "Discord",
    media: true,
    all_sends: true,
    sends_while_disabled: false,
    captionable: true,
    empty_list_between_chunks: true,
    forward_force_document: false,
    mentions: false,
    text_direct: false,
    reply_file_over: 8,
    media_via_adapter: false,
};
