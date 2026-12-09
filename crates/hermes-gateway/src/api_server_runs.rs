//! Durable `/v1/runs` admission, status, events, and control behavior.
//!
//! PARITY: `gateway/platforms/api_server_runs.py` @ a6d60ed (whole module).
//! Upstream behavior tests: `tests/gateway/test_api_server_runs.py`,
//! `test_api_server_runs_hosted_room.py`, `test_api_server_runs_room_policy_grant.py`,
//! and `test_api_server_runs_import_isolation.py`.
//!
//! LAYERING NOTE: upstream mixes wire handlers, an aiohttp SSE response, a
//! thread executor, adapter state, approval gates and SQLite idempotency in one
//! module. This crate owns none of those transports yet, so the port takes the
//! resolved values as arguments and returns the same status/event/error bodies.
//! No adapter, provider, key, or fixture is faked: the caller supplies the real
//! values from its own scope. The executor/thread-lifetime counters, the
//! `RequestKey` import guard, and the aiohttp handler bodies have no Rust
//! analog here; the observable decisions they made are ported below.
//! Divergences are recorded here because `PLAN.md` §7 is not owned by this lane.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

/// PARITY: `api_server_run_idempotency.TERMINAL_STATUSES`.
pub const TERMINAL_STATUSES: &[&str] = &["completed", "failed", "cancelled", "interrupted"];
/// PARITY: `_RunStream.BACKLOG_LIMIT`.
pub const RUN_STREAM_BACKLOG_LIMIT: usize = 1000;
/// PARITY: `_RunStream.SUBSCRIBER_QUEUE_LIMIT`.
pub const RUN_STREAM_SUBSCRIBER_QUEUE_LIMIT: usize = 256;
/// PARITY: `APIServerAdapter._RUN_STREAM_TTL`.
pub const RUN_STREAM_TTL: f64 = 300.0;
/// PARITY: `APIServerAdapter._RUN_STATUS_TTL`.
pub const RUN_STATUS_TTL: f64 = 3600.0;
/// PARITY: `_TOOL_COMPLETED_PREVIEW_MAX_CHARS`.
pub const TOOL_COMPLETED_PREVIEW_MAX_CHARS: usize = 500;

/// PARITY: `_SUBAGENT_EVENT_KEYS` (wire order).
pub const SUBAGENT_EVENT_KEYS: &[&str] = &[
    "goal",
    "task_count",
    "task_index",
    "subagent_id",
    "child_session_id",
    "delegation_id",
    "parent_id",
    "depth",
    "model",
    "tool_count",
    "status",
    "summary",
    "duration_seconds",
    "input_tokens",
    "output_tokens",
    "reasoning_tokens",
    "api_calls",
    "cost_usd",
    "files_read",
    "files_written",
    "output_tail",
];
/// PARITY: `_SUBAGENT_TEXT_KEYS` (force-redacted on the public stream).
pub const SUBAGENT_TEXT_KEYS: &[&str] = &["goal", "summary", "output_tail"];
/// PARITY: `_USAGE_FIELDS` (wire key, agent attribute), in wire order.
pub const USAGE_FIELDS: &[(&str, &str)] = &[
    ("input_tokens", "session_prompt_tokens"),
    ("output_tokens", "session_completion_tokens"),
    ("total_tokens", "session_total_tokens"),
    ("cache_read_tokens", "session_cache_read_tokens"),
    ("cache_write_tokens", "session_cache_write_tokens"),
];
/// PARITY: `_ROOM_CONTROL_PERMISSIONS` (suffix, permission).
pub const ROOM_CONTROL_PERMISSIONS: &[(&str, &str)] = &[
    ("/stop", "stop"),
    ("/resolve-unknown", "stop"),
    ("/approval", "approve"),
    ("/clarify", "approve"),
];

pub fn now_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

/// Python `bool(value)` on a JSON value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(v) => *v,
        Value::Number(v) => v.as_f64().is_some_and(|n| n != 0.0),
        Value::String(v) => !v.is_empty(),
        Value::Array(v) => !v.is_empty(),
        Value::Object(v) => !v.is_empty(),
    }
}

/// Python `str(value)` for the claim/header scalars upstream hashes.
fn py_str(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

fn f64_value(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

fn sha256_hex(parts: &[String]) -> String {
    let joined = parts.join("\0");
    format!("{:x}", Sha256::digest(joined.as_bytes()))
}

fn py_bool(value: Option<&Value>, default: bool) -> bool {
    match value {
        None | Some(Value::Null) => default,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => true,
            "0" | "false" | "no" | "off" => false,
            _ => default,
        },
        Some(v) => truthy(v),
    }
}

/// PARITY: `_coerce_request_bool` — only explicit bool-ish scalars count.
pub fn coerce_request_bool(value: Option<&Value>, default: bool) -> bool {
    py_bool(value, default)
}

/// PARITY: `_json_error` / `_openai_error` — the OpenAI-style error envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: u16,
    pub message: String,
    pub code: Option<String>,
    pub err_type: String,
}

