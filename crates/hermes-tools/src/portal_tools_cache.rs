//! Portal per-member tools cache, ported from
//! `tools/connectors/portal/tools_cache.py` @ a6d60ed (148 LOC).
//!
//! Upstream caches one connector's tools listing per (origin, member, slug)
//! on disk (`<HERMES_HOME>/cache/connectors/<origin_key>/<member_key>/<slug>.json`),
//! serves fresh entries without network, revalidates with `If-None-Match`,
//! degrades to stale on gateway failures, and deletes the file on
//! `GatewayUnavailable`. No-member tokens bypass the cache entirely.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - `_cached` uses `str()` coercion for `connector`/`toolkit_version`/`etag`
//!   and `float()` for `fetched_at`. This port requires JSON strings for the
//!   first three and a JSON number (or numeric string) for `fetched_at`;
//!   anything else is treated as corrupt (`None`). Cache files written by
//!   `_store` always satisfy the strict shape, so the only behavioral delta
//!   is a corrupt sidecar refetching instead of coercing.
//! - `float(True)` is `1.0` upstream; a JSON bool `fetched_at` is corrupt
//!   here (`None`). No writer emits a bool.
//! - `path.unlink(missing_ok=True)` ignores only missing files upstream.
//!   Here the delete is best-effort (all unlink errors ignored) so a
//!   read-only sidecar cannot mask the `GatewayUnavailable` the caller must
//!   see.
//! - `atomic_json_write` failures propagate as `ToolsCacheError::Io`.
//!   Upstream would raise the underlying `OSError`; same fail-closed shape.

use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

/// Fresh-cache lifetime: `TTL_SECONDS = 24 * 60 * 60` (upstream line 29).
pub const TTL_SECONDS: f64 = 86400.0;

/// Tool read/write risk class (`ConnectorTool.facet`, wire.py:16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolFacet {
    Read,
    Write,
    Destructive,
    Unclassified,
}

impl ToolFacet {
    /// Wire string (`"read"` / `"write"` / `"destructive"` / `"unclassified"`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Destructive => "destructive",
            Self::Unclassified => "unclassified",
        }
    }

    /// Upstream `_unknown_facet_is_unclassified` (wire.py:22-27): known
    /// strings map to themselves, any other string is `Unclassified`.
    /// Non-strings never reach here; the caller rejects them (strict).
    pub fn from_wire(s: &str) -> Self {
        match s {
            "read" => Self::Read,
            "write" => Self::Write,
            "destructive" => Self::Destructive,
            _ => Self::Unclassified,
        }
    }
}

/// One connector tool (`ConnectorTool`, wire.py:12-32).
#[derive(Debug, Clone, PartialEq)]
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

/// One connector's tools listing (`ConnectorToolsListing`, wire.py:35-39).
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectorToolsListing {
    pub connector: String,
    pub toolkit_version: String,
    pub etag: String,
    pub tools: Vec<ConnectorTool>,
}

/// Empty 304 answer (`NotModified`, client.py:46-48).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotModified;

/// `client.tools()` answer: a fresh listing or a 304 (`ConnectorToolsListing
/// | NotModified`, tools_cache.py:26).
#[derive(Debug, Clone, PartialEq)]
pub enum ToolsOutcome {
    Listing(ConnectorToolsListing),
    NotModified(NotModified),
}

/// Where a `ToolsRead` came from (`"cache"` / `"network"` / `"revalidated"`,
/// tools_cache.py:36).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolSource {
    Cache,
    Network,
    Revalidated,
}

impl ToolSource {
    /// Wire string matching the upstream literal.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Cache => "cache",
            Self::Network => "network",
            Self::Revalidated => "revalidated",
        }
    }
}

/// Cached-or-fresh tools read (`ToolsRead`, tools_cache.py:31-40).
#[derive(Debug, Clone, PartialEq)]
pub struct ToolsRead {
    pub connector: String,
    pub toolkit_version: String,
    pub etag: String,
    pub fetched_at: f64,
    pub source: ToolSource,
    pub stale: bool,
    pub tools: Vec<ConnectorTool>,
}

