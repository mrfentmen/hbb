//! Portal connector HTTP client, ported from
//! `tools/connectors/portal/client.py` @ a6d60ed (220 LOC).
//!
//! The client speaks the first-party portal routes (`/api/v1/connectors/...`)
//! with an injectable [`PortalTransport`] (upstream's `requests` module slot),
//! an endpoint resolver (upstream's `resolve_nous_portal_base_url`), and a
//! header provider (upstream's `read_nous_access_token` bearer slot).
//!
//! SEAMS (unported upstream pieces, documented not stubbed):
//! - Stored auth-state `portal_base_url`: [`default_portal_base_url`] honors
//!   the trusted operator overrides `HERMES_PORTAL_BASE_URL` /
//!   `NOUS_PORTAL_BASE_URL`, else `https://portal.nousresearch.com`
//!   (`DEFAULT_NOUS_PORTAL_URL` @ `hermes_cli/auth_constants.py`). The
//!   per-profile stored value (`hermes_cli.auth` state) has no Rust owner yet;
//!   pass an explicit resolver to reproduce it.
//! - Token store (`tools.managed_gateway_auth.read_nous_access_token`): the
//!   default header provider returns no bearer, so authenticated routes fail
//!   with the upstream `GatewayAuthError("portal authorization required",
//!   code="NO_TOKEN", status=401)` path. Install a provider that returns the
//!   real `Authorization` header.
//! - Identity headers (`tools.managed_gateway_identity.connector_headers`):
//!   version/surface/telemetry correlation is unported; every request carries
//!   `Accept: application/json` plus a static `User-Agent: hermes-agent`.
//! - Outcome logging (`log_connector_outcome`): unported; outcomes are not
//!   logged (no fake success is reported either).
//! - Gateway envelope parsing mirrors `tools.connectors.gateway.errors`
//!   `parse_gateway_error` @ a6d60ed; the render helpers there are out of
//!   scope for this module.
//! - Wire shapes mirror `tools.connectors.portal.wire` and the account rows
//!   of `tools.connectors.gateway.wire` @ a6d60ed, validated strictly
//!   (`extra="ignore"`, unknown facets become `unclassified`, categories are
//!   lowercased). Upstream returns `model_dump(by_alias)` dicts for the
//!   account routes; Rust returns the structs (same fields, alias keys via
//!   [`ConnectorAccount::to_aliased`] / [`RemovedConnectorAccount::to_aliased`]).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use crate::portal_errors::{PortalError, ToolGatewayErrorFields};

/// `DEFAULT_TIMEOUT_SECONDS` @ client.py:48. Per-attempt HTTP timeout.
pub const DEFAULT_TIMEOUT_SECONDS: f64 = 30.0;

/// `DEFAULT_NOUS_PORTAL_URL` @ `hermes_cli/auth_constants.py`.
pub const DEFAULT_NOUS_PORTAL_URL: &str = "https://portal.nousresearch.com";

/// Route words kept by `_route_key` @ client.py:221.
const PORTAL_ROUTE_WORDS: &[&str] = &[
    "connectors",
    "tools",
    "catalog",
    "public",
    "accounts",
    "policy",
];

/// `validate_slug` @ client.py:51-53: `^[a-z0-9][a-z0-9_-]*$`.
pub fn validate_slug(slug: &str) -> Result<(), PortalError> {
    let mut chars = slug.chars();
    let first = chars.next();
    let first_ok = matches!(first, Some('a'..='z' | '0'..='9'));
    if !first_ok {
        return Err(PortalError::invalid_connector_slug(
            "connector must be a slug",
        ));
    }
    if chars.all(|c| matches!(c, 'a'..='z' | '0'..='9' | '_' | '-')) {
        Ok(())
    } else {
        Err(PortalError::invalid_connector_slug(
            "connector must be a slug",
        ))
    }
}

/// Trusted operator override for the portal origin
/// (`_nous_portal_env_override` @ `hermes_cli/auth_nous.py`: honors
/// `HERMES_PORTAL_BASE_URL`, then its `NOUS_PORTAL_BASE_URL` alias).
fn portal_env_override() -> Option<String> {
    for key in ["HERMES_PORTAL_BASE_URL", "NOUS_PORTAL_BASE_URL"] {
        if let Ok(raw) = std::env::var(key) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.trim_end_matches('/').to_string());
            }
        }
    }
    None
}

/// Default endpoint resolver: operator override, else the default portal URL.
/// The stored per-profile `portal_base_url` is unported (see module docs).
pub fn default_portal_base_url() -> String {
    portal_env_override().unwrap_or_else(|| DEFAULT_NOUS_PORTAL_URL.to_string())
}

/// Static identity headers. Upstream adds version/surface/telemetry here;
/// unported, so this is the constant prefix every attempt carries.
fn connector_headers() -> HashMap<String, String> {
    let mut headers = HashMap::new();
    headers.insert("User-Agent".to_string(), "hermes-agent".to_string());
    headers
}

/// `response_request_id` @ `tools.managed_gateway_identity`: `x-request-id`
/// (any case), else `X-Request-Id`.
pub fn response_request_id(headers: &HashMap<String, String>) -> Option<String> {
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("x-request-id") && !value.is_empty() {
            return Some(value.clone());
        }
    }
    None
}

/// Outcome logging (`log_connector_outcome`) is unported: no-op by design.
fn log_connector_outcome(_route: &str, _status: Option<u16>) {}