impl ApiError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            code: None,
            err_type: "invalid_request_error".to_owned(),
        }
    }

    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    pub fn with_type(mut self, err_type: impl Into<String>) -> Self {
        self.err_type = err_type.into();
        self
    }

    /// The JSON body a handler would pass to `web.json_response(..., status=self.status)`.
    pub fn body(&self) -> Value {
        json!({"error": {
            "message": &self.message,
            "type": &self.err_type,
            "param": Value::Null,
            "code": &self.code,
        }})
    }
}

/// PARITY: `_run_not_found`.
pub fn run_not_found(run_id: &str) -> ApiError {
    ApiError::new(404, format!("Run not found: {run_id}")).with_code("run_not_found")
}

/// PARITY: `_steer_refused`.
pub fn steer_refused(run_id: &str) -> ApiError {
    ApiError::new(
        409,
        format!("Run is not currently accepting steer input: {run_id}"),
    )
    .with_code("run_not_accepting_steer")
}

/// PARITY: `_json_error` for `idempotency_key_conflict`.
pub fn idempotency_conflict() -> ApiError {
    ApiError::new(
        409,
        "Idempotency-Key was already used with a different request payload",
    )
    .with_code("idempotency_key_conflict")
}

/// PARITY: the `Idempotency-Key` header validation in `_handle_runs`.
pub fn validate_idempotency_key(key: &str) -> Result<(), ApiError> {
    // An empty header is unkeyed (upstream strips it), not an invalid key.
    let visible =
        key.chars().count() <= 255 && key.chars().all(|c| ('\u{21}'..='\u{7e}').contains(&c));
    if visible {
        Ok(())
    } else {
        Err(ApiError::new(
            400,
            "Idempotency-Key must be 1-255 visible ASCII characters",
        )
        .with_code("invalid_idempotency_key"))
    }
}

/// PARITY: `_room_grant_error_response` — 401 invalid grant, 403 revoked/superseded.
pub fn room_grant_error(reauthorization_required: bool) -> ApiError {
    if reauthorization_required {
        ApiError::new(403, "Room authorization needs to be renewed.")
            .with_code("room_reauthorization_required")
            .with_type("gateway_auth_error")
    } else {
        ApiError::new(401, "Room authorization is invalid or expired.")
            .with_code("invalid_room_grant")
            .with_type("gateway_auth_error")
    }
}

/// PARITY: `_run_event` — key order is part of the wire shape.
pub fn run_event(run_id: &str, name: &str, fields: Map<String, Value>) -> Value {
    let mut event = Map::new();
    event.insert("event".to_owned(), json!(name));
    event.insert("run_id".to_owned(), json!(run_id));
    event.insert("timestamp".to_owned(), json!(now_seconds()));
    for (key, value) in fields {
        event.insert(key, value);
    }
    Value::Object(event)
}

/// PARITY: `terminal_run_status`.
pub fn terminal_run_status(result: &Value) -> (String, Map<String, Value>) {
    let flag = |key: &str| result.get(key).is_some_and(truthy);
    let interrupted = flag("interrupted");
    let finished = !interrupted
        && !flag("failed")
        && !flag("partial")
        && result.get("completed").and_then(Value::as_bool) != Some(false);
    let status = if interrupted {
        "cancelled"
    } else if finished {
        "completed"
    } else {
        "failed"
    };
    let mut fields = Map::new();
    fields.insert("completed".to_owned(), json!(finished));
    fields.insert("partial".to_owned(), json!(flag("partial")));
    fields.insert("interrupted".to_owned(), json!(interrupted));
    if !finished && result.get("turn_exit_reason").is_some_and(truthy) {
        fields.insert(
            "turn_exit_reason".to_owned(),
            json!(py_str(result.get("turn_exit_reason").unwrap())),
        );
    }
    if result.get("pending_steer").is_some_and(truthy) {
        fields.insert(
            "pending_steer".to_owned(),
            result.get("pending_steer").unwrap().clone(),
        );
    }
    (status.to_owned(), fields)
}

/// PARITY: `_tool_completed_preview` — redact BEFORE truncation.
pub fn tool_completed_preview(result: &Value, redact: &dyn Fn(&str) -> String) -> String {
    if matches!(result, Value::Null) {
        return String::new();
    }
    let text = match result {
        Value::String(s) => s.clone(),
        other => serde_json::to_string(other).unwrap_or_default(),
    };
    let preview = redact(&text);
    let count = preview.chars().count();
    if count <= TOOL_COMPLETED_PREVIEW_MAX_CHARS {
        preview
    } else {
        let keep = TOOL_COMPLETED_PREVIEW_MAX_CHARS - 3;
        let head: String = preview.chars().take(keep).collect();
        format!("{head}...")
    }
}

fn call_id(kwargs: &Map<String, Value>) -> Option<Value> {
    kwargs
        .get("tool_call_id")
        .filter(|v| truthy(v))
        .map(|v| v.clone())
}

