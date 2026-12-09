//! Explicit RFC 8628 MCP device login, pure core.
//!
//! PARITY: `tools/mcp/oauth_device.py` @ a6d60ed (whole module, 236 lines).
//! Upstream has no dedicated unit-test file (missing-test gap); the e2e
//! oracle is `tests/e2e/core/providers/test_oauth_device_flow.py`, which pins
//! the poll cadence (interval wait, `slow_down` adds 5 s, timeout doubles the
//! interval) and the persisted refresh token.
//!
//! SCOPE: the SDK/network halves stay out by design — `httpx` discovery,
//! DCR, PKCE, `OAuthClientProvider` context, `HermesTokenStorage` disk
//! writes and the `asyncio.sleep` loop live with the caller. This module
//! ports the portable decisions with identical messages: the device-grant
//! constant, payload shape checks, `_positive_seconds`, required-field
//! checks, issuer root-slash binding, registration metadata shaping,
//! poll classification/interval evolution, token validation, the login
//! prompt text and the `login_device` error mapping.
//!
//! TRANSLATION NOTES: `asyncio.sleep(interval)` / `asyncio.wait_for` waits
//! become caller-driven `should_expire` + `poll_window_secs` checks on a
//! monotonic clock; `float(value)` coercion accepts JSON numbers and
//! numeric strings; `AnyHttpUrl` verification becomes
//! [`validate_verification_uri`]; `metadata_issued_by_origin` (origin
//! document check, needs the HTTP response URL) stays with the caller and
//! the root-slash fallback here mirrors `_device_metadata` lines 76-86.

use serde_json::Value;

/// PARITY: `DEVICE_GRANT` (upstream line 16).
pub const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// PARITY: `authorization.get("interval", 5)` default (upstream line 161).
pub const DEFAULT_DEVICE_INTERVAL_SECONDS: f64 = 5.0;

/// PARITY: `cfg.get("timeout", 300)` default (upstream lines 162-163).
pub const DEFAULT_DEVICE_TIMEOUT_SECONDS: f64 = 300.0;

/// PARITY: `cfg["_resolved_port"] = cfg.get("redirect_port", 8420)`
/// (upstream line 212). Device flow never binds a callback socket.
pub const DEFAULT_RESOLVED_PORT: i64 = 8420;

/// Errors mirroring the upstream `RuntimeError` / `OAuthFlowError` raises,
/// with the message text preserved.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DeviceError {
    #[error("{0}: invalid JSON response")]
    InvalidJson(String),
    #[error("{0}: expected a JSON object")]
    ExpectedObject(String),
    #[error("{0} failed (HTTP {1})")]
    RequestFailed(String, u16),
    #[error("Device authorization has invalid {0}")]
    InvalidField(String),
    #[error("Device authorization is missing {0}")]
    MissingField(String),
    #[error("Device authorization expired before approval; run login again")]
    Expired,
    #[error("Device token response has no access token")]
    MissingAccessToken,
    #[error("Device authorization failed: {0}")]
    AuthorizationFailed(String),
    #[error("Device OAuth response has invalid fields")]
    InvalidFields,
    #[error("Device OAuth network request failed")]
    NetworkFailed,
    #[error("Server does not advertise device authorization; use --flow browser if supported")]
    NoDeviceAuthorization,
    #[error("Server does not advertise the device_code grant")]
    DeviceGrantUnsupported,
    #[error("No OAuth authorization server metadata found")]
    NoMetadata,
    #[error("Authorization server metadata issuer mismatch: {0} != {1}")]
    IssuerMismatch(String, String),
    #[error("No advertised authorization server supports device login: {0}")]
    NoSupportedServer(String),
    #[error("Server has no registration endpoint; configure oauth.client_id (and client_secret if required)")]
    NoRegistrationEndpoint,
    #[error("Device OAuth client has unsupported or incomplete token endpoint authentication")]
    UnsupportedAuth,
}