/// `quote(value, safe='')`: everything but letters, digits and `_.-~` is
/// `%XX`-encoded (uppercase hex).
pub fn percent_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if matches!(byte, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// ``/api/v1/connectors/gmail/tools`` -> ``portal.connectors.tools``:
/// no slugs or ids @ client.py:213-218.
pub fn route_key(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let named: Vec<&str> = parts
        .into_iter()
        .skip(2)
        .filter(|p| PORTAL_ROUTE_WORDS.contains(p))
        .collect();
    if named.is_empty() {
        return "portal".to_string();
    }
    let mut key = "portal".to_string();
    for part in named {
        key.push('.');
        key.push_str(part);
    }
    key
}

// ---------------------------------------------------------------------------
// Gateway errors (mirrors tools/connectors/gateway/errors.py @ a6d60ed)
// ---------------------------------------------------------------------------

/// HTTP-level gateway failure. `Auth`/`Unavailable`/`Conflict`/`RateLimited`
/// are the `ToolGatewayError` subclasses `client.py` discriminates on.
#[derive(Debug, Clone, PartialEq)]
pub enum GatewayError {
    Tool(GatewayErrorBody),
    Auth(GatewayErrorBody),
    Unavailable(GatewayErrorBody),
    Conflict(GatewayErrorBody),
    RateLimited {
        body: GatewayErrorBody,
        retry_after: f64,
    },
}

/// The `ToolGatewayError.__init__` field bundle.
#[derive(Debug, Clone, PartialEq)]
pub struct GatewayErrorBody {
    pub message: String,
    pub code: String,
    pub status: Option<u16>,
    pub request_id: Option<String>,
    pub retryable: bool,
}

impl GatewayError {
    pub fn message(&self) -> &str {
        match self {
            Self::Tool(b) | Self::Auth(b) | Self::Unavailable(b) | Self::Conflict(b) => &b.message,
            Self::RateLimited { body, .. } => &body.message,
        }
    }

    pub fn code(&self) -> &str {
        match self {
            Self::Tool(b) | Self::Auth(b) | Self::Unavailable(b) | Self::Conflict(b) => &b.code,
            Self::RateLimited { body, .. } => &body.code,
        }
    }

    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Tool(b) | Self::Auth(b) | Self::Unavailable(b) | Self::Conflict(b) => b.status,
            Self::RateLimited { body, .. } => body.status,
        }
    }

    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Tool(b) | Self::Auth(b) | Self::Unavailable(b) | Self::Conflict(b) => {
                b.request_id.as_deref()
            }
            Self::RateLimited { body, .. } => body.request_id.as_deref(),
        }
    }

    pub fn retryable(&self) -> bool {
        match self {
            Self::Tool(b) | Self::Auth(b) | Self::Unavailable(b) | Self::Conflict(b) => b.retryable,
            Self::RateLimited { body, .. } => body.retryable,
        }
    }

    /// `type(exc) is ToolGatewayError`: the exact base class, no subclass.
    pub fn is_exact_tool(&self) -> bool {
        matches!(self, Self::Tool(_))
    }

    pub fn is_unavailable(&self) -> bool {
        matches!(self, Self::Unavailable(_))
    }

    fn with_request_id(mut self, request_id: Option<String>) -> Self {
        let slot = match &mut self {
            Self::Tool(b) | Self::Auth(b) | Self::Unavailable(b) | Self::Conflict(b) => b,
            Self::RateLimited { body, .. } => body,
        };
        if slot.request_id.is_none() {
            slot.request_id = request_id;
        }
        self
    }
}

impl std::fmt::Display for GatewayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for GatewayError {}

/// `parse_gateway_error` @ `tools.connectors.gateway.errors`: the three
/// envelope shapes (`{error: {code, message}}`, `{error: "<code>"` on account
/// routes, flat `{code, message, requestId, retryAfterMs}`), status mapping
/// (401/403 auth, 404 unavailable, 409 conflict, 429 rate-limited, else tool
/// with `retryable = status >= 500`).
pub fn parse_gateway_error(
    status: u16,
    body: Option<&Value>,
    headers: &HashMap<String, String>,
) -> GatewayError {
    let mut code = format!("HTTP_{status}");
    let mut message = String::new();
    let mut request_id: Option<String> = None;
    let mut retry_after_ms: Option<f64> = None;
    if let Some(Value::Object(map)) = body {
        if let Some(envelope) = map.get("error") {
            match envelope {
                Value::Object(inner) => {
                    if let Some(Value::String(c)) = inner.get("code") {
                        if !c.is_empty() {
                            code = c.clone();
                        }
                    }
                    if let Some(Value::String(m)) = inner.get("message") {
                        message = m.clone();
                    }
                }
                Value::String(c) if !c.is_empty() => code = c.clone(),
                _ => {}
            }
        } else if let Some(Value::String(c)) = map.get("code") {
            if !c.is_empty() {
                code = c.clone();
            }
            if let Some(Value::String(m)) = map.get("message") {
                message = m.clone();
            }
        }
        if let Some(raw) = map.get("requestId") {
            if let Value::String(s) = raw {
                request_id = Some(s.clone());
            } else if raw.is_number() || raw.is_boolean() {
                request_id = Some(raw.to_string());
            }
        }
        if let Some Value::Number(n) = map.get("retryAfterMs") {
            retry_after_ms = n.as_f64();
        }
    } else if let Some(body) = body {
        if body.is_null() {
            // No envelope and no scalar: fall through to the default message.
        } else if let Value::String(s) = body {
            message = s.chars().take(500).collect();
        } else {
            let text = body.to_string();
            message = text.chars().take(500).collect();
        }
    }
    if message.is_empty() {
        message = format!("tool gateway request failed with status {status}");
    }
    let base = GatewayErrorBody {
        message,
        code,
        status: Some(status),
        request_id,
        retryable: false,
    };
    match status {
        401 | 403 => GatewayError::Auth(base),
        404 => GatewayError::Unavailable(base),
        409 => GatewayError::Conflict(GatewayErrorBody {
            retryable: false,
            ..base
        }),
        429 => {
            let header_retry = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("Retry-After"))
                .and_then(|(_, v)| {
                    if v.trim().is_empty() {
                        None
                    } else {
                        v.trim().parse::<f64>().ok()
                    }
                });
            let retry_after = header_retry.unwrap_or_else(|| retry_after_ms.unwrap_or(1000.0) / 1000.0);
            GatewayError::RateLimited {
                body: base,
                retry_after,
            }
        }
        _ => GatewayError::Tool(GatewayErrorBody {
            retryable: status >= 500,
            ..base
        }),
    }
}