fn insert_call_id(fields: &mut Map<String, Value>, kwargs: &Map<String, Value>) {
    if let Some(id) = call_id(kwargs) {
        fields.insert("tool_call_id".to_owned(), id);
    }
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// PARITY: `_make_run_event_callback` plus `_FIXED_EVENT_FIELDS` — build one
/// public-stream event. `_thinking` and unlisted event types are dropped.
pub fn event_callback_event(
    run_id: &str,
    event_type: &str,
    tool_name: Option<&str>,
    preview: Option<&str>,
    kwargs: &Map<String, Value>,
    redact: &dyn Fn(&str) -> String,
) -> Option<Value> {
    let mut fields = Map::new();
    match event_type {
        "tool.started" => {
            fields.insert(
                "tool".to_owned(),
                tool_name.map(|name| json!(name)).unwrap_or(Value::Null),
            );
            fields.insert(
                "preview".to_owned(),
                preview.map(|text| json!(text)).unwrap_or(Value::Null),
            );
            insert_call_id(&mut fields, kwargs);
        }
        "tool.completed" => {
            fields.insert(
                "tool".to_owned(),
                tool_name.map(|name| json!(name)).unwrap_or(Value::Null),
            );
            fields.insert(
                "duration".to_owned(),
                json!(round3(f64_value(kwargs.get("duration")).unwrap_or(0.0))),
            );
            fields.insert(
                "error".to_owned(),
                json!(truthy(kwargs.get("is_error").unwrap_or(&Value::Null))),
            );
            insert_call_id(&mut fields, kwargs);
            fields.insert(
                "preview".to_owned(),
                json!(tool_completed_preview(
                    kwargs.get("result").unwrap_or(&Value::Null),
                    redact
                )),
            );
        }
        "reasoning.available" => {
            fields.insert("text".to_owned(), json!(preview.unwrap_or("")));
        }
        "subagent.start" | "subagent.complete" => {
            if let Some(text) = preview {
                fields.insert("preview".to_owned(), json!(redact(text)));
            }
            for key in SUBAGENT_EVENT_KEYS {
                let Some(value) = kwargs.get(*key).filter(|v| !matches!(v, Value::Null)) else {
                    continue;
                };
                if SUBAGENT_TEXT_KEYS.contains(key) && matches!(value, Value::String(_)) {
                    fields.insert((*key).to_owned(), json!(redact(&py_str(value))));
                } else {
                    fields.insert((*key).to_owned(), value.clone());
                }
            }
        }
        _ => return None,
    }
    Some(run_event(run_id, event_type, fields))
}

/// PARITY: `_RUN_STREAM_SUBSCRIBER_OVERFLOW` — a slow subscriber is detached
/// and gets one overflow item instead of unbounded buffering.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamItem {
    Event(Value),
    Terminal,
    Overflow,
}

/// PARITY: one `asyncio.Queue` in `_RunStream.subscribers`.
#[derive(Debug, Clone)]
pub struct Subscriber {
    pub queue: VecDeque<(u64, StreamItem)>,
    pub limit: usize,
}

/// PARITY: `_RunStream` — sequence and retain one run's events while fanning
/// out to SSE clients. The asyncio queue is replaced by an id-keyed buffer;
/// all sequencing, replay, TTL and overflow decisions are the same.
#[derive(Debug)]
pub struct RunStream {
    pub subscribers: BTreeMap<u64, Subscriber>,
    pub backlog: VecDeque<(u64, StreamItem)>,
    pub next_seq: u64,
    pub terminal: bool,
    /// The subscriber id dropped by the most recent overflow, for callers that
    /// need to log a slow consumer (upstream drops the queue reference instead).
    pub last_overflow_subscriber: Option<u64>,
    next_subscriber: u64,
}

impl Default for RunStream {
    fn default() -> Self {
        Self::new()
    }
}

impl RunStream {
    pub fn new() -> Self {
        Self {
            subscribers: BTreeMap::new(),
            backlog: VecDeque::with_capacity(RUN_STREAM_BACKLOG_LIMIT),
            next_seq: 0,
            terminal: false,
            last_overflow_subscriber: None,
            next_subscriber: 0,
        }
    }

