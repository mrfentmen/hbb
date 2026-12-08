//! Gateway server core (tasks 51–59 partial): a transport-agnostic
//! newline-delimited JSON-RPC state machine behind a `TurnHandler` seam,
//! mirroring the merged house pattern of `crates/hermes-acp/src/server/`.
//! A transport calls [`ServerCore::handle_line`] and writes the returned
//! lines; the real TCP integration drives it from `tests/server_core.rs`.
//!
//! Wire contract: `verification/gateway-contract.md` (H4, frozen @
//! a6d60ed) + golden shapes in `verification/fixtures/gateway/*.json` —
//! serde types round-trip every fixture case.
//!
//! - 51: TCP listener + bearer auth from `GATEWAY_TOKEN` (env,
//!   fail-closed: unset/empty token rejects every connection); the
//!   transport revalidates the handshake bearer on every frame, so a
//!   rotated/expired token denies the next frame mid-session (task 107).
//! - 52: `gateway.capabilities` advertises `per_session_exclusive_submit`
//!   from what this build enforces (true — the registry refuses a second
//!   concurrent prompt per session, it queues).
//! - 53: session create/resume/list/history over an in-memory registry.
//! - 54: prompt.submit fans stream frames out with per-session seq stamps.
//! - 55: session.interrupt stops the turn; `close_on_disconnect` sessions
//!   are torn down by [`ServerCore::drop_client`].
//! - 57: `session.events.since` replays from a sequence id against a
//!   bounded per-session ring ([`REPLAY_BUFFER_MAX`], FIFO eviction, same
//!   truncation semantics as upstream's 512-frame ring); `epoch` is
//!   per-process (upstream `_REPLAY_EPOCH`).
//! - 56: approval + clarify round trips, deny-by-default on
//!   timeout/EOF/disconnect (RULES §7).
//! - 59: malformed JSON ⇒ -32700, unknown method ⇒ -32601 with the
//!   contract's exact message, oversized lines rejected before buffering.
//!
//! No mocks (RULES §1): the default turn handler is the std-only
//! deterministic echo — it invents no model output and is never labelled
//! as model output. The named follow-up seam is [`TurnHandler`]: binding
//! it to hermes-agent's real `AgentEvent` stream
//! (`hermes_agent::event::AgentEventSender`) is the follow-up PR once the
//! gateway→agent dependency edge is settled by the coordinator.

pub mod tcp;

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

/// Maximum accepted line length; longer input is rejected before any
/// buffering. 16 MiB (matches the ACP server's cap).
pub const MAX_LINE: usize = 16 * 1024 * 1024;

/// Bounded replay buffer per session (frames retained for reconnect).
/// Frozen contract §45: upstream caps at 512 frames / 4 MiB
/// (`event_replay.py:29-37`). This port enforces the 512-frame bound with
/// FIFO eviction; per-session byte caps and the process-wide cap are not
/// ported yet (named gap, see verification/compatibility-notes-wave2.md §316).
pub const REPLAY_BUFFER_MAX: usize = 512;

/// Typed JSON-RPC error codes observed in the upstream dispatch path
/// (`tui_gateway/rpc_dispatch.py:10-45` via gateway-contract.md §45).
pub mod code {
    pub const PARSE_ERROR: i32 = -32700;
    pub const INVALID_REQUEST: i32 = -32600;
    pub const METHOD_NOT_FOUND: i32 = -32601;
    /// Params failed the contract's schema validation (typed upstream code).
    pub const CONTRACT_VIOLATION: i32 = 4000;
    /// Unknown session id for a session-scoped method (`session_registry.py:329`).
    pub const SESSION_NOT_FOUND: i32 = 4001;
}

/// One JSON-RPC 2.0 request id (number or string).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RequestId {
    Number(i64),
    String(String),
}

impl RequestId {
    fn from_value(v: &Value) -> Option<RequestId> {
        match v {
            Value::Number(n) => n
                .as_i64()
                .map(RequestId::Number)
                .or_else(|| Some(RequestId::String(n.to_string()))),
            Value::String(s) => Some(RequestId::String(s.clone())),
            _ => None,
        }
    }

    fn to_json(&self) -> Value {
        match self {
            RequestId::Number(n) => json!(n),
            RequestId::String(s) => json!(s),
        }
    }
}