/// PARITY: `_payload` (upstream lines 94-104). JSON first, then object
/// shape, then the 2xx check — descriptions stay redacted.
pub fn parse_payload(status: u16, body: &str, label: &str) -> Result<Value, DeviceError> {
    let data: Value =
        serde_json::from_str(body).map_err(|_| DeviceError::InvalidJson(label.to_string()))?;
    if !data.is_object() {
        return Err(DeviceError::ExpectedObject(label.to_string()));
    }
    if !(200..300).contains(&status) {
        return Err(DeviceError::RequestFailed(label.to_string(), status));
    }
    Ok(data)
}

/// PARITY: `_positive_seconds` (upstream lines 137-141).
/// Accepts JSON numbers and numeric strings like `float(value)`.
pub fn positive_seconds(value: &Value, label: &str) -> Result<f64, DeviceError> {
    let num = match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    };
    match num {
        Some(v) if v.is_finite() && v > 0.0 => Ok(v),
        _ => Err(DeviceError::InvalidField(label.to_string())),
    }
}

/// Required `expires_in`-style field: missing/non-object key reads as
/// invalid fields (the upstream `KeyError` arm in `login_device`).
pub fn required_positive_seconds(
    doc: &Value,
    key: &str,
) -> Result<f64, DeviceError> {
    match doc.get(key) {
        Some(v) => positive_seconds(v, key),
        None => Err(DeviceError::InvalidFields),
    }
}

/// Optional field with an upstream default (`interval` 5, `timeout` 300).
pub fn optional_positive_seconds(
    doc: &Value,
    key: &str,
    default: f64,
) -> Result<f64, DeviceError> {
    match doc.get(key) {
        Some(v) => positive_seconds(v, key),
        None => Ok(default),
    }
}

/// PARITY: `for key in ("device_code", "user_code", "verification_uri")`
/// (upstream lines 157-159). Non-strings and empty strings both miss.
pub fn require_device_field(doc: &Value, key: &str) -> Result<String, DeviceError> {
    match doc.get(key).and_then(|v| v.as_str()) {
        Some(s) if !s.is_empty() => Ok(s.to_string()),
        _ => Err(DeviceError::MissingField(key.to_string())),
    }
}

/// PARITY: `AnyHttpUrl(authorization["verification_uri"])` (upstream
/// line 160). A non-URL raises through `login_device` as invalid fields.
pub fn validate_verification_uri(uri: &str) -> Result<(), DeviceError> {
    let ok = uri.starts_with("https://") || uri.starts_with("http://");
    let host_ok = uri
        .split("://")
        .nth(1)
        .map(|rest| !rest.is_empty() && !rest.contains(' '))
        .unwrap_or(false);
    if ok && host_ok {
        Ok(())
    } else {
        Err(DeviceError::InvalidFields)
    }
}

/// PARITY: `DeviceOAuthMetadata` required document shape (upstream lines
/// 19-22 + `_device_metadata` lines 72-74). Returns the advertised
/// endpoints; grant/issuer checks are separate helpers below.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceMetadata {
    pub issuer: String,
    pub device_authorization_endpoint: String,
    pub token_endpoint: Option<String>,
    pub registration_endpoint: Option<String>,
    pub grant_types_supported: Option<Vec<String>>,
}

pub fn parse_device_metadata_document(data: &Value) -> Result<DeviceMetadata, DeviceError> {
    let issuer = data
        .get("issuer")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or(DeviceError::InvalidFields)?;
    let device_endpoint = match data.get("device_authorization_endpoint") {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        _ => return Err(DeviceError::NoDeviceAuthorization),
    };
    let token_endpoint = data
        .get("token_endpoint")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let registration_endpoint = data
        .get("registration_endpoint")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let grant_types_supported = match data.get("grant_types_supported") {
        None | Some(Value::Null) => None,
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(s) => out.push(s.to_string()),
                    None => return Err(DeviceError::InvalidFields),
                }
            }
            Some(out)
        }
        _ => return Err(DeviceError::InvalidFields),
    };
    Ok(DeviceMetadata {
        issuer: issuer.to_string(),
        device_authorization_endpoint: device_endpoint,
        token_endpoint,
        registration_endpoint,
        grant_types_supported,
    })
}