// ---------------------------------------------------------------------------
// Client error: gateway failures plus portal taxonomy
// ---------------------------------------------------------------------------

/// Everything `PortalConnectorClient` methods raise: gateway transport
/// failures and the portal taxonomy from `portal_errors`.
#[derive(Debug, Clone, PartialEq)]
pub enum PortalClientError {
    Gateway(GatewayError),
    Portal(PortalError),
}

impl PortalClientError {
    pub fn message(&self) -> &str {
        match self {
            Self::Gateway(err) => err.message(),
            Self::Portal(err) => err.message(),
        }
    }

    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Gateway(err) => err.status(),
            Self::Portal(err) => err.gateway_fields().and_then(|fields| fields.status),
        }
    }

    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Gateway(err) => err.request_id(),
            Self::Portal(err) => err
                .gateway_fields()
                .and_then(|fields| fields.request_id.as_deref()),
        }
    }

    pub fn is_gateway(&self) -> bool {
        matches!(self, Self::Gateway(_))
    }

    pub fn is_portal(&self) -> bool {
        matches!(self, Self::Portal(_))
    }

    pub fn as_gateway(&self) -> Option<&GatewayError> {
        match self {
            Self::Gateway(err) => Some(err),
            Self::Portal(_) => None,
        }
    }

    pub fn as_portal(&self) -> Option<&PortalError> {
        match self {
            Self::Gateway(_) => None,
            Self::Portal(err) => Some(err),
        }
    }
}

impl std::fmt::Display for PortalClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for PortalClientError {}

fn gateway_fields_of(err: &GatewayError) -> ToolGatewayErrorFields {
    ToolGatewayErrorFields {
        code: err.code().to_string(),
        status: err.status(),
        request_id: err.request_id().map(str::to_string),
        retryable: err.retryable(),
    }
}

// ---------------------------------------------------------------------------
// Transport
// ---------------------------------------------------------------------------

/// One HTTP attempt. Mirrors the `Transport` protocol @ client.py:32-42:
/// `request(method, url, headers=..., json=..., timeout=...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct PortalHttpResponse {
    pub status: u16,
    pub body: Option<Value>,
    pub headers: HashMap<String, String>,
}

impl PortalHttpResponse {
    pub fn new(status: u16, body: Option<Value>, headers: HashMap<String, String>) -> Self {
        Self {
            status,
            body,
            headers,
        }
    }
}

/// Upstream `requests` module slot. `Err` is the transport exception text
/// (never surfaced; the client reports the fixed `TRANSPORT_ERROR` message).
pub trait PortalTransport: Send + Sync {
    fn request(
        &self,
        method: &str,
        url: &str,
        headers: &HashMap<String, String>,
        json_body: Option<&Value>,
        timeout_secs: f64,
    ) -> Result<PortalHttpResponse, String>;
}

/// Default transport: real HTTP over the workspace `reqwest` blocking client.
#[derive(Debug, Default)]
pub struct ReqwestTransport;

impl PortalTransport for ReqwestTransport {
    fn request(
        &self,
        method: &str,
        url: &str,
        headers: &HashMap<String, String>,
        json_body: Option<&Value>,
        timeout_secs: f64,
    ) -> Result<PortalHttpResponse, String> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs_f64(timeout_secs.max(0.1)))
            .build()
            .map_err(|e| e.to_string())?;
        let mut req = match method {
            "GET" => client.get(url),
            "DELETE" => client.delete(url),
            "PUT" => client.put(url),
            "PATCH" => client.patch(url),
            "POST" => client.post(url),
            other => return Err(format!("unsupported method {other}")),
        };
        for (name, value) in headers {
            req = req.header(name.as_str(), value.as_str());
        }
        if let Some(body) = json_body {
            let text = serde_json::to_string(body).map_err(|e| e.to_string())?;
            req = req
                .header("Content-Type", "application/json")
                .body(text);
        }
        let response = req.send().map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let mut response_headers = HashMap::new();
        for (name, value) in response.headers().iter() {
            response_headers.insert(
                name.as_str().to_string(),
                value.to_str().unwrap_or("").to_string(),
            );
        }
        let text = response.text().map_err(|e| e.to_string())?;
        let body = if text.trim().is_empty() {
            None
        } else {
            serde_json::from_str(&text).ok()
        };
        Ok(PortalHttpResponse::new(status, body, response_headers))
    }
}

// ---------------------------------------------------------------------------
// Wire models (tools/connectors/portal/wire.py + gateway account rows)
// ---------------------------------------------------------------------------

/// `ConnectorTool.facet` @ wire.py: unknown strings become `unclassified`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolFacet {
    Read,
    Write,
    Destructive,
    Unclassified,
}

impl ToolFacet {
    fn from_str(value: &str) -> Self {
        match value {
            "read" => Self::Read,
            "write" => Self::Write,
            "destructive" => Self::Destructive,
            _ => Self::Unclassified,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Destructive => "destructive",
            Self::Unclassified => "unclassified",
        }
    }
}

/// `ConnectorTool` @ wire.py.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorTool {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub facet: ToolFacet,
    pub hints: Vec<String>,
    pub categories: Vec<String>,
    pub no_auth: bool,
    pub deprecated: bool,
}

/// `ConnectorToolsListing` @ wire.py.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorToolsListing {
    pub connector: String,
    pub toolkit_version: String,
    pub etag: String,
    pub tools: Vec<ConnectorTool>,
}

/// `ConnectorCatalogRow` @ wire.py.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorCatalogRow {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub category: String,
    pub logo_url: Option<String>,
}