    /// PARITY: `put_nowait` — returns the assigned sequence, or `None` after
    /// the terminal item (upstream returns early when `self.terminal`).
    pub fn put_nowait(&mut self, event: Option<Value>) -> Option<u64> {
        if self.terminal {
            return None;
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        let item = match event {
            Some(event) => StreamItem::Event(event),
            None => {
                self.terminal = true;
                StreamItem::Terminal
            }
        };
        if self.backlog.len() >= RUN_STREAM_BACKLOG_LIMIT {
            self.backlog.pop_front();
        }
        self.backlog.push_back((seq, item.clone()));

        let mut overflowed = Vec::new();
        for (&id, subscriber) in self.subscribers.iter_mut() {
            if subscriber.queue.len() >= subscriber.limit {
                overflowed.push(id);
                continue;
            }
            subscriber.queue.push_back((seq, item.clone()));
        }
        for id in overflowed {
            if let Some(mut subscriber) = self.subscribers.remove(&id) {
                subscriber.queue.clear();
                subscriber.queue.push_back((seq, StreamItem::Overflow));
                self.last_overflow_subscriber = Some(id);
            }
        }
        Some(seq)
    }

    /// PARITY: `attach(last_seq)` — replay only strictly newer sequences and
    /// leave headroom for events produced while replay is being written.
    pub fn attach(&mut self, last_seq: i64) -> (u64, Vec<(u64, StreamItem)>) {
        let replay: Vec<(u64, StreamItem)> = self
            .backlog
            .iter()
            .filter(|(seq, _)| (*seq as i64) > last_seq)
            .cloned()
            .collect();
        let id = self.next_subscriber;
        self.next_subscriber += 1;
        let limit = RUN_STREAM_SUBSCRIBER_QUEUE_LIMIT.saturating_add(replay.len());
        self.subscribers.insert(
            id,
            Subscriber {
                queue: VecDeque::from(replay.clone()),
                limit,
            },
        );
        (id, replay)
    }

    /// PARITY: `detach`.
    pub fn detach(&mut self, id: u64) -> bool {
        self.subscribers.remove(&id).is_some()
    }

    /// Take a subscriber's pending items, as the SSE writer drains its queue.
    pub fn drain(&mut self, id: u64) -> Vec<(u64, StreamItem)> {
        self.subscribers
            .get_mut(&id)
            .map(|subscriber| subscriber.queue.drain(..).collect())
            .unwrap_or_default()
    }
}

/// PARITY: `_run_idempotency_scope` for the non-room path. Never stores a key.
pub fn idempotency_scope(profile: &str, api_key: &str) -> String {
    let profile = if profile.is_empty() {
        "default"
    } else {
        profile
    };
    let key = if api_key.is_empty() {
        "unauthenticated-test-listener"
    } else {
        api_key
    };
    sha256_hex(&[profile.to_owned(), key.to_owned()])
}

/// PARITY: `room_run_scope` — one namespace per room member, not per grant.
pub fn room_run_scope(claims: &Map<String, Value>) -> String {
    let keys = [
        "room_id",
        "home_install_id",
        "authority_gateway_id",
        "authority_epoch",
        "member_id",
        "target_install_id",
        "target_profile",
    ];
    sha256_hex(
        &keys
            .iter()
            .map(|key| py_str(claims.get(*key).unwrap_or(&Value::Null)))
            .collect::<Vec<_>>(),
    )
}

/// PARITY: `_room_permission_for`.
pub fn room_permission_for(method: &str, path: &str) -> &'static str {
    for (suffix, permission) in ROOM_CONTROL_PERMISSIONS {
        if path.ends_with(suffix) {
            return permission;
        }
    }
    if method == "GET" {
        "status"
    } else {
        "dispatch"
    }
}

/// PARITY: `_uses_room_run_auth`.
pub fn uses_room_run_auth(path: &str, room_token_present: bool) -> bool {
    path.ends_with("/v1/runs") && room_token_present
}

/// PARITY: `_room_retention_until` — claims are `status_expires_at` then
/// `expires_at`, clamped at zero.
pub fn room_retention_until(claims: &Map<String, Value>) -> f64 {
    let raw: f64 = claims
        .get("status_expires_at")
        .filter(|v| truthy(v))
        .or_else(|| claims.get("expires_at"))
        .and_then(|value| f64_value(Some(value)))
        .unwrap_or(0.0);
    raw.max(0.0)
}

/// Canonical `json.dumps(sort_keys=True, separators=(",", ":"), ensure_ascii=False)`.
fn canonical_json(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => serde_json::to_string(s).unwrap_or_default(),
        Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(canonical_json)
                .collect::<Vec<_>>()
                .join(",")
        ),
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let body = keys
                .iter()
                .map(|key| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(key.as_str()).unwrap_or_default(),
                        canonical_json(map.get(key.as_str()).unwrap_or(&Value::Null))
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            format!("{{{body}}}")
        }
    }
}

/// PARITY: `_run_idempotency_identity` — `(scope, fingerprint)`; empty for
/// unkeyed requests, SHA-256 of the canonical body/session-key pair otherwise.
pub fn run_idempotency_identity(
    body: &Value,
    gateway_session_key: Option<&str>,
    idempotency_key: &str,
    scope: &str,
) -> (String, String) {
    if idempotency_key.is_empty() {
        return (String::new(), String::new());
    }
    let mut envelope = Map::new();
    envelope.insert("body".to_owned(), body.clone());
    envelope.insert(
        "gateway_session_key".to_owned(),
        json!(gateway_session_key.unwrap_or("")),
    );
    let fingerprint = sha256_hex(&[canonical_json(&Value::Object(envelope))]);
    (scope.to_owned(), fingerprint)
}

/// PARITY: `_accepted_response` body.
pub fn accepted_response(run_id: &str, status: &str, replayed: bool) -> Value {
    json!({"run_id": run_id, "status": status, "replayed": replayed})
}

/// PARITY: `_run_user_message`.
pub fn run_user_message(raw_input: Option<&Value>) -> Result<String, ApiError> {
    let Some(raw) = raw_input.filter(|v| truthy(v)) else {
        return Err(ApiError::new(400, "Missing 'input' field"));
    };
    let message = match raw {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .last()
            .and_then(|item| item.get("content"))
            .map(py_str)
            .unwrap_or_default(),
        _ => String::new(),
    };
    if message.is_empty() {
        return Err(ApiError::new(400, "No user message found in input"));
    }
    Ok(message)
}

/// PARITY: `_resolve_conversation_history` result.
#[derive(Debug, Clone)]
pub struct HistoryResolution {
    pub history: Vec<Value>,
    pub instructions: Option<Value>,
    pub stored_session_id: Option<String>,
}