/// PARITY: `if grants is not None and DEVICE_GRANT not in grants`
/// (upstream lines 87-89).
pub fn check_device_grant(grants: Option<&[String]>) -> Result<(), DeviceError> {
    match grants {
        Some(list) if !list.iter().any(|g| g == DEVICE_GRANT) => {
            Err(DeviceError::DeviceGrantUnsupported)
        }
        _ => Ok(()),
    }
}

/// Strip trailing `/` roots, the comparison `_device_metadata` uses
/// (upstream lines 82-84). `None`/empty stays unchecked by the caller.
pub fn normalize_root(url: &str) -> &str {
    url.trim_end_matches('/')
}

/// PARITY: the root-slash fallback in `_device_metadata` (upstream lines
/// 82-86). `None` when there is no advertised identifier to bind
/// (the origin-document check then owns the decision).
pub fn issuer_root_matches(
    auth_server_url: Option<&str>,
    metadata_issuer: &str,
) -> Option<bool> {
    let expected = match auth_server_url {
        Some(s) => normalize_root(s),
        None => return None,
    };
    if expected.is_empty() {
        return None;
    }
    Some(normalize_root(metadata_issuer) == expected)
}

/// PARITY: issuer-mismatch raise (upstream lines 83-86).
pub fn check_issuer_binding(
    auth_server_url: Option<&str>,
    metadata_issuer: &str,
) -> Result<(), DeviceError> {
    match issuer_root_matches(auth_server_url, metadata_issuer) {
        Some(true) | None => Ok(()),
        Some(false) => Err(DeviceError::IssuerMismatch(
            metadata_issuer.to_string(),
            auth_server_url.unwrap_or("").to_string(),
        )),
    }
}

/// PARITY: SEP-2352 binding in `_register` (upstream line 128):
/// `str(context.auth_server_url or context.oauth_metadata.issuer)`.
pub fn bind_client_issuer(
    auth_server_url: Option<&str>,
    metadata_issuer: &str,
) -> String {
    match auth_server_url {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => metadata_issuer.to_string(),
    }
}

/// PARITY: `servers = [...] if prm else [None]` (upstream line 45).
/// `Some` (even empty) stays a list; `None` (no PRM) tries one
/// identifier-less discovery.
pub fn select_auth_servers(prm_servers: Option<&[String]>) -> Vec<Option<String>> {
    match prm_servers {
        Some(list) => list.iter().map(|s| Some(s.clone())).collect(),
        None => vec![None],
    }
}

