//! Gateway-side clarify primitive (blocking event-based queue).
//!
//! PARITY: `approval/clarify_gateway.py` @ a6d60ed (301 LOC, whole module).
//! SHIM: `tools/clarify_gateway.py` @ a6d60ed (34 LOC) is a generated shim —
//! its only behavior is `import approval.clarify_gateway` and re-export, so
//! this module ports the real behavior from `approval/clarify_gateway.py`;
//! the shim itself needs no port.
//!
//! The agent runs on a worker thread while the event loop handles the user's
//! reply, so a pending clarify is stored module-level (same shape as
//! `approval.gate`) and the agent thread blocks until an adapter button
//! callback or the gateway text-intercept resolves it, or the timeout fires.
//! Adapters render inline buttons (an "Other" row flips the entry into
//! text-capture mode) or a numbered-list text fallback.
//!
//! DOCUMENTED DIVERGENCES:
//! - `threading.Event` per entry becomes `Arc<(Mutex<ClarifyEntry>, Condvar)>`;
//!   `wait_for_response` still sleeps in 1 s slices so a gateway inactivity
//!   heartbeat keeps firing during a live prompt.
//! - Upstream `register` fills `authority` from
//!   `approval.context.prompt_authority()` when `None`. That surface lives
//!   outside this crate, so `None` stays `None` here; the gateway layer
//!   supplies the authority record.
//! - Upstream `wait_for_response` touches process activity
//!   (`terminal_backends.environment.touch_activity_if_due`) each slice. That
//!   backend lives outside this crate; the 1 s cadence is preserved so the
//!   gateway can hook it.
//! - Interrupt uses the crate's real [`crate::interrupt::is_interrupted`]
//!   (same contract as `tools.context.is_interrupted`).
//! - `get_pending` / `get_pending_for_session` return cloned snapshots (Rust
//!   has no identity-comparable object refs); answering goes through
//!   [`resolve_gateway_clarify`], never by mutating the snapshot.
//! - `get_clarify_timeout` reads `config.yaml` via `hermes_cli.config`
//!   upstream; the config surface lives outside this crate, so it returns the
//!   documented default here — callers with config use
//!   [`resolve_clarify_timeout`].
//! - Case-insensitive matching lowercases (upstream `casefold`); digit checks
//!   are ASCII-only (upstream `str.isdigit` also accepts Unicode digits that
//!   `int()` would then reject); `is_int` rejects `_` literals (upstream
//!   `int("1_0")` is 10). None of these shapes appear in gateway replies.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use serde_json::Value;

use crate::clarify::strip_recommended;
use crate::interrupt::is_interrupted;

const LOCK: &str = "clarify_gateway lock";

/// Outcome of [`attempt_text_response`] when the reply resolved the waiter.
pub const TEXT_RESOLVED: &str = "resolved";
/// Free prose on a native choice prompt (gateway cancels/routes normally).
pub const TEXT_REJECTED_PROSE: &str = "rejected_prose";
/// Selection-shaped but invalid reply (keep the clarify armed for a retry).
pub const TEXT_REJECTED_SELECTION: &str = "rejected_selection";
/// No live entry under that id.
pub const TEXT_NO_PENDING: &str = "no_pending";
/// Typed skip word (case-insensitive).
pub const SKIP_WORD: &str = "skip";
/// Stored response for a skipped question.
pub const SKIPPED: &str = "\0skipped";
/// Stored response for a withdrawn prompt (interrupt / session clear).
pub const CANCELLED: &str = "\0cancelled";
/// Default clarify timeout in seconds; `<= 0` means unlimited.
pub const DEFAULT_CLARIFY_TIMEOUT_SECS: i64 = 90;

/// One pending clarify request inside a gateway session.
///
/// PARITY: `_ClarifyEntry` (upstream lines 19-31).
#[derive(Debug, Clone, PartialEq)]
pub struct ClarifyEntry {
    pub clarify_id: String,
    pub session_key: String,
    pub question: String,
    pub choices: Option<Vec<String>>,
    pub multi_select: bool,
    /// Set when the user picked "Other" or the clarify is open-ended.
    pub awaiting_text: bool,
    /// Who may answer it from a chat; `None` until the gateway supplies it.
    pub authority: Option<Value>,
    pub response: Option<String>,
    pub resolved: bool,
}

type SharedEntry = Arc<(Mutex<ClarifyEntry>, Condvar)>;

