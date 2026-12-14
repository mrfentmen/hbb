//! Gateway-side clarify primitive (blocking event-based queue).
//!
//! PARITY: `approval/clarify_gateway.py` @ a6d60ed (whole module, 301 lines).
//! The agent runs on a worker thread while the event loop handles the user's
//! reply, so a pending clarify is stored module-level (same shape as
//! `approval.gate`) and the agent thread blocks on a condition variable until
//! an adapter button callback or the gateway text-intercept resolves it, or
//! the timeout fires. Adapters render inline buttons (an "Other" row flips
//! the entry into text-capture mode) or a numbered-list text fallback.
//!
//! Rust notes (same observable behavior):
//! - Python `threading.Event` per entry is `(Mutex<EntryInner>, Condvar)`;
//!   `threading.RLock` module lock is one global `Mutex<GlobalState>` holding
//!   both maps, so `clear_session` stays atomic like upstream.
//! - `strip_recommended` is reused from `crate::clarify` (upstream imports it
//!   from `tools.clarify_tool`); case-insensitive matching uses
//!   `to_lowercase` for Python `casefold`.
//! - `authority` defaults via an injectable factory (upstream calls
//!   `approval.context.prompt_authority()`); without one it stays `None`.
//! - The optional `touch_activity_if_due` import is an injectable hook,
//!   default no-op; `is_interrupted` uses `crate::interrupt`.
//! - `get_clarify_timeout` reads through an injectable config loader,
//!   default `90` (upstream reads `hermes_cli.config.load_config` and falls
//!   back to `90` on any error).

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use serde_json::Value;

use crate::clarify::strip_recommended;
use crate::interrupt::is_interrupted;

/// Outcome: typed reply resolved the pending clarify.
pub const TEXT_RESOLVED: &str = "resolved";
/// Outcome: typed reply was free prose on a choice prompt (deadlock break).
pub const TEXT_REJECTED_PROSE: &str = "rejected_prose";
/// Outcome: typed reply was selection-shaped but invalid (keep armed).
pub const TEXT_REJECTED_SELECTION: &str = "rejected_selection";
/// Outcome: no pending entry for the id (unknown, answered, timed out).
pub const TEXT_NO_PENDING: &str = "no_pending";
/// Typed word that skips an open-ended clarify.
pub const SKIP_WORD: &str = "skip";
/// Stored response for a skipped clarify.
pub const SKIPPED: &str = "\0skipped";
/// Stored response for a cancelled clarify (interrupt / session cleanup).
pub const CANCELLED: &str = "\0cancelled";

#[derive(Debug)]
struct EntryInner {
    resolved: bool,
    response: Option<String>,
    awaiting_text: bool,
}

/// One pending clarify request inside a gateway session.
///
/// PARITY: `_ClarifyEntry` (upstream lines 19-31).
#[derive(Debug)]
pub struct ClarifyEntry {
    pub clarify_id: String,
    pub session_key: String,
    pub question: String,
    pub choices: Option<Vec<String>>,
    pub multi_select: bool,
    pub authority: Option<Value>,
    inner: Mutex<EntryInner>,
    signal: Condvar,
}

impl ClarifyEntry {
    /// True once answered, timed out, or cleared (Python `event.is_set()`).
    pub fn is_set(&self) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .resolved
    }

    /// True when the next message is the response (open-ended or "Other").
    pub fn awaiting_text(&self) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .awaiting_text
    }

    /// Current stored response, if any.
    pub fn response(&self) -> Option<String> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .response
            .clone()
    }
}

#[derive(Debug, Default)]
struct GlobalState {
    entries: HashMap<String, Arc<ClarifyEntry>>,
    session_index: HashMap<String, Vec<String>>,
}

static GLOBAL: Lazy<Mutex<GlobalState>> =
    Lazy::new(|| Mutex::new(GlobalState::default()));

/// Injectable default-authority factory (upstream `prompt_authority()`).
pub type AuthorityFactory = dyn Fn() -> Value + Send + Sync;
static AUTHORITY_FACTORY: Lazy<Mutex<Option<Arc<AuthorityFactory>>>> =
    Lazy::new(|| Mutex::new(None));

