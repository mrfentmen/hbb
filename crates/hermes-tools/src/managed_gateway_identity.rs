//! Caller identity for requests to the first-party gateways.
//!
//! PARITY: `tools/managed_gateway_identity.py` @ a6d60ed.
//!
//! `user_agent()` goes on every request. The correlation headers name the
//! conversation, turn and tool call, so they go only to connector routes and
//! only when the profile has opted in to sending telemetry. The gateway
//! strips every `x-nous-` header before it calls a vendor.
//!
//! SEAMS (env-dependent lookups are caller-supplied, so this module stays
//! pure and never reads process state):
//! - Turn/session platform, cron env, consent bools, conversation id, base
//!   version, `sys.platform`, and the per-attempt `x-request-id` arrive as
//!   parameters. Python reads them from `agent.relay_runtime`,
//!   `gateway.session_context`, `tools.connectors.gateway.config`,
//!   `hermes_cli` config/version, and `uuid.uuid4` at call time.
//! - `execution_surface` inlines the alias/known-gateway table from
//!   `hermes_cli/observability/shared_metrics_contract.py`. The
//!   `get_all_platforms()` fallback (catalog plugin names -> `gateway`) is
//!   not modeled: unknown non-listed names map to `gateway` only when in the
//!   known set, else `other`, which matches upstream for every built-in.
//! - `resolve_send_config` endpoint safety is not modeled; callers pass the
//!   already-resolved `enabled`/`send` bools.
//! - Never log secrets: only route, status, code, request id, and dispatch
//!   id are formatted. Bodies, headers, and tokens never reach the log.

use std::collections::{BTreeMap, HashMap};

/// Conversation root header.
pub const SESSION_HEADER: &str = "x-nous-hermes-session";
/// Turn id header.
pub const TURN_HEADER: &str = "x-nous-hermes-turn";
/// Tool call id header.
pub const TOOL_CALL_HEADER: &str = "x-nous-hermes-tool-call";
/// Per-attempt gateway request id header (lowercase form).
pub const REQUEST_ID_HEADER: &str = "x-request-id";
/// Alternate capitalization some transports surface.
pub const REQUEST_ID_HEADER_ALT: &str = "X-Request-Id";
/// `User-Agent` header name used on every connector attempt.
pub const USER_AGENT_HEADER: &str = "User-Agent";

/// The account route answers 404 with this code until the vendor has created
/// the account; that miss stays at DEBUG like a success.
pub const EXPECTED_MISS_CONNECTION_NOT_FOUND: &str = "connection_not_found";

/// The model's ids for the call a request serves. Absent fields are not sent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CallRef {
    pub turn_id: Option<String>,
    pub tool_call_id: Option<String>,
}

impl CallRef {
    pub fn new(turn_id: Option<&str>, tool_call_id: Option<&str>) -> Self {
        Self {
            turn_id: non_empty(turn_id),
            tool_call_id: non_empty(tool_call_id),
        }
    }
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value.and_then(|v| if v.is_empty() { None } else { Some(v.to_string()) })
}

