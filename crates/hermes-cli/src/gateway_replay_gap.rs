//! After `session.replay_gap`: re-attach, settle once, never splice
//! the reply across the hole.
//!
//! PARITY: `hermes_cli/gateway_replay_gap.py` @ a6d60ed (whole
//! module). On overflow the owner retires a viewer's subscription and
//! sends one `session.replay_gap`; the turns run on. The viewer
//! re-attaches with `session.resume`. Its snapshot is taken under the
//! event-stream lock, so an admission it still lists publishes its
//! completion on the new subscription, while one it no longer lists
//! ended in the hole and only its receipt holds the reply. Live text
//! stops at the gap.

use serde_json::Value;

/// Splice marker written where live text stopped at the gap.
///
/// PARITY: `RESUMED`.
pub const RESUMED: &str = "[output resumed]";

/// `"queued"`/`"started"` (its completion follows live), or `None`
/// (it ended in the hole).
///
/// PARITY: `pending_status`.
pub fn pending_status<'a>(pending: &'a [Value], admission: &str) -> Option<&'a str> {
    pending.iter().find_map(|row| {
        if row.get("admission_id").and_then(Value::as_str) == Some(admission) {
            row.get("status").and_then(Value::as_str)
        } else {
            None
        }
    })
}

/// `Some(true)`: terminal with its reply (cancelled/failed need none);
/// `Some(false)`: still running; `None`: unreadable.
///
/// PARITY: `settled` — terminal status with a `cancelled`/`interrupted`/
/// `failed` outcome or a `result` settles; a terminal receipt with
/// neither is unreadable rather than settled.
pub fn settled(receipt: &Value) -> Option<bool> {
    if receipt.get("status").and_then(Value::as_str) != Some("terminal") {
        return Some(false);
    }
    let outcome = receipt.get("outcome").and_then(Value::as_str);
    if matches!(outcome, Some("cancelled" | "interrupted" | "failed")) || receipt.get("result").is_some() {
        Some(true)
    } else {
        None
    }
}

/// What is owed of *final* after *shown* of its segment was painted:
/// the rest of an exact prefix (ignoring the owner's leading `"\n\n"`
/// and trailing whitespace), else a marker and the whole.
///
/// PARITY: `owed_reply`. (Also lives in `hermes-acp::gateway_reply` for
/// the ACP projection; this is the gateway-row home upstream shares.)
pub fn owed_reply(shown: &str, final_text: &str) -> String {
    let head = shown.strip_prefix("\n\n").unwrap_or(shown);
    for prefix in [head, head.trim_end()] {
        if let Some(rest) = final_text.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
    format!("\n{RESUMED}\n{final_text}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pending_status_finds_first_match_or_none() {
        let pending = json!([
            {"admission_id": "a1", "status": "queued"},
            {"admission_id": "a2", "status": "started"},
        ]);
        let pending = pending.as_array().unwrap();
        assert_eq!(pending_status(pending, "a1"), Some("queued"));
        assert_eq!(pending_status(pending, "a2"), Some("started"));
        assert_eq!(pending_status(pending, "a3"), None);
        assert_eq!(pending_status(&[], "a1"), None);
    }

    #[test]
    fn settled_matrix() {
        assert_eq!(settled(&json!({"status": "running"})), Some(false));
        assert_eq!(settled(&json!({"status": "terminal", "result": "hi"})), Some(true));
        assert_eq!(settled(&json!({"status": "terminal", "outcome": "cancelled"})), Some(true));
        assert_eq!(settled(&json!({"status": "terminal", "outcome": "interrupted"})), Some(true));
        assert_eq!(settled(&json!({"status": "terminal", "outcome": "failed"})), Some(true));
        assert_eq!(settled(&json!({"status": "terminal"})), None);
        assert_eq!(settled(&json!({"status": "terminal", "outcome": "done"})), None);
        assert_eq!(settled(&json!({})), Some(false));
    }

    #[test]
    fn owed_reply_prefix_marker_and_whitespace() {
        assert_eq!(owed_reply("hel", "hello world"), "lo world");
        assert_eq!(owed_reply("\n\nhel", "hello"), "lo");
        // Trailing-whitespace-insensitive exact prefix.
        assert_eq!(owed_reply("hel  ", "hello"), "lo");
        assert_eq!(
            owed_reply("something else", "hello"),
            "\n[output resumed]\nhello"
        );
        assert_eq!(owed_reply("", "hello"), "hello");
    }
}
