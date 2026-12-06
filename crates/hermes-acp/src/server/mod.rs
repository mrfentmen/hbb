//! ACP server core (tasks 72–77): the transport-agnostic JSON-RPC state
//! machine. `handle_line`/`handle_message` in, a batch of [`Outbound`]
//! messages out — exactly one response per request, in order, plus
//! `session/update` notifications fanned out from the turn stream
//! (task 74) with tool-call status transitions (task 75). A transport
//! calls `handle_line` and writes the returned lines; everything else —
//! the registry, the negotiation gate, the fail-closed defaults — lives
//! here. The real TCP integration (ephemeral localhost sockets) drives
//! this state machine from `tests/server_core.rs`.
//!
//! Wire rules (surface frozen in `verification/acp-contract.md`, golden
//! exchanges in `verification/fixtures/acp/`):
//! - unknown method ⇒ -32601 (liveness probes `ping`/`health`/
//!   `healthcheck` included, acp-contract.md:55-57);
//! - malformed envelope ⇒ -32600; invalid JSON ⇒ -32700;
//! - oversized lines rejected before buffering (cap [`MAX_LINE`]);
//! - `session/*` before `initialize` fails closed (-32600);
//! - `session/load` with an unknown id answers a `null` result
//!   (acp-contract.md:39); malformed params get -32602;
//! - prompt on an unknown session answers `stop_reason: "refusal"`
//!   (fixture provenance `unknown_session_stop_reason`);
//! - `session/cancel` (notification) is transport-owned cancellation:
//!   the transport flips the [`turn::TurnContext`] it passed to
//!   [`Server::prompt_turn`], the handler polls it between yields, and
//!   the turn ends cleanly with `stop_reason: "cancelled"`
//!   (task 77). The state machine holds no cancel flag of its own — a
//!   synchronous `handle_message` loop cannot interleave a cancel with
//!   its own prompt, so a threaded transport wires the cancel
//!   notification to its `TurnContext`;
//! - `session/close` ([`Server::close_session`], task 77) frees the
//!   registry entry — no leaked state.
//! - `authenticate` acknowledges only advertised auth methods; the
//!   capability table advertises none, so every request fails closed
//!   (app error -32001; RULES §7 fail-closed default).
//!
//! Permission requests (task 76) are agent→client: the server emits the
//! `session/request_permission` request ([`Server::permission_request`])
//! and applies the fail-closed mapping in [`permission`] via
//! [`Server::permission_decide`] — no reply, timeout, dismissal, or
//! unknown option denies; the tool-call bubble ends `failed` on every
//! deny path.
//!
//! No mocks (RULES): the default turn handler is the std-only
//! deterministic echo (text blocks joined, one chunk out, no I/O) so the
//! state machine is testable end to end without a model; it invents no
//! model output. Binding [`turn::TurnStream`] to hermes-agent's real
//! `AgentEvent` stream is the named follow-up seam
//! ([`Server::set_turn_handler`]).

pub mod permission;
pub mod turn;

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::types::{
    AgentCapabilities, AuthenticateParams, Extra, InitializeParams, InitializeResult,
    LoadSessionParams, NewSessionParams, NewSessionResult, PromptParams, PromptResult,
    SessionUpdateParams, SessionUpdateTag, StopReason, Usage,
};
use crate::{
    method, AcpError, ErrorResponse, Notification, Request, RequestId, Response, RpcErrorObject,
};
use permission::{Decision, PermissionReply};
use turn::{TurnContext, TurnEvent, TurnStream};

/// Maximum accepted line length; longer input is rejected before any
/// buffering. 16 MiB.
pub const MAX_LINE: usize = 16 * 1024 * 1024;

/// Idle time a permission round trip may wait before the fail-closed
/// timeout verdict (upstream default; permission-denied.json provenance).
pub const PERMISSION_TIMEOUT_SECS: f64 = 60.0;

/// App-error codes (outside the JSON-RPC reserved range; the frozen
/// contract names none, so these stay internal to the server surface).
pub mod app_error {
    /// Authentication failed (no advertised method matched).
    pub const AUTH_FAILED: i32 = -32001;
}

/// Agent identity reported by `initialize` (acp-contract.md:36).
pub const AGENT_NAME: &str = "hermes-agent";

/// One message bound for the wire; `to_line` renders the exact JSON line.
#[derive(Debug, Clone, PartialEq)]
pub enum Outbound {
    /// Agent→client request (e.g. `session/request_permission`).
    Request(Request),
    Response(Response),
    ErrorResponse(ErrorResponse),
    Notification(Notification),
}

impl Outbound {
    /// Serialize to the wire line (no trailing newline).
    pub fn to_line(&self) -> String {
        match self {
            Outbound::Request(r) => serde_json::to_string(r).expect("request serializes"),
            Outbound::Response(r) => serde_json::to_string(r).expect("response serializes"),
            Outbound::ErrorResponse(e) => serde_json::to_string(e).expect("error serializes"),
            Outbound::Notification(n) => serde_json::to_string(n).expect("notification serializes"),
        }
    }
}

/// One live session in the per-client registry (task 73). Each `Server`
/// instance serves one client connection, so isolation is structural:
/// session ids never cross `Server` boundaries.
#[derive(Debug)]
pub struct Session {
    pub id: String,
    pub cwd: String,
}

