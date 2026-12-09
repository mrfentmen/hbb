//! OAuth-gated remote MCP connection diagnosis.
//!
//! PARITY: `optional-skills/mcp/mcp-oauth-remote-gateway/scripts/diagnose-oauth-mcp.py`
//! @ a6d60ed (whole module, 178 lines). Upstream has no dedicated test file
//! (missing-test gap); cases here derive from the upstream code as oracle.
//!
//! The script decides which recovery branch applies WITHOUT mutating disk by
//! default: smoke-test the stored `access_token` against the MCP endpoint
//! (`initialize`), then on 401 attempt a refresh and smoke-test the new token.
//! Branches: `TOKEN_OK`, `REFRESH_FIXED`, `SESSION_REVOKED`, `REFRESH_DEAD`,
//! `UNKNOWN`, plus two `FATAL` exits (no URL, undiscoverable token endpoint).
//! Never prints secret values — only lengths, scope, expiry, and HTTP status.
//!
//! TRANSLATION NOTES: `urllib` exchanges become the workspace `reqwest`
//! blocking client (same timeouts: 30s POST, 20s discovery GET, same
//! `python-httpx/0.27` User-Agent); `hermes_constants.get_hermes_home`
//! becomes [`hermes_constants::home::get_hermes_home`]; the atomic
//! `tmp + chmod 0600 + os.replace` write is preserved byte-for-byte in
//! [`write_token_atomic`]. Refresh merging preserves unknown token-file keys
//! exactly like upstream's `dict(tok)` update.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

/// User-Agent sent on every request (upstream line 30: many providers block
/// the default urllib UA).
pub const USER_AGENT: &str = "python-httpx/0.27";

/// MCP `initialize` protocol version (upstream line 73).
pub const MCP_PROTOCOL_VERSION: &str = "2025-06-18";

/// Diagnosis client identity sent in the `initialize` params.
pub const DIAG_CLIENT_NAME: &str = "hermes-diag";

/// POST timeout in seconds (upstream `_post` default).
pub const POST_TIMEOUT_SECS: u64 = 30;

/// Discovery GET timeout in seconds (upstream `_get_json` default).
pub const DISCOVERY_TIMEOUT_SECS: u64 = 20;

/// How many body bytes the `initialize` verdict inspects (upstream `[:400]`).
pub const INIT_SNIFF_LEN: usize = 400;

/// Recovery branch decided by the diagnosis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Branch {
    /// Stored token works; "not connected" is the circuit breaker — restart
    /// the gateway.
    TokenOk,
    /// Refresh minted a working token; persist (`--write`) then restart.
    RefreshFixed,
    /// Refresh succeeds but the new token still gets -32002 "Session
    /// expired" — full interactive re-auth required, refresh loop won't help.
    SessionRevoked,
    /// Refresh grant rejected (or no refresh token) — full re-auth or a
    /// static API key.
    RefreshDead,
    /// New token failed for a non-session reason (upstream prints the
    /// capped snippet; callers keep it, never secrets).
    Unknown,
}

impl Branch {
    /// Upstream `BRANCH=` label.
    pub fn label(&self) -> &'static str {
        match self {
            Self::TokenOk => "TOKEN_OK",
            Self::RefreshFixed => "REFRESH_FIXED",
            Self::SessionRevoked => "SESSION_REVOKED",
            Self::RefreshDead => "REFRESH_DEAD",
            Self::Unknown => "UNKNOWN",
        }
    }
}

/// Fatal exits (upstream `print FATAL + sys.exit(2)`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DiagnoseError {
    /// No `--mcp-url` and no `resource` in the token file.
    #[error("FATAL: no --mcp-url and no `resource` in token file")]
    NoMcpUrl,
    /// `.well-known` discovery failed and no `--token-endpoint` was passed.
    #[error("FATAL: cannot discover token_endpoint; pass --token-endpoint")]
    NoTokenEndpoint,
    /// Token file unreadable/invalid. Carries the path, never the secret.
    #[error("cannot read token file {0}")]
    TokenFile(String),
    /// Client file unreadable/invalid. Carries the path, never the secret.
    #[error("cannot read client file {0}")]
    ClientFile(String),
    /// Stored token entry lacks `access_token`.
    #[error("token file has no access_token")]
    NoAccessToken,
    /// Refresh response has no `access_token`.
    #[error("refresh response has no access_token")]
    NoRefreshedToken,
    /// Transport failure. Message is redacted (status only, never tokens).
    #[error("http failed: {0}")]
    Http(String),
}