/// `ConnectorCatalogResponse` @ wire.py.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorCatalogResponse {
    pub connectors: Vec<ConnectorCatalogRow>,
}

/// `PolicyTags` @ wire.py.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PolicyTags {
    pub enable: Option<Vec<String>>,
    pub disable: Option<Vec<String>>,
}

/// `PolicyToolRule` @ wire.py.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PolicyToolRule {
    pub disable: Vec<String>,
}

/// `PolicyBody` @ wire.py, discriminated by `mode`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyBody {
    Unrestricted,
    DenyAll,
    Allow {
        connectors: Vec<String>,
        tools: HashMap<String, PolicyToolRule>,
        tags: Option<PolicyTags>,
    },
    Deny {
        disabled_connectors: Vec<String>,
        tools: HashMap<String, PolicyToolRule>,
        tags: Option<PolicyTags>,
    },
}

impl PolicyBody {
    pub fn mode(&self) -> &'static str {
        match self {
            Self::Unrestricted => "unrestricted",
            Self::DenyAll => "deny-all",
            Self::Allow { .. } => "allow",
            Self::Deny { .. } => "deny",
        }
    }
}

/// `ConnectorPolicyEffective` @ wire.py, discriminated by `mode`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyEffective {
    Unrestricted {
        version: i64,
        revision: String,
        issued_at_ms: i64,
    },
    DenyAll {
        version: i64,
        revision: String,
        issued_at_ms: i64,
    },
    Allow {
        version: i64,
        revision: String,
        issued_at_ms: i64,
        connectors: Vec<String>,
        tools: HashMap<String, PolicyToolRule>,
        tags: Option<PolicyTags>,
    },
    Deny {
        version: i64,
        revision: String,
        issued_at_ms: i64,
        disabled_connectors: Vec<String>,
        tools: HashMap<String, PolicyToolRule>,
        tags: Option<PolicyTags>,
    },
}

impl PolicyEffective {
    pub fn mode(&self) -> &'static str {
        match self {
            Self::Unrestricted { .. } => "unrestricted",
            Self::DenyAll { .. } => "deny-all",
            Self::Allow { .. } => "allow",
            Self::Deny { .. } => "deny",
        }
    }

    pub fn revision(&self) -> &str {
        match self {
            Self::Unrestricted { revision, .. }
            | Self::DenyAll { revision, .. }
            | Self::Allow { revision, .. }
            | Self::Deny { revision, .. } => revision,
        }
    }
}

/// `ConnectorPolicyLayer` @ wire.py.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorPolicyLayer {
    pub kind: String,
    pub id: Option<String>,
    pub body: PolicyBody,
    pub revision: String,
}

/// `ConnectorPolicyResponse` @ wire.py.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorPolicyResponse {
    pub layers: Vec<ConnectorPolicyLayer>,
    pub effective: PolicyEffective,
}

/// `ConnectorPolicyWriteResponse` @ wire.py.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorPolicyWriteResponse {
    pub revision: String,
    pub effective: PolicyEffective,
}

/// `ConnectorAccount` @ `tools.connectors.gateway.wire`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorAccount {
    pub connection_id: String,
    pub connector: String,
    pub status: String,
    pub status_reason: Option<String>,
    pub label: String,
    pub alias: Option<String>,
    pub active: bool,
    pub disabled: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl ConnectorAccount {
    /// Upstream `model_dump(by_alias=True)` shape.
    pub fn to_aliased(&self) -> Value {
        let mut map = serde_json::Map::new();
        map.insert(
            "connectionId".to_string(),
            Value::String(self.connection_id.clone()),
        );
        map.insert(
            "connector".to_string(),
            Value::String(self.connector.clone()),
        );
        map.insert("status".to_string(), Value::String(self.status.clone()));
        map.insert(
            "statusReason".to_string(),
            self.status_reason
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        map.insert("label".to_string(), Value::String(self.label.clone()));
        map.insert(
            "alias".to_string(),
            self.alias.clone().map(Value::String).unwrap_or(Value::Null),
        );
        map.insert("active".to_string(), Value::Bool(self.active));
        map.insert("disabled".to_string(), Value::Bool(self.disabled));
        map.insert(
            "createdAt".to_string(),
            Value::String(self.created_at.clone()),
        );
        map.insert(
            "updatedAt".to_string(),
            Value::String(self.updated_at.clone()),
        );
        Value::Object(map)
    }
}

/// `RemovedConnectorAccount` @ `tools.connectors.gateway.wire`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedConnectorAccount {
    pub connection_id: String,
    pub connector: String,
}

impl RemovedConnectorAccount {
    /// Upstream `model_dump(by_alias=True)` shape.
    pub fn to_aliased(&self) -> Value {
        serde_json::json!({
            "connectionId": self.connection_id,
            "connector": self.connector,
            "status": "removed",
        })
    }
}

// --- strict wire readers (pydantic strict=True, extra="ignore") ---

fn field<'a>(obj: &'a serde_json::Map<String, Value>, alias: &str, name: &str) -> Option<&'a Value> {
    obj.get(alias).or_else(|| obj.get(name))
}

fn req_str(obj: &serde_json::Map<String, Value>, alias: &str, name: &str) -> Result<String, ()> {
    match field(obj, alias, name) {
        Some(Value::String(s)) => Ok(s.clone()),
        _ => Err(()),
    }
}

fn opt_str(obj: &serde_json::Map<String, Value>, alias: &str, name: &str) -> Result<Option<String>, ()> {
    match field(obj, alias, name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(()),
    }
}

fn req_bool(obj: &serde_json::Map<String, Value>, alias: &str, name: &str) -> Result<bool, ()> {
    match field(obj, alias, name) {
        Some(Value::Bool(b)) => Ok(*b),
        _ => Err(()),
    }
}