/// `utils.is_truthy_value`: `{"1", "true", "yes", "on"}`, trimmed, case-insensitive.
pub fn is_truthy_value(value: &str) -> bool {
    matches!(
        value.trim().to_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// `True` when `code` is an expected miss that stays at DEBUG.
pub fn is_expected_miss(code: &str) -> bool {
    code == EXPECTED_MISS_CONNECTION_NOT_FOUND
}

/// `sys.platform` -> the shared-metrics OS family.
pub fn os_family_label(sys_platform: &str) -> &'static str {
    match sys_platform {
        "darwin" => "macos",
        "linux" => "linux",
        "win32" => "windows",
        _ => "unknown",
    }
}

/// The session's platform: the running turn's agent platform, else the bound
/// session vars, else `cron` when `HERMES_CRON_SESSION` is truthy, else `cli`.
/// Empty turn/session values fall through like falsy Python values.
pub fn platform_name(
    turn_platform: Option<&str>,
    session_platform: Option<&str>,
    cron_session_env: &str,
) -> String {
    if let Some(p) = turn_platform {
        if !p.is_empty() {
            return p.to_string();
        }
    }
    if let Some(s) = session_platform {
        let norm = s.trim().to_lowercase();
        if !norm.is_empty() {
            return norm;
        }
    }
    if is_truthy_value(cron_session_env) {
        "cron".to_string()
    } else {
        "cli".to_string()
    }
}

fn norm_surface(value: &str) -> String {
    value.trim().to_lowercase()
}

/// Normalize the safe session surface (`shared_metrics_contract.execution_surface`
/// minus the `get_all_platforms()` catalog fallback).
pub fn execution_surface(platform: &str) -> &'static str {
    let v = norm_surface(platform);
    let v = if v.is_empty() { "unknown".to_string() } else { v };
    match v.as_str() {
        "acp" | "api" | "batch" | "cli" | "desktop" | "gateway" | "python" | "scheduled_task"
        | "tui" | "other" | "unknown" => match v.as_str() {
            "acp" => "acp",
            "api" => "api",
            "batch" => "batch",
            "cli" => "cli",
            "desktop" => "desktop",
            "gateway" => "gateway",
            "python" => "python",
            "scheduled_task" => "scheduled_task",
            "tui" => "tui",
            "other" => "other",
            _ => "unknown",
        },
        "api_server" => "api",
        "relay" => "gateway",
        "cron" | "scheduler" | "scheduled" => "scheduled_task",
        "discord" | "email" | "slack" | "telegram" | "teams" | "whatsapp" => "gateway",
        _ => "other",
    }
}

/// `request_surface()`: the normalized surface, with `unknown` folded to `other`.
pub fn request_surface_for_platform(platform: &str) -> &'static str {
    match execution_surface(platform) {
        "unknown" => "other",
        other => other,
    }
}

/// `hermes-agent/<base_version> (<surface>; <os>)`.
pub fn build_user_agent(base_version: &str, surface: &str, sys_platform: &str) -> String {
    format!(
        "hermes-agent/{base_version} ({surface}; {})",
        os_family_label(sys_platform)
    )
}

/// `resolve_send_config(...).send is True`: collection on and send requested.
/// Callers pass the already-resolved config bools.
pub fn send_consented(enabled: bool, send_requested: bool) -> bool {
    enabled && send_requested
}

/// `get_conversation_context() or get_session_env("HERMES_SESSION_ID") or None`.
/// Empty values fall through like falsy Python values.
pub fn conversation_id(
    portal_context: Option<&str>,
    session_env: &str,
) -> Option<String> {
    if let Some(c) = portal_context {
        if !c.is_empty() {
            return Some(c.to_string());
        }
    }
    if !session_env.is_empty() {
        return Some(session_env.to_string());
    }
    None
}

/// `correlation_headers()`: fresh `x-request-id` plus the non-empty
/// conversation/turn/tool-call ids, or `{}` without send consent.
/// The caller supplies the per-attempt `request_id` (Python uses
/// `uuid.uuid4()`); header order is alphabetical and insignificant.
pub fn correlation_headers(
    send: bool,
    conv_id: Option<&str>,
    call: Option<&CallRef>,
    request_id: &str,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if !send {
        return out;
    }
    out.insert(REQUEST_ID_HEADER.to_string(), request_id.to_string());
    if let Some(c) = conv_id {
        if !c.is_empty() {
            out.insert(SESSION_HEADER.to_string(), c.to_string());
        }
    }
    if let Some(call) = call {
        if let Some(t) = &call.turn_id {
            if !t.is_empty() {
                out.insert(TURN_HEADER.to_string(), t.clone());
            }
        }
        if let Some(tc) = &call.tool_call_id {
            if !tc.is_empty() {
                out.insert(TOOL_CALL_HEADER.to_string(), tc.clone());
            }
        }
    }
    out
}

