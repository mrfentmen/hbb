//! Gateway HTTP errors and envelope parsing, ported from
//! `tools/connectors/gateway/errors.py` @ a6d60ed.
//!
//! Per-tool execute failures are result entries, not exceptions; connection
//! links are intentionally unredacted for the model to relay.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python uses exception inheritance (`GatewayAuthError(ToolGatewayError)`
//!   etc.); Rust has no inheritance, so all five classes are variants of one
//!   `ToolGatewayError` enum plus `is_*` predicates mirroring the upstream
//!   `except` relationships. `Display` returns the constructor message, as
//!   `str(exc)` does upstream.
//! - `SIDE`/`CARD`/`LINK` values (`"side"`/`"card"`/`"link"`) are re-declared
//!   here from `tools/connectors/turn.py`; the turn surface module has no Rust
//!   port yet, so this module carries the literal values it compares against.
//! - `headers` is `Option<&HashMap<String, String>>` and `Retry-After` parses
//!   via `f64::from_str`; a present-but-unparseable header falls back to the
//!   body/default seconds so the parser stays total ("without raising on a
//!   malformed body"). Upstream `float(header)` would raise on such input.

use std::collections::HashMap;
use std::fmt;

use serde_json::Value;

/// Connection surface values from `tools/connectors/turn.py`.
pub const SIDE: &str = "side";
/// Connection surface values from `tools/connectors/turn.py`.
pub const CARD: &str = "card";
/// Connection surface values from `tools/connectors/turn.py`.
pub const LINK: &str = "link";

/// Payload code for an app the call cannot use until the user connects it.
pub const CONNECTION_REQUIRED: &str = "CONNECTION_REQUIRED";
/// Payload code for an account whose vendor credentials no longer work.
pub const CONNECTION_EXPIRED: &str = "CONNECTION_EXPIRED";

/// Reported back by side agents, which cannot connect apps themselves.
pub const SIDE_AGENT_HINT: &str = "This app is not connected. Only the main agent can connect it, so report that back instead of trying to connect it here.";
/// Card-surface hint: open a connection card, there is no link to show.
pub const CARD_HINT: &str = "This app is not connected. Call manage_connections to open a connection card for it; there is no link to show the user.";
/// Expired side-agent hint: only the main agent can reconnect.
pub const EXPIRED_SIDE_AGENT_HINT: &str = "This app's connection expired. Only the main agent can reconnect it, so report that back instead of trying to reconnect it here.";
/// Expired card hint: open a reconnect card, there is no link to show.
pub const EXPIRED_CARD_HINT: &str = "This app's connection expired. Call manage_connections with action 'reconnect' to open a connection card for it; there is no link to show the user.";
/// Expired link hint: show the user the connect_url, then retry.
pub const EXPIRED_LINK_HINT: &str =
    "The connection expired. Show the user the connect_url to reconnect, then retry the call.";

/// HTTP-level gateway failure; `retryable` is decided by the envelope parser.
///
/// Variants mirror the upstream classes: `Gateway` is `ToolGatewayError`,
/// `Auth` is `GatewayAuthError` (401/403), `Unavailable` is
/// `GatewayUnavailable` (404, degrade silently to local-only),
/// `IdempotencyConflict` is `IdempotencyConflict` (409, never retry a reused
/// key with a different body), and `RateLimited` is `RateLimited` (429 with
/// the gateway's retry hint in seconds). Matching the enum is the equivalent
/// of `except ToolGatewayError`; the `is_*` predicates narrow to one class.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolGatewayError {
    Gateway {
        message: String,
        code: String,
        status: Option<u16>,
        request_id: Option<String>,
        retryable: bool,
    },
    Auth {
        message: String,
        code: String,
        status: Option<u16>,
        request_id: Option<String>,
        retryable: bool,
    },
    Unavailable {
        message: String,
        code: String,
        status: Option<u16>,
        request_id: Option<String>,
        retryable: bool,
    },
    IdempotencyConflict {
        message: String,
        code: String,
        status: Option<u16>,
        request_id: Option<String>,
        retryable: bool,
    },
    RateLimited {
        message: String,
        code: String,
        status: Option<u16>,
        request_id: Option<String>,
        retryable: bool,
        retry_after: f64,
    },
}