fn req_i64(obj: &serde_json::Map<String, Value>, alias: &str, name: &str) -> Result<i64, ()> {
    match field(obj, alias, name) {
        Some(Value::Number(n)) => {
            if let Some(v) = n.as_i64() {
                Ok(v)
            } else if let Some(v) = n.as_u64() {
                i64::try_from(v).map_err(|_| ())
            } else {
                Err(())
            }
        }
        _ => Err(()),
    }
}

fn req_list_str(
    obj: &serde_json::Map<String, Value>,
    alias: &str,
    name: &str,
) -> Result<Vec<String>, ()> {
    match field(obj, alias, name) {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::String(s) => Ok(s.clone()),
                _ => Err(()),
            })
            .collect(),
        _ => Err(()),
    }
}

fn opt_list_str(
    obj: &serde_json::Map<String, Value>,
    alias: &str,
    name: &str,
) -> Result<Option<Vec<String>>, ()> {
    match field(obj, alias, name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::String(s) => Ok(s.clone()),
                _ => Err(()),
            })
            .collect::<Result<Vec<String>, ()>>()
            .map(Some),
        Some(_) => Err(()),
    }
}

fn opt_tools_map(
    obj: &serde_json::Map<String, Value>,
) -> Result<HashMap<String, PolicyToolRule>, ()> {
    match field(obj, "tools", "tools") {
        None => Ok(HashMap::new()),
        Some(Value::Object(map)) => {
            let mut out = HashMap::new();
            for (key, value) in map {
                let rule = match value {
                    Value::Object(rule) => {
                        let disable = match rule.get("disable") {
                            None => Vec::new(),
                            Some(Value::Array(items)) => items
                                .iter()
                                .map(|item| match item {
                                    Value::String(s) => Ok(s.clone()),
                                    _ => Err(()),
                                })
                                .collect::<Result<Vec<String>, ()>>()?,
                            Some(_) => return Err(()),
                        };
                        PolicyToolRule { disable }
                    }
                    _ => return Err(()),
                };
                out.insert(key.clone(), rule);
            }
            Ok(out)
        }
        Some(_) => Err(()),
    }
}

fn opt_tags(obj: &serde_json::Map<String, Value>) -> Result<Option<PolicyTags>, ()> {
    match field(obj, "tags", "tags") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(tags)) => Ok(Some(PolicyTags {
            enable: opt_list_str(tags, "enable", "enable")?,
            disable: opt_list_str(tags, "disable", "disable")?,
        })),
        Some(_) => Err(()),
    }
}

fn parse_tool(value: &Value) -> Result<ConnectorTool, ()> {
    let obj = match value {
        Value::Object(obj) => obj,
        _ => return Err(()),
    };
    let facet = match field(obj, "facet", "facet") {
        Some(Value::String(s)) => ToolFacet::from_str(s),
        _ => return Err(()),
    };
    let categories = req_list_str(obj, "categories", "categories")?;
    Ok(ConnectorTool {
        slug: req_str(obj, "slug", "slug")?,
        name: req_str(obj, "name", "name")?,
        description: req_str(obj, "description", "description")?,
        facet,
        hints: req_list_str(obj, "hints", "hints")?,
        categories: categories.into_iter().map(|c| c.to_lowercase()).collect(),
        no_auth: req_bool(obj, "noAuth", "no_auth")?,
        deprecated: req_bool(obj, "deprecated", "deprecated")?,
    })
}

fn parse_tools_listing(value: &Value) -> Result<ConnectorToolsListing, ()> {
    let obj = match value {
        Value::Object(obj) => obj,
        _ => return Err(()),
    };
    let tools = match field(obj, "tools", "tools") {
        Some(Value::Array(items)) => items
            .iter()
            .map(parse_tool)
            .collect::<Result<Vec<ConnectorTool>, ()>>()?,
        _ => return Err(()),
    };
    Ok(ConnectorToolsListing {
        connector: req_str(obj, "connector", "connector")?,
        toolkit_version: req_str(obj, "toolkitVersion", "toolkit_version")?,
        etag: req_str(obj, "etag", "etag")?,
        tools,
    })
}

fn parse_catalog(value: &Value) -> Result<ConnectorCatalogResponse, ()> {
    let obj = match value {
        Value::Object(obj) => obj,
        _ => return Err(()),
    };
    let connectors = match field(obj, "connectors", "connectors") {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                let row = match item {
                    Value::Object(row) => row,
                    _ => return Err(()),
                };
                Ok(ConnectorCatalogRow {
                    slug: req_str(row, "slug", "slug")?,
                    name: req_str(row, "name", "name")?,
                    description: req_str(row, "description", "description")?,
                    category: req_str(row, "category", "category")?,
                    logo_url: opt_str(row, "logoUrl", "logo_url")?,
                })
            })
            .collect::<Result<Vec<ConnectorCatalogRow>, ()>>()?,
        _ => return Err(()),
    };
    Ok(ConnectorCatalogResponse { connectors })
}

fn parse_policy_body(value: &Value) -> Result<PolicyBody, ()> {
    let obj = match value {
        Value::Object(obj) => obj,
        _ => return Err(()),
    };
    match req_str(obj, "mode", "mode")?.as_str() {
        "unrestricted" => Ok(PolicyBody::Unrestricted),
        "deny-all" => Ok(PolicyBody::DenyAll),
        "allow" => Ok(PolicyBody::Allow {
            connectors: req_list_str(obj, "connectors", "connectors")?,
            tools: opt_tools_map(obj)?,
            tags: opt_tags(obj)?,
        }),
        "deny" => Ok(PolicyBody::Deny {
            disabled_connectors: req_list_str(obj, "disabledConnectors", "disabled_connectors")?,
            tools: opt_tools_map(obj)?,
            tags: opt_tags(obj)?,
        }),
        _ => Err(()),
    }
}