/// Install (or clear) the default-authority factory.
pub fn set_prompt_authority_factory(factory: Option<Arc<AuthorityFactory>>) {
    *AUTHORITY_FACTORY.lock().unwrap() = factory;
}

/// Heartbeat state passed to the activity hook (upstream `activity_state`).
#[derive(Debug, Clone)]
pub struct ActivityState {
    pub last_touch: Instant,
    pub start: Instant,
}

/// Injectable inactivity heartbeat (upstream `touch_activity_if_due`).
pub type TouchActivityFn = dyn Fn(&mut ActivityState, &str) + Send + Sync;
static TOUCH_HOOK: Lazy<Mutex<Option<Arc<TouchActivityFn>>>> =
    Lazy::new(|| Mutex::new(None));

/// Install (or clear) the activity-touch hook.
pub fn set_touch_activity_hook(hook: Option<Arc<TouchActivityFn>>) {
    *TOUCH_HOOK.lock().unwrap() = hook;
}

/// Injectable config loader for [`get_clarify_timeout`] (upstream
/// `hermes_cli.config.load_config`).
pub type ConfigLoader = dyn Fn() -> Option<Value> + Send + Sync;
static CONFIG_LOADER: Lazy<Mutex<Option<Arc<ConfigLoader>>>> =
    Lazy::new(|| Mutex::new(None));

/// Install (or clear) the config loader.
pub fn set_config_loader(loader: Option<Arc<ConfigLoader>>) {
    *CONFIG_LOADER.lock().unwrap() = loader;
}

/// Reset module-level state (test helper; mirrors the tests'
/// `_clear_clarify_state`).
pub fn clear_state() {
    let mut global = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
    global.entries.clear();
    global.session_index.clear();
}

/// Register a pending clarify request; caller then blocks on
/// [`wait_for_response`]. Open-ended (no choices) entries start in text
/// mode: the next message IS the response.
///
/// PARITY: `register` (upstream lines 49-62).
pub fn register(
    clarify_id: &str,
    session_key: &str,
    question: &str,
    choices: Option<Vec<String>>,
    multi_select: bool,
    authority: Option<Value>,
) -> Arc<ClarifyEntry> {
    let choices = match choices {
        Some(v) if !v.is_empty() => Some(v),
        _ => None,
    };
    let authority = match authority {
        Some(a) => Some(a),
        None => AUTHORITY_FACTORY
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .map(|f| f()),
    };
    let entry = Arc::new(ClarifyEntry {
        clarify_id: clarify_id.to_string(),
        session_key: session_key.to_string(),
        question: question.to_string(),
        multi_select: multi_select && choices.is_some(),
        choices,
        authority,
        inner: Mutex::new(EntryInner {
            resolved: false,
            response: None,
            awaiting_text: false,
        }),
        signal: Condvar::new(),
    });
    // awaiting_text lives in `inner`; set the initial value here.
    {
        let awaiting = entry.choices.is_none();
        entry
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .awaiting_text = awaiting;
    }
    let mut global = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
    global
        .entries
        .insert(clarify_id.to_string(), Arc::clone(&entry));
    global
        .session_index
        .entry(session_key.to_string())
        .or_default()
        .push(clarify_id.to_string());
    entry
}