static ENTRIES: Lazy<Mutex<HashMap<String, SharedEntry>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
static SESSION_INDEX: Lazy<Mutex<HashMap<String, Vec<String>>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// Drop the id from the registry and session index, waking any co-waiters.
///
/// PARITY: the pop + `event.set()` tail of `wait_for_response` (upstream
/// lines 96-101). Timeout retires shared projections of the waiter.
fn retire(clarify_id: &str) {
    let shared = ENTRIES.lock().expect(LOCK).remove(clarify_id);
    if let Some(shared) = shared {
        let (mutex, cvar) = &*shared;
        cvar.notify_all();
        let session_key = mutex.lock().expect(LOCK).session_key.clone();
        let mut index = SESSION_INDEX.lock().expect(LOCK);
        if let Some(ids) = index.get_mut(&session_key) {
            ids.retain(|id| id != clarify_id);
            if ids.is_empty() {
                index.remove(&session_key);
            }
        }
    }
}

/// Register a pending clarify request; the caller then blocks on
/// [`wait_for_response`]. Open-ended (no choices) entries start in text mode:
/// the next message IS the response.
///
/// PARITY: `register` (upstream lines 49-62).
pub fn register(
    clarify_id: &str,
    session_key: &str,
    question: &str,
    choices: Option<Vec<String>>,
    multi_select: bool,
    authority: Option<Value>,
) -> ClarifyEntry {
    let choices = choices.filter(|c| !c.is_empty());
    let has_choices = choices.is_some();
    let entry = ClarifyEntry {
        clarify_id: clarify_id.to_string(),
        session_key: session_key.to_string(),
        question: question.to_string(),
        choices,
        multi_select: multi_select && has_choices,
        awaiting_text: !has_choices,
        authority,
        response: None,
        resolved: false,
    };
    ENTRIES.lock().expect(LOCK).insert(
        clarify_id.to_string(),
        Arc::new((Mutex::new(entry.clone()), Condvar::new())),
    );
    SESSION_INDEX
        .lock()
        .expect(LOCK)
        .entry(session_key.to_string())
        .or_default()
        .push(clarify_id.to_string());
    entry
}

/// Block until the entry resolves or `timeout_secs` elapses (`<= 0` or
/// non-finite = unlimited); `None` on timeout/unknown id. Polls in 1 s slices
/// so the gateway inactivity heartbeat keeps firing.
///
/// PARITY: `wait_for_response` (upstream lines 65-104).
pub fn wait_for_response(clarify_id: &str, timeout_secs: f64) -> Option<String> {
    let shared = ENTRIES
        .lock()
        .expect(LOCK)
        .get(clarify_id)
        .cloned()?;
    let deadline = if timeout_secs.is_finite() && timeout_secs > 0.0 {
        Some(Instant::now() + Duration::from_secs_f64(timeout_secs))
    } else {
        None
    };
    loop {
        {
            let (mutex, _) = &*shared;
            let guard = mutex.lock().expect(LOCK);
            if guard.resolved {
                let response = guard.response.clone();
                drop(guard);
                retire(clarify_id);
                return response;
            }
        }
        if let Some(deadline) = deadline {
            if Instant::now() >= deadline {
                let (mutex, cvar) = &*shared;
                let mut guard = mutex.lock().expect(LOCK);
                if guard.resolved {
                    let response = guard.response.clone();
                    drop(guard);
                    retire(clarify_id);
                    return response;
                }
                guard.resolved = true;
                cvar.notify_all();
                drop(guard);
                retire(clarify_id);
                return None;
            }
        }
        let wait_for = match deadline {
            None => Duration::from_secs(1),
            Some(deadline) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    continue;
                }
                remaining.min(Duration::from_secs(1))
            }
        };
        let (mutex, cvar) = &*shared;
        let guard = mutex.lock().expect(LOCK);
        let (guard, _) = cvar.wait_timeout(guard, wait_for).expect(LOCK);
        let done = guard.resolved;
        let response = guard.response.clone();
        drop(guard);
        if done {
            retire(clarify_id);
            return response;
        }
        // /stop or gateway shutdown on this turn's thread withdraws the prompt
        // the way the approval wait does; a real answer that won the race stays.
        if is_interrupted() {
            let (mutex, cvar) = &*shared;
            let mut guard = mutex.lock().expect(LOCK);
            if guard.resolved {
                let response = guard.response.clone();
                drop(guard);
                retire(clarify_id);
                return response;
            }
            guard.response = Some(CANCELLED.to_string());
            guard.resolved = true;
            cvar.notify_all();
            drop(guard);
            retire(clarify_id);
            return Some(CANCELLED.to_string());
        }
    }
}

