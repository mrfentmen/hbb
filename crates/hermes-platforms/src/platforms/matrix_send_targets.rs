//! Matrix `send_message` target syntax (upstream `plugins/platforms/matrix/send_targets.py`).
//!
//! PARITY: the entry's `target_ref_syntax_fn` claims only the thread form
//! `<room>:$<event_id>`. The split is from the RIGHT because Matrix room ids
//! contain `:`. Every other ref returns `None`: bare `!room`/`@user` fall
//! through to the generic id rules, aliases to directory resolution.

/// Upstream `_parse_send_target`: `(chat_id, thread_id)` for an explicit
/// `<room>:$<event_id>` ref, `None` otherwise.
pub fn parse_send_target(ref_str: &str) -> Option<(String, String)> {
    let trimmed = ref_str.trim();
    let split_idx = trimmed.rfind(":$")?;
    if split_idx == 0 {
        return None;
    }
    Some((
        trimmed[..split_idx].to_string(),
        trimmed[split_idx + 1..].to_string(),
    ))
}