/// Result of one prompt turn: every notification in wire order, then the
/// final response (its id is 0; a threaded transport stamps the real
/// prompt request id before replying).
pub struct TurnOutput {
    pub notifications: Vec<Notification>,
    pub response: Response,
}

/// Boxed turn handler with a Debug impl (Server derives Debug for tests).
struct TurnHandler(Box<dyn TurnStream>);

impl std::fmt::Debug for TurnHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TurnHandler")
    }
}

/// The ACP server state machine — the product.
#[derive(Debug, Default)]
pub struct Server {
    initialized: bool,
    protocol_version: u32,
    sessions: HashMap<String, Session>,
    turn_handler: Option<TurnHandler>,
}

impl Server {
    pub fn new() -> Self {
        Self {
            turn_handler: Some(TurnHandler(Box::new(turn::EchoTurnStream))),
            ..Default::default()
        }
    }

    /// Negotiated protocol version (0 before `initialize`).
    pub fn protocol_version(&self) -> u32 {
        self.protocol_version
    }

    /// Live session count (registry introspection for tests and close).
    pub fn session_count(&self) -> usize {
        self.sessions.len()
    }

    /// Swap the turn handler — the named hermes-agent `AgentEvent` seam.
    pub fn set_turn_handler(&mut self, handler: Box<dyn TurnStream>) {
        self.turn_handler = Some(TurnHandler(handler));
    }

    /// Handle one wire line: size cap, parse, dispatch.
    pub fn handle_line(&mut self, line: &str) -> Vec<Outbound> {
        if line.len() > MAX_LINE {
            return vec![self.error_response(
                RequestId::Number(0),
                AcpError::InvalidRequest {
                    message: "payload exceeds maximum line size".into(),
                },
            )];
        }
        match serde_json::from_str::<Value>(line) {
            Err(e) => vec![self.error_response(
                RequestId::Number(0),
                AcpError::ParseError {
                    message: e.to_string(),
                },
            )],
            Ok(msg) => self.handle_message(msg),
        }
    }

    /// Handle one parsed inbound message. Dispatch on the JSON-RPC 2.0
    /// shape (§4): notifications never produce output; anything that is
    /// not a valid request/notification/error gets -32600.
    pub fn handle_message(&mut self, msg: Value) -> Vec<Outbound> {
        if !msg.is_object() {
            return vec![self.error_response(
                RequestId::Number(0),
                AcpError::InvalidRequest {
                    message: "not a JSON-RPC message object".into(),
                },
            )];
        }
        let id = msg.get("id").cloned();
        let has_method = msg.get("method").is_some();
        match (has_method, id) {
            (true, None) => self.handle_notification(),
            (true, Some(id)) => {
                let error_id = as_request_id(&Some(id));
                match serde_json::from_value::<Request>(msg) {
                    Ok(req) => self.handle_request(req),
                    Err(e) => vec![self.error_response(
                        error_id,
                        AcpError::InvalidRequest {
                            message: e.to_string(),
                        },
                    )],
                }
            }
            (false, Some(_)) => vec![self.error_response(
                RequestId::Number(0),
                AcpError::InvalidRequest {
                    message: "response-like message: no method".into(),
                },
            )],
            (false, None) => vec![self.error_response(
                RequestId::Number(0),
                AcpError::InvalidRequest {
                    message: "neither method nor id".into(),
                },
            )],
        }
    }

    /// Notification path: no server method has notification semantics on
    /// the synchronous surface (see module doc for `session/cancel`), so
    /// every notification is accepted and ignored.
    fn handle_notification(&mut self) -> Vec<Outbound> {
        Vec::new()
    }

    fn handle_request(&mut self, req: Request) -> Vec<Outbound> {
        if req.method != method::INITIALIZE && !self.initialized {
            return vec![self.error_response(
                req.id,
                AcpError::InvalidRequest {
                    message: "not initialized".into(),
                },
            )];
        }
        match req.method.as_str() {
            method::INITIALIZE => self.handle_initialize(req.id, req.params),
            method::AUTHENTICATE => self.handle_authenticate(req.id, req.params),
            method::SESSION_NEW => self.handle_session_new(req.id, req.params),
            method::SESSION_LOAD => self.handle_session_load(req.id, req.params),
            method::SESSION_PROMPT => self.handle_session_prompt(req.id, req.params),
            _ => vec![self.method_not_found(req.id, req.method)],
        }
    }

    /// Task 72: `initialize` — echo the protocol version and advertise the
    /// frozen capability table (fixture step 1: loadSession, image prompt
    /// capability, fork/list/resume session capabilities, no auth methods).
    fn handle_initialize(&mut self, id: RequestId, params: Value) -> Vec<Outbound> {
        let parsed: InitializeParams = match serde_json::from_value(params) {
            Ok(p) => p,
            Err(e) => return vec![self.invalid_params(id, e)],
        };
        self.initialized = true;
        self.protocol_version = parsed.protocol_version;
        let result = InitializeResult {
            protocol_version: parsed.protocol_version,
            agent_info: Some(crate::types::Implementation {
                name: AGENT_NAME.into(),
                version: env!("CARGO_PKG_VERSION").into(),
            }),
            agent_capabilities: Some(AgentCapabilities {
                load_session: true,
                prompt_capabilities: Some(crate::types::PromptCapabilities {
                    image: true,
                    extra: Extra::default(),
                }),
                session_capabilities: Some(crate::types::SessionCapabilities {
                    fork: Extra::default(),
                    list: Extra::default(),
                    resume: Extra::default(),
                    extra: Extra::default(),
                }),
                extra: Extra::default(),
            }),
            auth_methods: Vec::new(),
            extra: Extra::default(),
        };
        vec![self.ok_response(id, &result)]
    }

