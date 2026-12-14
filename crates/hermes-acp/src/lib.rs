//! ACP method names (surface: `verification/acp-contract.md`, frozen task
//! 71), JSON-RPC 2.0 envelopes (observed wire shapes:
//! `evals/acp_empty_session_wire.py:96-99` via the fixtures), and the typed
//! error enum.
//!
//! Upstream `acp_adapter.__init__` (pin a6d60ed) is a one-line facade
//! docstring; its exact text is exposed as [`ACP_ADAPTER_DESCRIPTION`].

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

pub mod modes;
pub mod server;
pub mod types;

/// The upstream `acp_adapter.__init__` module docstring, verbatim.
pub const ACP_ADAPTER_DESCRIPTION: &str =
    "ACP (Agent Communication Protocol) adapter for hermes-agent.";

/// Transport-agnostic ACP server state machine (tasks 72–77): initialize
/// negotiation, session registry, prompt streaming, tool-call
/// notifications, fail-closed permissions, cancel/close. Re-exports the
/// server surface for `hermes_acp::server::...` users.
pub use server::{permission, turn, Outbound, Server};

pub use types::{
    AgentCapabilities, AuthMethod, AuthenticateParams, AuthenticateResult, CancelParams,
    ClientCapabilities, ContentBlock, ContentEntryTag, Extra, ForkSessionParams, ForkSessionResult,
    ImageBlockTag, Implementation, InitializeParams, InitializeResult, KnownSessionUpdateTag,
    KnownToolCallStatus, KnownToolKind, ListSessionsParams, ListSessionsResult, LoadSessionParams,
    LoadSessionResult, McpServer, ModeState, ModelState, NewSessionParams, NewSessionResult,
    PermissionOption, PermissionOptionKind, PermissionOutcome, PermissionOutcomeKind,
    PromptCapabilities, PromptParams, PromptResult, RequestPermissionParams,
    RequestPermissionResult, ResumeSessionParams, ResumeSessionResult, SessionCapabilities,
    SessionInfo, SessionMode, SessionSettingsParams, SessionSettingsResult, SessionUpdate,
    SessionUpdateParams, SessionUpdateTag, StopReason, TextBlockTag, ToolCallContent,
    ToolCallStatus, ToolKind, UpdateContent, Usage,
};

/// ACP method-name constants (`verification/acp-contract.md` method
/// surface; literals match the fixtures).
pub mod method {
    /// `initialize`.
    pub const INITIALIZE: &str = "initialize";
    /// `authenticate`.
    pub const AUTHENTICATE: &str = "authenticate";
    /// `session/new`.
    pub const SESSION_NEW: &str = "session/new";
    /// `session/load`.
    pub const SESSION_LOAD: &str = "session/load";
    /// `session/resume`.
    pub const SESSION_RESUME: &str = "session/resume";
    /// `session/fork`.
    pub const SESSION_FORK: &str = "session/fork";
    /// `session/list`.
    pub const SESSION_LIST: &str = "session/list";
    /// `session/prompt`.
    pub const SESSION_PROMPT: &str = "session/prompt";
    /// `session/cancel` (notification).
    pub const SESSION_CANCEL: &str = "session/cancel";
    /// `session/set_model` (session settings method).
    pub const SESSION_SET_MODEL: &str = "session/set_model";
    /// `session/set_mode` (session settings method).
    pub const SESSION_SET_MODE: &str = "session/set_mode";
    /// `set_config_option` (extension method on the session settings block).
    pub const SET_CONFIG_OPTION: &str = "set_config_option";
    /// `session/update` (agent -> client notification).
    pub const SESSION_UPDATE: &str = "session/update";
    /// `session/request_permission` (agent -> client request; literal
    /// TODO(contract): SDK-derived, verification/acp-fixture-tests.md).
    pub const REQUEST_PERMISSION: &str = "session/request_permission";
}