/// PARITY: `_resolve_conversation_history` — explicit history > response chain
/// > all-but-last `input` messages. `stored` resolves a ResponseStore entry.
pub fn resolve_conversation_history(
    body: &Value,
    raw_input: Option<&Value>,
    stored: &dyn Fn(&str) -> Option<Map<String, Value>>,
) -> Result<HistoryResolution, ApiError> {
    let mut instructions = body.get("instructions").cloned();
    let previous_response_id = body
        .get("previous_response_id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let mut history = Vec::new();

    if let Some(raw_history) = body.get("conversation_history").filter(|v| truthy(v)) {
        let Some(entries) = raw_history.as_array() else {
            return Err(ApiError::new(
                400,
                "'conversation_history' must be an array of message objects",
            ));
        };
        for (index, entry) in entries.iter().enumerate() {
            let valid = entry
                .as_object()
                .is_some_and(|map| map.contains_key("role") && map.contains_key("content"));
            if !valid {
                return Err(ApiError::new(
                    400,
                    format!("conversation_history[{index}] must have 'role' and 'content' fields"),
                ));
            }
            let map = entry.as_object().unwrap();
            history.push(json!({
                "role": py_str(map.get("role").unwrap()),
                "content": py_str(map.get("content").unwrap()),
            }));
        }
    }

    let mut stored_session_id = None;
    if history.is_empty() {
        if let Some(response_id) = previous_response_id.as_deref() {
            if let Some(record) = stored(response_id) {
                if let Some(entries) = record.get("conversation_history").and_then(Value::as_array)
                {
                    history.extend(entries.iter().cloned());
                }
                stored_session_id = record.get("session_id").map(py_str);
                if instructions.is_none() {
                    instructions = record.get("instructions").cloned();
                }
            }
        }
    }

    if history.is_empty() {
        if let Some(items) = raw_input.and_then(Value::as_array) {
            if items.len() > 1 {
                for message in &items[..items.len() - 1] {
                    let Some(map) = message.as_object() else {
                        continue;
                    };
                    let (Some(role), Some(content)) = (map.get("role"), map.get("content")) else {
                        continue;
                    };
                    if !truthy(role) || !truthy(content) {
                        continue;
                    }
                    let text = match content {
                        Value::Array(blocks) => blocks
                            .iter()
                            .filter_map(|block| {
                                let block = block.as_object()?;
                                if block.get("type").and_then(Value::as_str) == Some("text") {
                                    Some(py_str(block.get("text").unwrap_or(&Value::Null)))
                                } else {
                                    None
                                }
                            })
                            .collect::<Vec<_>>()
                            .join(" "),
                        other => py_str(other),
                    };
                    history.push(json!({"role": py_str(role), "content": text}));
                }
            }
        }
    }

    Ok(HistoryResolution {
        history,
        instructions,
        stored_session_id,
    })
}

/// PARITY: `_set_run_status` — `(status body, should_persist)`.
pub fn set_run_status(
    current: Option<&Map<String, Value>>,
    run_id: &str,
    status: &str,
    mut fields: Map<String, Value>,
    shutdown_requested_at: Option<f64>,
    now: f64,
) -> (Map<String, Value>, bool) {
    let mut current = current.cloned().unwrap_or_default();
    let previous_status = current.get("status").map(py_str).unwrap_or_default();
    // Python evaluates fields.pop() even when created_at is already present.
    let created_at = fields.remove("created_at").unwrap_or_else(|| json!(now));
    let field_names: BTreeSet<String> = fields.keys().cloned().collect();
    let had_created_at = current.contains_key("created_at");

    current.insert("object".to_owned(), json!("hermes.run"));
    current.insert("run_id".to_owned(), json!(run_id));
    current.insert("status".to_owned(), json!(status));
    current.insert("updated_at".to_owned(), json!(now));
    if !had_created_at {
        current.insert("created_at".to_owned(), created_at);
    }
    for (key, value) in fields {
        current.insert(key, value);
    }
    if let Some(marker) = shutdown_requested_at {
        if !TERMINAL_STATUSES.contains(&status) && !current.contains_key("shutdown_requested_at") {
            current.insert("shutdown_requested_at".to_owned(), json!(marker));
        }
    }
    if status != "waiting_for_approval" {
        current.remove("approval");
    }

    let should_persist = previous_status != status
        || TERMINAL_STATUSES.contains(&status)
        || field_names.iter().any(|key| {
            matches!(
                key.as_str(),
                "output"
                    | "error"
                    | "usage"
                    | "pending_steer"
                    | "session_id"
                    | "shutdown_requested_at"
            )
        });
    (current, should_persist)
}

/// PARITY: `_run_usage` — missing/non-numeric counters read as zero.
pub fn run_usage(agent: &Map<String, Value>) -> Map<String, Value> {
    let mut usage = Map::new();
    for (wire, attribute) in USAGE_FIELDS {
        let value = match agent.get(*attribute) {
            Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
            Some(Value::String(s)) => s.parse::<i64>().ok(),
            _ => None,
        };
        usage.insert((*wire).to_owned(), json!(value.unwrap_or(0)));
    }
    usage
}

/// PARITY: `_served_runtime` — non-string attributes read as `""`.
pub fn served_runtime(provider: Option<&Value>, model: Option<&Value>) -> Map<String, Value> {
    let string = |value: Option<&Value>| match value {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    let mut runtime = Map::new();
    runtime.insert("provider".to_owned(), json!(string(provider)));
    runtime.insert("model".to_owned(), json!(string(model)));
    runtime
}

/// PARITY: the stale-owner half of `_durable_run_status`.
pub fn interrupted_for_dead_owner(
    status: &Map<String, Value>,
    alive: bool,
    now: f64,
) -> Option<Map<String, Value>> {
    let current = status.get("status").map(py_str).unwrap_or_default();
    if TERMINAL_STATUSES.contains(&current.as_str()) || alive {
        return None;
    }
    let mut status = status.clone();
    status.insert("status".to_owned(), json!("interrupted"));
    status.insert(
        "error".to_owned(),
        json!("The gateway restarted before this run settled."),
    );
    status.insert("last_event".to_owned(), json!("run.interrupted"));
    status.insert("updated_at".to_owned(), json!(now));
    Some(status)
}

/// PARITY: `_request_owns_run` — ownerless state fails closed unless a durable
/// record under the caller's scope (or the authority) says it owns the run.
pub fn request_owns_run(
    owner: Option<&str>,
    scope: &str,
    store_owns_run: bool,
    authority_owns_run: bool,
) -> bool {
    match owner {
        Some(owner) => owner == scope,
        None => store_owns_run || authority_owns_run,
    }
}

/// PARITY: the run-keyed tables in `_forget_run`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunTable {
    Statuses,
    Streams,
    StreamsCreated,
    Owners,
    IdempotencyIds,
    ActiveAgents,
    ActiveTasks,
    ApprovalSessions,
    Stopping,
    ShutdownInterrupted,
}

/// PARITY: adapter-owned live/durable run state from `_initialize_run_state`.
#[derive(Debug, Default)]
pub struct RunState {
    pub run_streams: BTreeMap<String, RunStream>,
    pub run_streams_created: BTreeMap<String, f64>,
    pub run_statuses: BTreeMap<String, Map<String, Value>>,
    pub run_owners: BTreeMap<String, String>,
    pub run_idempotency_ids: BTreeSet<String>,
    pub stopping_run_ids: BTreeSet<String>,
    pub shutdown_interrupted_run_ids: BTreeSet<String>,
    pub run_approval_sessions: BTreeMap<String, String>,
    pub active_run_agents: BTreeSet<String>,
    pub active_run_tasks: BTreeSet<String>,
    pub shutdown_requested_at: Option<f64>,
}

impl RunState {
    /// PARITY: `_set_run_status`.
    pub fn set_status(
        &mut self,
        run_id: &str,
        status: &str,
        fields: Map<String, Value>,
        now: f64,
    ) -> Map<String, Value> {
        let (body, _) = set_run_status(
            self.run_statuses.get(run_id),
            run_id,
            status,
            fields,
            self.shutdown_requested_at,
            now,
        );
        self.run_statuses.insert(run_id.to_owned(), body.clone());
        body
    }

    /// PARITY: `_forget_run` for an explicit set of run-keyed tables.
    pub fn forget_from(&mut self, run_id: &str, tables: &[RunTable]) {
        for table in tables {
            match table {
                RunTable::Statuses => {
                    self.run_statuses.remove(run_id);
                }
                RunTable::Streams => {
                    self.run_streams.remove(run_id);
                }
                RunTable::StreamsCreated => {
                    self.run_streams_created.remove(run_id);
                }
                RunTable::Owners => {
                    self.run_owners.remove(run_id);
                }
                RunTable::IdempotencyIds => {
                    self.run_idempotency_ids.remove(run_id);
                }
                RunTable::ActiveAgents => {
                    self.active_run_agents.remove(run_id);
                }
                RunTable::ActiveTasks => {
                    self.active_run_tasks.remove(run_id);
                }
                RunTable::ApprovalSessions => {
                    self.run_approval_sessions.remove(run_id);
                }
                RunTable::Stopping => {
                    self.stopping_run_ids.remove(run_id);
                }
                RunTable::ShutdownInterrupted => {
                    self.shutdown_interrupted_run_ids.remove(run_id);
                }
            }
        }
        self.release_run_owner_if_forgotten(run_id);
    }

    /// PARITY: `_release_run_owner_if_forgotten` — ownership outlives every
    /// surface protecting it.
    pub fn release_run_owner_if_forgotten(&mut self, run_id: &str) {
        let live = !self.run_statuses.contains_key(run_id)
            && !self.active_run_agents.contains(run_id)
            && !self.active_run_tasks.contains(run_id)
            && !self.run_streams.contains_key(run_id)
            && !self.run_approval_sessions.contains_key(run_id);
        if live {
            self.run_owners.remove(run_id);
        }
    }

    /// PARITY: `_retire_live_run`.
    pub fn retire_live_run(&mut self, run_id: &str) {
        self.forget_from(
            run_id,
            &[
                RunTable::ActiveAgents,
                RunTable::ActiveTasks,
                RunTable::ApprovalSessions,
                RunTable::Stopping,
                RunTable::ShutdownInterrupted,
            ],
        );
    }

    /// PARITY: `_drop_run_transport`.
    pub fn drop_run_transport(&mut self, run_id: &str) {
        self.forget_from(run_id, &[RunTable::Streams, RunTable::StreamsCreated]);
    }

    /// PARITY: `_mark_shutdown_requested` — marker only on live runs.
    pub fn mark_shutdown_requested(&mut self, now: f64) -> usize {
        if self.shutdown_requested_at.is_none() {
            self.shutdown_requested_at = Some(now);
        }
        let marker = self.shutdown_requested_at.unwrap();
        let mut marked = 0;
        let ids: Vec<String> = self.run_statuses.keys().cloned().collect();
        for run_id in ids {
            let status = self
                .run_statuses
                .get(&run_id)
                .map(|body| py_str(body.get("status").unwrap_or(&Value::Null)))
                .unwrap_or_default();
            if TERMINAL_STATUSES.contains(&status.as_str())
                || self.run_statuses[&run_id].contains_key("shutdown_requested_at")
            {
                continue;
            }
            let mut fields = Map::new();
            fields.insert("shutdown_requested_at".to_owned(), json!(marker));
            self.set_status(&run_id, &status, fields, now);
            marked += 1;
        }
        marked
    }

    /// PARITY: `_mark_shutdown_interrupted_runs`.
    pub fn mark_shutdown_interrupted_runs<'a>(
        &mut self,
        run_ids: impl IntoIterator<Item = &'a str>,
        now: f64,
    ) {
        for run_id in run_ids {
            self.shutdown_interrupted_run_ids.insert(run_id.to_owned());
            let mut fields = Map::new();
            fields.insert(
                "error".to_owned(),
                json!("Gateway shutdown interrupted the run."),
            );
            fields.insert("last_event".to_owned(), json!("run.interrupted"));
            self.set_status(run_id, "interrupted", fields, now);
        }
    }

    /// PARITY: `_sweep_orphaned_runs_once` — transport TTL bounds buffering;
    /// live control state survives until its task returns.
    pub fn sweep_orphaned_runs_once(&mut self, now: f64) {
        let stream_ids: Vec<String> = self.run_streams_created.keys().cloned().collect();
        for run_id in stream_ids {
            let created = self
                .run_streams_created
                .get(&run_id)
                .copied()
                .unwrap_or(0.0);
            let subscribed = self
                .run_streams
                .get(&run_id)
                .is_some_and(|stream| !stream.subscribers.is_empty());
            if now - created <= RUN_STREAM_TTL || subscribed {
                continue;
            }
            self.drop_run_transport(&run_id);
            if !self.active_run_tasks.contains(&run_id) {
                self.retire_live_run(&run_id);
            }
        }
        let status_ids: Vec<String> = self.run_statuses.keys().cloned().collect();
        for run_id in status_ids {
            let Some(status) = self.run_statuses.get(&run_id) else {
                continue;
            };
            let name = status.get("status").map(py_str).unwrap_or_default();
            let updated = f64_value(status.get("updated_at")).unwrap_or(0.0);
            if ["completed", "failed", "cancelled"].contains(&name.as_str())
                && now - updated > RUN_STATUS_TTL
            {
                self.forget_from(&run_id, &[RunTable::Statuses, RunTable::IdempotencyIds]);
            }
        }
    }
}