/// Success fields of a refresh grant (upstream lines 144-147).
#[derive(Debug, Clone, PartialEq)]
pub struct RefreshSuccess {
    pub access_token_len: usize,
    pub scope: Option<String>,
    pub expires_in: Option<f64>,
    pub rotated_refresh: bool,
}

/// Resolve `$HERMES_HOME` via the profile-safe resolver (upstream
/// `_hermes_home`, lines 33-39).
pub fn resolve_hermes_home() -> PathBuf {
    hermes_constants::home::get_hermes_home()
}

/// `$HERMES_HOME/mcp-tokens` (upstream `_tokens_dir`).
pub fn tokens_dir() -> PathBuf {
    resolve_hermes_home().join("mcp-tokens")
}

/// `$HERMES_HOME/mcp-tokens/<server>.json`.
pub fn token_path(server: &str) -> PathBuf {
    tokens_dir().join(format!("{server}.json"))
}

/// `$HERMES_HOME/mcp-tokens/<server>.client.json`.
pub fn client_path(server: &str) -> PathBuf {
    tokens_dir().join(format!("{server}.client.json"))
}

/// Effective MCP URL: `--mcp-url` wins, else the token's `resource`
/// (upstream line 102). `None`/empty when neither exists (FATAL upstream).
pub fn resolve_mcp_url(
    mcp_url_override: Option<&str>,
    token_resource: Option<&str>,
) -> Option<String> {
    match mcp_url_override {
        Some(u) if !u.is_empty() => Some(u.to_string()),
        _ => token_resource
            .filter(|r| !r.is_empty())
            .map(str::to_string),
    }
}

/// `resource` sent with the refresh grant: token's `resource` or the MCP URL
/// (upstream line 105).
pub fn resource_for_refresh(token_resource: Option<&str>, mcp_url: &str) -> String {
    match token_resource {
        Some(r) if !r.is_empty() => r.to_string(),
        _ => mcp_url.to_string(),
    }
}

/// Authorization-server metadata URL from the MCP URL host root
/// (upstream lines 125-127). Returns `None` on malformed input.
pub fn discovery_url(mcp_url: &str) -> Option<String> {
    let (scheme, rest) = mcp_url.split_once("://")?;
    if scheme.is_empty() || rest.is_empty() {
        return None;
    }
    let host = rest.split('/').next().filter(|h| !h.is_empty())?;
    Some(format!("{scheme}://{host}/.well-known/oauth-authorization-server"))
}

/// Extract `token_endpoint` from a `.well-known` metadata document.
pub fn parse_token_endpoint(metadata: &Value) -> Option<String> {
    metadata
        .get("token_endpoint")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Exact `initialize` request body (upstream lines 70-74).
pub fn initialize_body() -> Value {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": DIAG_CLIENT_NAME, "version": "1.0"},
        },
    })
}

/// First 400 bytes of a response body, lossy-decoded (upstream `[:400]`).
pub fn body_prefix(body: &[u8]) -> String {
    let end = INIT_SNIFF_LEN.min(body.len());
    String::from_utf8_lossy(&body[..end]).into_owned()
}

/// Upstream `_mcp_initialize` verdict: `ok` is `status == 200` with
/// `serverInfo` or `"result"` in the sniffed text.
pub fn is_initialize_ok(status: u16, sniffed: &str) -> bool {
    status == 200 && (sniffed.contains("serverInfo") || sniffed.contains("\"result\""))
}

/// Upstream `expired` flag: `-32002` or `Session expired` in the body, or
/// `invalid_token` in `WWW-Authenticate`.
pub fn is_session_expired(sniffed: &str, www_authenticate: Option<&str>) -> bool {
    sniffed.contains("-32002")
        || sniffed.contains("Session expired")
        || www_authenticate.is_some_and(|h| h.contains("invalid_token"))
}

/// Classify one `initialize` exchange (status + headers + raw body).
pub fn classify_initialize(
    status: u16,
    www_authenticate: Option<&str>,
    body: &[u8],
) -> (bool, bool) {
    let sniffed = body_prefix(body);
    (
        is_initialize_ok(status, &sniffed),
        is_session_expired(&sniffed, www_authenticate),
    )
}

/// Refresh-grant form fields (upstream lines 136-137).
pub fn refresh_form_fields() -> [&'static str; 4] {
    ["grant_type", "refresh_token", "client_id", "resource"]
}

