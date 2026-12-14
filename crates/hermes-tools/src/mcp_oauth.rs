//! MCP OAuth loopback/CIMD helpers, ported from `tools/mcp/oauth.py` @ a6d60ed.
//!
//! SHIM: upstream `tools/mcp_oauth.py` (34 LOC) is a generated shim —
//! `"""tools.mcp_oauth moved to tools.mcp.oauth."""` — forwarding every
//! attribute to `tools.mcp.oauth`. This module ports the portable pure core
//! of that target: filename/redirect/user-agent/timeout/CIMD/Figmas/humanized
//! registration errors. Network/SDK halves (provider build, callback server,
//! refresh fence I/O, dashboard bridge) stay with `mcp_client` /
//! `mcp_dashboard_oauth`; the SDK import itself is out of scope here.
//!
//! DIVERGENCES: YAML string→float coercion for timeouts lives in the config
//! loader, so [`login_connect_timeout`] takes `f64`s; the
//! `_DISCOVERY_CONTEXT_LEAD` passthrough in `humanize_*` lives in
//! `tools.mcp.oauth_provider`, so callers filter that prefix first.

use std::fmt;

/// `tools/mcp_oauth.py` shim target.
pub const SHIM_TARGET: &str = "tools.mcp.oauth";

/// Published Client ID Metadata Document URL (oauth.py:993).
pub const CIMD_CLIENT_METADATA_URL: &str =
    "https://nousresearch.github.io/hermes-agent/docs/oauth/client-metadata.json";

/// Loopback ports declared in that document (oauth.py:996).
pub const CIMD_PORTS: &[u16] = &[27890, 27891, 27892, 27893, 27894];

/// Hostnames the document declares (oauth.py:997).
pub const CIMD_REDIRECT_HOSTS: &[&str] = &["127.0.0.1", "localhost"];

/// Figma DCR allowlist workaround (oauth.py:1150-1151).
pub const FIGMA_DCR_CLIENT_NAME: &str = "Claude Code";
pub const FIGMA_DEFAULT_SCOPE: &str = "mcp:connect";

/// Refresh-fence bound (oauth.py:57).
pub const REFRESH_FENCE_TIMEOUT_SECONDS: f64 = 60.0;

/// Paste-prompt sentinel that exits OAuth without auth (oauth.py:221).
pub const USER_SKIPPED_SENTINEL: &str = "__hermes_user_skipped__";

/// Raised when OAuth needs a browser but no interactive session exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthNonInteractiveError(pub String);

impl fmt::Display for OAuthNonInteractiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for OAuthNonInteractiveError {}

/// The refresh fence could not be acquired; caller must FAIL CLOSED.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshFenceTimeout(pub String);

impl fmt::Display for RefreshFenceTimeout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RefreshFenceTimeout {}

/// Sibling fence path for a token file (oauth.py:76-77).
pub fn refresh_lock_path(token_file: &str) -> String {
    format!("{token_file}.refresh.lock")
}

/// Sanitize a server name for use as a token filename (oauth.py:231-233):
/// non-`[A-Za-z0-9_-]` → `_`, strip surrounding `_`, truncate to 128,
/// `"default"` when empty.
pub fn safe_filename(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_');
    let mut short: String = trimmed.chars().take(128).collect();
    if short.is_empty() {
        short.push_str("default");
    }
    short
}

/// Paste-prompt words that exit OAuth without auth (oauth.py:220).
pub fn is_skip_token(word: &str) -> bool {
    matches!(
        word.trim().to_ascii_lowercase().as_str(),
        "skip" | "cancel" | "s" | "n" | "no" | "q" | "quit"
    )
}

/// `code/state/error/iss` from a redirect query string (oauth.py:670-674).
/// `parse_qs` semantics: blank values read as missing, first value wins,
/// `+` → space, `%XX` decoded.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RedirectQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
    pub iss: Option<String>,
}