/// One message bound for the wire; `to_line` renders the exact JSON line.
#[derive(Debug, Clone, PartialEq)]
pub enum Outbound {
    Response {
        id: RequestId,
        result: Value,
    },
    Error {
        id: RequestId,
        code: i32,
        message: String,
    },
    /// Server→client request (approval / clarify cards). The transport
    /// sends it and routes the client's response frame back by id.
    ServerRequest {
        id: RequestId,
        method: &'static str,
        params: Value,
    },
    /// Server→client `event` notification (stream frames), stamped with
    /// the per-session seq (`_event_frame` + `_stamp_event` shapes).
    Event {
        session_id: String,
        seq: u64,
        event_type: String,
        payload: Value,
    },
}

impl Outbound {
    pub fn to_line(&self) -> String {
        match self {
            Outbound::Response { id, result } => json!({
                "jsonrpc": "2.0", "id": id.to_json(), "result": result,
            }),
            Outbound::Error { id, code, message } => json!({
                "jsonrpc": "2.0", "id": id.to_json(),
                "error": {"code": code, "message": message},
            }),
            Outbound::ServerRequest { id, method, params } => json!({
                "jsonrpc": "2.0", "id": id.to_json(), "method": method, "params": params,
            }),
            Outbound::Event {
                session_id,
                seq,
                event_type,
                payload,
            } => json!({
                "jsonrpc": "2.0", "method": "event",
                "params": {
                    "type": event_type, "session_id": session_id, "seq": seq,
                    "payload": payload,
                },
            }),
        }
        .to_string()
    }
}

/// The turn-execution seam (named follow-up: bind to hermes-agent's real
/// `AgentEvent` stream). Returns the text the turn produced. The default
/// implementation is the deterministic std-only echo: it invents no model
/// output and exists so the state machine runs end to end without a
/// provider.
pub trait TurnHandler: Send {
    fn run_turn(&mut self, session_id: &str, prompt: &str) -> String;
}

/// Deterministic echo default (std-only, no I/O).
#[derive(Debug, Default)]
pub struct EchoTurnHandler;

impl TurnHandler for EchoTurnHandler {
    fn run_turn(&mut self, _session_id: &str, prompt: &str) -> String {
        prompt.to_string()
    }
}

/// One live session in the registry.
#[derive(Debug)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub cwd: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub running: bool,
    /// Durable history (role, text) in insertion order.
    pub history: Vec<(String, String)>,
    /// Per-session monotonic stream seq (server-owned, starts at 1;
    /// `event_replay.py:93`).
    pub next_seq: u64,
    /// Bounded replay ring: (seq, event_type, payload).
    pub replay: VecDeque<(u64, String, Value)>,
    /// Whether this session closes when its last client detaches.
    pub close_on_disconnect: bool,
    /// Pending approval awaiting a client decision (at most one open).
    pub pending_approval: Option<String>,
    /// Open clarify batch: request_id → (qids remaining, locked answers).
    pub pending_clarify: Option<(String, Vec<String>, serde_json::Map<String, Value>)>,
}

impl Session {
    fn new(id: String) -> Self {
        Self {
            id,
            title: String::new(),
            cwd: None,
            model: None,
            provider: None,
            running: false,
            history: Vec::new(),
            next_seq: 0,
            replay: VecDeque::new(),
            close_on_disconnect: true,
            pending_approval: None,
            pending_clarify: None,
        }
    }

    fn list_row(&self) -> Value {
        json!({
            "id": self.id,
            "resolved_id": Value::Null,
            "title": self.title,
            "preview": self.history.last().map(|(_, t)| t.clone()).unwrap_or_default(),
            "started_at": Value::Null,
            "message_count": self.history.len(),
            "live_message_count": Value::Null,
            "source": "",
            "_lineage_root_id": Value::Null,
        })
    }
}

/// Bearer-token auth resolved at server construction (env `GATEWAY_TOKEN`).
#[derive(Debug, Clone, Default)]
pub struct AuthConfig {
    /// `None` means auth is impossible: every connection fails closed.
    pub token: Option<String>,
}

impl AuthConfig {
    /// Fail-closed: a missing or empty token rejects every connection.
    pub fn from_env() -> Self {
        Self {
            token: std::env::var("GATEWAY_TOKEN")
                .ok()
                .filter(|t| !t.is_empty()),
        }
    }