/// PARITY: `canonical_approval_choice` — aliases collapse to the narrowest scope.
pub fn canonical_approval_choice(choice: Option<&Value>) -> String {
    let Some(Value::String(raw)) = choice else {
        return String::new();
    };
    let normalized = raw.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "approve" | "approved" | "allow" => "once".to_owned(),
        other => other.to_owned(),
    }
}

/// PARITY: the validated fields from `_handle_run_approval`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequest {
    pub choice: String,
    pub request_id: String,
    pub resolve_all: bool,
}

/// PARITY: `_handle_run_approval`'s validation table.
pub fn validate_approval_request(
    body: &Value,
    room_scoped: bool,
    run_id: &str,
    has_approval_session: bool,
) -> Result<ApprovalRequest, ApiError> {
    let raw_request_id = body.get("request_id");
    let request_id = raw_request_id
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_owned();
    let choice = canonical_approval_choice(body.get("choice"));
    let resolve_all = coerce_request_bool(body.get("all"), false)
        || coerce_request_bool(body.get("resolve_all"), false);
    let allowed: &[&str] = if room_scoped {
        &["deny", "once"]
    } else {
        &["always", "deny", "once", "session"]
    };
    for (failed, message, code, status) in [
        (
            raw_request_id.is_some() && (request_id.is_empty() || request_id.chars().count() > 256),
            "Approval request_id is invalid.".to_owned(),
            "invalid_approval_request",
            400,
        ),
        (
            !allowed.contains(&choice.as_str()),
            format!(
                "Invalid approval choice; expected one of: {}",
                allowed.join(", ")
            ),
            "invalid_approval_choice",
            400,
        ),
        (
            room_scoped && resolve_all,
            "Room approvals can resolve only one exact request".to_owned(),
            "invalid_approval_scope",
            400,
        ),
        (
            room_scoped && request_id.is_empty(),
            "Room approvals require the exact request_id.".to_owned(),
            "approval_request_required",
            400,
        ),
        (
            !has_approval_session,
            format!("Run has no active approval session: {run_id}"),
            "approval_not_active",
            409,
        ),
    ] {
        if failed {
            return Err(ApiError::new(status, message).with_code(code));
        }
    }
    Ok(ApprovalRequest {
        choice,
        request_id,
        resolve_all,
    })
}

