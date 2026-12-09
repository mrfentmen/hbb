//! Port of `plugins/platforms/a2a/protocol.py` (pinned `a6d60ed`): A2A v1.0
//! wire shapes, task store, turn/rate guards, metrics, and conversation logs.
//!
//! The upstream module reads `A2A_*` values from the process environment and
//! `HERMES_HOME` for logs. This crate must not read either, so callers inject
//! those values: [`AgentCardParams`] carries provider fields, `max_pingpong_turns`
//! takes the parsed override, [`RateLimiter::allow`] takes the configured limit,
//! and the persistence functions take a base directory. All wire shapes and
//! state transitions are the upstream ones (SCREAMING_SNAKE_CASE states/roles,
//! member-presence Parts/events, SSE closure as a comment).
//!
//! Random ids are SHA-256-derived from a monotonic clock, process id and an
//! atomic counter instead of Python's `uuid4().hex`; they keep the observable
//! 32-hex shape and uniqueness without a new dependency.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const PROTOCOL_VERSION: &str = "1.0";

pub const STATE_SUBMITTED: &str = "TASK_STATE_SUBMITTED";
pub const STATE_WORKING: &str = "TASK_STATE_WORKING";
pub const STATE_INPUT_REQUIRED: &str = "TASK_STATE_INPUT_REQUIRED";
pub const STATE_COMPLETED: &str = "TASK_STATE_COMPLETED";
pub const STATE_FAILED: &str = "TASK_STATE_FAILED";
pub const STATE_CANCELED: &str = "TASK_STATE_CANCELED";
pub const STATE_REJECTED: &str = "TASK_STATE_REJECTED";
pub const TERMINAL_STATES: [&str; 4] = [
    STATE_COMPLETED,
    STATE_FAILED,
    STATE_CANCELED,
    STATE_REJECTED,
];
pub const ROLE_USER: &str = "ROLE_USER";
pub const ROLE_AGENT: &str = "ROLE_AGENT";

pub const INPUT_REQUIRED_MARKER: &str = "[INPUT_REQUIRED]";

pub const ERR_PARSE: i64 = -32700;
pub const ERR_INVALID_PARAMS: i64 = -32602;
pub const ERR_METHOD_NOT_FOUND: i64 = -32601;
pub const ERR_TASK_NOT_FOUND: i64 = -32001;
pub const ERR_TASK_NOT_CANCELABLE: i64 = -32002;
pub const ERR_UNAUTHORIZED: i64 = -32050;
pub const ERR_RATE_LIMITED: i64 = -32051;
pub const ERR_UNTRUSTED_PEER: i64 = -32052;

pub const DEFAULT_MAX_PINGPONG: i64 = 5;
pub const HARD_MAX_PINGPONG: i64 = 20;
pub const DEFAULT_RATE_LIMIT: i64 = 60;
pub const RATE_WINDOW: f64 = 60.0;

static ID_COUNTER: AtomicU64 = AtomicU64::new(0);

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(v)) => *v,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|v| v != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}

fn unix_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn hex16(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest[..8].iter().map(|b| format!("{:02x}", *b)).collect()
}

fn random_hex16() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut seed = Vec::with_capacity(24);
    seed.extend_from_slice(&nanos.to_le_bytes());
    seed.extend_from_slice(&(std::process::id() as u64).to_le_bytes());
    seed.extend_from_slice(&ID_COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    hex16(&seed)
}

fn random_uuid_hex() -> String {
    format!("{}{}", random_hex16(), random_hex16())
}

/// A2A v1.0 UTC timestamp with millisecond precision.
pub fn now_iso() -> String {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!(
        "{}.{:03}Z",
        civil_timestamp(duration.as_secs() as i64),
        duration.subsec_millis()
    )
}