/// Block until the entry resolves or `timeout_secs` elapses (`<= 0` =
/// unlimited); None on timeout/unknown id. Polls in 1s slices so the
/// inactivity heartbeat keeps firing.
///
/// PARITY: `wait_for_response` (upstream lines 65-104).
pub fn wait_for_response(clarify_id: &str, timeout_secs: f64) -> Option<String> {
    let entry: Arc<ClarifyEntry> = {
        let global = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
        match global.entries.get(clarify_id).cloned() {
            Some(e) => e,
            None => return None,
        }
    };
    let deadline: Option<Instant> = if timeout_secs > 0.0 && timeout_secs.is_finite() {
        Some(Instant::now() + Duration::from_secs_f64(timeout_secs))
    } else {
        None
    };
    let mut activity = ActivityState {
        last_touch: Instant::now(),
        start: Instant::now(),
    };
    loop {
        let wait_dur = match deadline {
            None => Duration::from_secs_f64(1.0),
            Some(d) => {
                let now = Instant::now();
                if now >= d {
                    break;
                }
                (d - now).min(Duration::from_secs_f64(1.0))
            }
        };
        {
            let guard = entry.inner.lock().unwrap_or_else(|e| e.into_inner());
            if guard.resolved {
                break;
            }
            let (guard, _) = entry
                .signal
                .wait_timeout(guard, wait_dur)
                .unwrap_or_else(|e| e.into_inner());
            if guard.resolved {
                break;
            }
        }
        if is_interrupted() {
            // /stop or gateway shutdown on this turn's thread: withdraw the
            // prompt the way the approval wait does. A real answer that won
            // the race stays.
            let _global = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
            let mut inner = entry.inner.lock().unwrap_or_else(|e| e.into_inner());
            if !inner.resolved {
                inner.response = Some(CANCELLED.to_string());
            }
            drop(inner);
            drop(_global);
            break;
        }
        if let Some(hook) = TOUCH_HOOK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            hook(&mut activity, "waiting for user clarify response");
        }
    }
    let mut global = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
    global.entries.remove(clarify_id);
    {
        let mut inner = entry.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.resolved = true;
        entry.signal.notify_all();
        if let Some(ids) = global.session_index.get_mut(&entry.session_key) {
            if let Some(pos) = ids.iter().position(|c| c == clarify_id) {
                ids.remove(pos);
            }
            if ids.is_empty() {
                global.session_index.remove(&entry.session_key);
            }
        }
        inner.response.clone()
    }
}

/// Unblock the waiter on `clarify_id`; False if already resolved/expired.
///
/// PARITY: `resolve_gateway_clarify` (upstream lines 107-115).
pub fn resolve_gateway_clarify(clarify_id: &str, response: &str) -> bool {
    let global = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
    let Some(entry) = global.entries.get(clarify_id).cloned() else {
        return false;
    };
    let mut inner = entry.inner.lock().unwrap_or_else(|e| e.into_inner());
    if inner.resolved {
        return false;
    }
    inner.response = Some(response.to_string());
    inner.resolved = true;
    entry.signal.notify_all();
    true
}

/// The entry for `clarify_id` while still awaiting an answer, else None.
///
/// PARITY: `get_pending` (upstream lines 118-125).
pub fn get_pending(clarify_id: &str) -> Option<Arc<ClarifyEntry>> {
    let global = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
    let entry = global.entries.get(clarify_id).cloned()?;
    let inner = entry.inner.lock().unwrap_or_else(|e| e.into_inner());
    if inner.resolved {
        None
    } else {
        Some(entry)
    }
}

/// Oldest pending entry awaiting free text (open-ended, or after "Other");
/// `include_choice_prompts` returns the oldest unresolved entry of any kind.
///
/// PARITY: `get_pending_for_session` (upstream lines 128-137).
pub fn get_pending_for_session(
    session_key: &str,
    include_choice_prompts: bool,
) -> Option<Arc<ClarifyEntry>> {
    let global = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
    let ids = global.session_index.get(session_key)?.clone();
    for cid in ids {
        let Some(entry) = global.entries.get(&cid).cloned() else {
            continue;
        };
        let inner = entry.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.resolved {
            continue;
        }
        if include_choice_prompts || inner.awaiting_text {
            return Some(entry);
        }
    }
    None
}

/// Stripped choice text matching `text` case-insensitively, ignoring the
/// '(Recommended)' suffix; None if no match.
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

