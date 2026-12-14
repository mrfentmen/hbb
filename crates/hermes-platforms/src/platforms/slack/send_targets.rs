//! Slack `send_message` target syntax, ported from
//! `plugins/platforms/slack/send_targets.py` @ a6d60ed.
//!
//! PARITY: `_parse_send_target(ref) -> (chat_id, thread_id) | None`. Thread
//! targets (`<conversation>:<thread_ts>`) come first; bare conversation ids,
//! user ids, `<@U…>` mentions, and `@handles` follow in upstream order.
//! Upstream `SEND_ENTRY_KWARGS` also declares a `StandaloneSendPolicy`
//! (label `Slack`, media/captionable/empty-list-between-chunks true). That
//! declaration is consumed by the adapter entry; no Rust send-entry seam
//! carries it yet, so this module ports the parsing behavior only.

fn is_space(c: char) -> bool {
    // Python `re.\s` also matches FS/GS/RS/US (U+001C..U+001F).
    c.is_whitespace() || matches!(c, '\u{001c}' | '\u{001d}' | '\u{001e}' | '\u{001f}')
}

fn is_upper_alnum(c: char) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit()
}

fn is_id(value: &str, prefix: char) -> bool {
    value
        .strip_prefix(prefix)
        .is_some_and(|tail| tail.len() >= 8 && tail.chars().all(is_upper_alnum))
}

fn is_thread(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|c| c != ':' && !is_space(c))
}

fn is_handle(value: &str) -> bool {
    let len = value.chars().count();
    (1..=80).contains(&len)
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Parse a Slack target ref into `(chat_id, thread_id)`.
///
/// Conversation ids are `C`/`G`/`D` plus at least eight uppercase alphanumerics.
/// User ids and mentions become `user:U…` (opened as a DM by the sender);
/// `@handle` becomes `user_name:<handle>` (resolved via `users.list`).
/// Returns `None` for refs no upstream form matches.
pub fn parse_send_target(target_ref: &str) -> Option<(String, Option<String>)> {
    let value = target_ref.trim_matches(is_space);

    // Thread form before bare id; `[^\s:]+` forbids a second colon.
    if let Some((chat, thread)) = value.split_once(':') {
        let conversation = is_id(chat, 'C') || is_id(chat, 'G') || is_id(chat, 'D');
        if conversation && is_thread(thread) {
            return Some((chat.to_string(), Some(thread.to_string())));
        }
    }

    if is_id(value, 'C') || is_id(value, 'G') || is_id(value, 'D') {
        return Some((value.to_string(), None));
    }

    if is_id(value, 'U') {
        return Some((format!("user:{value}"), None));
    }

    if let Some(inner) = value
        .strip_prefix("<@")
        .and_then(|rest| rest.strip_suffix('>'))
    {
        if !inner.contains('>') {
            let (user, label) = match inner.split_once('|') {
                Some((user, label)) => (user, Some(label)),
                None => (inner, None),
            };
            if is_id(user, 'U') && label.is_none_or(|label| !label.is_empty()) {
                return Some((format!("user:{user}"), None));
            }
        }
    }

    if let Some(handle) = value.strip_prefix('@') {
        if is_handle(handle) {
            return Some((format!("user_name:{handle}"), None));
        }
    }

    None
}