fn civil_timestamp(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let rem = seconds.rem_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let adjusted_year = year + i64::from(month <= 2);
    format!(
        "{adjusted_year:04}-{:02}-{day:02}T{:02}:{:02}:{:02}",
        month,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Upstream `max_pingpong_turns()` with the parsed `A2A_MAX_PINGPONG_TURNS`
/// override injected by the caller instead of read from the environment.
pub fn max_pingpong_turns(override_value: Option<i64>) -> i64 {
    override_value
        .unwrap_or(DEFAULT_MAX_PINGPONG)
        .clamp(1, HARD_MAX_PINGPONG)
}

/// Caller-supplied values for the environment-backed fields of `build_agent_card`.
#[derive(Debug, Clone)]
pub struct AgentCardParams<'a> {
    pub name: &'a str,
    pub url: &'a str,
    pub description: &'a str,
    pub skills: Vec<Value>,
    pub streaming: bool,
    pub push_notifications: bool,
    pub auth_required: bool,
    pub tenant: &'a str,
    pub provider_org: &'a str,
    pub provider_url: &'a str,
}

/// A2A v1.0 Agent Card; `tenant` is the optional routing key clients echo back.
pub fn build_agent_card(params: AgentCardParams<'_>) -> Value {
    let mut iface = json!({
        "url": params.url,
        "protocolBinding": "JSONRPC",
        "protocolVersion": PROTOCOL_VERSION,
    });
    if !params.tenant.is_empty() {
        iface.as_object_mut().expect("card interface").insert(
            "tenant".to_string(),
            Value::String(params.tenant.to_string()),
        );
    }
    let org = if params.provider_org.is_empty() {
        "Hermes Agent"
    } else {
        params.provider_org
    };
    let provider_url = if params.provider_url.is_empty() {
        params.url
    } else {
        params.provider_url
    };
    let mut card = json!({
        "name": params.name,
        "description": params.description,
        "url": params.url,
        "version": "1.0.0",
        "provider": {"organization": org, "url": provider_url},
        "supportedInterfaces": [iface],
        "capabilities": {
            "streaming": params.streaming,
            "pushNotifications": params.push_notifications,
            "stateTransitionHistory": false,
            "extendedAgentCard": false,
        },
        "defaultInputModes": ["text/plain"],
        "defaultOutputModes": ["text/plain"],
        "skills": params.skills,
    });
    if params.auth_required {
        card["securitySchemes"] = json!({"bearer": {"type": "http", "scheme": "bearer"}});
        card["security"] = json!([{"bearer": []}]);
    }
    card
}

/// Either bare toolset names or a toolset -> tool-names mapping.
#[derive(Debug, Clone, Copy)]
pub enum Toolsets<'a> {
    Names(&'a [&'a str]),
    Map(&'a [(&'a str, &'a [&'a str])]),
}

/// A2A skill descriptors; tool names become tags, capped at ten.
pub fn skills_from_toolsets(toolsets: Toolsets<'_>) -> Vec<Value> {
    let entries: Vec<(&str, &[&str])> = match toolsets {
        Toolsets::Names(names) => {
            let mut unique: Vec<&str> = names.to_vec();
            unique.sort_unstable();
            unique.dedup();
            unique.into_iter().map(|name| (name, &[][..])).collect()
        }
        Toolsets::Map(map) => {
            let mut entries = map.to_vec();
            entries.sort_unstable_by(|a, b| a.0.cmp(b.0));
            entries
        }
    };
    let mut skills: Vec<Value> = entries
        .into_iter()
        .map(|(name, tools)| {
            let mut tags = vec![Value::String(name.to_string())];
            tags.extend(
                tools
                    .iter()
                    .take(10)
                    .map(|tool| Value::String((*tool).to_string())),
            );
            json!({
                "id": format!("toolset.{name}"),
                "name": name,
                "description": format!("Hermes '{name}' capabilities"),
                "tags": tags,
            })
        })
        .collect();
    if skills.is_empty() {
        skills.push(json!({
            "id": "general",
            "name": "general",
            "description": "General-purpose conversational agent",
            "tags": ["general"],
        }));
    }
    skills
}

pub fn jsonrpc_result(req_id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": req_id, "result": result})
}

pub fn jsonrpc_error(req_id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": req_id, "error": {"code": code, "message": message}})
}

/// The v1.0 SendMessageResponse oneof: exactly one of `task` / `message`.
pub fn send_message_response(payload: &Value) -> Value {
    if truthy(payload.get("status")) && truthy(payload.get("id")) {
        json!({"task": payload})
    } else {
        json!({"message": payload})
    }
}

/// Task/Message inside a v1.0 response; legacy bare payloads pass through.
pub fn unwrap_send_message_response(result: &Value) -> Value {
    if let Some(task) = result.get("task").filter(|value| value.is_object()) {
        return task.clone();
    }
    if let Some(message) = result.get("message").filter(|value| value.is_object()) {
        return message.clone();
    }
    result.clone()
}