/// Comma-separated tokens, or space-separated all-numeric tokens; else None.
///
/// PARITY: `_split_tokens` (upstream lines 151-156).
pub fn split_tokens(text: &str) -> Option<Vec<String>> {
    if text.contains(',') {
        return Some(
            text.split(',')
                .map(|t| t.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
        );
    }
    let parts: Vec<String> = text.split_whitespace().map(|s| s.to_string()).collect();
    if parts.len() > 1
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    {
        Some(parts)
    } else {
        None
    }
}

/// True when `text` parses as an integer (Python `int(text)`).
///
/// PARITY: `_is_int` (upstream lines 159-164).
pub fn is_int(text: &str) -> bool {
    text.trim().parse::<i64>().is_ok()
}

/// Tokens when `text` looks like a typed selection; None for free prose.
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
    let tokens = split_tokens(stripped);
    if tokens.is_none() {
        let digits = stripped.strip_prefix('-').unwrap_or(stripped);
        let all_digits =
            !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit());
        if all_digits || is_int(stripped) {
            return Some(vec![stripped.to_string()]);
        }
        return None;
    }
    let tokens = tokens.unwrap_or_default();
    if !stripped.contains(',') || tokens.is_empty() {
        if tokens.is_empty() {
            return None;
        }
        return Some(tokens);
    }
    let max_words = choices
        .map(|cs| {
            cs.iter()
                .map(|c| {
                    let n = c.split_whitespace().count();
                    if n == 0 { 1 } else { n }
                })
                .max()
                .unwrap_or(1)
        })
        .unwrap_or(1)
        .max(1);
    if tokens.iter().all(|t| {
        (!t.is_empty() && t.chars().all(|c| c.is_ascii_digit()))
            || t.split_whitespace().count() <= max_words
    }) {
        Some(tokens)
    } else {
        None
    }
}

/// Map a typed reply to `(value, None)` or `(None, reason)`:
/// `"invalid_selection"` (keep armed) or `"prose"` (may cancel).
///
/// PARITY: `_coerce_text_response_detailed` (upstream lines 184-209).
pub fn coerce_text_response_detailed(
    entry: &ClarifyEntry,
    response: &str,
) -> (Option<String>, Option<String>) {
    let text = response.trim().to_string();
    let is_skip = text.to_lowercase() == SKIP_WORD;
    let choices_opt = entry.choices.clone();
    let has_choices = choices_opt
        .as_ref()
        .map(|c| !c.is_empty())
        .unwrap_or(false);
    if !has_choices {
        return (Some(if is_skip { SKIPPED.to_string() } else { text }), None);
    }
    let choices = choices_opt.unwrap_or_default();
    if entry.multi_select {
        let coerced = coerce_multi_select_text(entry, &text);
        let shaped =
            selection_attempt_tokens(&text, Some(choices.as_slice())).is_some();
        if coerced.is_some() {
            return (coerced, None);
        }
        if is_skip {
            return (Some(SKIPPED.to_string()), None);
        }
        if entry.awaiting_text() {
            return (Some(text), None);
        }
        return (
            None,
            Some(
                if shaped {
                    "invalid_selection".to_string()
                } else {
                    "prose".to_string()
                },
            ),
        );
    }
    let shaped = is_int(&text);
    let idx = if shaped {
        text.parse::<i64>().unwrap_or(-1) - 1
    } else {
        -1
    };
    let coerced = if idx >= 0 && (idx as usize) < choices.len() {
        Some(choices[idx as usize].clone())
    } else {
        match_label(&text, &choices)
    };
    if coerced.is_some() {
        return (coerced, None);
    }
    if is_skip {
        return (Some(SKIPPED.to_string()), None);
    }
    if entry.awaiting_text() {
        return (Some(text), None);
    }
    (
        None,
        Some(
            if shaped {
                "invalid_selection".to_string()
            } else {
                "prose".to_string()
            },
        ),
    )
}

/// Parse "1,3" / "1 3" / "staging, prod" into a JSON array of choice
/// labels; None when any token is out of range or unrecognised.
///
/// PARITY: `_coerce_multi_select_text` (upstream lines 212-229).
pub fn coerce_multi_select_text(entry: &ClarifyEntry, text: &str) -> Option<String> {
    let choices = entry.choices.clone().unwrap_or_default();
    if text.is_empty() {
        return None;
    }
    let tokens = split_tokens(text);
    let list: Vec<String> = match tokens {
        None => vec![text.to_string()],
        Some(v) => v,
    };
    let mut selected: Vec<String> = Vec::new();
    for token in list {
        let label = if !token.is_empty() && token.chars().all(|c| c.is_ascii_digit()) {
            match token.parse::<usize>() {
                Ok(n) if n >= 1 && n - 1 < choices.len() => {
                    Some(choices[n - 1].trim().to_string())
                }
                _ => None,
            }
        } else if choices.is_empty() {
            None
        } else {
            match_label(&token, &choices)
        };
        let Some(label) = label else {
            return None;
        };
        if !selected.contains(&label) {
            selected.push(label);
        }
    }
    if selected.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&selected).unwrap_or_default())
    }
}