/// Failures `read_tools` and `ToolsClient::tools` report.
///
/// Variant names mirror the upstream exception classes
/// (`InvalidConnectorSlug`, `PortalToolsUnavailable`, `GatewayUnavailable`,
/// `GatewayAuthError`, `ToolGatewayError`); the carried fields are exactly
/// what `ToolGatewayError.__init__` sets (`message`, `code`, `status`,
/// `request_id`, `retryable`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ToolsCacheError {
    /// `InvalidConnectorSlug("connector must be a slug")`.
    #[error("{message}")]
    InvalidConnectorSlug { message: String },
    /// `PortalToolsUnavailable`, including the `INVALID_RESPONSE` arm.
    #[error("{message}")]
    PortalToolsUnavailable {
        message: String,
        code: String,
        status: Option<u16>,
        request_id: Option<String>,
        retryable: bool,
    },
    /// `GatewayUnavailable` (always re-raised; file deleted first).
    #[error("{message}")]
    GatewayUnavailable {
        message: String,
        code: String,
        status: Option<u16>,
        request_id: Option<String>,
        retryable: bool,
    },
    /// `GatewayAuthError` (always re-raised, file kept).
    #[error("{message}")]
    GatewayAuthError {
        message: String,
        code: String,
        status: Option<u16>,
        request_id: Option<String>,
        retryable: bool,
    },
    /// Generic `ToolGatewayError` (stale fallback when cached).
    #[error("{message}")]
    ToolGatewayError {
        message: String,
        code: String,
        status: Option<u16>,
        request_id: Option<String>,
        retryable: bool,
    },
    /// Filesystem failure writing the cache (`atomic_json_write` /
    /// `create_dir_all`; upstream would raise `OSError`).
    #[error("io error: {0}")]
    Io(String),
}

impl ToolsCacheError {
    /// `InvalidConnectorSlug("connector must be a slug")` (client.py:51-53).
    pub fn invalid_slug() -> Self {
        Self::InvalidConnectorSlug {
            message: "connector must be a slug".to_string(),
        }
    }

    /// `PortalToolsUnavailable("portal tools unavailable", code="INVALID_RESPONSE")`
    /// (tools_cache.py:109,138).
    pub fn invalid_response() -> Self {
        Self::PortalToolsUnavailable {
            message: "portal tools unavailable".to_string(),
            code: "INVALID_RESPONSE".to_string(),
            status: None,
            request_id: None,
            retryable: false,
        }
    }

    /// The constructor message (`str(exc)` upstream).
    pub fn message(&self) -> &str {
        match self {
            Self::InvalidConnectorSlug { message }
            | Self::PortalToolsUnavailable { message, .. }
            | Self::GatewayUnavailable { message, .. }
            | Self::GatewayAuthError { message, .. }
            | Self::ToolGatewayError { message, .. } => message,
            Self::Io(message) => message,
        }
    }

    /// The gateway code (`ToolGatewayError.code`); absent on slug/io errors.
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::PortalToolsUnavailable { code, .. }
            | Self::GatewayUnavailable { code, .. }
            | Self::GatewayAuthError { code, .. }
            | Self::ToolGatewayError { code, .. } => Some(code),
            Self::InvalidConnectorSlug { .. } | Self::Io(_) => None,
        }
    }
}

/// Upstream `ToolsClient` protocol (tools_cache.py:21-26).
pub trait ToolsClient {
    /// Portal origin (`https://...`, no trailing `/`).
    fn origin(&self) -> String;
    /// Bearer token from the authorized headers, if any.
    fn authorization_token(&self) -> Option<String>;
    /// `GET /api/v1/connectors/<slug>/tools`, `304` as `NotModified`.
    fn tools(
        &self,
        slug: &str,
        if_none_match: Option<&str>,
    ) -> Result<ToolsOutcome, ToolsCacheError>;
}

/// `validate_slug` (client.py:51-53, `_SLUG_RE = ^[a-z0-9][a-z0-9_-]*$`).
pub fn validate_slug(slug: &str) -> Result<(), ToolsCacheError> {
    let mut chars = slug.chars();
    let first = match chars.next() {
        Some(c) => c,
        None => return Err(ToolsCacheError::invalid_slug()),
    };
    if !matches!(first, 'a'..='z' | '0'..='9') {
        return Err(ToolsCacheError::invalid_slug());
    }
    for c in chars {
        if !matches!(c, 'a'..='z' | '0'..='9' | '_' | '-') {
            return Err(ToolsCacheError::invalid_slug());
        }
    }
    Ok(())
}

/// SHA-256 hex, first 16 chars (`hexdigest()[:16]`, tools_cache.py:57,61).
fn sha256_hex_16(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out[..16].to_string()
}