pub fn stream_task(task: &Value) -> Value {
    json!({"task": task})
}

pub fn new_task_id() -> String {
    format!("task-{}", random_hex16())
}

pub fn new_context_id() -> String {
    format!("ctx-{}", random_hex16())
}

/// The context a first message without `contextId` opens; a retry reopens it.
pub fn message_context_id(scope: &str, message_id: &str) -> String {
    format!("ctx-{}", hex16(format!("{scope}\0{message_id}").as_bytes()))
}

/// v1.0 text Part: member-presence discriminated, no `kind`.
pub fn text_part(text: &str) -> Value {
    json!({"text": text, "mediaType": "text/plain"})
}

/// A2A v1.0 Message with a single text Part.
pub fn text_message(role: &str, text: &str, context_id: &str) -> Value {
    let mut msg = json!({
        "role": role,
        "parts": [text_part(text)],
        "messageId": random_uuid_hex(),
    });
    if !context_id.is_empty() {
        msg.as_object_mut().expect("message object").insert(
            "contextId".to_string(),
            Value::String(context_id.to_string()),
        );
    }
    msg
}

fn file_note(fname: &str, body: &str, mtype: &str) -> String {
    let label = if fname.is_empty() {
        "[file]".to_string()
    } else {
        format!("[file: {fname}]")
    };
    let note = format!("{label} {body}");
    if mtype.is_empty() {
        note
    } else {
        format!("{note} ({mtype})")
    }
}