/// Every ACP method name on the frozen surface, in contract-table order
/// (acp-contract.md:34-47, plus the outgoing `session/update` and
/// `session/request_permission`).
pub const METHODS: &[&str] = &[
    method::INITIALIZE,
    method::AUTHENTICATE,
    method::SESSION_NEW,
    method::SESSION_LOAD,
    method::SESSION_RESUME,
    method::SESSION_FORK,
    method::SESSION_LIST,
    method::SESSION_PROMPT,
    method::SESSION_CANCEL,
    method::SESSION_SET_MODEL,
    method::SESSION_SET_MODE,
    method::SET_CONFIG_OPTION,
    method::SESSION_UPDATE,
    method::REQUEST_PERMISSION,
];

/// JSON-RPC request id (string or number, per JSON-RPC 2.0 §4.1).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RequestId {
    Number(i64),
    String(String),
}

impl std::fmt::Display for RequestId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RequestId::Number(n) => write!(f, "{n}"),
            RequestId::String(s) => f.write_str(s),
        }
    }
}

/// JSON-RPC 2.0 request (fixtures: `{"jsonrpc":"2.0","id":N,"method":...,
/// "params":...}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// Always `"2.0"`.
    pub jsonrpc: String,
    pub id: RequestId,
    pub method: String,
    #[serde(default = "Value::default", skip_serializing_if = "Value::is_null")]
    pub params: Value,
}

/// JSON-RPC 2.0 notification (no `id`; fixture `session/update`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notification {
    /// Always `"2.0"`.
    pub jsonrpc: String,
    pub method: String,
    #[serde(default = "Value::default", skip_serializing_if = "Value::is_null")]
    pub params: Value,
}

/// JSON-RPC 2.0 success response (fixtures: `{"jsonrpc":"2.0","id":N,
/// "result":...}`; a `null` result is preserved).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    /// Always `"2.0"`.
    pub jsonrpc: String,
    pub id: RequestId,
    pub result: Value,
}

/// JSON-RPC 2.0 error object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcErrorObject {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// JSON-RPC 2.0 error response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorResponse {
    /// Always `"2.0"`.
    pub jsonrpc: String,
    pub id: RequestId,
    pub error: RpcErrorObject,
}

/// JSON-RPC 2.0 reserved error codes (§5.1).
pub mod error_code {
    /// Parse error — invalid JSON.
    pub const PARSE_ERROR: i32 = -32700;
    /// Invalid request — valid JSON, not a valid request object.
    pub const INVALID_REQUEST: i32 = -32600;
    /// Method not found (acp-contract.md:55-57: `ping`/`health`/
    /// `healthcheck` answer this).
    pub const METHOD_NOT_FOUND: i32 = -32601;
    /// Invalid params.
    pub const INVALID_PARAMS: i32 = -32602;
    /// Internal error.
    pub const INTERNAL_ERROR: i32 = -32603;
}

/// Typed ACP application errors. The reserved range stays JSON-RPC-owned
/// (§5.1); app errors live outside it (>= -32000 excluded —
/// TODO(contract): the contract names no app error codes; this enum stays
/// error-shaped until a code is pinned).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AcpError {
    /// JSON-RPC `parse_error` (-32700).
    #[error("parse error: {message}")]
    ParseError { message: String },
    /// JSON-RPC `invalid_request` (-32600).
    #[error("invalid request: {message}")]
    InvalidRequest { message: String },
    /// JSON-RPC `method_not_found` (-32601).
    #[error("method not found: {method}")]
    MethodNotFound { method: String },
    /// JSON-RPC `invalid_params` (-32602).
    #[error("invalid params: {message}")]
    InvalidParams { message: String },
    /// JSON-RPC `internal_error` (-32603).
    #[error("internal error: {message}")]
    InternalError { message: String },
    /// App error outside the reserved range (contract names none yet).
    #[error("acp app error {code}: {message}")]
    App { code: i32, message: String },
}

impl AcpError {
    /// The JSON-RPC error code for this error.
    pub fn code(&self) -> i32 {
        match self {
            AcpError::ParseError { .. } => error_code::PARSE_ERROR,
            AcpError::InvalidRequest { .. } => error_code::INVALID_REQUEST,
            AcpError::MethodNotFound { .. } => error_code::METHOD_NOT_FOUND,
            AcpError::InvalidParams { .. } => error_code::INVALID_PARAMS,
            AcpError::InternalError { .. } => error_code::INTERNAL_ERROR,
            AcpError::App { code, .. } => *code,
        }
    }