fn parse_policy_effective(value: &Value) -> Result<PolicyEffective, ()> {
    let obj = match value {
        Value::Object(obj) => obj,
        _ => return Err(()),
    };
    match field(obj, "version", "version") {
        Some(Value::Number(n)) if n.as_i64() == Some(1) => {}
        _ => return Err(()),
    }
    let revision = req_str(obj, "revision", "revision")?;
    let issued_at_ms = req_i64(obj, "issuedAtMs", "issued_at_ms")?;
    match req_str(obj, "mode", "mode")?.as_str() {
        "unrestricted" => Ok(PolicyEffective::Unrestricted {
            version: 1,
            revision,
            issued_at_ms,
        }),
        "deny-all" => Ok(PolicyEffective::DenyAll {
            version: 1,
            revision,
            issued_at_ms,
        }),
        "allow" => Ok(PolicyEffective::Allow {
            version: 1,
            revision,
            issued_at_ms,
            connectors: req_list_str(obj, "connectors", "connectors")?,
            tools: opt_tools_map(obj)?,
            tags: opt_tags(obj)?,
        }),
        "deny" => Ok(PolicyEffective::Deny {
            version: 1,
            revision,
            issued_at_ms,
            disabled_connectors: req_list_str(obj, "disabledConnectors", "disabled_connectors")?,
            tools: opt_tools_map(obj)?,
            tags: opt_tags(obj)?,
        }),
        _ => Err(()),
    }
}

fn parse_policy_layer(value: &Value) -> Result<ConnectorPolicyLayer, ()> {
    let obj = match value {
        Value::Object(obj) => obj,
        _ => return Err(()),
    };
    let kind = req_str(obj, "kind", "kind")?;
    if !matches!(kind.as_str(), "org" | "role" | "member") {
        return Err(());
    }
    let id = opt_str(obj, "id", "id")?;
    let body = match field(obj, "body", "body") {
        Some(body) => parse_policy_body(body)?,
        None => return Err(()),
    };
    Ok(ConnectorPolicyLayer {
        kind,
        id,
        body,
        revision: req_str(obj, "revision", "revision")?,
    })
}

fn parse_policy(value: &Value) -> Result<ConnectorPolicyResponse, ()> {
    let obj = match value {
        Value::Object(obj) => obj,
        _ => return Err(()),
    };
    let layers = match field(obj, "layers", "layers") {
        Some(Value::Array(items)) => items
            .iter()
            .map(parse_policy_layer)
            .collect::<Result<Vec<ConnectorPolicyLayer>, ()>>()?,
        _ => return Err(()),
    };
    let effective = match field(obj, "effective", "effective") {
        Some(effective) => parse_policy_effective(effective)?,
        None => return Err(()),
    };
    Ok(ConnectorPolicyResponse { layers, effective })
}

fn parse_policy_write(value: &Value) -> Result<ConnectorPolicyWriteResponse, ()> {
    let obj = match value {
        Value::Object(obj) => obj,
        _ => return Err(()),
    };
    let effective = match field(obj, "effective", "effective") {
        Some(effective) => parse_policy_effective(effective)?,
        None => return Err(()),
    };
    Ok(ConnectorPolicyWriteResponse {
        revision: req_str(obj, "revision", "revision")?,
        effective,
    })
}

const ACCOUNT_STATUSES: &[&str] = &[
    "pending",
    "active",
    "failed",
    "expired",
    "revoked",
    "inactive",
];

fn parse_account(value: &Value) -> Result<ConnectorAccount, ()> {
    let obj = match value {
        Value::Object(obj) => obj,
        _ => return Err(()),
    };
    let status = req_str(obj, "status", "status")?;
    if !ACCOUNT_STATUSES.contains(&status.as_str()) {
        return Err(());
    }
    let label = req_str(obj, "label", "label")?;
    if label.is_empty() {
        return Err(());
    }
    let disabled = match field(obj, "disabled", "disabled") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(()),
    };
    Ok(ConnectorAccount {
        connection_id: req_str(obj, "connectionId", "connection_id")?,
        connector: req_str(obj, "connector", "connector")?,
        status,
        status_reason: opt_str(obj, "statusReason", "status_reason")?,
        label,
        alias: opt_str(obj, "alias", "alias")?,
        active: req_bool(obj, "active", "active")?,
        disabled,
        created_at: req_str(obj, "createdAt", "created_at")?,
        updated_at: req_str(obj, "updatedAt", "updated_at")?,
    })
}

fn parse_accounts(value: &Value) -> Result<Vec<ConnectorAccount>, ()> {
    let obj = match value {
        Value::Object(obj) => obj,
        _ => return Err(()),
    };
    match field(obj, "accounts", "accounts") {
        Some(Value::Array(items)) => items.iter().map(parse_account).collect(),
        _ => Err(()),
    }
}

fn parse_removed_account(value: &Value) -> Result<RemovedConnectorAccount, ()> {
    let obj = match value {
        Value::Object(obj) => obj,
        _ => return Err(()),
    };
    match field(obj, "status", "status") {
        Some(Value::String(s)) if s == "removed" => {}
        _ => return Err(()),
    }
    Ok(RemovedConnectorAccount {
        connection_id: req_str(obj, "connectionId", "connection_id")?,
        connector: req_str(obj, "connector", "connector")?,
    })
}

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

/// `NotModified` marker @ client.py:45-47: the tools `304` answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotModified;

/// `ConnectorTools` answer: fresh listing or `NotModified` on `304`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolsResult {
    Listing(ConnectorToolsListing),
    NotModified(NotModified),
}

/// `PortalConnectorClient` @ client.py:64-82. All hooks are injectable;
/// `None` selects the documented default for that slot.
pub struct PortalConnectorClient {
    transport: Arc<dyn PortalTransport>,
    endpoint_resolver: Arc<dyn Fn() -> String + Send + Sync>,
    header_provider: Arc<dyn Fn(&str) -> HashMap<String, String> + Send + Sync>,
}