/// Python's `json.dumps(..., ensure_ascii=False)` separators (`, ` and `: `),
/// which the wire tests see inside data Parts and SSE frames.
fn json_or_str(data: &Value) -> String {
    match data {
        Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .map(|(key, value)| {
                    format!(
                        "{}: {}",
                        json_or_str(&Value::String(key.clone())),
                        json_or_str(value)
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(json_or_str).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::String(text) => serde_json::to_string(text).unwrap_or_else(|_| text.clone()),
        other => other.to_string(),
    }
}

fn as_nonempty_str(value: Option<&Value>) -> &str {
    value.and_then(Value::as_str).unwrap_or("")
}

/// Concatenated text from a Message / Task-result / params payload. v1.0,
/// v0.3 (`kind`) and pre-0.3 (`type`) Parts all carry `text`; file/data Parts
/// render as a note or their JSON.
pub fn extract_text(message_or_params: &Value) -> String {
    let msg = message_or_params
        .get("message")
        .unwrap_or(message_or_params);
    let Some(parts) = msg.get("parts").and_then(Value::as_array) else {
        return String::new();
    };
    let mut chunks = Vec::new();
    for part in parts {
        if !part.is_object() {
            continue;
        }
        if let Some(text) = part.get("text").and_then(Value::as_str) {
            chunks.push(text.to_string());
        } else if !as_nonempty_str(part.get("url")).is_empty() {
            let filename = as_nonempty_str(part.get("filename"));
            let filename = if filename.is_empty() {
                as_nonempty_str(part.get("name"))
            } else {
                filename
            };
            let mtype = as_nonempty_str(part.get("mediaType"));
            let mtype = if mtype.is_empty() {
                as_nonempty_str(part.get("mimeType"))
            } else {
                mtype
            };
            chunks.push(file_note(filename, as_nonempty_str(part.get("url")), mtype));
        } else if let Some(file) = part.get("file").and_then(Value::as_object) {
            if let Some(uri) = file
                .get("fileWithUri")
                .and_then(Value::as_str)
                .filter(|uri| !uri.is_empty())
            {
                chunks.push(file_note(
                    as_nonempty_str(file.get("name")),
                    uri,
                    as_nonempty_str(file.get("mimeType")),
                ));
            }
        } else if let Some(raw) = part.get("raw").and_then(Value::as_str) {
            chunks.push(file_note(
                as_nonempty_str(part.get("filename")),
                &format!("{} bytes base64-encoded", raw.len()),
                as_nonempty_str(part.get("mediaType")),
            ));
        } else if let Some(data) = part.get("data").filter(|value| !value.is_null()) {
            let mtype = as_nonempty_str(part.get("mediaType"));
            let mtype = if mtype.is_empty() {
                "application/json"
            } else {
                mtype
            };
            chunks.push(format!("[data ({mtype})]\n{}", json_or_str(data)));
        }
    }
    chunks.join("\n").trim().to_string()
}

pub fn extract_message_id(params: &Value) -> String {
    let msg = params.get("message").unwrap_or(&Value::Null);
    as_nonempty_str(msg.get("messageId")).to_string()
}

/// v1.0 puts `contextId` inside the Message; tolerate legacy top-level.
pub fn extract_context_id(params: &Value) -> String {
    let msg = params.get("message").unwrap_or(&Value::Null);
    let inner = as_nonempty_str(msg.get("contextId"));
    if inner.is_empty() {
        as_nonempty_str(params.get("contextId")).to_string()
    } else {
        inner.to_string()
    }
}

/// A2A v1.0 Task. `created_at` is accepted upstream but never serialized.
pub fn build_task(
    task_id: &str,
    context_id: &str,
    state: &str,
    agent_text: &str,
    created_at: &str,
) -> Value {
    let _ = created_at;
    let mut task = json!({
        "id": task_id,
        "contextId": context_id,
        "status": {"state": state, "timestamp": now_iso()},
    });
    if !agent_text.is_empty() {
        task["status"]["message"] = text_message(ROLE_AGENT, agent_text, context_id);
        if state == STATE_COMPLETED {
            task["artifacts"] = json!([{
                "artifactId": random_uuid_hex(),
                "parts": [text_part(agent_text)],
            }]);
        }
    }
    task
}

pub fn status_update(task_id: &str, context_id: &str, state: &str, text: &str) -> Value {
    let mut status = json!({"state": state, "timestamp": now_iso()});
    if !text.is_empty() {
        status["message"] = text_message(ROLE_AGENT, text, context_id);
    }
    json!({"statusUpdate": {"taskId": task_id, "contextId": context_id, "status": status}})
}

pub fn artifact_update(task_id: &str, context_id: &str, text: &str) -> Value {
    json!({"artifactUpdate": {
        "taskId": task_id,
        "contextId": context_id,
        "artifact": {"artifactId": random_uuid_hex(), "parts": [text_part(text)]},
    }})
}

/// One StreamResponse as an SSE data frame; `req_id=None` is the legacy path.
pub fn sse_data(payload: &Value, req_id: Option<Value>) -> String {
    let envelope = match req_id {
        Some(id) => jsonrpc_result(id, payload.clone()),
        None => payload.clone(),
    };
    format!("data: {}\n\n", json_or_str(&envelope))
}

/// Stream closure is an SSE comment, never a parseable data frame.
pub fn sse_done() -> &'static str {
    ": done\n\n"
}

pub fn is_terminal(state: &str) -> bool {
    TERMINAL_STATES.contains(&state)
}

/// Counts inbound turns per context; contexts idle over an hour are pruned.
#[derive(Debug, Default)]
pub struct TurnTracker {
    turns: Mutex<HashMap<String, (i64, f64)>>,
}

impl TurnTracker {
    const TTL: f64 = 3600.0;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn track(&self, context_id: &str) -> i64 {
        let mut turns = self.turns.lock().expect("turn tracker lock");
        let now = unix_seconds();
        turns.retain(|_, (_, seen)| now - *seen <= Self::TTL);
        let count = turns.get(context_id).map_or(0, |(count, _)| *count) + 1;
        turns.insert(context_id.to_string(), (count, now));
        count
    }

    pub fn reset(&self, context_id: &str) {
        self.turns
            .lock()
            .expect("turn tracker lock")
            .remove(context_id);
    }
}

/// Sliding-window limiter, one bucket per authenticated identity. The limit is
/// injected because the crate cannot read `A2A_RATE_LIMIT`.
#[derive(Debug, Default)]
pub struct RateLimiter {
    buckets: Mutex<HashMap<String, VecDeque<f64>>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn allow(&self, identity: &str, limit: i64) -> bool {
        let mut buckets = self.buckets.lock().expect("rate limiter lock");
        let limit = limit.max(1) as usize;
        let now = unix_seconds();
        let bucket = buckets.entry(identity.to_string()).or_default();
        while bucket
            .front()
            .is_some_and(|first| now - *first > RATE_WINDOW)
        {
            bucket.pop_front();
        }
        if bucket.len() >= limit {
            return false;
        }
        bucket.push_back(now);
        true
    }
}

const METRIC_COUNTERS: [&str; 9] = [
    "inbound_total",
    "outbound_total",
    "streams_started",
    "push_sent",
    "push_failed",
    "tasks_completed",
    "tasks_failed",
    "anti_loop_triggers",
    "rate_limit_triggers",
];

/// Counters for A2A operations; not persisted.
#[derive(Debug)]
pub struct Metrics {
    pub inbound_total: u64,
    pub outbound_total: u64,
    pub streams_started: u64,
    pub push_sent: u64,
    pub push_failed: u64,
    pub tasks_completed: u64,
    pub tasks_failed: u64,
    pub anti_loop_triggers: u64,
    pub rate_limit_triggers: u64,
    start: Instant,
    latencies: Mutex<VecDeque<f64>>,
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}

impl Metrics {
    pub fn new() -> Self {
        Self {
            inbound_total: 0,
            outbound_total: 0,
            streams_started: 0,
            push_sent: 0,
            push_failed: 0,
            tasks_completed: 0,
            tasks_failed: 0,
            anti_loop_triggers: 0,
            rate_limit_triggers: 0,
            start: Instant::now(),
            latencies: Mutex::new(VecDeque::with_capacity(100)),
        }
    }

    pub fn record_latency(&self, seconds: f64) {
        let mut latencies = self.latencies.lock().expect("metrics lock");
        if latencies.len() == 100 {
            latencies.pop_front();
        }
        latencies.push_back(seconds);
    }

    pub fn avg_latency(&self) -> f64 {
        let latencies = self.latencies.lock().expect("metrics lock");
        if latencies.is_empty() {
            return 0.0;
        }
        latencies.iter().sum::<f64>() / latencies.len() as f64
    }

    pub fn snapshot(&self) -> Value {
        let mut map = serde_json::Map::new();
        map.insert(
            "uptime_seconds".to_string(),
            json!(round_one(self.start.elapsed().as_secs_f64())),
        );
        let counters = [
            self.inbound_total,
            self.outbound_total,
            self.streams_started,
            self.push_sent,
            self.push_failed,
            self.tasks_completed,
            self.tasks_failed,
            self.anti_loop_triggers,
            self.rate_limit_triggers,
        ];
        for (name, value) in METRIC_COUNTERS.iter().zip(counters) {
            map.insert((*name).to_string(), json!(value));
        }
        map.insert(
            "avg_latency_ms".to_string(),
            json!(round_one(self.avg_latency() * 1000.0)),
        );
        Value::Object(map)
    }
}

fn round_one(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// In-memory A2A task record; readers get a not-found outside their scope.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskRecord {
    pub task_id: String,
    pub context_id: String,
    pub peer: String,
    pub agent_slug: String,
    pub tenant: String,
    pub input_id: String,
    pub state: String,
    pub reply: String,
    pub created_at: f64,
    pub created_iso: String,
    pub push_url: String,
    pub push_config_id: String,
    pub completed_at: Option<f64>,
}

type WatchPair = Arc<(Mutex<Option<(String, String)>>, Condvar)>;

/// A blocked `watch` handle; `wait` resolves when the task reaches a terminal state.
#[derive(Debug, Clone)]
pub struct TaskWatch {
    pair: WatchPair,
}

impl TaskWatch {
    pub fn is_done(&self) -> bool {
        self.pair.0.lock().expect("watch lock").is_some()
    }

    pub fn wait(&self) -> (String, String) {
        let (lock, cv) = &*self.pair;
        let mut result = lock.lock().expect("watch lock");
        while result.is_none() {
            result = cv.wait(result).expect("watch condvar");
        }
        result.clone().expect("resolved watch")
    }
}

/// Filters for `TaskStore::list`; grouped so the upstream seven filter arguments
/// do not become an eight-argument Rust function.
#[derive(Debug, Clone)]
pub struct ListFilter<'a> {
    pub context_id: &'a str,
    pub state: &'a str,
    pub page_size: usize,
    pub offset: usize,
    pub agent_slug: &'a str,
    pub tenant: &'a str,
    pub with_total: bool,
}

impl Default for ListFilter<'_> {
    fn default() -> Self {
        Self {
            context_id: "",
            state: "",
            page_size: 50,
            offset: 0,
            agent_slug: "",
            tenant: "",
            with_total: false,
        }
    }
}