pub fn parse_redirect_query(query: &str) -> RedirectQuery {
    let query = query.strip_prefix('?').unwrap_or(query);
    let mut out = RedirectQuery::default();
    for pair in query.split('&') {
        let Some((raw_k, raw_v)) = pair.split_once('=') else {
            continue;
        };
        if raw_v.is_empty() {
            continue;
        }
        let v = percent_decode(raw_v);
        match raw_k {
            "code" if out.code.is_none() => out.code = Some(v),
            "state" if out.state.is_none() => out.state = Some(v),
            "error" if out.error.is_none() => out.error = Some(v),
            "iss" if out.iss.is_none() => out.iss = Some(v),
            _ => {}
        }
    }
    out
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Configured `redirect_uri` (proxy) or `http://<host>:<port>/callback`
/// (oauth.py:1141-1145).
pub fn resolve_redirect_uri(
    configured_uri: Option<&str>,
    redirect_host: Option<&str>,
    port: u16,
) -> String {
    if let Some(uri) = configured_uri {
        return uri.to_string();
    }
    format!(
        "http://{}:{port}/callback",
        redirect_host.unwrap_or("127.0.0.1")
    )
}

/// Configured `oauth.user_agent` for token-endpoint requests, else `None`
/// (oauth.py:1081-1086).
pub fn token_request_user_agent(user_agent: Option<&str>) -> Option<String> {
    match user_agent {
        Some(ua) => {
            let trimmed = ua.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        None => None,
    }
}

fn seconds_or(value: Option<f64>, default: f64) -> f64 {
    match value {
        Some(v) if v.is_finite() => v.max(0.0),
        _ => default,
    }
}

/// Connect bound for an interactive OAuth login probe (oauth.py:1089-1101):
/// `max(connect_timeout, oauth.timeout + 15)`, oauth default 300 s.
pub fn login_connect_timeout(
    connect_timeout_secs: Option<f64>,
    oauth_timeout_secs: Option<f64>,
) -> f64 {
    seconds_or(connect_timeout_secs, 0.0)
        .max(seconds_or(oauth_timeout_secs, 300.0) + 15.0)
}

/// True when `url` is usable as a CIMD `client_id` (oauth.py:1000-1012):
/// https, non-root path, no userinfo/fragment/dot-segments. The SDK's own
/// https + non-root check is folded in (SDK absent here by design).
pub fn is_valid_cimd_url(url: &str) -> bool {
    let rest = match url.strip_prefix("https://") {
        Some(rest) => rest,
        None => return false,
    };
    if rest.contains('#') {
        return false;
    }
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => return false,
    };
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    if path.is_empty() || path == "/" {
        return false;
    }
    !path.split('/').any(|seg| seg == "." || seg == "..")
}

fn url_host_lower(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    rest.split('/').next().unwrap_or("").to_ascii_lowercase()
}

fn host_matches(host: &str, domain: &str) -> bool {
    let host = host.trim().trim_end_matches('.');
    host == domain || host.ends_with(&format!(".{domain}"))
}

/// True when this MCP server is Figma's hosted remote endpoint
/// (oauth.py:1154-1161).
pub fn is_figma_remote_mcp(
    server_name: Option<&str>,
    server_url: Option<&str>,
) -> bool {
    let url = server_url.unwrap_or("").to_ascii_lowercase();
    let host = url_host_lower(&url);
    if host_matches(&host, "mcp.figma.com")
        || (host_matches(&host, "figma.com") && url.contains("/mcp"))
    {
        return true;
    }
    let name_figma = server_name
        .unwrap_or("")
        .to_ascii_lowercase()
        .contains("figma");
    name_figma && (url.is_empty() || url_host_lower(&url).contains("figma"))
}

/// Turn a DCR 403/Forbidden or 404 into a next step; `None` otherwise
/// (oauth.py:1255-1290). The `_DISCOVERY_CONTEXT_LEAD` arm lives in
/// `tools.mcp.oauth_provider`: filter that prefix before calling.
pub fn humanize_oauth_registration_error(
    server_name: &str,
    err: &str,
    server_url: Option<&str>,
) -> Option<String> {
    let lowered = err.to_ascii_lowercase();
    if lowered.contains("404")
        && (lowered.contains("not found") || lowered.contains("/register"))
        && (lowered.contains("regist")
            || lowered.contains("dcr")
            || lowered.contains("dynamic client"))
    {
        return Some(format!(
            "'{server_name}' does not support automatic client registration — the registration request returned \
             404 (typical for Google's hosted Gmail/Drive MCP servers and other providers without RFC 7591 dynamic \
             client registration). Create an OAuth client for this provider and add it under config.yaml as \
             \"`oauth: {{client_id: ..., client_secret: ...}}`, then re-run:\n  hermes mcp login {server_name}"
        ));
    }
    let looks_like_registration = (err.contains("403") || lowered.contains("forbidden"))
        && (lowered.contains("regist")
            || lowered.contains("dcr")
            || lowered.contains("dynamic client")
            || ["forbidden", "403 forbidden", "http 403: forbidden"]
                .contains(&lowered.trim())
            || (err.contains("403") && lowered.contains("forbidden")));
    if !looks_like_registration {
        return None;
    }
    if is_figma_remote_mcp(Some(server_name), server_url) {
        return Some(format!(
            "'{server_name}' is Figma's remote MCP — DCR is allowlisted by exact client_name \
             (\"{figma}\" and \"Codex\" work; most other names 403). Hermes defaults to \
             client_name: '{figma}' automatically. If you set oauth.client_name yourself, \
             change it to one of those, or clear it and re-run:\n  hermes mcp login {server_name}",
            figma = FIGMA_DCR_CLIENT_NAME,
        ));
    }
    Some(format!(
        "'{server_name}' only allows pre-approved OAuth clients — it rejected client registration (403), so no \
         browser flow can start. Options: set oauth.client_name to a name the provider allowlists, add a \
         pre-registered client (oauth: {{client_id: ..., client_secret: ...}}), or use the provider's stdio / \
         API-key / local server instead."
    ))
}