/// Unblock the waiter on `clarify_id`; false if already resolved/expired/unknown.
///
/// PARITY: `resolve_gateway_clarify` (upstream lines 107-115).
pub fn resolve_gateway_clarify(clarify_id: &str, response: &str) -> bool {
    let shared = ENTRIES
        .lock()
        .expect(LOCK)
        .get(clarify_id)
        .cloned();
    match shared {
        None => false,
        Some(shared) => {
            let (mutex, cvar) = &*shared;
            let mut guard = mutex.lock().expect(LOCK);
            if guard.resolved {
                return false;
            }
            guard.response = Some(response.to_string());
            guard.resolved = true;
            cvar.notify_all();
            true
        }
    }
}

/// The entry for `clarify_id` while still awaiting an answer, else `None`.
///
/// PARITY: `get_pending` (upstream lines 118-125).
pub fn get_pending(clarify_id: &str) -> Option<ClarifyEntry> {
    let shared = ENTRIES
        .lock()
        .expect(LOCK)
        .get(clarify_id)
        .cloned()?;
    let guard = shared.0.lock().expect(LOCK);
    if guard.resolved {
        None
    } else {
        Some(guard.clone())
    }
}

/// Oldest pending entry awaiting free text, or — with
/// `include_choice_prompts` — the oldest unresolved entry of any kind.
///
/// PARITY: `get_pending_for_session` (upstream lines 128-137).
pub fn get_pending_for_session(
    session_key: &str,
    include_choice_prompts: bool,
) -> Option<ClarifyEntry> {
    let ids: Vec<String> = SESSION_INDEX
        .lock()
        .expect(LOCK)
        .get(session_key)
        .cloned()
        .unwrap_or_default();
    for cid in ids {
        let shared = ENTRIES
            .lock()
            .expect(LOCK)
            .get(&cid)
            .cloned();
        if let Some(shared) = shared {
            let guard = shared.0.lock().expect(LOCK);
            if !guard.resolved && (include_choice_prompts || guard.awaiting_text) {
                return Some(guard.clone());
            }
        }
    }
    None
}

/// Stripped choice text matching `text` case-insensitively, ignoring the
/// '(Recommended)' suffix the first choice carries by the time it reaches
/// adapters; `None` if no match.
///
/// PARITY: `_match_label` (upstream lines 140-148).
pub fn match_label(text: &str, choices: &[String]) -> Option<String> {
    let wanted = strip_recommended(text).to_lowercase();
    for choice in choices {
        if strip_recommended(choice).to_lowercase() == wanted {
            return Some(choice.trim().to_string());
        }
    }
    None
}

/// Comma-separated tokens, or space-separated all-numeric tokens; else `None`.
///
/// PARITY: `_split_tokens` (upstream lines 151-156).
pub fn split_tokens(text: &str) -> Option<Vec<String>> {
    if text.contains(',') {
        return Some(
            text.split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect(),
        );
    }
    let parts: Vec<&str> = text.split_whitespace().collect();
    if parts.len() > 1
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    {
        return Some(parts.into_iter().map(|s| s.to_string()).collect());
    }
    None
}

/// Whether `text` parses as an integer (surrounding whitespace tolerated).
///
/// PARITY: `_is_int` (upstream lines 159-164).
pub fn is_int(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty() && trimmed.parse::<i64>().is_ok()
}

/// Tokens when `text` looks like a typed selection (bare int, comma list,
/// all-numeric space list); `None` for free prose. Comma-list labels may span
/// up to the longest choice's word count.
///
/// PARITY: `_selection_attempt_tokens` (upstream lines 167-181).
pub fn selection_attempt_tokens(
    text: &str,
    choices: Option<&[String]>,
) -> Option<Vec<String>> {
    let stripped = text.trim();
    if stripped.is_empty() {
        return None;
    }
    match split_tokens(stripped) {
        None => {
            let digits = stripped.strip_prefix('-').unwrap_or(stripped);
            let ascii_digits =
                !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit());
            if ascii_digits || is_int(stripped) {
                Some(vec![stripped.to_string()])
            } else {
                None
            }
        }
        Some(tokens) => {
            if !stripped.contains(',') || tokens.is_empty() {
                return if tokens.is_empty() {
                    None
                } else {
                    Some(tokens)
                };
            }
            let max_words = choices
                .map(|cs| {
                    cs.iter()
                        .map(|c| c.split_whitespace().count().max(1))
                        .max()
                        .unwrap_or(1)
                })
                .unwrap_or(1)
                .max(1);
            let ok = tokens.iter().all(|t| {
                t.chars().all(|c| c.is_ascii_digit())
                    || t.split_whitespace().count() <= max_words
            });
            if ok {
                Some(tokens)
            } else {
                None
            }
        }
    }
}

