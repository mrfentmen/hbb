//! 'clarify.lock' on the session owner (#140400).
//!
//! PARITY: 'gateway/session_clarify_lock.py' @ a6d60ed (whole module).
//!
//! The owner sends a local viewer's clarify batch as one 'clarify' server
//! request; Ink and Desktop answer it one question at a time with
//! 'clarify.lock {request_id, question_id, answer}'. The owner had no such
//! verb, so every answer was refused as an unknown method and the turn waited
//! out 'clarify_timeout'.
//!
//! Boundaries kept separate upstream (and not duplicated here):
//! - 'gateway.session_server_requests.lock_answer' owns the process-wide
//!   open-request table, the locked answers, and settlement;
//! - 'gateway.session_server_requests.may_settle' is the single entitlement
//!   rule shared with a closing response frame (own authority,
//!   'session:respond', attached to that session).
//!
//! Both are injected by the caller; this row owns only the handler's param
//! validation, answer coercion, and result shape.

use serde_json::Value;

/// The entitlement seam: `may_settle` for one connection.
pub type SessionOk<'a> = dyn Fn(&str, &Value) -> bool + 'a;

/// `lock_answer`'s remaining-question result.
type LockRemaining = Result<Option<Vec<String>>, ()>;

/// The open-request-table seam: `lock_answer` from session_server_requests.
pub type LockAnswer<'a> = dyn Fn(&str, &str, Option<&str>, &SessionOk<'a>) -> LockRemaining + 'a;

/// The handler's only refusal. Upstream raises AuthorityRefusal('invalid_params').
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClarifyLockError {
    InvalidParams,
}

impl std::fmt::Display for ClarifyLockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid_params")
    }
}

impl std::error::Error for ClarifyLockError {}

/// Python json.dumps(value, ensure_ascii=False) with its default ', ' / ': '
/// separators — upstream uses it to encode a non-string answer.
/// Object key order follows serde_json's map order; the answer contract's
/// ordinary values (strings and choice arrays) are unaffected.
fn json_dumps(value: &Value) -> String {
    match value {
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(json_dumps).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .map(|(key, value)| {
                    format!(
                        "{}: {}",
                        serde_json::to_string(key).unwrap_or_default(),
                        json_dumps(value)
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        scalar => serde_json::to_string(scalar).unwrap_or_default(),
    }
}

/// Handle one 'clarify.lock' request.
///
/// PARITY: clarify_lock (upstream lines 22-41). lock_answer returns:
/// Ok(Some(remaining)) for a locked answer, Ok(None) when the wait has
/// already ended or the caller may not answer that session (status
/// 'expired', not an error), and Err(()) for an unknown question id
/// (Python ValueError -> invalid_params). 'entitled' is the same
/// may_settle check the closing response frame runs.
pub fn clarify_lock<'a>(
    params: &Value,
    authority: &'a Value,
    actor: &'a str,
    may_settle: &'a dyn Fn(&Value, &str, &str, &Value) -> bool,
    lock_answer: &LockAnswer<'a>,
) -> Result<Value, ClarifyLockError> {
    // The dispatcher already refused unknown keys and mistyped fields against
    // ClarifyLockParams; a missing or empty id is the handler's own refusal.
    let request_id = params
        .get("request_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(ClarifyLockError::InvalidParams)?;
    let question_id = params
        .get("question_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(ClarifyLockError::InvalidParams)?;

    // params.get('answer', ''): absent answers default to '', an explicit
    // null is a skipped question (None), non-strings are JSON-encoded.
    let answer = match params.get("answer") {
        None => Some(String::new()),
        Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(value) => Some(json_dumps(value)),
    };

    let entitled =
        |session_id: &str, events: &Value| may_settle(authority, actor, session_id, events);
    let remaining = lock_answer(request_id, question_id, answer.as_deref(), &entitled)
        .map_err(|_| ClarifyLockError::InvalidParams)?;
    match remaining {
        None => Ok(serde_json::json!({"status": "expired"})),
        Some(remaining) => Ok(serde_json::json!({"status": "ok", "remaining": remaining})),
    }
}