impl ListFilter<'_> {
    pub fn new() -> Self {
        Self::default()
    }
}

/// A page of tasks; `total` is `Some` only for `with_total` callers.
#[derive(Debug, Clone)]
pub struct TaskPage {
    pub records: Vec<TaskRecord>,
    pub next_offset: usize,
    pub total: Option<usize>,
}

#[derive(Debug, Default)]
struct StoreInner {
    tasks: Vec<TaskRecord>,
    watchers: HashMap<String, Vec<WatchPair>>,
}

/// In-memory A2A tasks, kept after completion for `tasks/get`.
#[derive(Debug, Default)]
pub struct TaskStore {
    inner: Mutex<StoreInner>,
}

impl TaskStore {
    const MAX_TERMINAL: usize = 500;

    pub fn new() -> Self {
        Self::default()
    }

    fn in_scope(rec: &TaskRecord, agent_slug: &str, tenant: &str) -> bool {
        !((!agent_slug.is_empty() && rec.agent_slug != agent_slug)
            || (!tenant.is_empty() && rec.tenant != tenant))
    }

    fn position(inner: &StoreInner, task_id: &str) -> Option<usize> {
        inner.tasks.iter().position(|rec| rec.task_id == task_id)
    }

    pub fn create(
        &self,
        task_id: &str,
        context_id: &str,
        peer: &str,
        agent_slug: &str,
        tenant: &str,
        input_id: &str,
    ) -> TaskRecord {
        let rec = TaskRecord {
            task_id: task_id.to_string(),
            context_id: context_id.to_string(),
            peer: peer.to_string(),
            agent_slug: agent_slug.to_string(),
            tenant: tenant.to_string(),
            input_id: input_id.to_string(),
            state: STATE_SUBMITTED.to_string(),
            reply: String::new(),
            created_at: unix_seconds(),
            created_iso: now_iso(),
            push_url: String::new(),
            push_config_id: String::new(),
            completed_at: None,
        };
        let mut inner = self.inner.lock().expect("task store lock");
        if let Some(pos) = Self::position(&inner, task_id) {
            inner.tasks[pos] = rec.clone();
        } else {
            inner.tasks.push(rec.clone());
        }
        rec
    }