impl PortalConnectorClient {
    pub fn new(
        transport: Option<Arc<dyn PortalTransport>>,
        endpoint_resolver: Option<Arc<dyn Fn() -> String + Send + Sync>>,
        header_provider: Option<Arc<dyn Fn(&str) -> HashMap<String, String> + Send + Sync>>,
    ) -> Self {
        Self {
            transport: transport.unwrap_or_else(|| Arc::new(ReqwestTransport)),
            endpoint_resolver: endpoint_resolver.unwrap_or_else(|| Arc::new(default_portal_base_url)),
            header_provider: header_provider.unwrap_or_else(|| Arc::new(|_| HashMap::new())),
        }
    }

    /// `origin` @ client.py:84-85.
    pub fn origin(&self) -> String {
        self.endpoint_resolver().trim_end_matches('/').to_string()
    }

    fn base_headers(&self, extra: Option<&HashMap<String, String>>) -> HashMap<String, String> {
        let mut headers = HashMap::new();
        headers.insert("Accept".to_string(), "application/json".to_string());
        if let Some(extra) = extra {
            for (name, value) in extra {
                headers.insert(name.clone(), value.clone());
            }
        }
        for (name, value) in connector_headers() {
            headers.insert(name, value);
        }
        headers
    }

    /// `_authorized_headers` @ client.py:98-101.
    fn authorized_headers(
        &self,
        url: &str,
        extra: Option<HashMap<String, String>>,
    ) -> Result<HashMap<String, String>, PortalClientError> {
        let mut headers = self.base_headers(extra.as_ref());
        for (name, value) in (self.header_provider)(url) {
            headers.insert(name, value);
        }
        let authed = headers
            .get("Authorization")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);
        if !authed {
            return Err(PortalClientError::Gateway(GatewayError::Auth(
                GatewayErrorBody {
                    message: "portal authorization required".to_string(),
                    code: "NO_TOKEN".to_string(),
                    status: Some(401),
                    request_id: None,
                    retryable: false,
                },
            )));
        }
        Ok(headers)
    }

    /// `require_authentication` @ client.py:87-88.
    pub fn require_authentication(&self) -> Result<(), PortalClientError> {
        let origin = self.origin();
        self.authorized_headers(&origin, None).map(|_| ())
    }

    /// `authorization_token` @ client.py:90-96.
    pub fn authorization_token(&self) -> Option<String> {
        let origin = self.origin();
        let headers = self.authorized_headers(&origin, None).ok()?;
        let authorization = headers.get("Authorization")?;
        let (scheme, token) = match authorization.find(' ') {
            Some(index) => (
                authorization[..index].to_string(),
                authorization[index + 1..].to_string(),
            ),
            None => (authorization.clone(), String::new()),
        };
        if scheme.eq_ignore_ascii_case("bearer") && !token.trim().is_empty() {
            Some(token.trim().to_string())
        } else {
            None
        }
    }

    /// `tools` @ client.py:103-120, with the `GatewayUnavailable` rewrite.
    pub fn tools(
        &self,
        slug: &str,
        if_none_match: Option<&str>,
    ) -> Result<ToolsResult, PortalClientError> {
        validate_slug(slug).map_err(PortalClientError::Portal)?;
        let extra = if_none_match.map(|etag| {
            let mut headers = HashMap::new();
            headers.insert("If-None-Match".to_string(), etag.to_string());
            headers
        });
        let (response, status, route) = match self.do_request(
            "GET",
            &format!("/api/v1/connectors/{slug}/tools"),
            None,
            extra,
            false,
        ) {
            Ok(ok) => ok,
            Err(PortalClientError::Gateway(gateway)) => {
                let missing_route =
                    gateway.is_unavailable() && gateway.code() != "connector_not_found";
                if !gateway.is_exact_tool() && !missing_route {
                    return Err(PortalClientError::Gateway(gateway));
                }
                return Err(PortalClientError::Portal(
                    PortalError::portal_tools_unavailable(
                        "portal tools unavailable",
                        gateway_fields_of(&gateway),
                    ),
                ));
            }
            Err(other) => return Err(other),
        };
        if status == 304 {
            return Ok(ToolsResult::NotModified(NotModified));
        }
        let mut listing = self.parse_body(
            response.body.as_ref(),
            status,
            &response.headers,
            &route,
            parse_tools_listing,
            "portal tools unavailable",
            true,
        )?;
        if let Some(etag) = response
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("etag"))
            .map(|(_, value)| value.clone())
        {
            if !etag.is_empty() {
                listing.etag = etag;
            }
        }
        Ok(ToolsResult::Listing(listing))
    }

    /// `catalog` @ client.py:122-124.
    pub fn catalog(&self) -> Result<ConnectorCatalogResponse, PortalClientError> {
        let (response, status, route) = self.do_request(
            "GET",
            "/api/v1/connectors/catalog",
            None,
            None,
            false,
        )?;
        self.parse_body(
            response.body.as_ref(),
            status,
            &response.headers,
            &route,
            parse_catalog,
            "portal catalog unavailable",
            false,
        )
    }

    /// `public_catalog` @ client.py:126-131: no bearer on the wire.
    pub fn public_catalog(&self) -> Result<ConnectorCatalogResponse, PortalClientError> {
        let (response, status, route) = self.do_request(
            "GET",
            "/api/v1/connectors/catalog/public",
            None,
            None,
            true,
        )?;
        self.parse_body(
            response.body.as_ref(),
            status,
            &response.headers,
            &route,
            parse_catalog,
            "portal catalog unavailable",
            false,
        )
    }

    /// `list_accounts` @ client.py:133-136.
    pub fn list_accounts(&self) -> Result<Vec<ConnectorAccount>, PortalClientError> {
        let (response, status, route) = self.do_request(
            "GET",
            "/api/v1/connectors/accounts",
            None,
            None,
            false,
        )?;
        self.parse_body(
            response.body.as_ref(),
            status,
            &response.headers,
            &route,
            parse_accounts,
            "portal accounts unavailable",
            false,
        )
    }

    /// `rename_account` @ client.py:138-142.
    pub fn rename_account(
        &self,
        connection_id: &str,
        alias: &str,
    ) -> Result<ConnectorAccount, PortalClientError> {
        let path = format!(
            "/api/v1/connectors/accounts/{}",
            percent_encode(connection_id)
        );
        let mut body = serde_json::Map::new();
        body.insert("alias".to_string(), Value::String(alias.to_string()));
        let (response, status, route) = self.do_request(
            "PATCH",
            &path,
            Some(Value::Object(body)),
            None,
            false,
        )?;
        self.parse_body(
            response.body.as_ref(),
            status,
            &response.headers,
            &route,
            parse_account,
            "portal accounts unavailable",
            false,
        )
    }

    /// `delete_account` @ client.py:144-148.
    pub fn delete_account(
        &self,
        connection_id: &str,
    ) -> Result<RemovedConnectorAccount, PortalClientError> {
        let path = format!(
            "/api/v1/connectors/accounts/{}",
            percent_encode(connection_id)
        );
        let (response, status, route) =
            self.do_request("DELETE", &path, None, None, false)?;
        self.parse_body(
            response.body.as_ref(),
            status,
            &response.headers,
            &route,
            parse_removed_account,
            "portal accounts unavailable",
            false,
        )
    }

    /// `policy` @ client.py:150-152.
    pub fn policy(&self) -> Result<ConnectorPolicyResponse, PortalClientError> {
        let (response, status, route) =
            self.do_request("GET", "/api/v1/connectors/policy", None, None, false)?;
        self.parse_body(
            response.body.as_ref(),
            status,
            &response.headers,
            &route,
            parse_policy,
            "portal policy unavailable",
            false,
        )
    }

    /// `set_policy` @ client.py:154-157.
    pub fn set_policy(&self, body: Value) -> Result<ConnectorPolicyWriteResponse, PortalClientError> {
        let (response, status, route) = self.do_request(
            "PUT",
            "/api/v1/connectors/policy",
            Some(body),
            None,
            false,
        )?;
        self.parse_body(
            response.body.as_ref(),
            status,
            &response.headers,
            &route,
            parse_policy_write,
            "portal policy unavailable",
            false,
        )
    }

    /// `_request` @ client.py:159-196: answer, status and route key. Failed
    /// statuses are logged and raised here; 2xx is logged by `_parse`.
    /// `public` routes carry no `Authorization`.
    fn do_request(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        extra: Option<HashMap<String, String>>,
        public: bool,
    ) -> Result<(PortalHttpResponse, u16, String), PortalClientError> {
        let url = format!("{}{}", self.origin(), path);
        let route = route_key(path);
        let headers = if public {
            self.base_headers(extra.as_ref())
        } else {
            self.authorized_headers(&url, extra)?
        };
        let response = match self.transport.request(
            method,
            &url,
            &headers,
            body.as_ref(),
            DEFAULT_TIMEOUT_SECONDS,
        ) {
            Ok(response) => response,
            Err(_) => {
                log_connector_outcome(&route, None);
                return Err(PortalClientError::Portal(
                    PortalError::portal_connector_unavailable(
                        "portal connector metadata unavailable",
                        ToolGatewayErrorFields {
                            code: "TRANSPORT_ERROR".to_string(),
                            status: None,
                            request_id: None,
                            retryable: true,
                        },
                    ),
                ));
            }
        };
        let status = response.status;
        let request_id = response_request_id(&response.headers);
        if !(200..300).contains(&status) && status != 304 {
            let mut error = parse_gateway_error(status, response.body.as_ref(), &response.headers);
            error = error.with_request_id(request_id);
            log_connector_outcome(&route, Some(status));
            return Err(PortalClientError::Gateway(error));
        }
        if status == 304 {
            log_connector_outcome(&route, Some(status));
        }
        Ok((response, status, route))
    }

    /// `_parse` @ client.py:198-210. The payload must be an object; a 2xx
    /// with a broken body is `INVALID_RESPONSE` under the caller's portal
    /// type. `tools_unavailable` selects `PortalToolsUnavailable`, every
    /// other caller selects `PortalConnectorUnavailable`.
    fn parse_body<T>(
        &self,
        body: Option<&Value>,
        status: u16,
        headers: &HashMap<String, String>,
        route: &str,
        parse: fn(&Value) -> Result<T, ()>,
        message: &str,
        tools_unavailable: bool,
    ) -> Result<T, PortalClientError> {
        let request_id = response_request_id(headers);
        let payload = match body {
            Some(Value::Object(_)) => body.expect("matched object"),
            _ => {
                log_connector_outcome(route, Some(status));
                return Err(self.invalid_response(message, status, request_id, tools_unavailable));
            }
        };
        match parse(payload) {
            Ok(parsed) => {
                log_connector_outcome(route, Some(status));
                Ok(parsed)
            }
            Err(()) => {
                log_connector_outcome(route, Some(status));
                Err(self.invalid_response(message, status, request_id, tools_unavailable))
            }
        }
    }

    fn invalid_response(
        &self,
        message: &str,
        status: u16,
        request_id: Option<String>,
        tools_unavailable: bool,
    ) -> PortalClientError {
        let fields = ToolGatewayErrorFields {
            code: "INVALID_RESPONSE".to_string(),
            status: Some(status),
            request_id,
            retryable: false,
        };
        PortalClientError::Portal(if tools_unavailable {
            PortalError::portal_tools_unavailable(message, fields)
        } else {
            PortalError::portal_connector_unavailable(message, fields)
        })
    }
}