/// PARITY: `_discover` failure aggregation (upstream lines 56-59).
/// One failure re-raises itself; several join as
/// `"url: error; url: error"`.
pub fn aggregate_discovery_errors(
    failures: &[(Option<String>, DeviceError)],
) -> DeviceError {
    if failures.len() == 1 {
        return failures[0].1.clone();
    }
    let joined = failures
        .iter()
        .map(|(url, err)| {
            format!(
                "{}: {}",
                url.as_deref().unwrap_or("None"),
                err
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    DeviceError::NoSupportedServer(joined)
}

/// PARITY: `metadata.update(grant_types=[DEVICE_GRANT, "refresh_token"],
/// response_types=[])` (upstream line 113).
pub fn device_registration_metadata(client_metadata: &Value) -> Value {
    let mut out = match client_metadata {
        Value::Object(map) => Value::Object(map.clone()),
        _ => Value::Object(Default::default()),
    };
    if let Value::Object(map) = &mut out {
        map.insert(
            "grant_types".to_string(),
            Value::Array(vec![
                Value::String(DEVICE_GRANT.to_string()),
                Value::String("refresh_token".to_string()),
            ]),
        );
        map.insert("response_types".to_string(), Value::Array(vec![]));
    }
    out
}

/// PARITY: `if cfg.get("client_id")` (upstream line 114).
pub fn has_local_client_id(cfg: &Value) -> bool {
    match cfg.get("client_id") {
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Null) | None => false,
        _ => true,
    }
}

/// PARITY: missing-registration-endpoint raise (upstream lines 119-121).
pub fn registration_endpoint(endpoint: Option<&str>) -> Result<String, DeviceError> {
    match endpoint {
        Some(s) if !s.is_empty() => Ok(s.to_string()),
        _ => Err(DeviceError::NoRegistrationEndpoint),
    }
}

/// PARITY: `cfg["_resolved_port"] = cfg.get("redirect_port", 8420)`.
pub fn resolved_device_port(redirect_port: Option<i64>) -> i64 {
    redirect_port.unwrap_or(DEFAULT_RESOLVED_PORT)
}

/// PARITY: same default read from a JSON config block.
pub fn resolved_device_port_from_config(cfg: &Value) -> i64 {
    cfg.get("redirect_port")
        .and_then(|v| v.as_i64())
        .unwrap_or(DEFAULT_RESOLVED_PORT)
}

/// PARITY: `deadline = monotonic + min(expires_in, timeout)`
/// (upstream lines 162-163). Caller adds the monotonic start.
pub fn poll_window_secs(expires_in: f64, timeout_secs: f64) -> f64 {
    expires_in.min(timeout_secs)
}

/// PARITY: `if remaining <= interval` expiry arm (upstream lines 171-172).
pub fn should_expire_before_approval(remaining_secs: f64, interval_secs: f64) -> bool {
    remaining_secs <= interval_secs
}

/// PARITY: RFC 8628 §3.5 timeout backoff (upstream lines 179-182).
pub fn next_interval_after_timeout(interval_secs: f64) -> f64 {
    interval_secs * 2.0
}

/// PARITY: RFC 8628 §3.5 `slow_down` (upstream lines 197-199).
pub fn next_interval_after_slow_down(interval_secs: f64) -> f64 {
    interval_secs + 5.0
}

/// PARITY: the stderr login prompt (upstream lines 164-165).
pub fn device_prompt(verification_uri: &str, user_code: &str) -> String {
    format!(
        "\n  MCP OAuth: open {verification_uri} on any device.\n  Code: {user_code}\n  Waiting for approval...\n"
    )
}

/// Extract the token-poll `error` value, swallowing non-JSON and
/// non-object bodies like the upstream `except (ValueError,
/// AttributeError)` arm (upstream lines 191-194).
pub fn extract_poll_error(body: &str) -> Option<String> {
    let data: Value = serde_json::from_str(body).ok()?;
    data.get("error")?.as_str().map(str::to_string)
}

/// True for the 2xx token-success arm (upstream line 183).
pub fn is_token_success_status(status: u16) -> bool {
    (200..300).contains(&status)
}

/// PARITY: `safe_error` mapping (upstream line 200):
/// `access_denied` / `expired_token` pass through, anything else
/// (including a missing error) renders as `HTTP <status>`.
pub fn poll_failure_message(status: u16, error: Option<&str>) -> String {
    let safe = match error {
        Some(e) if e == "access_denied" || e == "expired_token" => e.to_string(),
        _ => format!("HTTP {status}"),
    };
    format!("Device authorization failed: {safe}")
}

/// The non-2xx poll decision: keep waiting, slow down, or fail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollStep {
    Pending,
    SlowDown,
    Failed(String),
}

pub fn classify_poll(status: u16, error: Option<&str>) -> PollStep {
    match error {
        Some("authorization_pending") => PollStep::Pending,
        Some("slow_down") => PollStep::SlowDown,
        _ => PollStep::Failed(poll_failure_message(status, error)),
    }
}

/// Validated device-token grant (upstream lines 183-190).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceTokens {
    pub access_token: String,
    pub scope: Option<String>,
}

pub fn validate_device_token(
    data: &Value,
    default_scope: Option<&str>,
) -> Result<DeviceTokens, DeviceError> {
    let access_token = match data.get("access_token").and_then(|v| v.as_str()) {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => return Err(DeviceError::MissingAccessToken),
    };
    let scope = match data.get("scope") {
        None | Some(Value::Null) => default_scope.map(str::to_string),
        Some(Value::String(s)) => Some(s.clone()),
        _ => return Err(DeviceError::InvalidFields),
    };
    Ok(DeviceTokens {
        access_token,
        scope,
    })
}