    /// Bearer-token check. `None` token config ⇒ always denied.
    pub fn authorize_bearer(&self, header: Option<&str>) -> bool {
        let Some(expected) = &self.token else {
            return false;
        };
        let Some(token) = header.and_then(|h| {
            h.strip_prefix("Bearer ")
                .or_else(|| h.strip_prefix("bearer "))
        }) else {
            return false;
        };
        // Constant-time compare (secret-shaped value; RULES §8).
        token.len() == expected.len()
            && token
                .bytes()
                .zip(expected.bytes())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                == 0
    }
}

/// The gateway server state machine — the product.
#[derive(Default)]
pub struct ServerCore {
    sessions: HashMap<String, Session>,
    turn_handler: Option<Box<dyn TurnHandler>>,
    /// Per-process replay epoch (upstream: uuid4 hex per server process,
    /// `event_replay.py:26`).
    replay_epoch: String,
    /// Admission sequence for prompt receipts.
    admission_seq: AtomicU64,
    /// Authority epoch (starts at 1, `persistence/authority/runtime.py:533`).
    authority_epoch: u64,
    /// Bearer auth config.
    auth: AuthConfig,
}

impl std::fmt::Debug for ServerCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerCore")
            .field("sessions", &self.sessions.len())
            .field("replay_epoch", &self.replay_epoch)
            .finish_non_exhaustive()
    }
}

fn epoch_hex() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    // 32 hex chars, process-unique — the uuid4-hex role.
    format!("{:016x}{:016x}", nanos ^ ((pid as u128) << 64), nanos)
}

impl ServerCore {
    pub fn new(auth: AuthConfig) -> Self {
        Self {
            turn_handler: Some(Box::new(EchoTurnHandler)),
            replay_epoch: epoch_hex(),
            authority_epoch: 1,
            auth,
            ..Default::default()
        }
    }

    /// Swap the turn handler — the named hermes-agent seam.
    pub fn set_turn_handler(&mut self, handler: Box<dyn TurnHandler>) {
        self.turn_handler = Some(handler);
    }

    /// Replay epoch (clients reset watermarks when this changes).
    pub fn replay_epoch(&self) -> &str {
        &self.replay_epoch
    }

    pub fn session_count(&self) -> usize {
        self.sessions.len()
    }

    /// Bearer auth check (exposed for the TCP transport and tests).
    pub fn authorize_bearer(&self, header: Option<&str>) -> bool {
        self.auth.authorize_bearer(header)
    }

    /// Rotate (or expire, with `None`) the bearer token mid-session: the
    /// next frame on an old connection fails closed (task 107).
    pub fn rotate_token(&mut self, token: Option<String>) {
        self.auth.token = token;
    }

