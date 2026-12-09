//! Authenticated control-frame projection of the gateway authority
//! (`gateway/session_controls.py` @ a6d60ed).
//!
//! PARITY: the module's own request-framing and control-validation logic —
//! `_refusal_data`, `_profile_label`, `_log_refusal`, `_seen_storage_refusal`,
//! `_log_storage_failure`, `_PROFILE_IMPLICIT`, `detach`, `events_since` and
//! `submission`'s closed parameter sets. Upstream behavior tests:
//! `tests/gateway/test_session_policy_refusal_fields.py`,
//! `test_authority_connection.py`, `test_restore_policy_field_diagnostics.py`.
//!
//! Not ported: `AuthorityConnection.dispatch` and its handler fan-out. They
//! require the session authority, transports, plugin RPC and TUI sidecar that
//! are separate rows; none of them is stubbed here. The frame seam they will
//! call is this module's typed refusal, log and validator surface.
//!
//! Divergence (RULES §2): profile labels resolve only the `<root>/profiles/<name>`
//! home shape locally; `hermes_constants.profile_name_for_home`'s marker scan
//! lives in the constants crate and is not duplicated here.

use std::collections::HashSet;

use serde_json::{json, Map, Value};

/// The reason code is the wire-visible identity of a refusal; the other fields
/// only name the check that fired.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorityRefusal {
    pub reason: String,
    pub field: Option<String>,
    pub detail: Option<String>,
    pub revision: Option<i64>,
    pub execution_generation: Option<i64>,
    pub admitted: Option<bool>,
}

impl AuthorityRefusal {
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            field: None,
            detail: None,
            revision: None,
            execution_generation: None,
            admitted: None,
        }
    }

    pub fn field(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn revision(mut self, revision: i64) -> Self {
        self.revision = Some(revision);
        self
    }

    pub fn execution_generation(mut self, generation: i64) -> Self {
        self.execution_generation = Some(generation);
        self
    }

    /// Nothing of the request was admitted; the sender may finalize with its
    /// own receipt (bot delivery, group send).
    pub fn not_admitted(mut self) -> Self {
        self.admitted = Some(false);
        self
    }

    /// `_refusal_data`: the `error.data` sent beside the reason code. Truthy
    /// field/detail only; integer counters even when zero; `admitted` only
    /// when explicitly false.
    pub fn data(&self) -> Map<String, Value> {
        let mut data = Map::new();
        data.insert("reason".into(), Value::String(self.reason.clone()));
        if let Some(field) = self.field.as_deref().filter(|value| !value.is_empty()) {
            data.insert("field".into(), Value::String(field.into()));
        }
        if let Some(detail) = self.detail.as_deref().filter(|value| !value.is_empty()) {
            data.insert("detail".into(), Value::String(detail.into()));
        }
        if let Some(revision) = self.revision {
            data.insert("revision".into(), json!(revision));
        }
        if let Some(generation) = self.execution_generation {
            data.insert("execution_generation".into(), json!(generation));
        }
        if self.admitted == Some(false) {
            data.insert("admitted".into(), Value::Bool(false));
        }
        data
    }
}

/// `_profile_label`: a named profile by name, a root profile keyed by its home
/// path by its name, never the path itself. Windows and POSIX separators are
/// both recognized so a logged label stays host-independent.
pub fn profile_label(profile_id: Option<&str>) -> String {
    let Some(text) = profile_id.filter(|value| !value.is_empty()) else {
        return "default".into();
    };
    if !text.contains('/') && !text.contains('\\') {
        return text.into();
    }
    let is_sep = |c: char| c == '/' || c == '\\';
    let trimmed = text.trim_end_matches(is_sep);
    let mut parts = trimmed.rsplit(is_sep);
    let name = parts.next().unwrap_or("default");
    if parts.next() == Some("profiles") && !name.starts_with('.') {
        name.into()
    } else {
        "default".into()
    }
}

/// The audience-appropriate level of one refusal line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Debug,
    Info,
    Warning,
}

/// One line per named refusal, at the level its audience deserves.
pub fn refusal_line(profile: Option<&str>, method: &str, refusal: &AuthorityRefusal) -> String {
    let field = refusal
        .field
        .as_deref()
        .filter(|value| !value.is_empty())
        .map(|value| format!(" field={value}"))
        .unwrap_or_default();
    let detail = refusal
        .detail
        .as_deref()
        .filter(|value| !value.is_empty())
        .map(|value| format!(" detail={value}"))
        .unwrap_or_default();
    format!(
        "{method} refused for profile={}: {}{field}{detail}",
        profile_label(profile),
        refusal.reason
    )
}

/// `_STORAGE_REFUSALS`: the named storage refusals this process already warned.
#[derive(Debug, Default)]
pub struct RefusalLog {
    storage_refusals: HashSet<String>,
}