/// PARITY: the authority-mode room approval guard in `_handle_run_approval`.
pub fn validate_authority_room_choice(
    authority_mode: bool,
    room_scoped: bool,
    choice: &str,
) -> Result<(), ApiError> {
    if authority_mode && room_scoped && !matches!(choice, "once" | "deny") {
        return Err(ApiError::new(400, "Room approvals require once or deny"));
    }
    Ok(())
}

/// PARITY: the steer text key precedence in `_handle_steer_run`.
pub fn steer_input(body: &Value) -> Option<&Value> {
    ["input", "message", "text"]
        .iter()
        .find_map(|key| body.get(*key).filter(|value| truthy(value)))
}

/// PARITY: `_handle_steer_run`'s status, input, and agent checks.
pub fn validate_steer(
    run_id: &str,
    status: &str,
    has_agent: bool,
    body: &Value,
    normalize: &dyn Fn(&Value) -> String,
) -> Result<String, ApiError> {
    if status != "running" || !has_agent {
        return Err(steer_refused(run_id));
    }
    let text = normalize(steer_input(body).unwrap_or(&Value::Null));
    let text = text.trim();
    if text.is_empty() {
        return Err(ApiError::new(
            400,
            "Missing non-empty steer text; expected 'input', 'message', or 'text'.",
        )
        .with_code("invalid_steer_input"));
    }
    Ok(text.to_owned())
}