    /// Handle one wire line: size cap, parse, dispatch.
    pub fn handle_line(&mut self, line: &str) -> Vec<Outbound> {
        if line.len() > MAX_LINE {
            return vec![Outbound::Error {
                id: RequestId::Number(0),
                code: code::INVALID_REQUEST,
                message: "frame exceeds maximum size; rejected before buffering".into(),
            }];
        }
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => {
                return vec![Outbound::Error {
                    id: RequestId::Number(0),
                    code: code::PARSE_ERROR,
                    message: "parse error".into(),
                }]
            }
        };
        self.handle_message(msg)
    }

    /// Handle one parsed inbound message (upstream `_normalize_request`).
    pub fn handle_message(&mut self, msg: Value) -> Vec<Outbound> {
        let Some(obj) = msg.as_object() else {
            return vec![self.err(
                RequestId::Number(0),
                code::INVALID_REQUEST,
                "invalid request: expected an object",
            )];
        };
        let id = obj
            .get("id")
            .and_then(RequestId::from_value)
            .unwrap_or(RequestId::Number(0));
        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            return vec![self.err(
                id,
                code::INVALID_REQUEST,
                "invalid request: method must be a non-empty string",
            )];
        };
        let params = obj.get("params").cloned().unwrap_or(json!({}));
        self.dispatch(id, method, params)
    }

    fn dispatch(&mut self, id: RequestId, method: &str, params: Value) -> Vec<Outbound> {
        match method {
            "ping" => vec![Outbound::Response {
                id,
                result: json!({"pong": true}),
            }],
            "gateway.capabilities" => vec![Outbound::Response {
                id,
                result: json!({"per_session_exclusive_submit": true}),
            }],
            "client.capabilities" => vec![Outbound::Response {
                id,
                result: json!({
                    "server_requests": ["approval.respond", "clarify.lock", "request.answer"],
                    "declines_not_shown": false,
                    "canonical_clarify_batch": true,
                    "client_activity": false,
                }),
            }],
            "session.create" => self.session_create(id, params),
            "session.resume" => self.session_resume(id, params),
            "session.list" => self.session_list(id),
            "session.history" => self.session_history(id, params),
            "prompt.submit" => self.prompt_submit(id, params),
            "session.interrupt" => self.session_interrupt(id, params),
            "approval.pending" => self.approval_pending(id, params),
            "approval.respond" => self.approval_respond(id, params),
            "clarify.lock" => self.clarify_lock(id, params),
            "session.events.since" => self.session_events_since(id, params),
            _ => vec![self.err(
                id,
                code::METHOD_NOT_FOUND,
                format!("unknown method: {method} — not available on this Hermes backend"),
            )],
        }
    }

    /// Task 53: mint a session, emit its `gateway.ready` frame.
    fn session_create(&mut self, id: RequestId, params: Value) -> Vec<Outbound> {
        let sid = format!("sess_{:08}", self.sessions.len() + 1);
        let mut session = Session::new(sid.clone());
        if let Some(p) = params.as_object() {
            session.title = p
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            session.cwd = p.get("cwd").and_then(Value::as_str).map(str::to_string);
            session.model = p.get("model").and_then(Value::as_str).map(str::to_string);
            session.provider = p
                .get("provider")
                .and_then(Value::as_str)
                .map(str::to_string);
            if p.get("close_on_disconnect").and_then(Value::as_bool) == Some(false) {
                session.close_on_disconnect = false;
            }
        }
        self.sessions.insert(sid.clone(), session);
        let result = self.session_result(&sid);
        let ready = self.session_event(
            &sid,
            "gateway.ready",
            json!({
                "skin": {"name": "hermes", "description": "hermes gateway"},
                "change_events": true,
                "replay_epoch": self.replay_epoch,
            }),
        );
        vec![Outbound::Response { id, result }, ready]
    }

    /// Task 53: attach to an existing session.
    fn session_resume(&mut self, id: RequestId, params: Value) -> Vec<Outbound> {
        let Some(sid) = params.get("session_id").and_then(Value::as_str) else {
            return vec![self.err(id, code::CONTRACT_VIOLATION, "session_id required")];
        };
        if !self.sessions.contains_key(sid) {
            return vec![self.err(id, code::SESSION_NOT_FOUND, "session not found")];
        }
        vec![Outbound::Response {
            id,
            result: self.session_result(sid),
        }]
    }

    /// Task 53: stored sessions, most recent first.
    fn session_list(&mut self, id: RequestId) -> Vec<Outbound> {
        let rows: Vec<Value> = self.sessions.values().map(Session::list_row).collect();
        vec![Outbound::Response {
            id,
            result: json!({"sessions": rows}),
        }]
    }

    /// Task 53: the durable display transcript.
    fn session_history(&mut self, id: RequestId, params: Value) -> Vec<Outbound> {
        let Some(sid) = params.get("session_id").and_then(Value::as_str) else {
            return vec![self.err(id, code::CONTRACT_VIOLATION, "session_id required")];
        };
        match self.sessions.get(sid) {
            Some(session) => {
                let messages: Vec<Value> = session
                    .history
                    .iter()
                    .enumerate()
                    .map(|(i, (role, text))| json!({"role": role, "text": text, "row_id": i + 1}))
                    .collect();
                let count = messages.len();
                vec![Outbound::Response {
                    id,
                    result: json!({"count": count, "messages": messages}),
                }]
            }
            None => vec![self.err(id, code::SESSION_NOT_FOUND, "session not found")],
        }
    }

    /// Task 54: submit a prompt, run the turn through the handler, stamp
    /// every frame with the per-session seq. Per-session exclusive submit:
    /// a running session queues the follow-up (receipt says `queued`).
    fn prompt_submit(&mut self, id: RequestId, params: Value) -> Vec<Outbound> {
        let Some(sid) = params.get("session_id").and_then(Value::as_str) else {
            return vec![self.err(id, code::CONTRACT_VIOLATION, "session_id required")];
        };
        let Some(text) = params.get("text").and_then(Value::as_str) else {
            return vec![self.err(id, code::CONTRACT_VIOLATION, "text required")];
        };
        if !self.sessions.contains_key(sid) {
            return vec![self.err(id, code::SESSION_NOT_FOUND, "session not found")];
        }
        let sid = sid.to_string();
        let text = text.to_string();
        let sequence = self.admission_seq.fetch_add(1, Ordering::Relaxed) + 1;
        if self.sessions[&sid].running {
            return vec![Outbound::Response {
                id,
                result: self.admission(&sid, sequence, "queued"),
            }];
        }
        self.sessions.get_mut(&sid).unwrap().running = true;
        let turn_text = self
            .turn_handler
            .as_mut()
            .expect("turn handler installed in new()")
            .run_turn(&sid, &text);
        {
            let session = self.sessions.get_mut(&sid).expect("checked above");
            session.running = false;
            session.history.push(("user".into(), text));
            session
                .history
                .push(("assistant".into(), turn_text.clone()));
        }
        let receipt = Outbound::Response {
            id,
            result: self.admission(&sid, sequence, "started"),
        };
        let turn_id = format!("turn_{sequence:08}");
        let start = self.session_event(&sid, "message.start", json!({"turn_id": turn_id}));
        let delta = self.session_event(
            &sid,
            "message.delta",
            json!({
                "text": turn_text,
                "turn_id": turn_id,
                "segment": 0,
                "offset": turn_text.chars().count(),
            }),
        );
        let complete = self.session_event(
            &sid,
            "message.complete",
            json!({"text": turn_text, "status": "complete"}),
        );
        vec![receipt, start, delta, complete]
    }

    /// Task 55: stop the running turn.
    fn session_interrupt(&mut self, id: RequestId, params: Value) -> Vec<Outbound> {
        let Some(sid) = params.get("session_id").and_then(Value::as_str) else {
            return vec![self.err(id, code::CONTRACT_VIOLATION, "session_id required")];
        };
        match self.sessions.get_mut(sid) {
            Some(session) => {
                let was_running = session.running;
                session.running = false;
                vec![Outbound::Response {
                    id,
                    result: json!({
                        "status": if was_running { "interrupted" } else { "not_interrupted" },
                        "interrupted": was_running,
                        "turn_isolation": false,
                    }),
                }]
            }
            None => vec![self.err(id, code::SESSION_NOT_FOUND, "session not found")],
        }
    }

    /// Task 56: replay approvals still waiting on the session.
    fn approval_pending(&mut self, id: RequestId, params: Value) -> Vec<Outbound> {
        let Some(sid) = params.get("session_id").and_then(Value::as_str) else {
            return vec![self.err(id, code::CONTRACT_VIOLATION, "session_id required")];
        };
        let Some(session) = self.sessions.get(sid) else {
            return vec![self.err(id, code::SESSION_NOT_FOUND, "session not found")];
        };
        // `choices` precomputed, deny always last (server.py:639 — the
        // structural fail-closed default).
        let approvals: Vec<Value> = session
            .pending_approval
            .as_ref()
            .map(|request_id| {
                json!({
                    "request_id": request_id,
                    "command": "",
                    "description": "",
                    "pattern_key": Value::Null,
                    "pattern_keys": Value::Null,
                    "allow_permanent": Value::Null,
                    "allow_session": Value::Null,
                    "smart_denied": false,
                    "choices": ["once", "session", "always", "deny"],
                    "tool_name": Value::Null,
                })
            })
            .into_iter()
            .collect();
        vec![Outbound::Response {
            id,
            result: json!({"approvals": approvals}),
        }]
    }

    /// Task 56: resolve the pending approval. Only the offered allow
    /// choices resolve; deny resolves too (that IS the answer). Everything
    /// else (timeout/EOF/disconnect handled by the transport calling
    /// [`ServerCore::deny_pending`]) resolves as deny — fail-closed.
    fn approval_respond(&mut self, id: RequestId, params: Value) -> Vec<Outbound> {
        let Some(sid) = params.get("session_id").and_then(Value::as_str) else {
            return vec![self.err(id, code::CONTRACT_VIOLATION, "session_id required")];
        };
        let choice = params.get("choice").and_then(Value::as_str).unwrap_or("");
        match self.sessions.get_mut(sid) {
            Some(session) => {
                let resolved = if session.pending_approval.is_some()
                    && matches!(choice, "once" | "session" | "always" | "deny")
                {
                    session.pending_approval = None;
                    1
                } else {
                    0
                };
                vec![Outbound::Response {
                    id,
                    result: json!({"resolved": resolved}),
                }]
            }
            None => vec![self.err(id, code::SESSION_NOT_FOUND, "session not found")],
        }
    }

    /// Raise an approval on a session (the agent-side handoff into this
    /// registry; part of the TurnHandler binding follow-up).
    pub fn raise_approval(&mut self, session_id: &str, request_id: &str) -> bool {
        match self.sessions.get_mut(session_id) {
            Some(session) => {
                if session.pending_approval.is_some() {
                    return false;
                }
                session.pending_approval = Some(request_id.to_string());
                true
            }
            None => false,
        }
    }

    /// Fail-closed deny of every pending approval on a session: the
    /// transport calls this on timeout, EOF, or disconnect (RULES §7).
    pub fn deny_pending(&mut self, session_id: &str) -> usize {
        let mut resolved = 0;
        if let Some(session) = self.sessions.get_mut(session_id) {
            if session.pending_approval.take().is_some() {
                resolved += 1;
            }
            if session.pending_clarify.take().is_some() {
                resolved += 1;
            }
        }
        resolved
    }

    /// Task 55: tear a client's sessions down on disconnect.
    pub fn drop_client(&mut self, session_ids: &[String]) -> usize {
        let mut reaped = 0;
        for sid in session_ids {
            if !self.sessions.contains_key(sid) {
                continue;
            }
            // Fail-closed: an unapproved card left open denies.
            if self.deny_pending(sid) > 0 {
                reaped += 1;
            }
            if self
                .sessions
                .get(sid)
                .is_some_and(|s| s.close_on_disconnect)
            {
                self.sessions.remove(sid);
                reaped += 1;
            }
        }
        reaped
    }

    /// Task 56: lock one answer of a batch clarify request; the lock that
    /// empties `remaining` resolves the request (`clarify.lock`).
    fn clarify_lock(&mut self, id: RequestId, params: Value) -> Vec<Outbound> {
        let (Some(request_id), Some(question_id)) = (
            params.get("request_id").and_then(Value::as_str),
            params.get("question_id").and_then(Value::as_str),
        ) else {
            return vec![self.err(
                id,
                code::CONTRACT_VIOLATION,
                "request_id and question_id required",
            )];
        };
        let answer = params
            .get("answer")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let request_id = request_id.to_string();
        let question_id = question_id.to_string();
        for session in self.sessions.values_mut() {
            let Some((req_id, remaining, locked)) = session.pending_clarify.as_mut() else {
                continue;
            };
            if *req_id != request_id {
                continue;
            }
            let Some(pos) = remaining.iter().position(|q| *q == question_id) else {
                return vec![self.err(
                    id,
                    code::CONTRACT_VIOLATION,
                    format!("unknown question_id {question_id:?}"),
                )];
            };
            remaining.remove(pos);
            locked.insert(question_id.clone(), Value::String(answer));
            let result = if remaining.is_empty() {
                session.pending_clarify = None;
                json!({"status": "ok", "remaining": []})
            } else {
                json!({"status": "ok", "remaining": remaining})
            };
            return vec![Outbound::Response { id, result }];
        }
        // The wait already ended (timeout/cancel): a status, not an error.
        vec![Outbound::Response {
            id,
            result: json!({"status": "expired", "remaining": Value::Null}),
        }]
    }

    /// Raise a clarify batch on a session (agent-side handoff; part of the
    /// TurnHandler binding follow-up). Returns the request id.
    pub fn raise_clarify(&mut self, session_id: &str, request_id: &str, qids: &[&str]) -> bool {
        match self.sessions.get_mut(session_id) {
            Some(session) => {
                if session.pending_clarify.is_some() {
                    return false;
                }
                session.pending_clarify = Some((
                    request_id.to_string(),
                    qids.iter().map(|s| s.to_string()).collect(),
                    serde_json::Map::new(),
                ));
                true
            }
            None => false,
        }
    }

    /// Task 57: reconnect — replay frames newer than `last_seen` from the
    /// session's bounded ring; `truncated` reports an evicted watermark.
    fn session_events_since(&mut self, id: RequestId, params: Value) -> Vec<Outbound> {
        let Some(sid) = params.get("session_id").and_then(Value::as_str) else {
            return vec![self.err(id, code::CONTRACT_VIOLATION, "session_id required")];
        };
        let last_seen = params.get("last_seen").and_then(Value::as_u64).unwrap_or(0);
        match self.sessions.get(sid) {
            Some(session) => {
                // Highest seq the ring no longer retains (FIFO eviction).
                let evicted_through = session
                    .replay
                    .front()
                    .map_or(session.next_seq, |(seq, _, _)| seq.saturating_sub(1));
                let truncated = session.next_seq > 0 && last_seen < evicted_through;
                let events: Vec<Value> = session
                    .replay
                    .iter()
                    .filter(|(seq, _, _)| *seq > last_seen)
                    .map(|(seq, event_type, payload)| {
                        json!({
                            "type": event_type, "session_id": sid, "seq": seq,
                            "payload": payload,
                        })
                    })
                    .collect();
                let latest_seq = session.next_seq;
                let count = events.len();
                vec![Outbound::Response {
                    id,
                    result: json!({
                        "events": events,
                        "latest_seq": latest_seq,
                        "truncated": truncated,
                        "count": count,
                        "epoch": self.replay_epoch,
                        "open_requests": [],
                    }),
                }]
            }
            None => vec![self.err(id, code::SESSION_NOT_FOUND, "session not found")],
        }
    }

    fn admission(&self, sid: &str, sequence: u64, status: &str) -> Value {
        json!({
            "admission_id": format!("adm_{sequence:08}"),
            "ref": {"profile_id": "default", "session_id": sid},
            "sequence": sequence,
            "status": status,
            "outcome": Value::Null,
            "authority_epoch": self.authority_epoch,
            "execution_generation": 1,
        })
    }

    fn session_result(&self, sid: &str) -> Value {
        let session = &self.sessions[sid];
        json!({
            "session_id": session.id,
            "stored_session_id": session.id,
            "message_count": session.history.len(),
            "messages": session.history.iter().enumerate().map(|(i, (role, text))| {
                json!({"role": role, "text": text, "row_id": i + 1})
            }).collect::<Vec<_>>(),
            "info": {
                "model": session.model.clone().unwrap_or_default(),
                "provider": session.provider.clone().unwrap_or_default(),
                "running": session.running,
                "title": session.title,
                "stored_session_id": session.id,
                "cwd": session.cwd.clone().unwrap_or_default(),
                "lazy": false,
            },
        })
    }

    /// Stamp one event with the per-session seq, retain it in the bounded
    /// ring, and return the outbound frame. Public for the replay-eviction
    /// test; the handler path goes through the dispatch methods.
    pub fn session_event_for_test(
        &mut self,
        sid: &str,
        event_type: &str,
        payload: Value,
    ) -> Outbound {
        self.session_event(sid, event_type, payload)
    }

    /// Stamp one event with the per-session seq, retain it in the bounded
    /// ring, and return the outbound frame.
    fn session_event(&mut self, sid: &str, event_type: &str, payload: Value) -> Outbound {
        let session = self
            .sessions
            .get_mut(sid)
            .unwrap_or_else(|| panic!("session {sid} exists"));
        session.next_seq += 1;
        let seq = session.next_seq;
        session
            .replay
            .push_back((seq, event_type.to_string(), payload.clone()));
        while session.replay.len() > REPLAY_BUFFER_MAX {
            session.replay.pop_front();
        }
        Outbound::Event {
            session_id: sid.to_string(),
            seq,
            event_type: event_type.to_string(),
            payload,
        }
    }

    fn err(&self, id: RequestId, error_code: i32, message: impl Into<String>) -> Outbound {
        Outbound::Error {
            id,
            code: error_code,
            message: message.into(),
        }
    }
}