impl RefusalLog {
    /// `_log_refusal`: `session_busy` and bare reasons are routine client
    /// state; an explicit request-id retry is expected; a repeated named
    /// storage refusal is already diagnosed. Everything else is a launch
    /// diagnostic and warns.
    pub fn level(
        &mut self,
        profile: Option<&str>,
        method: &str,
        refusal: &AuthorityRefusal,
    ) -> LogLevel {
        let field = refusal.field.as_deref().filter(|value| !value.is_empty());
        let detail = refusal.detail.as_deref().filter(|value| !value.is_empty());
        if refusal.reason == "session_busy" || (field.is_none() && detail.is_none()) {
            return LogLevel::Debug;
        }
        if field == Some("request_id") && refusal.reason == "admission_conflict" {
            return LogLevel::Info;
        }
        let key = format!(
            "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
            method,
            profile_label(profile),
            refusal.reason,
            field.unwrap_or(""),
            detail.unwrap_or("")
        );
        if refusal.reason == "storage_unavailable" && self.seen_storage_refusal(key) {
            return LogLevel::Debug;
        }
        LogLevel::Warning
    }

    /// `_seen_storage_refusal`: remember at most 512 keys; an eviction must
    /// never let an older repeat warn again.
    fn seen_storage_refusal(&mut self, key: String) -> bool {
        if self.storage_refusals.contains(&key) {
            return true;
        }
        if self.storage_refusals.len() < 512 {
            self.storage_refusals.insert(key);
        }
        false
    }
}

/// `_log_storage_failure`: keep SQLite's diagnostic at the gateway, the
/// retryable wire error at the client. The traceback comes once per method
/// and error class; a client-sized `session_id` is capped.
#[derive(Debug, Default)]
pub struct StorageFailureLog {
    tracebacks: HashSet<(String, String)>,
}

/// The rendered diagnostic and whether this failure carries the traceback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageFailureLine {
    pub line: String,
    pub traceback: bool,
}

impl StorageFailureLog {
    pub fn record(
        &mut self,
        profile: Option<&str>,
        method: &str,
        session_id: &str,
        error_class: &str,
        error_message: &str,
    ) -> StorageFailureLine {
        let traceback = self
            .tracebacks
            .insert((method.to_owned(), error_class.to_owned()));
        StorageFailureLine {
            line: format!(
                "{method} storage failure for profile={} session_id={}: {error_message}",
                profile_label(profile),
                capped_repr(session_id)
            ),
            traceback,
        }
    }
}

/// Python's `repr` of a string, then the upstream display cap: >64 chars keeps
/// the first 48 plus an ellipsis and the real length, never the whole value.
fn capped_repr(session_id: &str) -> String {
    let mut shown = String::from("'");
    for ch in session_id.chars() {
        match ch {
            '\'' => shown.push_str("\\'"),
            '\\' => shown.push_str("\\\\"),
            '\n' => shown.push_str("\\n"),
            '\r' => shown.push_str("\\r"),
            '\t' => shown.push_str("\\t"),
            ch => shown.push(ch),
        }
    }
    shown.push('\'');
    let len = session_id.chars().count() + 2;
    if len > 64 {
        let head: String = shown.chars().take(48).collect();
        format!("{head}… ({len} chars)")
    } else {
        shown
    }
}

/// Verbs whose param sets are closed and never carried a `profile` key.
const PROFILE_IMPLICIT: &[&str] = &[
    "session.create",
    "session.list",
    "session.info",
    "session.resume",
    "session.detach",
    "prompt.submit",
    "prompt.receipt",
    "prompt.cancel",
    "prompt.resolve_unknown",
    "prompt.steer_queued",
    "prompt.replace_queued",
    "session.interrupt",
    "session.events.since",
    "session.mutate",
    "session.stats",
    "session.account_usage",
    "approval.respond",
    "clarify.respond",
];

/// The dispatch seam: a strict verb owns its profile, so a client-supplied
/// `profile` never reaches its closed handler.
pub fn strip_implicit_profile(method: &str, params: &mut Map<String, Value>) {
    if !PROFILE_IMPLICIT.contains(&method) {
        return;
    }
    if params
        .get("profile")
        .and_then(Value::as_str)
        .is_some_and(|profile| !profile.is_empty())
    {
        params.remove("profile");
    }
}

/// `_END_REASON` — a short snake_case label stored verbatim as
/// `sessions.end_reason`.
pub fn valid_end_reason(value: Option<&Value>) -> bool {
    let Some(Value::String(reason)) = value else {
        return false;
    };
    let mut chars = reason.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    reason.len() <= 32
        && first.is_ascii_lowercase()
        && chars.all(|ch| ch.is_ascii_lowercase() || ch == '_')
}

/// The live viewer memberships one control connection owns.
#[derive(Debug, Default)]
pub struct ControlConnection {
    subscriptions: std::collections::HashMap<String, String>,
    handed_back: HashSet<String>,
    reconnects: HashSet<String>,
}