    /// The JSON-RPC error object for this error.
    pub fn to_error_object(&self) -> RpcErrorObject {
        RpcErrorObject {
            code: self.code(),
            message: self.to_string(),
            data: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn method_constants_match_fixture_literals() {
        assert_eq!(method::INITIALIZE, "initialize");
        assert_eq!(method::SESSION_NEW, "session/new");
        assert_eq!(method::SESSION_LOAD, "session/load");
        assert_eq!(method::SESSION_RESUME, "session/resume");
        assert_eq!(method::SESSION_FORK, "session/fork");
        assert_eq!(method::SESSION_LIST, "session/list");
        assert_eq!(method::SESSION_PROMPT, "session/prompt");
        assert_eq!(method::SESSION_CANCEL, "session/cancel");
        assert_eq!(method::SESSION_UPDATE, "session/update");
        assert_eq!(method::REQUEST_PERMISSION, "session/request_permission");
    }

    #[test]
    fn methods_table_has_no_duplicates() {
        let mut seen = std::collections::HashSet::new();
        for m in METHODS {
            assert!(seen.insert(*m), "duplicate method literal: {m}");
        }
        assert_eq!(METHODS.len(), 14);
    }

    #[test]
    fn request_envelope_round_trips_field_order() {
        let wire = serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": 1, "clientCapabilities": {},
                       "clientInfo": {"name": "local-acp-probe", "version": "1"}}
        });
        let req: Request = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(req.id, RequestId::Number(1));
        assert_eq!(req.method, "initialize");
        let back = serde_json::to_value(&req).unwrap();
        assert_eq!(
            serde_json::to_string(&back).unwrap(),
            serde_json::to_string(&wire).unwrap()
        );
    }

    #[test]
    fn notification_has_no_id_field() {
        let wire = serde_json::json!({
            "jsonrpc": "2.0", "method": "session/cancel",
            "params": {"sessionId": "s1"}
        });
        let n: Notification = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(n.method, "session/cancel");
        let back = serde_json::to_value(&n).unwrap();
        assert_eq!(back, wire);
        assert!(back.get("id").is_none());
    }

    #[test]
    fn response_round_trips_and_preserves_null_result() {
        let wire = serde_json::json!({"jsonrpc": "2.0", "id": 42, "result": null});
        let r: Response = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(serde_json::to_value(&r).unwrap(), wire);
        assert!(r.result.is_null());
    }

    #[test]
    fn reserved_error_codes() {
        assert_eq!(error_code::PARSE_ERROR, -32700);
        assert_eq!(error_code::INVALID_REQUEST, -32600);
        assert_eq!(error_code::METHOD_NOT_FOUND, -32601);
        assert_eq!(error_code::INVALID_PARAMS, -32602);
        assert_eq!(error_code::INTERNAL_ERROR, -32603);
    }

    #[test]
    fn error_response_wire_shape() {
        let e = AcpError::MethodNotFound {
            method: "ping".into(),
        };
        let resp = ErrorResponse {
            jsonrpc: "2.0".into(),
            id: RequestId::Number(7),
            error: e.to_error_object(),
        };
        let v = serde_json::to_value(&resp).unwrap();
        assert_eq!(v["error"]["code"], -32601);
        // Full envelope round trip.
        let back: ErrorResponse = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), v);
    }

    #[test]
    fn error_codes_map_back() {
        for (err, code) in [
            (
                AcpError::ParseError {
                    message: "x".into(),
                },
                -32700,
            ),
            (
                AcpError::InvalidRequest {
                    message: "x".into(),
                },
                -32600,
            ),
            (
                AcpError::InvalidParams {
                    message: "x".into(),
                },
                -32602,
            ),
            (
                AcpError::InternalError {
                    message: "x".into(),
                },
                -32603,
            ),
            (
                AcpError::App {
                    code: 1,
                    message: "x".into(),
                },
                1,
            ),
        ] {
            assert_eq!(err.code(), code);
        }
    }
}