fn b64_value(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

/// Base64 (standard + urlsafe `-_`) decode for the JWT payload.
///
/// Upstream uses `base64.urlsafe_b64decode`; `binascii.Error`/`ValueError`
/// map to `None` (tools_cache.py:52).
fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    if bytes.len() % 4 != 0 {
        return None;
    }
    let mut pad = 0;
    while pad < bytes.len() && bytes[bytes.len() - 1 - pad] == b'=' {
        pad += 1;
    }
    if pad > 2 {
        return None;
    }
    for &b in &bytes[..bytes.len() - pad] {
        if b == b'=' {
            return None;
        }
        b64_value(b)?;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let mut sextets = [0u8; 4];
        for (i, &c) in chunk.iter().enumerate() {
            if c == b'=' {
                sextets[i] = 0;
            } else {
                sextets[i] = b64_value(c)?;
            }
        }
        out.push((sextets[0] << 2) | (sextets[1] >> 4));
        if chunk[2] != b'=' {
            out.push(((sextets[1] & 0x0f) << 4) | (sextets[2] >> 2));
        }
        if chunk[3] != b'=' {
            out.push(((sextets[2] & 0x03) << 6) | sextets[3]);
        }
    }
    Some(out)
}

/// `_member_key` (tools_cache.py:43-57): `sha256(sub)[:16]` for a JWT bearer,
/// else `None` (non-JWT, bad payload, missing/empty `sub`).
pub fn member_key(token: Option<&str>) -> Option<String> {
    let token = token?;
    let mut parts = token.split('.');
    let _header = parts.next()?;
    let payload = parts.next()?;
    let _sig = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let padded = match payload.len() % 4 {
        0 => payload.to_string(),
        r => format!("{payload}{}", "=".repeat(4 - r)),
    };
    let decoded = base64url_decode(&padded)?;
    let text = String::from_utf8(decoded).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let subject = value.as_object()?.get("sub")?.as_str()?;
    if subject.is_empty() {
        return None;
    }
    Some(sha256_hex_16(subject.as_bytes()))
}

/// `_cache_path` (tools_cache.py:60-62).
pub fn cache_path(origin: &str, member_key: &str, slug: &str) -> PathBuf {
    let origin_key = sha256_hex_16(origin.as_bytes());
    hermes_constants::get_hermes_home()
        .join("cache")
        .join("connectors")
        .join(origin_key)
        .join(member_key)
        .join(format!("{slug}.json"))
}

fn connector_tool_from_value(value: &Value) -> Option<ConnectorTool> {
    let obj = value.as_object()?;
    let slug = obj.get("slug")?.as_str()?.to_string();
    let name = obj.get("name")?.as_str()?.to_string();
    let description = obj.get("description")?.as_str()?.to_string();
    let facet = ToolFacet::from_wire(obj.get("facet")?.as_str()?);
    let hints: Vec<String> = obj
        .get("hints")?
        .as_array()?
        .iter()
        .map(|h| h.as_str().map(str::to_string))
        .collect::<Option<Vec<String>>>()?;
    let categories: Vec<String> = obj
        .get("categories")?
        .as_array()?
        .iter()
        .map(|c| c.as_str().map(|s| s.to_lowercase()))
        .collect::<Option<Vec<String>>>()?;
    let no_auth = obj
        .get("noAuth")
        .or_else(|| obj.get("no_auth"))?
        .as_bool()?;
    let deprecated = obj.get("deprecated")?.as_bool()?;
    Some(ConnectorTool {
        slug,
        name,
        description,
        facet,
        hints,
        categories,
        no_auth,
        deprecated,
    })
}

fn connector_tool_to_value(tool: &ConnectorTool) -> Value {
    serde_json::json!({
        "slug": tool.slug,
        "name": tool.name,
        "description": tool.description,
        "facet": tool.facet.as_str(),
        "hints": tool.hints,
        "categories": tool.categories,
        "noAuth": tool.no_auth,
        "deprecated": tool.deprecated,
    })
}