impl ToolGatewayError {
    /// Base error with upstream defaults (`GATEWAY_ERROR`, no status, not
    /// retryable), mirroring `ToolGatewayError.__init__` defaults.
    pub fn new(message: impl Into<String>) -> Self {
        Self::Gateway {
            message: message.into(),
            code: "GATEWAY_ERROR".to_string(),
            status: None,
            request_id: None,
            retryable: false,
        }
    }

    /// Full base constructor mirroring `ToolGatewayError.__init__`.
    pub fn gateway(
        message: impl Into<String>,
        code: impl Into<String>,
        status: Option<u16>,
        request_id: Option<String>,
        retryable: bool,
    ) -> Self {
        Self::Gateway {
            message: message.into(),
            code: code.into(),
            status,
            request_id,
            retryable,
        }
    }

    /// Authentication or entitlement failure (inherits base defaults).
    pub fn auth(
        message: impl Into<String>,
        code: impl Into<String>,
        status: Option<u16>,
        request_id: Option<String>,
        retryable: bool,
    ) -> Self {
        Self::Auth {
            message: message.into(),
            code: code.into(),
            status,
            request_id,
            retryable,
        }
    }

    /// 404: callers degrade silently to local-only behavior.
    pub fn unavailable(
        message: impl Into<String>,
        code: impl Into<String>,
        status: Option<u16>,
        request_id: Option<String>,
        retryable: bool,
    ) -> Self {
        Self::Unavailable {
            message: message.into(),
            code: code.into(),
            status,
            request_id,
            retryable,
        }
    }

    /// 409: never retry a reused idempotency key with a different body.
    pub fn idempotency_conflict(
        message: impl Into<String>,
        code: impl Into<String>,
        status: Option<u16>,
        request_id: Option<String>,
        retryable: bool,
    ) -> Self {
        Self::IdempotencyConflict {
            message: message.into(),
            code: code.into(),
            status,
            request_id,
            retryable,
        }
    }

    /// 429 with the gateway's retry hint in seconds.
    pub fn rate_limited(
        message: impl Into<String>,
        code: impl Into<String>,
        status: Option<u16>,
        request_id: Option<String>,
        retryable: bool,
        retry_after: f64,
    ) -> Self {
        Self::RateLimited {
            message: message.into(),
            code: code.into(),
            status,
            request_id,
            retryable,
            retry_after,
        }
    }

    /// Upstream `str(exc)`: the constructor message, nothing else.
    pub fn message(&self) -> &str {
        match self {
            Self::Gateway { message, .. }
            | Self::Auth { message, .. }
            | Self::Unavailable { message, .. }
            | Self::IdempotencyConflict { message, .. }
            | Self::RateLimited { message, .. } => message,
        }
    }

    /// Envelope code (`GATEWAY_ERROR` unless the parser set another).
    pub fn code(&self) -> &str {
        match self {
            Self::Gateway { code, .. }
            | Self::Auth { code, .. }
            | Self::Unavailable { code, .. }
            | Self::IdempotencyConflict { code, .. }
            | Self::RateLimited { code, .. } => code,
        }
    }