/// Every identity header for one connector HTTP attempt: `User-Agent` plus
/// the correlation headers. Call once per attempt so the request id is fresh.
pub fn connector_headers(
    user_agent: &str,
    send: bool,
    conv_id: Option<&str>,
    call: Option<&CallRef>,
    request_id: &str,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    out.insert(USER_AGENT_HEADER.to_string(), user_agent.to_string());
    out.extend(correlation_headers(send, conv_id, call, request_id));
    out
}

/// `response_request_id()`: the gateway's request id from either header
/// spelling, or `None` when absent/empty. Lowercase wins when both exist.
pub fn response_request_id<'a>(
    pairs: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Option<String> {
    let mut lower: Option<&str> = None;
    let mut alt: Option<&str> = None;
    for (k, v) in pairs {
        if k == REQUEST_ID_HEADER && lower.is_none() {
            lower = Some(v);
        } else if k == REQUEST_ID_HEADER_ALT && alt.is_none() {
            alt = Some(v);
        }
    }
    let v = lower.or(alt)?;
    if v.is_empty() {
        None
    } else {
        Some(v.to_string())
    }
}

/// Convenience over [`response_request_id`] for `BTreeMap` header maps.
pub fn response_request_id_btree(headers: &BTreeMap<String, String>) -> Option<String> {
    response_request_id(headers.iter().map(|(k, v)| (k.as_str(), v.as_str())))
}

/// Convenience over [`response_request_id`] for `HashMap` header maps.
pub fn response_request_id_hashmap<S: std::hash::BuildHasher>(
    headers: &HashMap<String, String, S>,
) -> Option<String> {
    response_request_id(headers.iter().map(|(k, v)| (k.as_str(), v.as_str())))
}

/// Log level for one connector HTTP outcome: WARNING on a real failure code,
/// DEBUG for successes and expected misses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectorOutcomeLevel {
    Debug,
    Warning,
}

/// The `code` makes a line a failure, not the status: a 200 whose body
/// failed carries one, and a 304 that refreshed a cached list does not.
pub fn connector_outcome_level(code: Option<&str>) -> ConnectorOutcomeLevel {
    match code {
        Some(c) if !is_expected_miss(c) => ConnectorOutcomeLevel::Warning,
        _ => ConnectorOutcomeLevel::Debug,
    }
}

/// `connector %s %s %s request_id=%s dispatch=%s`: route, status or
/// `transport`, code or `-`, request id or `-`, tool call id or `-`.
/// Pure formatter so tests can assert the exact line without capturing logs.
pub fn format_connector_outcome(
    route: &str,
    status: Option<u16>,
    code: Option<&str>,
    request_id: Option<&str>,
    call: Option<&CallRef>,
) -> (ConnectorOutcomeLevel, String) {
    let level = connector_outcome_level(code);
    let status = status.map(|s| s.to_string()).unwrap_or_else(|| "transport".to_string());
    let code = code.filter(|c| !c.is_empty()).unwrap_or("-");
    let request_id = request_id.filter(|r| !r.is_empty()).unwrap_or("-");
    let dispatch = call
        .and_then(|c| c.tool_call_id.as_deref())
        .filter(|d| !d.is_empty())
        .unwrap_or("-");
    (
        level,
        format!("connector {route} {status} {code} request_id={request_id} dispatch={dispatch}"),
    )
}

/// One line per connector HTTP outcome: failures at WARNING, success and
/// expected misses at DEBUG. Only identity fields are logged, never bodies.
pub fn log_connector_outcome(
    route: &str,
    status: Option<u16>,
    code: Option<&str>,
    request_id: Option<&str>,
    call: Option<&CallRef>,
) {
    let (level, msg) = format_connector_outcome(route, status, code, request_id, call);
    match level {
        ConnectorOutcomeLevel::Warning => log::warn!("{msg}"),
        ConnectorOutcomeLevel::Debug => log::debug!("{msg}"),
    }
}