    /// Task 72: `authenticate` — no auth methods are advertised, so every
    /// request fails closed (fail-closed auth default).
    fn handle_authenticate(&mut self, id: RequestId, params: Value) -> Vec<Outbound> {
        let parsed: AuthenticateParams = match serde_json::from_value(params) {
            Ok(p) => p,
            Err(e) => return vec![self.invalid_params(id, e)],
        };
        let detail = match parsed.method {
            Some(m) => format!("unknown auth method {m:?}"),
            None => "no auth method given".into(),
        };
        vec![self.app_error(
            id,
            app_error::AUTH_FAILED,
            format!("authentication failed: {detail}"),
        )]
    }

    /// Task 73: `session/new` — register an isolated session and answer
    /// the fixture result shape (models + modes included).
    fn handle_session_new(&mut self, id: RequestId, params: Value) -> Vec<Outbound> {
        let parsed: NewSessionParams = match serde_json::from_value(params) {
            Ok(p) => p,
            Err(e) => return vec![self.invalid_params(id, e)],
        };
        let session_id = next_session_id(self.sessions.len());
        self.sessions.insert(
            session_id.clone(),
            Session {
                id: session_id.clone(),
                cwd: parsed.cwd,
            },
        );
        let result = NewSessionResult {
            session_id,
            models: Some(fixture_models()),
            modes: Some(fixture_modes()),
            extra: Extra::default(),
        };
        vec![self.ok_response(id, &result)]
    }

    /// Task 73: `session/load` — known id restores the session shape;
    /// unknown id answers a `null` result (frozen contract:
    /// acp-contract.md:39).
    fn handle_session_load(&mut self, id: RequestId, params: Value) -> Vec<Outbound> {
        let parsed: LoadSessionParams = match serde_json::from_value(params) {
            Ok(p) => p,
            Err(e) => return vec![self.invalid_params(id, e)],
        };
        match self.sessions.get(&parsed.session_id) {
            Some(session) => {
                let result = NewSessionResult {
                    session_id: session.id.clone(),
                    models: Some(fixture_models()),
                    modes: Some(fixture_modes()),
                    extra: Extra::default(),
                };
                vec![self.ok_response(id, &result)]
            }
            None => vec![Outbound::Response(Response {
                jsonrpc: "2.0".into(),
                id,
                result: Value::Null,
            })],
        }
    }

    /// Tasks 74/75: run the turn, fan out every `session/update`
    /// notification in order, then answer. Unknown session ⇒ refusal
    /// result (frozen behavior, not an error); malformed params ⇒ -32602.
    fn handle_session_prompt(&mut self, id: RequestId, params: Value) -> Vec<Outbound> {
        let parsed: PromptParams = match serde_json::from_value(params) {
            Ok(p) => p,
            Err(_) => return vec![self.invalid_params(id, "malformed prompt params")],
        };
        if !self.sessions.contains_key(&parsed.session_id) {
            return vec![self.prompt_response(id, StopReason::Refusal, None)];
        }
        let output = self.prompt_turn(&parsed, &TurnContext::new());
        let mut out: Vec<Outbound> = output
            .notifications
            .into_iter()
            .map(Outbound::Notification)
            .collect();
        out.push(Outbound::Response(Response {
            id,
            ..output.response
        }));
        out
    }

    /// Run one turn: fan every handler event out as a `session/update`
    /// notification (task 74/75 mapping), then finish with the prompt
    /// response. Cancel (task 77): the transport flips `ctx` (from its
    /// reader side or a `session/cancel` notification); the handler polls
    /// [`TurnContext::cancelled`] between yields, so the stream stops
    /// cleanly and the response reports `stop_reason: "cancelled"`.
    ///
    /// The response id is 0 — a threaded transport stamps the real prompt
    /// request id before replying.
    pub fn prompt_turn(&mut self, params: &PromptParams, ctx: &TurnContext) -> TurnOutput {
        let session_id = params.session_id.clone();
        let mut notifications = Vec::new();
        {
            let Some(TurnHandler(handler)) = self.turn_handler.as_mut() else {
                unreachable!("Server::new installs the default handler");
            };
            let mut yield_event = |event: TurnEvent| {
                // Cancel poll: nothing streams after the flag flips.
                if ctx.cancelled() {
                    return;
                }
                let update = match event {
                    TurnEvent::MessageChunk(text) => turn::message_chunk(&text),
                    TurnEvent::ThoughtChunk(text) => {
                        let mut update = turn::message_chunk(&text);
                        update.tag = SessionUpdateTag::Known(
                            crate::types::KnownSessionUpdateTag::AgentThoughtChunk,
                        );
                        update
                    }
                    TurnEvent::ToolCall { id, title, kind } => turn::tool_call(&id, &title, kind),
                    TurnEvent::ToolCallUpdate { id, status, fields } => {
                        turn::tool_call_update(&id, status, fields)
                    }
                };
                notifications.push(Notification {
                    jsonrpc: "2.0".into(),
                    method: method::SESSION_UPDATE.into(),
                    params: serde_json::to_value(SessionUpdateParams {
                        session_id: session_id.clone(),
                        update,
                        extra: Extra::default(),
                    })
                    .expect("session update serializes"),
                });
            };
            handler.run(ctx, params, &mut yield_event);
        }
        let cancelled = ctx.cancelled();
        let usage = match self.turn_handler {
            Some(TurnHandler(ref h)) => h.usage(),
            None => None,
        };
        let response = Response {
            jsonrpc: "2.0".into(),
            id: RequestId::Number(0),
            result: serde_json::to_value(PromptResult {
                stop_reason: if cancelled {
                    StopReason::Cancelled
                } else {
                    StopReason::EndTurn
                },
                usage,
                extra: Extra::default(),
            })
            .expect("prompt result serializes"),
        };
        TurnOutput {
            notifications,
            response,
        }
    }