/// Parse "1,3" / "1 3" / "staging, prod" into a JSON array of choice labels;
/// `None` when any token is out of range or unrecognised (reject the whole reply).
///
/// PARITY: `_coerce_multi_select_text` (upstream lines 212-229).
pub fn coerce_multi_select_text(entry: &ClarifyEntry, text: &str) -> Option<String> {
    let choices: &[String] = entry.choices.as_deref().unwrap_or(&[]);
    if text.is_empty() {
        return None;
    }
    let tokens: Vec<String> = match split_tokens(text) {
        Some(tokens) => tokens,
        None => vec![text.to_string()],
    };
    let mut selected: Vec<String> = Vec::new();
    for token in &tokens {
        let label = if !token.is_empty() && token.chars().all(|c| c.is_ascii_digit()) {
            match token.parse::<usize>() {
                Ok(n) if n >= 1 => {
                    choices.get(n - 1).map(|s| s.trim().to_string())
                }
                _ => None,
            }
        } else {
            match_label(token, choices)
        };
        match label {
            None => return None,
            Some(label) => {
                if !selected.contains(&label) {
                    selected.push(label);
                }
            }
        }
    }
    if selected.is_empty() {
        None
    } else {
        serde_json::to_string(&selected).ok()
    }
}

/// Map a typed reply to `(value, None)` or `(None, reason)`: `"invalid_selection"`
/// (selection-shaped but out of range/unrecognised — keep armed) or `"prose"`
/// (free text on a native choice prompt — the gateway may cancel and route
/// normally). Open-ended and `awaiting_text` entries accept any text; numeric
/// picks and exact labels always resolve; multi-select returns a JSON array
/// string; one bad token rejects the whole reply.
///
/// PARITY: `_coerce_text_response_detailed` (upstream lines 184-209).
pub fn coerce_text_response_detailed(
    entry: &ClarifyEntry,
    response: &str,
) -> (Option<String>, Option<String>) {
    let text = response.trim();
    let is_skip = text.to_lowercase() == SKIP_WORD;
    let has_choices = entry.choices.as_ref().map_or(false, |c| !c.is_empty());
    if !has_choices {
        return (
            Some(if is_skip {
                SKIPPED.to_string()
            } else {
                text.to_string()
            }),
            None,
        );
    }
    let choices: &[String] = entry.choices.as_deref().unwrap_or(&[]);
    let (coerced, selection_shaped) = if entry.multi_select {
        (
            coerce_multi_select_text(entry, text),
            selection_attempt_tokens(text, Some(choices)).is_some(),
        )
    } else {
        let shaped = is_int(text);
        let coerced = if shaped {
            match text.parse::<i64>() {
                Some(n) if n >= 1 => match choices.get((n as usize).saturating_sub(1)) {
                    Some(label) => Some(label.trim().to_string()),
                    None => match_label(text, choices),
                },
                _ => match_label(text, choices),
            }
        } else {
            match_label(text, choices)
        };
        (coerced, shaped)
    };
    if let Some(value) = coerced {
        return (Some(value), None);
    }
    if is_skip {
        return (Some(SKIPPED.to_string()), None);
    }
    if entry.awaiting_text {
        return (Some(text.to_string()), None);
    }
    if selection_shaped {
        (None, Some("invalid_selection".to_string()))
    } else {
        (None, Some("prose".to_string()))
    }
}

/// Try to resolve the entry `clarify_id` names from typed text; returns a
/// `TEXT_*` outcome. A reply checked against one question never settles
/// another raised meanwhile.
///
/// PARITY: `attempt_text_response` + `_attempt_text_response` (upstream lines
/// 232-246).
pub fn attempt_text_response(clarify_id: &str, response: &str) -> &'static str {
    let pending = get_pending(clarify_id);
    match pending {
        None => TEXT_NO_PENDING,
        Some(entry) => {
            let (coerced, reason) = coerce_text_response_detailed(&entry, response);
            match (coerced, reason.as_deref()) {
                (None, Some("invalid_selection")) => TEXT_REJECTED_SELECTION,
                (None, _) => TEXT_REJECTED_PROSE,
                (Some(value), _) => {
                    if resolve_gateway_clarify(clarify_id, &value) {
                        TEXT_RESOLVED
                    } else {
                        TEXT_NO_PENDING
                    }
                }
            }
        }
    }
}