    /// HTTP status carried by the parser; absent on direct construction.
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Gateway { status, .. }
            | Self::Auth { status, .. }
            | Self::Unavailable { status, .. }
            | Self::IdempotencyConflict { status, .. }
            | Self::RateLimited { status, .. } => *status,
        }
    }

    /// Gateway request id, stringified as upstream `str(raw_request_id)`.
    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Gateway { request_id, .. }
            | Self::Auth { request_id, .. }
            | Self::Unavailable { request_id, .. }
            | Self::IdempotencyConflict { request_id, .. }
            | Self::RateLimited { request_id, .. } => request_id.as_deref(),
        }
    }

    /// Parser-decided retry flag (`status >= 500` on the base path).
    pub fn retryable(&self) -> bool {
        match self {
            Self::Gateway { retryable, .. }
            | Self::Auth { retryable, .. }
            | Self::Unavailable { retryable, .. }
            | Self::IdempotencyConflict { retryable, .. }
            | Self::RateLimited { retryable, .. } => *retryable,
        }
    }

    /// Retry hint in seconds; present only on the 429 variant.
    pub fn retry_after(&self) -> Option<f64> {
        match self {
            Self::RateLimited { retry_after, .. } => Some(*retry_after),
            _ => None,
        }
    }

    /// `except GatewayAuthError`.
    pub fn is_auth(&self) -> bool {
        matches!(self, Self::Auth { .. })
    }

    /// `except GatewayUnavailable`.
    pub fn is_unavailable(&self) -> bool {
        matches!(self, Self::Unavailable { .. })
    }

    /// `except IdempotencyConflict`.
    pub fn is_idempotency_conflict(&self) -> bool {
        matches!(self, Self::IdempotencyConflict { .. })
    }

    /// `except RateLimited`.
    pub fn is_rate_limited(&self) -> bool {
        matches!(self, Self::RateLimited { .. })
    }

    /// True only for the base `ToolGatewayError` variant (every variant is
    /// caught by `except ToolGatewayError` upstream via enum matching).
    pub fn is_gateway(&self) -> bool {
        matches!(self, Self::Gateway { .. })
    }
}

impl fmt::Display for ToolGatewayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for ToolGatewayError {}

/// Python truthiness for JSON bodies (empty string/0/false/null/empty
/// collection are all falsy, matching the `or`/`if` checks upstream).
fn value_is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                true
            }
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Upstream `str(value)`: strings stay verbatim, other JSON values render as
/// their JSON text (numbers/bools render without quotes, as `str()` does for
/// scalars in the positions this parser uses).
fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        _ => value.to_string(),
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

/// Parse every gateway error envelope without raising on a malformed body.
///
/// Three envelope shapes exist: `{error: {code, message}}` on most routes,
/// `{error: "<code>"}` on the account routes, and a flat
/// `{code, message, requestId, retryAfterMs}` on a 429.
pub fn parse_gateway_error(
    status: u16,
    body: &Value,
    headers: Option<&HashMap<String, String>>,
) -> ToolGatewayError {
    let mut code = format!("HTTP_{status}");
    let mut message = String::new();
    let mut request_id: Option<String> = None;
    let mut retry_after_ms: Option<f64> = None;

    if let Some(obj) = body.as_object() {
        match obj.get("error") {
            Some(envelope) if envelope.is_object() => {
                let env = envelope.as_object().expect("checked object");
                if let Some(c) = env.get("code") {
                    if value_is_truthy(c) {
                        code = value_to_string(c);
                    }
                }
                if let Some(m) = env.get("message") {
                    if value_is_truthy(m) {
                        message = value_to_string(m);
                    }
                }
            }
            Some(envelope) if envelope.as_str().is_some_and(|s| !s.is_empty()) => {
                code = envelope.as_str().expect("checked str").to_string();
            }
            _ => {
                if let Some(c) = obj.get("code") {
                    if value_is_truthy(c) {
                        code = value_to_string(c);
                        message = match obj.get("message") {
                            Some(m) if value_is_truthy(m) => value_to_string(m),
                            _ => String::new(),
                        };
                    }
                }
            }
        }
        if let Some(raw) = obj.get("requestId") {
            if !raw.is_null() {
                request_id = Some(value_to_string(raw));
            }
        }
        if let Some(ms) = obj.get("retryAfterMs").and_then(|v| v.as_f64()) {
            retry_after_ms = Some(ms);
        }
    } else if value_is_truthy(body) {
        message = truncate_chars(&value_to_string(body), 500);
    }

    if message.is_empty() {
        message = format!("tool gateway request failed with status {status}");
    }

    match status {
        401 | 403 => ToolGatewayError::auth(message, code, Some(status), request_id, false),
        404 => ToolGatewayError::unavailable(message, code, Some(status), request_id, false),
        409 => {
            ToolGatewayError::idempotency_conflict(message, code, Some(status), request_id, false)
        }
        429 => {
            // `retry_after_ms or 1000.0`: None and 0.0 both fall back.
            let default_secs = match retry_after_ms {
                Some(ms) if ms != 0.0 => ms / 1000.0,
                _ => 1.0,
            };
            let retry_after = match headers.and_then(|h| h.get("Retry-After")) {
                Some(header) if !header.is_empty() => {
                    header.trim().parse::<f64>().unwrap_or(default_secs)
                }
                _ => default_secs,
            };
            ToolGatewayError::rate_limited(
                message,
                code,
                Some(status),
                request_id,
                false,
                retry_after,
            )
        }
        _ => ToolGatewayError::gateway(
            message,
            code,
            Some(status),
            request_id,
            status >= 500,
        ),
    }
}