/// Parse a 200 refresh response into [`RefreshSuccess`].
pub fn parse_refresh_response(body: &[u8]) -> Result<(RefreshSuccess, Value), DiagnoseError> {
    let json: Value =
        serde_json::from_slice(body).map_err(|_| DiagnoseError::NoRefreshedToken)?;
    let access_token = json
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(DiagnoseError::NoRefreshedToken)?;
    Ok((
        RefreshSuccess {
            access_token_len: access_token.len(),
            scope: json
                .get("scope")
                .and_then(Value::as_str)
                .map(str::to_string),
            expires_in: json.get("expires_in").and_then(Value::as_f64),
            rotated_refresh: json
                .get("refresh_token")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty()),
        },
        json,
    ))
}

/// Minutes until `expires_at`, rounded like upstream line 110
/// (`round((exp - now)/60)`).
pub fn minutes_until_expiry(expires_at: f64, now_unix: f64) -> i64 {
    ((expires_at - now_unix) / 60.0).round() as i64
}

/// Merge a working refresh into the stored token file value, preserving
/// unknown keys (upstream lines 154-160: `dict(tok)` update).
pub fn merge_refreshed_token(stored: &Value, refresh_json: &Value, now_unix: f64) -> Value {
    let mut new = stored.clone();
    let empty = serde_json::Map::new();
    let stored_obj = stored.as_object().unwrap_or(&empty);
    if let Some(map) = new.as_object_mut() {
        if let Some(at) = refresh_json.get("access_token").and_then(Value::as_str) {
            map.insert("access_token".to_string(), Value::from(at));
        }
        let token_type = refresh_json
            .get("token_type")
            .and_then(Value::as_str)
            .unwrap_or("Bearer");
        map.insert("token_type".to_string(), Value::from(token_type));
        let expires_in = refresh_json
            .get("expires_in")
            .cloned()
            .or_else(|| stored_obj.get("expires_in").cloned());
        if let Some(v) = expires_in {
            map.insert("expires_in".to_string(), v);
        }
        let scope = refresh_json
            .get("scope")
            .cloned()
            .or_else(|| stored_obj.get("scope").cloned());
        if let Some(v) = scope {
            map.insert("scope".to_string(), v);
        }
        let expires_in_secs = refresh_json
            .get("expires_in")
            .and_then(Value::as_f64)
            .unwrap_or(3600.0);
        map.insert(
            "expires_at".to_string(),
            Value::from(now_unix + expires_in_secs),
        );
        if let Some(rt) = refresh_json
            .get("refresh_token")
            .and_then(Value::as_str)
        {
            map.insert("refresh_token".to_string(), Value::from(rt));
        }
    }
    new
}

/// Atomic persist of a refreshed token file: `tmp` + `0600` + rename
/// (upstream lines 161-164).
pub fn write_token_atomic(token_file: &std::path::Path, value: &Value) -> std::io::Result<()> {
    let tmp = token_file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(value).unwrap_or_default())?;
    #[cfg(unix)]
    std::fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    std::fs::rename(&tmp, token_file)?;
    Ok(())
}

/// Read a token/client JSON file. Error carries the path, never secrets.
pub fn read_json_file(path: &std::path::Path, is_token: bool) -> Result<Value, DiagnoseError> {
    let raw = std::fs::read(path).map_err(|_| {
        let name = path.to_string_lossy().into_owned();
        if is_token {
            DiagnoseError::TokenFile(name)
        } else {
            DiagnoseError::ClientFile(name)
        }
    })?;
    serde_json::from_slice(&raw).map_err(|_| {
        let name = path.to_string_lossy().into_owned();
        if is_token {
            DiagnoseError::TokenFile(name)
        } else {
            DiagnoseError::ClientFile(name)
        }
    })
}

/// Stored-token `access_token` (upstream line 114 indexes it directly).
pub fn stored_access_token(token_json: &Value) -> Result<&str, DiagnoseError> {
    token_json
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(DiagnoseError::NoAccessToken)
}