    /// Task 76: build the outbound `session/request_permission` request
    /// (agent→client). The transport sends it, waits (bounded by
    /// [`PERMISSION_TIMEOUT_SECS`]) and applies [`Server::permission_decide`]
    /// to whatever comes back — EOF/disconnect ⇒ `PermissionReply::NoReply`.
    pub fn permission_request(
        &self,
        params: &crate::types::RequestPermissionParams,
        id: RequestId,
    ) -> Outbound {
        Outbound::Request(Request {
            jsonrpc: "2.0".into(),
            id,
            method: method::REQUEST_PERMISSION.into(),
            params: serde_json::to_value(params).expect("permission params serialize"),
        })
    }

    /// Task 76: apply the fail-closed decision mapping to a client reply.
    pub fn permission_decide(
        &self,
        reply: &PermissionReply,
        options: &[crate::types::PermissionOption],
    ) -> Decision {
        permission::decide(reply, options)
    }

    /// Task 77: `session/close` — free the registry entry (idempotent;
    /// unknown ids are no-ops). Cancellation state is transport-owned, so
    /// this is everything the state machine holds for the session.
    pub fn close_session(&mut self, session_id: &str) {
        self.sessions.remove(session_id);
    }

    // ---- envelope helpers ----

    fn ok_response(&self, id: RequestId, result: &impl serde::Serialize) -> Outbound {
        Outbound::Response(Response {
            jsonrpc: "2.0".into(),
            id,
            result: serde_json::to_value(result).expect("result serializes"),
        })
    }

    fn error_response(&self, id: RequestId, err: AcpError) -> Outbound {
        Outbound::ErrorResponse(ErrorResponse {
            jsonrpc: "2.0".into(),
            id,
            error: err.to_error_object(),
        })
    }

    fn invalid_params(&self, id: RequestId, e: impl std::fmt::Display) -> Outbound {
        self.error_response(
            id,
            AcpError::InvalidParams {
                message: e.to_string(),
            },
        )
    }

    fn method_not_found(&self, id: RequestId, method: String) -> Outbound {
        self.error_response(id, AcpError::MethodNotFound { method })
    }

    fn app_error(&self, id: RequestId, code: i32, message: impl Into<String>) -> Outbound {
        Outbound::ErrorResponse(ErrorResponse {
            jsonrpc: "2.0".into(),
            id,
            error: RpcErrorObject {
                code,
                message: message.into(),
                data: None,
            },
        })
    }

    fn prompt_response(&self, id: RequestId, reason: StopReason, usage: Option<Usage>) -> Outbound {
        self.ok_response(
            id,
            &PromptResult {
                stop_reason: reason,
                usage,
                extra: Extra::default(),
            },
        )
    }
}

/// Session-id minting: deterministic and unique within the registry.
fn next_session_id(count: usize) -> String {
    format!("sess-{count:08}")
}

/// Recover a request id for an error response from a raw `id` value.
fn as_request_id(v: &Option<Value>) -> RequestId {
    match v {
        Some(Value::Number(n)) => match n.as_i64() {
            Some(i) => RequestId::Number(i),
            None => RequestId::String(n.to_string()),
        },
        Some(Value::String(s)) => RequestId::String(s.clone()),
        Some(other) => RequestId::String(other.to_string()),
        None => RequestId::Number(0),
    }
}

/// Fixture model state (ide-client-session.json `session/new` result;
/// TODO(contract): real model catalog arrives with the model crate).
fn fixture_models() -> crate::types::ModelState {
    serde_json::from_value(json!({
        "availableModels": [{"modelId": "fixture-model", "name": "fixture-model"}],
        "currentModel": "fixture-model"
    }))
    .expect("fixture model state is valid")
}