/// Try to resolve `clarify_id` from typed text; returns a `TEXT_*` outcome.
///
/// PARITY: `attempt_text_response` (upstream lines 232-235).
pub fn attempt_text_response(clarify_id: &str, response: &str) -> String {
    attempt_on_entry(get_pending(clarify_id), response)
}

fn attempt_on_entry(entry: Option<Arc<ClarifyEntry>>, response: &str) -> String {
    let Some(entry) = entry else {
        return TEXT_NO_PENDING.to_string();
    };
    let (coerced, reason) = coerce_text_response_detailed(&entry, response);
    let Some(value) = coerced else {
        if reason.as_deref() == Some("invalid_selection") {
            return TEXT_REJECTED_SELECTION.to_string();
        }
        return TEXT_REJECTED_PROSE.to_string();
    };
    if resolve_gateway_clarify(&entry.clarify_id, &value) {
        TEXT_RESOLVED.to_string()
    } else {
        TEXT_NO_PENDING.to_string()
    }
}

/// Flip an entry into text-capture mode (user picked 'Other').
///
/// PARITY: `mark_awaiting_text` (upstream lines 249-255).
pub fn mark_awaiting_text(clarify_id: &str) -> bool {
    let global = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
    let Some(entry) = global.entries.get(clarify_id).cloned() else {
        return false;
    };
    entry
        .inner
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .awaiting_text = true;
    true
}

/// True when this session has at least one pending clarify entry.
///
/// PARITY: `has_pending` (upstream lines 258-261).
pub fn has_pending(session_key: &str) -> bool {
    let global = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
    match global.session_index.get(session_key) {
        Some(ids) => ids.iter().any(|cid| global.entries.get(cid).is_some()),
        None => false,
    }
}

/// Drop every pending clarify for a session; returns how many were
/// cancelled. First-writer-wins: an already-set entry keeps its response.
///
/// PARITY: `clear_session` (upstream lines 264-278).
pub fn clear_session(session_key: &str) -> usize {
    let mut global = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
    let ids = global.session_index.remove(session_key).unwrap_or_default();
    let mut cancelled = 0usize;
    for cid in ids {
        let Some(entry) = global.entries.remove(&cid) else {
            continue;
        };
        let mut inner = entry.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.resolved {
            continue;
        }
        inner.response = Some(CANCELLED.to_string());
        inner.resolved = true;
        entry.signal.notify_all();
        cancelled += 1;
    }
    cancelled
}

fn int_or_90(value: &Value) -> i64 {
    match value {
        Value::Null => 90,
        Value::Bool(b) => {
            if *b {
                1
            } else {
                0
            }
        }
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(f) = n.as_f64() {
                if f.is_finite() {
                    f.trunc() as i64
                } else {
                    90
                }
            } else {
                90
            }
        }
        Value::String(s) => match s.trim().parse::<i64>() {
            Ok(i) => i,
            Err(_) => 90,
        },
        _ => 90,
    }
}

/// Clarify timeout (seconds): legacy `clarify.timeout` if explicitly set,
/// else `agent.clarify_timeout`, else 90. `<= 0` kept verbatim (unlimited);
/// non-numeric -> 90.
///
/// PARITY: `resolve_clarify_timeout` (upstream lines 281-291).
pub fn resolve_clarify_timeout(config: &Value) -> i64 {
    let legacy = config.get("clarify").and_then(|c| c.get("timeout"));
    match legacy {
        Some(Value::Null) | None => {
            let fallback = config
                .get("agent")
                .and_then(|a| a.get("clarify_timeout"))
                .cloned()
                .unwrap_or(Value::Number(90.into()));
            int_or_90(&fallback)
        }
        Some(v) => int_or_90(v),
    }
}

/// Clarify timeout from config; 0/negative = unlimited. Default 90.
///
/// PARITY: `get_clarify_timeout` (upstream lines 294-301).
pub fn get_clarify_timeout() -> i64 {
    let loader = CONFIG_LOADER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let Some(loader) = loader else {
        return 90;
    };
    let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| loader()));
    match loaded {
        Ok(Some(cfg)) => resolve_clarify_timeout(&cfg),
        _ => 90,
    }
}