/// PARITY: `_handle_stop_run`'s decision; a terminal run answers with its
/// current status body, a run with no agent/task with `run_not_active`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopDecision {
    CurrentStatus,
    NotActive,
    Stopping,
}

pub fn stop_decision(status: &str, has_agent_or_task: bool) -> StopDecision {
    if TERMINAL_STATUSES.contains(&status) {
        StopDecision::CurrentStatus
    } else if !has_agent_or_task {
        StopDecision::NotActive
    } else {
        StopDecision::Stopping
    }
}

pub fn run_not_active(run_id: &str) -> ApiError {
    ApiError::new(
        409,
        format!("Run is not active in this gateway process: {run_id}"),
    )
    .with_code("run_not_active")
}

/// PARITY: `Last-Event-ID` / `last_seq` parsing in `_handle_run_events`.
pub fn parse_last_event_id(raw: Option<&str>) -> i64 {
    match raw.and_then(|value| value.trim().parse::<i64>().ok()) {
        Some(seq) => seq.max(-1),
        None => -1,
    }
}

/// `json.dumps(ensure_ascii=True)` on the SSE wire (serde_json emits raw UTF-8).
fn sse_json(payload: &Value) -> String {
    let raw = serde_json::to_string(payload).unwrap_or_default();
    let mut escaped = String::with_capacity(raw.len());
    for character in raw.chars() {
        if character.is_ascii() {
            escaped.push(character);
            continue;
        }
        let code = character as u32;
        if code <= 0xffff {
            escaped.push_str(&format!("\\u{code:04x}"));
        } else {
            let offset = code - 0x10000;
            let high = 0xd800 + (offset >> 10);
            let low = 0xdc00 + (offset & 0x3ff);
            escaped.push_str(&format!("\\u{high:04x}\\u{low:04x}"));
        }
    }
    escaped
}

/// PARITY: `_api_server._sse_frame` — `id`/`event` lines then the JSON frame.
pub fn sse_frame(payload: &Value, event: Option<&str>, id: Option<u64>) -> String {
    let mut frame = String::new();
    if let Some(id) = id {
        frame.push_str(&format!("id: {id}\n"));
    }
    if let Some(event) = event.filter(|name| !name.is_empty()) {
        frame.push_str(&format!("event: {event}\n"));
    }
    frame.push_str(&format!("data: {}\n\n", sse_json(payload)));
    frame
}

/// PARITY: the `replay.truncated` event written before a resumed backlog.
pub fn replay_truncation(run_id: &str, oldest_retained_seq: u64, requested: Option<i64>) -> Value {
    let mut fields = Map::new();
    fields.insert("oldest_retained_seq".to_owned(), json!(oldest_retained_seq));
    if let Some(seq) = requested {
        fields.insert("requested_seq".to_owned(), json!(seq));
    }
    run_event(run_id, "replay.truncated", fields)
}

/// PARITY: a subscriber's wire payload, with `seq` stamped last.
pub fn sse_payload(seq: u64, item: &StreamItem) -> Option<Value> {
    match item {
        StreamItem::Event(payload) => {
            let mut payload = payload.clone();
            payload
                .as_object_mut()?
                .insert("seq".to_owned(), json!(seq));
            Some(payload)
        }
        StreamItem::Terminal | StreamItem::Overflow => None,
    }
}
