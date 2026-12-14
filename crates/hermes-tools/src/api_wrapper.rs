//! FastMCP REST API wrapper starter template.
//!
//! PARITY: `optional-skills/mcp/fastmcp/templates/api_wrapper.py` @ a6d60ed
//! (54 LOC, status missing).
//!
//! Upstream is a runnable FastMCP server template: env-driven config
//! (`API_BASE_URL`, `API_TOKEN`, `API_TIMEOUT_SECONDS`), one shared
//! `_request` helper (`httpx.Client` per call, `raise_for_status`, return
//! `response.json()`), and three tools (`health_check`, `get_resource`,
//! `search_resources`). Upstream ships no dedicated test; the observable
//! contract is the template plus the "API Wrapper Pattern" section of
//! `optional-skills/mcp/fastmcp/SKILL.md` and the `__SERVER_NAME__`
//! substitution in `scripts/scaffold_fastmcp.py`.
//!
//! DIVERGENCE: HTTP execution stays with the caller's client (upstream uses
//! `httpx`). This module owns everything needed to make the identical call —
//! config parsing, URL joining, headers, request specs, and the tool result
//! envelopes — and is transport-free so it stays testable without a network.

use serde_json::{Value, json};

/// Placeholder the scaffold script replaces with the real server name.
pub const SERVER_NAME_PLACEHOLDER: &str = "__SERVER_NAME__";
/// Fallback when `API_BASE_URL` is unset.
pub const DEFAULT_API_BASE_URL: &str = "https://api.example.com";
/// Fallback when `API_TIMEOUT_SECONDS` is unset.
pub const DEFAULT_TIMEOUT_SECS: f64 = 20.0;

pub const ENV_BASE_URL: &str = "API_BASE_URL";
pub const ENV_API_TOKEN: &str = "API_TOKEN";
pub const ENV_TIMEOUT_SECS: &str = "API_TIMEOUT_SECONDS";

/// Tool names in template order.
pub const TOOL_NAMES: &[&str] = &["health_check", "get_resource", "search_resources"];

/// Upstream `float(os.getenv(...))` failure: the raw value is not a number.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiWrapperError {
    #[error("invalid API_TIMEOUT_SECONDS '{0}': not a number")]
    InvalidTimeout(String),
}

/// Env-driven config mirroring the three module-level upstream assignments.
#[derive(Debug, Clone, PartialEq)]
pub struct ApiWrapperConfig {
    pub base_url: String,
    pub api_token: Option<String>,
    pub timeout_secs: f64,
}

impl Default for ApiWrapperConfig {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_API_BASE_URL.to_string(),
            api_token: None,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        }
    }
}

impl ApiWrapperConfig {
    /// Pure constructor behind [`ApiWrapperConfig::from_env`]; `None` means
    /// the env var is unset and the upstream default applies.
    pub fn from_map(
        base_url: Option<&str>,
        api_token: Option<&str>,
        timeout_raw: Option<&str>,
    ) -> Result<Self, ApiWrapperError> {
        Ok(Self {
            base_url: base_url.unwrap_or(DEFAULT_API_BASE_URL).to_string(),
            api_token: api_token.map(str::to_string),
            timeout_secs: parse_timeout(timeout_raw.unwrap_or("20"))?,
        })
    }

    /// Read `API_BASE_URL` / `API_TOKEN` / `API_TIMEOUT_SECONDS` from the
    /// process environment, exactly as the template does at import time.
    pub fn from_env() -> Result<Self, ApiWrapperError> {
        let base = std::env::var(ENV_BASE_URL).ok();
        let token = std::env::var(ENV_API_TOKEN).ok();
        let timeout = std::env::var(ENV_TIMEOUT_SECS).ok();
        Self::from_map(base.as_deref(), token.as_deref(), timeout.as_deref())
    }
}

/// Mirror `float(...)`: leading/trailing whitespace is accepted, anything
/// else is a typed error.
pub fn parse_timeout(raw: &str) -> Result<f64, ApiWrapperError> {
    raw.trim()
        .parse::<f64>()
        .map_err(|_| ApiWrapperError::InvalidTimeout(raw.to_string()))
}

/// Mirror `_headers()`: always `Accept: application/json`, plus
/// `Authorization: Bearer <token>` when a non-empty token is configured.
pub fn headers(config: &ApiWrapperConfig) -> Vec<(String, String)> {
    let mut out = vec![("Accept".to_string(), "application/json".to_string())];
    if let Some(token) = config.api_token.as_deref().filter(|t| !t.is_empty()) {
        out.push(("Authorization".to_string(), format!("Bearer {token}")));
    }
    out
}

/// Mirror `f"{API_BASE_URL.rstrip('/')}/{path.lstrip('/')}"`.
pub fn join_url(base_url: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base_url.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

/// Everything `_request` needs besides the headers: method, joined URL, and
/// query pairs (upstream passes `params` through to `httpx` unencoded here).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestSpec {
    pub method: String,
    pub url: String,
    pub params: Vec<(String, String)>,
}

pub fn build_request(
    method: &str,
    config: &ApiWrapperConfig,
    path: &str,
    params: Vec<(String, String)>,
) -> RequestSpec {
    RequestSpec {
        method: method.to_string(),
        url: join_url(&config.base_url, path),
        params,
    }
}

/// `GET /health`.
pub fn health_check_spec(config: &ApiWrapperConfig) -> RequestSpec {
    build_request("GET", config, "/health", Vec::new())
}

/// `{"base_url": ..., "result": <upstream JSON>}`.
pub fn health_check_envelope(config: &ApiWrapperConfig, payload: Value) -> Value {
    json!({"base_url": config.base_url, "result": payload})
}

/// `GET /resources/{resource_id}` (no quoting, exactly like the template).
pub fn get_resource_path(resource_id: &str) -> String {
    format!("/resources/{resource_id}")
}

pub fn get_resource_spec(config: &ApiWrapperConfig, resource_id: &str) -> RequestSpec {
    build_request("GET", config, &get_resource_path(resource_id), Vec::new())
}

/// `{"resource_id": ..., "data": <upstream JSON>}`.
pub fn get_resource_envelope(resource_id: &str, payload: Value) -> Value {
    json!({"resource_id": resource_id, "data": payload})
}

/// `GET /resources?q=<query>&limit=<limit>` (default `limit` is 10 upstream).
pub fn search_resources_spec(
    config: &ApiWrapperConfig,
    query: &str,
    limit: i64,
) -> RequestSpec {
    build_request(
        "GET",
        config,
        "/resources",
        vec![
            ("q".to_string(), query.to_string()),
            ("limit".to_string(), limit.to_string()),
        ],
    )
}

/// `{"query": ..., "limit": ..., "results": <upstream JSON>}`.
pub fn search_resources_envelope(query: &str, limit: i64, payload: Value) -> Value {
    json!({"query": query, "limit": limit, "results": payload})
}

/// The template's user-facing descriptions (its `@mcp.tool` docstrings).
pub fn tool_description(name: &str) -> Option<&'static str> {
    match name {
        "health_check" => Some("Check whether the upstream API is reachable."),
        "get_resource" => Some("Fetch one resource by ID from the upstream API."),
        "search_resources" => Some("Search upstream resources by query string."),
        _ => None,
    }
}

/// Mirror `scaffold_fastmcp.render_template` for this template: substitute
/// every `__SERVER_NAME__` occurrence with the real server name.
pub fn render_template(template_source: &str, server_name: &str) -> String {
    template_source.replace(SERVER_NAME_PLACEHOLDER, server_name)
}