    pub fn set_state(&self, task_id: &str, state: &str) {
        let mut inner = self.inner.lock().expect("task store lock");
        let mutable = Self::position(&inner, task_id)
            .is_some_and(|pos| !is_terminal(&inner.tasks[pos].state));
        if mutable {
            let pos = Self::position(&inner, task_id).expect("checked position");
            inner.tasks[pos].state = state.to_string();
        }
    }

    fn scoped_position(
        inner: &StoreInner,
        task_id: &str,
        agent_slug: &str,
        tenant: &str,
    ) -> Option<usize> {
        Self::position(inner, task_id)
            .filter(|pos| Self::in_scope(&inner.tasks[*pos], agent_slug, tenant))
    }

    pub fn set_push_config(
        &self,
        task_id: &str,
        url: &str,
        agent_slug: &str,
        tenant: &str,
    ) -> Option<Value> {
        let mut inner = self.inner.lock().expect("task store lock");
        let pos = Self::scoped_position(&inner, task_id, agent_slug, tenant)?;
        let rec = &mut inner.tasks[pos];
        rec.push_url = url.to_string();
        rec.push_config_id = format!("cfg-{}", &random_hex16()[..12]);
        Some(Self::push_config_view(rec))
    }

    fn push_config_view(rec: &TaskRecord) -> Value {
        json!({
            "configId": rec.push_config_id,
            "taskId": rec.task_id,
            "createdAt": rec.created_iso,
            "pushNotificationConfig": {"url": rec.push_url},
        })
    }

    pub fn get_push_config(
        &self,
        task_id: &str,
        config_id: &str,
        agent_slug: &str,
        tenant: &str,
    ) -> Option<Value> {
        let inner = self.inner.lock().expect("task store lock");
        let pos = Self::scoped_position(&inner, task_id, agent_slug, tenant)?;
        let rec = &inner.tasks[pos];
        if rec.push_url.is_empty() || (!config_id.is_empty() && rec.push_config_id != config_id) {
            return None;
        }
        Some(Self::push_config_view(rec))
    }