/// `_cached` (tools_cache.py:65-79): the JSON object at `path`, or `None`
/// when missing, unreadable, malformed, or failing strict validation.
pub fn cached(path: &Path) -> Option<ToolsRead> {
    let raw = hermes_utils::json::read_json_or_empty(path);
    let obj = raw.as_object()?;
    let tools_json = obj.get("tools")?.as_array()?;
    let mut tools = Vec::with_capacity(tools_json.len());
    for item in tools_json {
        tools.push(connector_tool_from_value(item)?);
    }
    let connector = obj.get("connector")?.as_str()?.to_string();
    let toolkit_version = obj.get("toolkit_version")?.as_str()?.to_string();
    let etag = obj.get("etag")?.as_str()?.to_string();
    let fetched_at = match obj.get("fetched_at")? {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.parse::<f64>().ok()?,
        _ => return None,
    };
    Some(ToolsRead {
        connector,
        toolkit_version,
        etag,
        fetched_at,
        source: ToolSource::Cache,
        stale: false,
        tools,
    })
}

/// `_store` (tools_cache.py:82-94): mkdir, atomic write, return the entry.
pub fn store(path: &Path, entry: &ToolsRead) -> Result<ToolsRead, ToolsCacheError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| ToolsCacheError::Io(e.to_string()))?;
    }
    let tools: Vec<Value> = entry.tools.iter().map(connector_tool_to_value).collect();
    let data = serde_json::json!({
        "etag": entry.etag,
        "toolkit_version": entry.toolkit_version,
        "connector": entry.connector,
        "tools": tools,
        "fetched_at": entry.fetched_at,
    });
    hermes_utils::atomic::atomic_json_write(path, &data, 2, None, false)
        .map_err(|e| ToolsCacheError::Io(e.to_string()))?;
    Ok(entry.clone())
}

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// `read_tools` (tools_cache.py:97-148) with the process clock.
pub fn read_tools(
    slug: &str,
    client: &dyn ToolsClient,
    refresh: bool,
) -> Result<ToolsRead, ToolsCacheError> {
    read_tools_at(slug, client, refresh, now_secs())
}

/// `read_tools` with an explicit clock (the `now` seam, tools_cache.py:102).
pub fn read_tools_at(
    slug: &str,
    client: &dyn ToolsClient,
    refresh: bool,
    now: f64,
) -> Result<ToolsRead, ToolsCacheError> {
    validate_slug(slug)?;
    let key = member_key(client.authorization_token().as_deref());
    let Some(key) = key else {
        match client.tools(slug, None)? {
            ToolsOutcome::NotModified(_) => return Err(ToolsCacheError::invalid_response()),
            ToolsOutcome::Listing(listing) => {
                return Ok(ToolsRead {
                    connector: listing.connector,
                    toolkit_version: listing.toolkit_version,
                    etag: listing.etag,
                    fetched_at: now,
                    source: ToolSource::Network,
                    stale: false,
                    tools: listing.tools,
                });
            }
        }
    };
    let path = cache_path(&client.origin(), &key, slug);
    let hit = cached(&path);
    if let Some(ref entry) = hit {
        let age = now - entry.fetched_at;
        if !refresh && age >= 0.0 && age < TTL_SECONDS {
            return Ok(entry.clone());
        }
    }
    let if_none = hit.as_ref().map(|entry| entry.etag.as_str());
    match client.tools(slug, if_none) {
        Err(err) => {
            if matches!(err, ToolsCacheError::GatewayUnavailable { .. }) {
                let _ = std::fs::remove_file(&path);
                return Err(err);
            }
            if matches!(err, ToolsCacheError::GatewayAuthError { .. }) {
                return Err(err);
            }
            if matches!(
                err,
                ToolsCacheError::PortalToolsUnavailable { .. }
                    | ToolsCacheError::ToolGatewayError { .. }
            ) {
                if let Some(entry) = hit {
                    let mut stale = entry;
                    stale.stale = true;
                    return Ok(stale);
                }
                return Err(err);
            }
            Err(err)
        }
        Ok(ToolsOutcome::NotModified(_)) => {
            if let Some(entry) = hit {
                let revalidated = ToolsRead {
                    connector: entry.connector,
                    toolkit_version: entry.toolkit_version,
                    etag: entry.etag,
                    fetched_at: now,
                    source: ToolSource::Revalidated,
                    stale: false,
                    tools: entry.tools,
                };
                store(&path, &revalidated)?;
                Ok(revalidated)
            } else {
                Err(ToolsCacheError::invalid_response())
            }
        }
        Ok(ToolsOutcome::Listing(listing)) => {
            let fresh = ToolsRead {
                connector: listing.connector,
                toolkit_version: listing.toolkit_version,
                etag: listing.etag,
                fetched_at: now,
                source: ToolSource::Network,
                stale: false,
                tools: listing.tools,
            };
            store(&path, &fresh)?;
            Ok(fresh)
        }
    }
}
