//! After `session.replay_gap`: re-attach, settle once, never splice the reply
//! across the hole.
//!
//! PARITY: `hermes_cli/gateway_replay_gap.py` @ a6d60ed. PORT SEAM: receipt
//! and pending rows arrive as borrowed `serde_json::Value`; statuses are
//! returned only when they are strings.

use serde_json::Value;

/// Marker prefixed to a reply that cannot be spliced onto the shown prefix.
pub const RESUMED: &str = "[output resumed]";

/// `queued`/`started` (its completion follows live), or `None` (it ended in
/// the hole).
pub fn pending_status(pending: Option<&[Value]>, admission: &str) -> Option<String> {
    pending?
        .iter()
        .find(|row| row.get("admission_id").and_then(Value::as_str) == Some(admission))
        .and_then(|row| row.get("status"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// `Some(true)`: terminal with its reply (cancelled/failed need none);
/// `Some(false)`: still running; `None`: unreadable.
pub fn settled(receipt: &Value) -> Option<bool> {
    if receipt.get("status").and_then(Value::as_str) != Some("terminal") {
        return Some(false);
    }
    let outcome = receipt.get("outcome").and_then(Value::as_str);
    if matches!(outcome, Some("cancelled" | "interrupted" | "failed"))
        || receipt.get("result").is_some()
    {
        Some(true)
    } else {
        None
    }
}

/// What is owed of `final` after `shown` of its segment was painted: the rest
/// of an exact prefix (ignoring the owner's leading `"\n\n"` and trailing
/// whitespace), else a marker and the whole.
pub fn owed_reply(shown: &str, final_text: &str) -> String {
    let head = shown.strip_prefix("\n\n").unwrap_or(shown);
    for prefix in [head, head.trim_end()] {
        if let Some(rest) = final_text.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
    format!("\n{RESUMED}\n{final_text}")
}