    pub fn list_push_configs(&self, task_id: &str, agent_slug: &str, tenant: &str) -> Vec<Value> {
        self.get_push_config(task_id, "", agent_slug, tenant)
            .into_iter()
            .collect()
    }

    pub fn delete_push_config(
        &self,
        task_id: &str,
        config_id: &str,
        agent_slug: &str,
        tenant: &str,
    ) -> bool {
        let mut inner = self.inner.lock().expect("task store lock");
        let Some(pos) = Self::scoped_position(&inner, task_id, agent_slug, tenant) else {
            return false;
        };
        let rec = &mut inner.tasks[pos];
        if rec.push_url.is_empty() || (!config_id.is_empty() && rec.push_config_id != config_id) {
            return false;
        }
        rec.push_url.clear();
        rec.push_config_id.clear();
        true
    }

    pub fn pop_push_url(&self, task_id: &str) -> String {
        let mut inner = self.inner.lock().expect("task store lock");
        let Some(pos) = Self::position(&inner, task_id) else {
            return String::new();
        };
        let rec = &mut inner.tasks[pos];
        std::mem::take(&mut rec.push_url)
    }

    pub fn get(&self, task_id: &str, agent_slug: &str, tenant: &str) -> Option<TaskRecord> {
        let inner = self.inner.lock().expect("task store lock");
        Self::scoped_position(&inner, task_id, agent_slug, tenant)
            .map(|pos| inner.tasks[pos].clone())
    }

    /// Idempotent terminal transition; a second call returns `None`.
    pub fn complete(&self, task_id: &str, state: &str, reply: &str) -> Option<TaskRecord> {
        let watchers = {
            let mut inner = self.inner.lock().expect("task store lock");
            let pos = Self::position(&inner, task_id)?;
            if is_terminal(&inner.tasks[pos].state) {
                return None;
            }
            let rec = &mut inner.tasks[pos];
            rec.state = state.to_string();
            rec.reply = reply.to_string();
            rec.completed_at = Some(unix_seconds());
            let out = rec.clone();
            let watchers = inner.watchers.remove(task_id).unwrap_or_default();
            Self::trim_locked(&mut inner);
            (out, watchers)
        };
        for watcher in watchers.1 {
            let (lock, cv) = &*watcher;
            let mut result = lock.lock().expect("watch lock");
            if result.is_none() {
                *result = Some((state.to_string(), reply.to_string()));
                cv.notify_all();
            }
        }
        Some(watchers.0)
    }

    pub fn watch(&self, task_id: &str, agent_slug: &str, tenant: &str) -> Option<TaskWatch> {
        let mut inner = self.inner.lock().expect("task store lock");
        let pos = Self::scoped_position(&inner, task_id, agent_slug, tenant)?;
        let pair: WatchPair = Arc::new((Mutex::new(None), Condvar::new()));
        if is_terminal(&inner.tasks[pos].state) {
            *pair.0.lock().expect("watch lock") = Some((
                inner.tasks[pos].state.clone(),
                inner.tasks[pos].reply.clone(),
            ));
        } else {
            inner
                .watchers
                .entry(task_id.to_string())
                .or_default()
                .push(Arc::clone(&pair));
        }
        Some(TaskWatch { pair })
    }

    pub fn list(&self, filter: &ListFilter<'_>) -> TaskPage {
        let page_size = filter.page_size.clamp(1, 100);
        let inner = self.inner.lock().expect("task store lock");
        let records: Vec<TaskRecord> = inner
            .tasks
            .iter()
            .rev()
            .filter(|rec| {
                Self::in_scope(rec, filter.agent_slug, filter.tenant)
                    && (filter.context_id.is_empty() || rec.context_id == filter.context_id)
                    && (filter.state.is_empty() || rec.state == filter.state)
            })
            .cloned()
            .collect();
        let total = records.len();
        let page: Vec<TaskRecord> = records
            .into_iter()
            .skip(filter.offset)
            .take(page_size)
            .collect();
        let next_offset = if filter.offset + page_size < total {
            filter.offset + page_size
        } else {
            0
        };
        TaskPage {
            records: page,
            next_offset,
            total: filter.with_total.then_some(total),
        }
    }