impl ControlConnection {
    pub fn subscribe(&mut self, session_id: impl Into<String>, token: impl Into<String>) {
        self.subscriptions.insert(session_id.into(), token.into());
    }

    /// `session.detach`: a viewer leaving the conversation. A mismatched token
    /// reports `detached: false` and keeps the live subscription; a closing
    /// `end_reason` hands the session back instead of marking it backgrounded.
    pub fn detach(&mut self, params: &Map<String, Value>) -> Result<Value, AuthorityRefusal> {
        let allowed =
            |key: &str| key == "session_id" || key == "subscription_id" || key == "end_reason";
        if params.keys().any(|key| !allowed(key)) {
            return Err(AuthorityRefusal::new("invalid_params"));
        }
        let session_id = params.get("session_id").and_then(Value::as_str);
        let subscription_id = params.get("subscription_id").and_then(Value::as_str);
        let end_reason = params.get("end_reason");
        if !session_id.is_some_and(|value| !value.is_empty())
            || !subscription_id.is_some_and(|value| !value.is_empty())
            || (end_reason.is_some() && !valid_end_reason(end_reason))
        {
            return Err(AuthorityRefusal::new("invalid_params"));
        }
        let session_id = session_id.unwrap().to_owned();
        let subscription_id = subscription_id.unwrap().to_owned();
        let mut result = json!({
            "session_id": session_id,
            "subscription_id": subscription_id,
            "detached": false,
        });
        if self.subscriptions.get(&session_id) != Some(&subscription_id) {
            return Ok(result);
        }
        self.subscriptions.remove(&session_id);
        if end_reason.is_some() {
            self.handed_back.remove(&session_id);
        } else {
            self.handed_back.insert(session_id.clone());
        }
        self.reconnects.remove(&session_id);
        result["detached"] = Value::Bool(true);
        Ok(result)
    }

    /// `session.events.since`: unsubscribed readers count as reconnects; a
    /// snapshot-requiring replay leaves the last answered cursor untouched.
    pub fn note_reconnect(&mut self, session_id: &str) {
        if !self.subscriptions.contains_key(session_id) && !self.handed_back.contains(session_id) {
            self.reconnects.insert(session_id.to_owned());
        }
    }

    pub fn is_reconnect(&self, session_id: &str) -> bool {
        self.reconnects.contains(session_id)
    }
}

/// `session.events.since` parameters: non-negative integer cursor, optional
/// replay epoch. `last_seen` is the legacy alias.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventsSince {
    pub sequence: i64,
    pub replay_epoch: Option<String>,
}

pub fn events_since_params(params: &Map<String, Value>) -> Result<EventsSince, AuthorityRefusal> {
    let cursor = params
        .get("last_sequence")
        .or_else(|| params.get("last_seen"));
    let sequence = match cursor {
        None => 0,
        Some(value) => value
            .as_i64()
            .ok_or_else(|| AuthorityRefusal::new("invalid_params"))?,
    };
    if sequence < 0 {
        return Err(AuthorityRefusal::new("invalid_params"));
    }
    let replay_epoch = match params.get("replay_epoch") {
        None | Some(Value::Null) => None,
        Some(Value::String(epoch)) => Some(epoch.clone()),
        Some(_) => return Err(AuthorityRefusal::new("invalid_params")),
    };
    Ok(EventsSince {
        sequence,
        replay_epoch,
    })
}

/// The request identity and payload fields `prompt.submit` admits. The rest
/// of the `Submission` is assembled by the authority's own lanes.
#[derive(Debug, Clone, PartialEq)]
pub struct SubmissionFields {
    pub request_id: String,
    pub text: Option<String>,
    pub queued: Option<bool>,
    pub attachments: Option<Value>,
}

const SUBMISSION_FIELDS: &[&str] = &[
    "session_id",
    "text",
    "submission_id",
    "input_id",
    "queued",
    "attachments",
    "finite",
    "unattended",
    "surface",
    "voice_context",
    "interrupted",
    "voice_turn",
    "display_kind",
    "title_preview",
    "turn_author",
    "api_text",
    "model_override",
    "clarify_batch",
];

/// `submission`: only a subscriber may submit, and the param set is closed.
pub fn submission_fields(
    subscribed: bool,
    params: &Map<String, Value>,
) -> Result<SubmissionFields, AuthorityRefusal> {
    if !subscribed {
        return Err(AuthorityRefusal::new("permission_denied"));
    }
    if params
        .keys()
        .any(|key| !SUBMISSION_FIELDS.contains(&key.as_str()))
    {
        return Err(AuthorityRefusal::new("invalid_params"));
    }
    let request_id = params
        .get("submission_id")
        .or_else(|| params.get("input_id"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AuthorityRefusal::new("invalid_params"))?;
    Ok(SubmissionFields {
        request_id: request_id.into(),
        text: params
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_owned),
        queued: params.get("queued").and_then(Value::as_bool),
        attachments: params.get("attachments").cloned(),
    })
}