/// Side/card/link hints for a payload code; unknown codes fall back to the
/// `CONNECTION_REQUIRED` row, as `_HINTS.get(code, _HINTS[...])` does.
fn hints_for(code: &str) -> (&'static str, &'static str, Option<&'static str>) {
    match code {
        CONNECTION_EXPIRED => (
            EXPIRED_SIDE_AGENT_HINT,
            EXPIRED_CARD_HINT,
            Some(EXPIRED_LINK_HINT),
        ),
        _ => (SIDE_AGENT_HINT, CARD_HINT, None),
    }
}

fn default_message(code: &str, connector: Option<&str>) -> String {
    let app = match connector {
        Some(name) if !name.is_empty() => format!("The {name} connector"),
        _ => "This connector".to_string(),
    };
    if code == CONNECTION_EXPIRED {
        format!("{app} connection for this account has expired and must be reconnected.")
    } else {
        format!("{app} is not connected for this account.")
    }
}

/// The model-facing shape for an app the call cannot use until the user
/// connects it.
///
/// `code` is `CONNECTION_REQUIRED` or `CONNECTION_EXPIRED`; both keep the card
/// and link behaviour, the expired one with reconnect wording.
#[allow(clippy::too_many_arguments)]
pub fn render_connection_required(
    connector: Option<&str>,
    message: Option<&str>,
    connect_url: Option<&str>,
    hint: Option<&str>,
    surface: &str,
    code: &str,
) -> Value {
    let (side_hint, card_hint, link_hint) = hints_for(code);
    let fallback = default_message(code, connector);
    let text = match message {
        Some(m) if !m.is_empty() => m.to_string(),
        _ => fallback,
    };
    let mut payload = serde_json::Map::new();
    payload.insert("code".to_string(), Value::String(code.to_string()));
    payload.insert("message".to_string(), Value::String(text));
    if let Some(name) = connector {
        if !name.is_empty() {
            payload.insert("connector".to_string(), Value::String(name.to_string()));
        }
    }
    if surface == SIDE {
        payload.insert("hint".to_string(), Value::String(side_hint.to_string()));
        return Value::Object(payload);
    }
    if surface == CARD {
        payload.insert("connect_card_available".to_string(), Value::Bool(true));
        payload.insert("hint".to_string(), Value::String(card_hint.to_string()));
        return Value::Object(payload);
    }
    let mut effective_hint: Option<&str> = match hint {
        Some(h) if !h.is_empty() => Some(h),
        _ => None,
    };
    if let Some(url) = connect_url {
        if !url.is_empty() {
            payload.insert("connect_url".to_string(), Value::String(url.to_string()));
            if effective_hint.is_none() {
                effective_hint = link_hint;
            }
        }
    }
    if let Some(h) = effective_hint {
        payload.insert("hint".to_string(), Value::String(h.to_string()));
    }
    Value::Object(payload)
}