    /// Fails non-terminal tasks older than `timeout_seconds`, excluding pinned ids.
    pub fn fail_orphans(&self, timeout_seconds: f64, exclude: &HashSet<String>) -> Vec<String> {
        self.fail_orphans_with_now(timeout_seconds, unix_seconds(), exclude)
    }

    /// Same sweep with an injected clock, for deterministic callers and tests.
    pub fn fail_orphans_with_now(
        &self,
        timeout_seconds: f64,
        now: f64,
        exclude: &HashSet<String>,
    ) -> Vec<String> {
        let stale: Vec<String> = {
            let inner = self.inner.lock().expect("task store lock");
            inner
                .tasks
                .iter()
                .filter(|rec| {
                    !exclude.contains(&rec.task_id)
                        && !is_terminal(&rec.state)
                        && now - rec.created_at > timeout_seconds
                })
                .map(|rec| rec.task_id.clone())
                .collect()
        };
        stale
            .into_iter()
            .filter(|id| {
                self.complete(id, STATE_FAILED, "[task orphaned — no reply produced]")
                    .is_some()
            })
            .collect()
    }

    fn trim_locked(inner: &mut StoreInner) {
        let terminal: Vec<String> = inner
            .tasks
            .iter()
            .filter(|rec| is_terminal(&rec.state))
            .map(|rec| rec.task_id.clone())
            .collect();
        let excess = terminal.len().saturating_sub(Self::MAX_TERMINAL);
        for id in terminal.into_iter().take(excess) {
            if let Some(pos) = Self::position(inner, &id) {
                inner.tasks.remove(pos);
                inner.watchers.remove(&id);
            }
        }
    }

    /// Render a stored record as an A2A v1.0 Task.
    pub fn to_task(rec: &TaskRecord, include_artifacts: bool) -> Value {
        let mut task = build_task(
            &rec.task_id,
            &rec.context_id,
            &rec.state,
            &rec.reply,
            &rec.created_iso,
        );
        if !include_artifacts {
            task.as_object_mut()
                .expect("task object")
                .remove("artifacts");
        }
        task
    }
}

/// Sanitize a context id into a conversation log filename.
pub fn conversation_path(base: &Path, context_id: &str) -> PathBuf {
    let source = if context_id.is_empty() {
        "default"
    } else {
        context_id
    };
    let safe: String = source
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let safe = if safe.is_empty() {
        "default".to_string()
    } else {
        safe
    };
    base.join("a2a_conversations").join(format!("{safe}.jsonl"))
}

/// Append one message to the context's log; I/O failure is ignored like upstream.
pub fn persist_message(
    base: &Path,
    context_id: &str,
    role: &str,
    text: &str,
    task_id: &str,
    input_id: &str,
) {
    let Ok(_) = std::fs::create_dir_all(base.join("a2a_conversations")) else {
        return;
    };
    let mut entry = serde_json::Map::new();
    entry.insert("ts".to_string(), json!(unix_seconds()));
    entry.insert("role".to_string(), json!(role));
    entry.insert("text".to_string(), json!(text));
    entry.insert("task_id".to_string(), json!(task_id));
    if !input_id.is_empty() {
        entry.insert("input_id".to_string(), json!(input_id));
    }
    let line = format!("{}\n", Value::Object(entry));
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(conversation_path(base, context_id))
    {
        let _ = file.write_all(line.as_bytes());
    }
}

/// Last `limit` messages for a context (`0` means all), empty if unreadable.
pub fn load_conversation(base: &Path, context_id: &str, limit: usize) -> Vec<Value> {
    let Ok(text) = std::fs::read_to_string(conversation_path(base, context_id)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(Value::Object(entry)) = serde_json::from_str::<Value>(line) {
            out.push(Value::Object(entry));
        }
    }
    if limit > 0 && out.len() > limit {
        out.drain(..out.len() - limit);
    }
    out
}

/// True when the context's durable log already holds the forwarded input id.
pub fn logged_input(base: &Path, context_id: &str, input_id: &str) -> bool {
    load_conversation(base, context_id, 0)
        .iter()
        .any(|entry| as_nonempty_str(entry.get("input_id")) == input_id)
}

/// Context ids that have persisted conversations.
pub fn list_conversations(base: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(base.join("a2a_conversations")) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(stem) = name.strip_suffix(".jsonl") {
                out.push(stem.to_string());
            }
        }
    }
    out.sort();
    out
}