/// Stored `refresh_token`, if any (upstream line 120 branches on it).
pub fn stored_refresh_token(token_json: &Value) -> Option<String> {
    token_json
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Decide the branch from the stored-token verdict, the refresh outcome, and
/// the new-token verdict — the upstream `main` control flow (lines 113-174)
/// without I/O.
pub fn decide_branch(
    stored_ok: bool,
    refresh_token_present: bool,
    refresh_http_status: Option<u16>,
    new_token_ok: Option<bool>,
    new_token_expired: Option<bool>,
) -> Branch {
    if stored_ok {
        return Branch::TokenOk;
    }
    if !refresh_token_present {
        return Branch::RefreshDead;
    }
    if refresh_http_status != Some(200) {
        return Branch::RefreshDead;
    }
    match (new_token_ok, new_token_expired) {
        (Some(true), _) => Branch::RefreshFixed,
        (_, Some(true)) => Branch::SessionRevoked,
        _ => Branch::Unknown,
    }
}

/// Real `initialize` smoke-test over the workspace blocking client.
/// Returns `(ok, expired, status, sniffed)`. Errors carry status text only.
pub fn mcp_initialize(
    mcp_url: &str,
    access_token: &str,
) -> Result<(bool, bool, u16, String), DiagnoseError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(POST_TIMEOUT_SECS))
        .build()
        .map_err(|e| DiagnoseError::Http(redact_error(&e.to_string())))?;
    let body = initialize_body().to_string();
    let resp = client
        .post(mcp_url)
        .header("Authorization", format!("Bearer {access_token}"))
        .header("Accept", "application/json, text/event-stream")
        .header("Content-Type", "application/json")
        .header("MCP-Protocol-Version", MCP_PROTOCOL_VERSION)
        .header("User-Agent", USER_AGENT)
        .body(body)
        .send()
        .map_err(|e| DiagnoseError::Http(map_transport(&e)))?;
    let status = resp.status().as_u16();
    let www_auth = resp
        .headers()
        .get("www-authenticate")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let bytes = resp
        .bytes()
        .map_err(|e| DiagnoseError::Http(redact_error(&e.to_string())))?;
    let (ok, expired) = classify_initialize(status, www_auth.as_deref(), &bytes);
    Ok((ok, expired, status, body_prefix(&bytes)))
}

/// Real refresh-grant POST. Returns the raw body on HTTP 200, else the
/// status plus a capped, secret-free snippet (upstream `[:200]`).
pub fn post_refresh(
    token_endpoint: &str,
    refresh_token: &str,
    client_id: &str,
    resource: &str,
) -> Result<Vec<u8>, (u16, String)> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(POST_TIMEOUT_SECS))
        .build()
        .map_err(|e| (0, redact_error(&e.to_string())))?;
    let params = [
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("client_id", client_id),
        ("resource", resource),
    ];
    let resp = client
        .post(token_endpoint)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("User-Agent", USER_AGENT)
        .form(&params)
        .send()
        .map_err(|e| (0, map_transport(&e)))?;
    let status = resp.status().as_u16();
    let bytes = resp
        .bytes()
        .map_err(|e| (status, redact_error(&e.to_string())))?;
    if status != 200 {
        let snippet: String = String::from_utf8_lossy(&bytes[..200.min(bytes.len())]).into_owned();
        return Err((status, snippet));
    }
    Ok(bytes.to_vec())
}

/// Real `.well-known` discovery GET. Returns the raw metadata JSON.
pub fn discover_metadata(mcp_url: &str) -> Result<Value, DiagnoseError> {
    let url = discovery_url(mcp_url).ok_or(DiagnoseError::NoTokenEndpoint)?;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(DISCOVERY_TIMEOUT_SECS))
        .build()
        .map_err(|e| DiagnoseError::Http(redact_error(&e.to_string())))?;
    let resp = client
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .send()
        .map_err(|e| DiagnoseError::Http(map_transport(&e)))?;
    let bytes = resp
        .bytes()
        .map_err(|e| DiagnoseError::Http(redact_error(&e.to_string())))?;
    serde_json::from_slice(&bytes).map_err(|_| DiagnoseError::NoTokenEndpoint)
}

fn map_transport(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        return "request timed out".to_string();
    }
    if err.is_connect() {
        return "connection failed".to_string();
    }
    redact_error(&err.to_string())
}

/// Strip any echoed URL/query (which may carry secrets); keep 200 chars.
fn redact_error(message: &str) -> String {
    let first = message.lines().next().unwrap_or("request failed");
    let cut = match first.find("http") {
        Some(i) => first[..i].trim_end().to_string(),
        None => first.to_string(),
    };
    let cut = cut.trim();
    if cut.is_empty() {
        return "request failed".to_string();
    }
    cut.chars().take(200).collect()
}