/// Fixture mode state (verbatim from ide-client-session.json `session/new`).
fn fixture_modes() -> crate::types::ModeState {
    serde_json::from_value(json!({
        "currentModeId": "default",
        "availableModes": [
            {"id": "default", "name": "Default",
             "description": "Ask before edits."},
            {"id": "accept_edits", "name": "Accept Edits",
             "description": "Auto-allow workspace and temp-dir edits; still asks for sensitive paths."},
            {"id": "dont_ask", "name": "Don't Ask",
             "description": "Auto-allow file edits for this session except sensitive paths."}
        ]
    }))
    .expect("fixture mode state is valid")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error_code;
    use crate::types::{KnownToolCallStatus, KnownToolKind, ToolCallStatus, ToolKind};

    fn init_line() -> String {
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"probe","version":"1"}}}"#.into()
    }

    fn parse(out: &[Outbound]) -> Vec<Value> {
        out.iter()
            .map(|o| serde_json::from_str(&o.to_line()).unwrap())
            .collect()
    }

    fn new_session_id(v: &[Value]) -> String {
        v[0]["result"]["sessionId"].as_str().unwrap().to_string()
    }

    #[test]
    fn task72_initialize_negotiates_version_and_capabilities() {
        let mut s = Server::new();
        let v = parse(&s.handle_line(&init_line()));
        assert_eq!(v.len(), 1);
        assert_eq!(v[0]["id"], 1);
        assert_eq!(v[0]["result"]["protocolVersion"], 1);
        assert_eq!(v[0]["result"]["agentInfo"]["name"], "hermes-agent");
        assert_eq!(
            v[0]["result"]["agentInfo"]["version"],
            env!("CARGO_PKG_VERSION")
        );
        assert_eq!(v[0]["result"]["agentCapabilities"]["loadSession"], true);
        assert_eq!(
            v[0]["result"]["agentCapabilities"]["promptCapabilities"]["image"],
            true
        );
        assert_eq!(
            v[0]["result"]["agentCapabilities"]["sessionCapabilities"],
            json!({"fork": {}, "list": {}, "resume": {}})
        );
        assert_eq!(v[0]["result"]["authMethods"], json!([]));
        assert_eq!(s.protocol_version(), 1);
    }

    #[test]
    fn task72_session_methods_fail_closed_before_initialize() {
        let mut s = Server::new();
        let v = parse(&s.handle_line(
            r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/"}}"#,
        ));
        assert_eq!(v[0]["error"]["code"], error_code::INVALID_REQUEST);
    }

    #[test]
    fn task72_authenticate_fails_closed_with_no_advertised_methods() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        let v = parse(&s.handle_line(
            r#"{"jsonrpc":"2.0","method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"p","version":"1"}}}"#,
        ));
        assert!(
            v.is_empty(),
            "initialize notification has no id: no response"
        );
        let v = parse(&s.handle_line(
            r#"{"jsonrpc":"2.0","id":7,"method":"authenticate","params":{"method":"env"}}"#,
        ));
        assert_eq!(v[0]["error"]["code"], app_error::AUTH_FAILED);
    }

    #[test]
    fn unknown_method_is_32601_including_liveness_probes() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        for m in ["ping", "health", "healthcheck", "no/such"] {
            let v = parse(&s.handle_line(&format!(r#"{{"jsonrpc":"2.0","id":9,"method":"{m}"}}"#)));
            assert_eq!(v[0]["error"]["code"], error_code::METHOD_NOT_FOUND, "{m}");
        }
    }

    #[test]
    fn malformed_envelope_32600_and_invalid_json_32700() {
        let mut s = Server::new();
        for line in [
            r#"{"id":1,"method":"m"}"#.to_string(), // missing jsonrpc
            r#"{"jsonrpc":"1.0","id":1,"method":"m"}"#.to_string(), // wrong version
            r#"{"jsonrpc":"2.0","id":1.5,"method":"m"}"#.to_string(), // fractional id
        ] {
            let v = parse(&s.handle_line(&line));
            assert_eq!(v[0]["error"]["code"], error_code::INVALID_REQUEST, "{line}");
        }
        let v = parse(&s.handle_line("{not json"));
        assert_eq!(v[0]["error"]["code"], error_code::PARSE_ERROR);
    }

    #[test]
    fn oversized_line_rejected_before_buffering() {
        let mut s = Server::new();
        let big = format!("{{\"x\":\"{}\"}}", "a".repeat(MAX_LINE + 1));
        let v = parse(&s.handle_line(&big));
        assert_eq!(v[0]["error"]["code"], error_code::INVALID_REQUEST);
        assert!(
            v[0]["error"]["message"]
                .as_str()
                .unwrap()
                .contains("payload exceeds maximum line size"),
            "error message must name the size cap"
        );
    }

    #[test]
    fn task73_session_new_registers_and_load_resolves() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        let v = parse(&s.handle_line(
            r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/home/dev/project","mcpServers":[]}}"#,
        ));
        let sid = new_session_id(&v);
        assert!(!sid.is_empty());
        assert_eq!(s.session_count(), 1);
        let v = parse(&s.handle_line(&format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"session/load","params":{{"sessionId":"{sid}"}}}}"#
        )));
        assert_eq!(v[0]["result"]["sessionId"], json!(sid));
        assert_eq!(v[0]["result"]["modes"]["currentModeId"], "default");
        assert_eq!(v[0]["result"]["models"]["currentModel"], "fixture-model");
    }

    #[test]
    fn task73_load_unknown_session_answers_null_result() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        let v = parse(&s.handle_line(
            r#"{"jsonrpc":"2.0","id":4,"method":"session/load","params":{"sessionId":"nope"}}"#,
        ));
        assert_eq!(v[0]["result"], Value::Null);
    }

    #[test]
    fn task73_malformed_session_params_are_32602() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        for (m, params) in [
            ("session/new", json!({"mcpServers": []})), // cwd missing
            ("session/load", json!({"cwd": "/"})),      // session_id missing
            ("session/prompt", json!({"sessionId": "s"})), // prompt missing
        ] {
            let v = parse(&s.handle_line(&format!(
                r#"{{"jsonrpc":"2.0","id":8,"method":"{m}","params":{params}}}"#
            )));
            assert_eq!(v[0]["error"]["code"], error_code::INVALID_PARAMS, "{m}");
        }
    }

    #[test]
    fn task74_prompt_unknown_session_refuses() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        let v = parse(&s.handle_line(
            r#"{"jsonrpc":"2.0","id":5,"method":"session/prompt","params":{"sessionId":"ghost","prompt":[{"type":"text","text":"hi"}]}}"#,
        ));
        assert_eq!(v[0]["result"]["stopReason"], "refusal");
    }

    #[test]
    fn task74_prompt_streams_update_then_end_turn() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        let v = parse(&s.handle_line(
            r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/"}}"#,
        ));
        let sid = new_session_id(&v);
        let out = s.handle_line(&format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{{"sessionId":"{sid}","prompt":[{{"type":"text","text":"Describe this image."}}]}}}}"#
        ));
        let vs = parse(&out);
        assert_eq!(vs.len(), 2);
        assert_eq!(vs[0]["method"], "session/update");
        assert_eq!(vs[0]["params"]["sessionId"], json!(sid));
        assert_eq!(
            vs[0]["params"]["update"]["sessionUpdate"],
            "agent_message_chunk"
        );
        assert_eq!(
            vs[0]["params"]["update"]["content"]["text"],
            "Describe this image."
        );
        assert_eq!(vs[1]["id"], 3);
        assert_eq!(vs[1]["result"]["stopReason"], "end_turn");
    }

    #[test]
    fn task75_tool_events_fan_out_with_status_transitions() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        let v = parse(&s.handle_line(
            r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/"}}"#,
        ));
        let sid = new_session_id(&v);
        s.set_turn_handler(Box::new(ScriptedTurn {
            events: vec![
                TurnEvent::ToolCall {
                    id: "t1".into(),
                    title: "dangerous command: rm -rf /".into(),
                    kind: ToolKind::Known(KnownToolKind::Execute),
                },
                TurnEvent::ToolCallUpdate {
                    id: "t1".into(),
                    status: ToolCallStatus::Known(KnownToolCallStatus::InProgress),
                    fields: vec![],
                },
                TurnEvent::ToolCallUpdate {
                    id: "t1".into(),
                    status: ToolCallStatus::Known(KnownToolCallStatus::Completed),
                    fields: vec![],
                },
            ],
        }));
        let out = s.handle_line(&format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{{"sessionId":"{sid}","prompt":[]}}}}"#
        ));
        let vs = parse(&out);
        assert_eq!(vs.len(), 4, "three updates + the response");
        assert_eq!(vs[0]["params"]["update"]["sessionUpdate"], "tool_call");
        assert_eq!(vs[0]["params"]["update"]["status"], "pending");
        assert_eq!(vs[1]["params"]["update"]["status"], "in_progress");
        assert_eq!(vs[2]["params"]["update"]["status"], "completed");
        assert_eq!(vs[3]["result"]["stopReason"], "end_turn");
    }

    /// Test double: replays scripted events then stops.
    struct ScriptedTurn {
        events: Vec<TurnEvent>,
    }

    impl TurnStream for ScriptedTurn {
        fn run(
            &mut self,
            ctx: &TurnContext,
            _params: &PromptParams,
            yield_event: &mut dyn FnMut(TurnEvent),
        ) {
            for event in self.events.drain(..) {
                if ctx.cancelled() {
                    return;
                }
                yield_event(event);
            }
        }
    }

    #[test]
    fn task76_permission_request_envelope_and_fail_closed_decisions() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        let params: crate::types::RequestPermissionParams = serde_json::from_value(json!({
            "sessionId": "s1",
            "toolCall": {
                "sessionUpdate": "tool_call_update",
                "toolCallId": "perm-check-7",
                "title": "dangerous command: rm -rf /",
                "kind": "execute",
                "status": "pending"
            },
            "options": [
                {"optionId": "allow_once", "kind": "allow_once", "name": "Allow once"},
                {"optionId": "deny", "kind": "reject_once", "name": "Deny"}
            ]
        }))
        .unwrap();
        let wire: Value = serde_json::from_str(
            &s.permission_request(&params, RequestId::Number(42))
                .to_line(),
        )
        .unwrap();
        assert_eq!(wire["jsonrpc"], "2.0");
        assert_eq!(wire["id"], 42);
        assert_eq!(wire["method"], "session/request_permission");
        assert_eq!(wire["params"]["toolCall"]["toolCallId"], "perm-check-7");
        assert_eq!(wire["params"]["options"][1]["kind"], "reject_once");

        // Fail-closed defaults (permission-denied.json, step 2).
        let options = params.options.clone();
        let deny: crate::types::RequestPermissionResult = serde_json::from_value(json!({
            "outcome": {"outcome": "selected", "optionId": "deny", "kind": "reject_once"}
        }))
        .unwrap();
        assert_eq!(
            s.permission_decide(&PermissionReply::Responded(deny), &options),
            Decision::Deny
        );
        // EOF/disconnect/error surface as NoReply ⇒ deny.
        assert_eq!(
            s.permission_decide(&PermissionReply::NoReply, &options),
            Decision::Deny
        );
        // Timeout is a distinct verdict but still closed.
        assert!(!s
            .permission_decide(&PermissionReply::Timeout, &options)
            .is_allow());
    }

    #[test]
    fn task77_cancel_stops_turn_with_cancelled_reason() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        let v = parse(&s.handle_line(
            r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/"}}"#,
        ));
        let sid = new_session_id(&v);
        let params: PromptParams = serde_json::from_value(json!({
            "sessionId": sid,
            "prompt": []
        }))
        .unwrap();

        // Cancel before the turn starts: nothing streams, cancelled reason.
        let ctx = TurnContext::new();
        ctx.cancel();
        let out = s.prompt_turn(&params, &ctx);
        assert!(out.notifications.is_empty());
        assert_eq!(
            serde_json::from_value::<Value>(out.response.result).unwrap()["stopReason"],
            "cancelled"
        );

        // Cancel between yields: the handler polls the ctx the transport
        // owns; this test stands in for the transport and cancels after
        // the second chunk (i>=2 fires before chunk #3 would yield).
        let ctx = TurnContext::new();
        let flag = ctx.clone();
        s.set_turn_handler(Box::new(CancelAwareTurn {
            chunks: 5,
            on_each: Box::new(move |i: usize| {
                if i >= 2 {
                    flag.cancel();
                }
            }),
        }));
        let out = s.prompt_turn(&params, &ctx);
        assert_eq!(out.notifications.len(), 2, "stream stopped at the poll");
        assert_eq!(
            serde_json::from_value::<Value>(out.response.result).unwrap()["stopReason"],
            "cancelled"
        );
    }

    /// Test double: yields `chunks` chunks, calling `on_each(i)` before
    /// each yield (the hook a cancel test flips the context through).
    struct CancelAwareTurn {
        chunks: usize,
        on_each: Box<dyn Fn(usize)>,
    }

    impl TurnStream for CancelAwareTurn {
        fn run(
            &mut self,
            ctx: &TurnContext,
            _params: &PromptParams,
            yield_event: &mut dyn FnMut(TurnEvent),
        ) {
            for i in 0..self.chunks {
                if ctx.cancelled() {
                    return;
                }
                (self.on_each)(i);
                yield_event(TurnEvent::MessageChunk(format!("chunk{i}")));
            }
        }
    }

    #[test]
    fn task77_close_frees_registry_and_load_answers_null() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        let v = parse(&s.handle_line(
            r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/"}}"#,
        ));
        let sid = new_session_id(&v);
        s.close_session(&sid);
        assert_eq!(s.session_count(), 0);
        // Idempotent; unknown ids are no-ops.
        s.close_session(&sid);
        s.close_session("never-existed");
        assert_eq!(s.session_count(), 0);
        // Load after close answers null — no leaked state.
        let v = parse(&s.handle_line(&format!(
            r#"{{"jsonrpc":"2.0","id":9,"method":"session/load","params":{{"sessionId":"{sid}"}}}}"#
        )));
        assert_eq!(v[0]["result"], Value::Null);
    }

    #[test]
    fn non_object_message_is_invalid_request() {
        let mut s = Server::new();
        let v = parse(&s.handle_line("42"));
        assert_eq!(v[0]["error"]["code"], error_code::INVALID_REQUEST);
    }

    // ---- H2 hardening (tasks 121–128) ----

    fn session(s: &mut Server, id: u64) -> String {
        let v = parse(&s.handle_line(&format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"session/new","params":{{"cwd":"."}}}}"#
        )));
        v[0]["result"]["sessionId"].as_str().unwrap().to_string()
    }

    #[test]
    fn task121_reinitialize_renegotiates_in_place_and_keeps_sessions() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        let sid = session(&mut s, 2);
        // Capability renegotiation: a second initialize re-answers the same
        // frozen capability table; negotiated version and sessions survive.
        let v = parse(&s.handle_line(&init_line()));
        assert_eq!(v.len(), 1);
        assert_eq!(v[0]["result"]["protocolVersion"], 1);
        assert_eq!(v[0]["result"]["agentCapabilities"]["loadSession"], true);
        assert_eq!(
            v[0]["result"]["agentCapabilities"]["sessionCapabilities"]["fork"],
            json!({})
        );
        assert_eq!(s.protocol_version(), 1);
        assert_eq!(s.session_count(), 1);
        // The renegotiated session still prompts (one update + response).
        let v = parse(&s.handle_line(&format!(
            r#"{{"jsonrpc":"2.0","id":9,"method":"session/prompt","params":{{"sessionId":"{sid}","prompt":[{{"type":"text","text":"hi"}}]}}}}"#
        )));
        assert_eq!(v.len(), 2);
        assert_eq!(v[1]["result"]["stopReason"], "end_turn");
    }

    #[test]
    fn task122_session_load_missing_session_id_is_32602() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        // Missing field: -32602. Empty id parses but is unknown ⇒ null
        // result (frozen contract behavior), never an error.
        let v = parse(
            &s.handle_line(r#"{"jsonrpc":"2.0","id":3,"method":"session/load","params":{}}"#),
        );
        assert_eq!(v[0]["error"]["code"], error_code::INVALID_PARAMS);
        let v = parse(&s.handle_line(
            r#"{"jsonrpc":"2.0","id":4,"method":"session/load","params":{"sessionId":""}}"#,
        ));
        assert_eq!(v[0]["result"], Value::Null);
    }

    #[test]
    fn task123_prompt_after_session_close_refuses() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        let sid = session(&mut s, 2);
        s.close_session(&sid);
        let v = parse(&s.handle_line(&format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{{"sessionId":"{sid}","prompt":[{{"type":"text","text":"hi"}}]}}}}"#
        )));
        assert_eq!(v[0]["result"]["stopReason"], "refusal");
        assert_eq!(s.session_count(), 0);
    }

    #[test]
    fn task124_tool_call_notifications_stream_in_wire_order() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        let sid = session(&mut s, 2);
        // Two interleaved tool calls: every update lands in yield order,
        // never grouped or reordered by tool id.
        s.set_turn_handler(Box::new(ScriptedTurn {
            events: vec![
                TurnEvent::ToolCall {
                    id: "t1".into(),
                    title: "first".into(),
                    kind: ToolKind::Known(KnownToolKind::Read),
                },
                TurnEvent::ToolCall {
                    id: "t2".into(),
                    title: "second".into(),
                    kind: ToolKind::Known(KnownToolKind::Edit),
                },
                TurnEvent::ToolCallUpdate {
                    id: "t1".into(),
                    status: ToolCallStatus::Known(KnownToolCallStatus::Completed),
                    fields: vec![],
                },
                TurnEvent::ToolCallUpdate {
                    id: "t2".into(),
                    status: ToolCallStatus::Known(KnownToolCallStatus::Failed),
                    fields: vec![],
                },
            ],
        }));
        let v = parse(&s.handle_line(&format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{{"sessionId":"{sid}","prompt":[]}}}}"#
        )));
        let order: Vec<String> = v
            .iter()
            .filter(|m| m["method"] == "session/update")
            .map(|m| {
                format!(
                    "{}:{}",
                    m["params"]["update"]["sessionUpdate"].as_str().unwrap(),
                    m["params"]["update"]["toolCallId"].as_str().unwrap_or("-")
                )
            })
            .collect();
        assert_eq!(
            order,
            [
                "tool_call:t1",
                "tool_call:t2",
                "tool_call_update:t1",
                "tool_call_update:t2"
            ]
        );
        assert_eq!(v[4]["result"]["stopReason"], "end_turn");
    }

    #[test]
    fn task125_timeout_defaults_to_deny_terminal_failed() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        let opts = [crate::types::PermissionOption {
            option_id: "allow_once".into(),
            kind: crate::types::PermissionOptionKind::AllowOnce,
            name: Some("Allow once".into()),
            extra: Default::default(),
        }];
        let d = s.permission_decide(&PermissionReply::Timeout, &opts);
        assert!(!d.is_allow(), "timeout must not allow");
        // Denied terminal bubble: failed (same rule the deny decision uses).
        let tool_call = serde_json::from_value::<crate::types::SessionUpdate>(json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "perm-t",
            "title": "t", "kind": "execute", "status": "pending"
        }))
        .unwrap();
        assert_eq!(
            serde_json::to_value(crate::server::permission::terminal_tool_update(
                &tool_call, &d
            ))
            .unwrap()["status"],
            json!("failed")
        );
    }

    #[test]
    fn task127_cancel_during_tool_call_stream_stops_cleanly() {
        let mut s = Server::new();
        s.handle_line(&init_line());
        let sid = session(&mut s, 2);
        // Cancel flips mid-tool-stream: nothing after the poll, the turn
        // reports cancelled, no half-open tool call lingers.
        let ctx = TurnContext::new();
        let flag = ctx.clone();
        s.set_turn_handler(Box::new(CancelDuringToolStream {
            flag,
            events: vec![
                TurnEvent::ToolCall {
                    id: "t1".into(),
                    title: "long".into(),
                    kind: ToolKind::Known(KnownToolKind::Execute),
                },
                TurnEvent::ToolCallUpdate {
                    id: "t1".into(),
                    status: ToolCallStatus::Known(KnownToolCallStatus::InProgress),
                    fields: vec![],
                },
                TurnEvent::ToolCallUpdate {
                    id: "t1".into(),
                    status: ToolCallStatus::Known(KnownToolCallStatus::Completed),
                    fields: vec![],
                },
                TurnEvent::MessageChunk("after".into()),
            ],
        }));
        let params: PromptParams =
            serde_json::from_value(json!({"sessionId": sid, "prompt": []})).unwrap();
        let out = s.prompt_turn(&params, &ctx);
        // t1 opens, in_progress streams; the completed update + trailing
        // chunk never stream (flag flipped before them).
        let kinds: Vec<String> = out
            .notifications
            .iter()
            .map(|n| {
                serde_json::to_value(n).unwrap()["params"]["update"]["sessionUpdate"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect();
        assert_eq!(kinds, ["tool_call", "tool_call_update"]);
        assert_eq!(
            serde_json::from_value::<Value>(out.response.result).unwrap()["stopReason"],
            "cancelled"
        );
    }

    /// Handler that flips cancel after two streamed events (mid-stream).
    struct CancelDuringToolStream {
        flag: TurnContext,
        events: Vec<TurnEvent>,
    }

    impl TurnStream for CancelDuringToolStream {
        fn run(
            &mut self,
            ctx: &TurnContext,
            _params: &PromptParams,
            yield_event: &mut dyn FnMut(TurnEvent),
        ) {
            for (i, event) in self.events.drain(..).enumerate() {
                if ctx.cancelled() {
                    return;
                }
                if i == 2 {
                    self.flag.cancel();
                }
                yield_event(event);
            }
        }
    }
}
