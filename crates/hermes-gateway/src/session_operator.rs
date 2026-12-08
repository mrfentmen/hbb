//! Private provenance for already-authorized local operator input.
//!
//! PARITY: `gateway/session_operator.py` @ a6d60ed — `LOCAL_INPUT_FIELDS` and
//! `is_viewer_input`. `check_local_input` stays with the session-authority
//! port: it needs `AuthorityRefusal` and `owner_identity::same_owner`, neither
//! of which exists in this crate yet.

use serde_json::Value;

/// Fields `SessionAuthority.submit` commits for a local session's input.
/// PARITY: `LOCAL_INPUT_FIELDS` (upstream lines 12-13).
pub const LOCAL_INPUT_FIELDS: [&str; 8] = [
    "text",
    "attachments_v1",
    "finite",
    "unattended",
    "surface_v1",
    "display_v1",
    "cli_turn_v1",
    "kanban_card_v1",
];

/// The only field allowed beyond [`LOCAL_INPUT_FIELDS`], committed by
/// `SessionAuthority.submit` after authorization.
const OPERATOR_FIELD: &str = "local_operator_v1";

/// True only for a row the session viewer submitted through `session.submit`.
///
/// PARITY: `is_viewer_input` (upstream lines 16-21). Producer admissions
/// (`local_automation_v1`), hosted-room tasks (`hosted:` request ids) and
/// messaging envelopes are refused.
pub fn is_viewer_input(row: &Value) -> bool {
    // Python `str(row['request_id']).startswith('hosted:')`; a non-string
    // JSON value cannot stringify to that prefix.
    if row["request_id"]
        .as_str()
        .is_some_and(|id| id.starts_with("hosted:"))
    {
        return false;
    }
    let Some(payload) = row.get("payload").and_then(Value::as_object) else {
        return false;
    };
    payload.contains_key("text")
        && payload
            .keys()
            .all(|key| LOCAL_INPUT_FIELDS.contains(&key.as_str()) || key.as_str() == OPERATOR_FIELD)
}