/// Flip an entry into text-capture mode (user picked 'Other'); false if unknown.
///
/// PARITY: `mark_awaiting_text` (upstream lines 249-255).
pub fn mark_awaiting_text(clarify_id: &str) -> bool {
    let shared = ENTRIES
        .lock()
        .expect(LOCK)
        .get(clarify_id)
        .cloned();
    match shared {
        None => false,
        Some(shared) => {
            shared.0.lock().expect(LOCK).awaiting_text = true;
            true
        }
    }
}

/// True when this session has at least one pending clarify entry.
///
/// PARITY: `has_pending` (upstream lines 258-261).
pub fn has_pending(session_key: &str) -> bool {
    let ids: Vec<String> = SESSION_INDEX
        .lock()
        .expect(LOCK)
        .get(session_key)
        .cloned()
        .unwrap_or_default();
    let entries = ENTRIES.lock().expect(LOCK);
    ids.iter().any(|id| entries.contains_key(id))
}

/// Drop every pending clarify for a session (`/new`, shutdown, cached-agent
/// eviction); returns how many were cancelled. First-writer-wins: an
/// already-set entry was answered for real, so it is dropped but its response
/// is preserved.
///
/// PARITY: `clear_session` (upstream lines 264-278).
pub fn clear_session(session_key: &str) -> usize {
    let ids: Vec<String> = SESSION_INDEX
        .lock()
        .expect(LOCK)
        .remove(session_key)
        .unwrap_or_default();
    let mut cancelled = 0;
    for cid in ids {
        let shared = ENTRIES.lock().expect(LOCK).remove(&cid);
        let Some(shared) = shared else {
            continue;
        };
        let (mutex, cvar) = &*shared;
        let mut guard = mutex.lock().expect(LOCK);
        if guard.resolved {
            cvar.notify_all();
            continue;
        }
        guard.response = Some(CANCELLED.to_string());
        guard.resolved = true;
        cvar.notify_all();
        cancelled += 1;
    }
    cancelled
}

/// Clarify timeout in seconds: legacy `clarify.timeout` if explicitly set,
/// else `agent.clarify_timeout`, else 90. `<= 0` is kept verbatim (unlimited);
/// non-numeric becomes 90.
///
/// PARITY: `resolve_clarify_timeout` (upstream lines 281-291).
pub fn resolve_clarify_timeout(config: &Value) -> i64 {
    let legacy = config
        .get("clarify")
        .and_then(|v| v.get("timeout"))
        .filter(|v| !v.is_null());
    let raw = match legacy {
        Some(v) => Some(v),
        None => config
            .get("agent")
            .and_then(|v| v.get("clarify_timeout")),
    };
    match raw {
        None => DEFAULT_CLARIFY_TIMEOUT_SECS,
        Some(v) => coerce_timeout(v),
    }
}

fn coerce_timeout(value: &Value) -> i64 {
    match value {
        Value::Null => DEFAULT_CLARIFY_TIMEOUT_SECS,
        Value::Bool(true) => 1,
        Value::Bool(false) => 0,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).unwrap_or(i64::MAX)
            } else if let Some(f) = n.as_f64() {
                if f.is_finite() {
                    f.trunc() as i64
                } else {
                    DEFAULT_CLARIFY_TIMEOUT_SECS
                }
            } else {
                DEFAULT_CLARIFY_TIMEOUT_SECS
            }
        }
        Value::String(s) => s
            .trim()
            .parse::<i64>()
            .unwrap_or(DEFAULT_CLARIFY_TIMEOUT_SECS),
        _ => DEFAULT_CLARIFY_TIMEOUT_SECS,
    }
}

/// Clarify timeout from config.yaml; 0/negative = unlimited. Default 90.
///
/// PARITY: `get_clarify_timeout` (upstream lines 294-300); the config load is
/// a caller seam (see module docs), so this returns the documented default.
pub fn get_clarify_timeout() -> i64 {
    DEFAULT_CLARIFY_TIMEOUT_SECS
}

/// Test seam: drop all registry state (upstream tests reach into
/// `clarify_gateway._entries` / `_session_index` directly).
#[doc(hidden)]
pub fn clear_all_for_test() {
    ENTRIES.lock().expect(LOCK).clear();
    SESSION_INDEX.lock().expect(LOCK).clear();
}
