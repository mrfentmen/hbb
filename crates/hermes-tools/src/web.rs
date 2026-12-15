//! Web fetch (O27 task 71) plus later-tool gate and permission notes
//! (tasks 76, 78, 80).
//!
//! Gate decisions (task 76):
//! - `web_fetch` is ON by default: a real HTTP client exists
//!   (`reqwest` blocking with rustls, already a workspace dependency), so
//!   [`WebFetch::fetch`] performs a real GET with a connect/read timeout and
//!   a 2 MiB response cap. [`LaterTools::default`] enables it; setting
//!   `HBB_DISABLE_WEB_FETCH=1` forces every fetch path to return
//!   [`WebError::Unavailable`] (explicit gates and the env kill-switch are
//!   ANDed, so the kill-switch always wins).
//! - `web_search` is HIDDEN (task 72 BLOCKED: no search backend exists in
//!   this repo; nothing is implemented and no schema constructor is
//!   provided).
//! - `browser` is HIDDEN (see [`crate::browser`]: schema constructor only,
//!   no backend, every call returns typed unavailable).
//! - `delegate` is HIDDEN (task 74 BLOCKED: no Codex loop exists to
//!   delegate to; nothing is implemented).
//!
//! Registration (task 75): NOTHING here registers into any [`ToolRegistry`].
//! There is deliberately no `register_web_*` function. Schemas exist only as
//! constructors ([`web_fetch_schema`], [`crate::browser::browser_schema`])
//! so the model can never see these tools until a backend lands and an
//! explicit registration path is added.
//!
//! Redirect and origin policy (tasks 131, 192; oracle pin a6d60ed): upstream
//! allows only http(s) (`_HTTP_SCHEMES`, `utils/url_safety.py:30`, refused in
//! `is_safe_url` at `utils/url_safety.py:436-439`) — matched by `scheme_of`
//! plus [`WebError::InvalidScheme`]. Upstream's fetch providers follow
//! redirects by default and re-gate only the LANDED URL (`tools/web_tools_extract.py:3-8`
//! order-of-controls, `:193-213` `_final_url_refusal`, `:216-227`
//! `_gate_final_urls`; `plugins/web/keyless_mcp.py:315` reports the
//! post-redirect URL so the dispatch re-gates it). This module pins the same
//! transport default: redirects are followed, bounded by reqwest's 10-hop
//! policy — set explicitly in [`WebFetch::fetch_with_gates`] (task 192) so a
//! future reqwest default change cannot loosen the loop cap; a redirect loop
//! therefore fails typed instead of hanging. Documented seam (not invented
//! here): upstream's post-redirect SSRF/origin re-gate (`is_safe_url`,
//! `utils/url_safety.py:430-486`) is NOT ported — [`WebFetch`] performs the
//! scheme check, the gates and the 2 MiB cap but has no private-address or
//! origin check yet; porting one is a parity task of its own, and the
//! explicit gates plus the env kill-switch bound the surface meanwhile.
//! Pins: `fetch_follows_redirect_by_default`,
//! `fetch_redirect_loop_fails_at_client_cap` (tests/later_tools.rs).
//!
//! Permission matrix (task 78):
//!
//! | tool       | read | write | network | available |
//! |------------|------|-------|---------|-----------|
//! | web_fetch  | no   | no    | yes     | yes       |
//! | browser    | no   | no    | yes     | no        |
//!
//! The machine-readable form is [`LATER_TOOL_PERMISSIONS`]. Both tools are
//! network-classified; only `web_fetch` is currently available.

use std::time::Duration;

use serde_json::{json, Value};

/// Maximum fetched response body: 2 MiB (task 71).
pub const MAX_FETCH_BYTES: usize = 2 * 1024 * 1024;

/// Env kill-switch: when set to `1`, every fetch path returns
/// [`WebError::Unavailable`] (task 76).
pub const FETCH_DISABLE_ENV: &str = "HBB_DISABLE_WEB_FETCH";

/// Timeout for the whole fetch (connect + read).
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);

/// Typed fetch failures (task 71). No URL or body content is carried in any
/// variant, so errors are safe to log.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum WebError {
    /// URL did not use `http` or `https`. Carries only the offending scheme.
    #[error("unsupported url scheme (expected http or https): {0}")]
    InvalidScheme(String),
    /// Backend gated off or missing. Never a fake success (task 79).
    #[error("web_fetch unavailable: {0}")]
    Unavailable(String),
    /// Response body exceeded [`MAX_FETCH_BYTES`]. Carries only the length.
    #[error("response exceeds 2 MiB cap: {bytes} bytes")]
    TooLarge { bytes: usize },
    /// Transport / status / decode failure, with the URL redacted out.
    #[error("fetch failed: {0}")]
    Http(String),
}

/// Feature gates for the later tool surfaces (task 76).
///
/// `web_fetch` defaults ON because the real client exists. There is no gate
/// field for `web_search`, `browser`, or `delegate`: those have no backend,
/// so there is nothing to enable yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaterTools {
    /// Explicit operator policy for `web_fetch`.
    pub web_fetch: bool,
}

impl Default for LaterTools {
    fn default() -> Self {
        Self { web_fetch: true }
    }
}

impl LaterTools {
    /// Gates folded with the environment: `HBB_DISABLE_WEB_FETCH=1` forces
    /// `web_fetch` off.
    pub fn from_env() -> Self {
        Self {
            web_fetch: !fetch_disabled_by_env(),
        }
    }

    /// Effective enablement: explicit gate AND env kill-switch.
    pub fn web_fetch_enabled(&self) -> bool {
        self.web_fetch && !fetch_disabled_by_env()
    }
}

/// True when `HBB_DISABLE_WEB_FETCH=1` is set.
pub fn fetch_disabled_by_env() -> bool {
    std::env::var(FETCH_DISABLE_ENV).is_ok_and(|v| v == "1")
}

/// One verb in the permission matrix (task 78).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaterToolPermission {
    /// Registry-style tool name.
    pub tool: &'static str,
    /// Reads local state.
    pub read: bool,
    /// Writes local state.
    pub write: bool,
    /// Touches the network.
    pub network: bool,
    /// Backend present and callable today.
    pub available: bool,
}

/// Permission matrix for the later tool surfaces (task 78).
pub const LATER_TOOL_PERMISSIONS: &[LaterToolPermission] = &[
    LaterToolPermission {
        tool: "web_fetch",
        read: false,
        write: false,
        network: true,
        available: true,
    },
    LaterToolPermission {
        tool: "browser",
        read: false,
        write: false,
        network: true,
        available: false,
    },
];

/// Real web fetch over the workspace `reqwest` blocking client (task 71).
pub struct WebFetch;

impl WebFetch {
    /// Fetch `url` with ambient gates ([`LaterTools::from_env`]).
    pub fn fetch(url: &str) -> Result<String, WebError> {
        Self::fetch_with_gates(url, &LaterTools::from_env())
    }

    /// Fetch `url` under explicit `gates`. The env kill-switch still applies
    /// on top: disabling wins over an enabled gate, never the reverse.
    pub fn fetch_with_gates(url: &str, gates: &LaterTools) -> Result<String, WebError> {
        if !matches!(scheme_of(url), Some("http" | "https")) {
            return Err(WebError::InvalidScheme(describe_scheme(url)));
        }
        if !gates.web_fetch {
            return Err(WebError::Unavailable("web_fetch is gated off".to_string()));
        }
        if fetch_disabled_by_env() {
            return Err(WebError::Unavailable(format!(
                "{FETCH_DISABLE_ENV}=1 is set"
            )));
        }
        let client = reqwest::blocking::Client::builder()
            .timeout(FETCH_TIMEOUT)
            // Task 192: reqwest's default redirect policy (at most 10 hops),
            // pinned explicitly so a default change cannot silently loosen it.
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .map_err(|e| WebError::Http(redact_reqwest(&e.to_string())))?;
        let response = client
            .get(url)
            .send()
            .map_err(|e| WebError::Http(map_reqwest_error(&e)))?;
        let response = response
            .error_for_status()
            .map_err(|e| WebError::Http(redact_reqwest(&e.to_string())))?;
        let bytes = response
            .bytes()
            .map_err(|e| WebError::Http(redact_reqwest(&e.to_string())))?;
        if bytes.len() > MAX_FETCH_BYTES {
            return Err(WebError::TooLarge { bytes: bytes.len() });
        }
        String::from_utf8(bytes.to_vec())
            .map_err(|e| WebError::Http(format!("response is not valid utf-8: {e}")))
    }
}

/// Lower-cased scheme of `url` (`None` when there is no `://` separator).
fn scheme_of(url: &str) -> Option<&str> {
    let (scheme, _) = url.split_once("://")?;
    if scheme.is_empty() || !scheme.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    // Compare case-insensitively without allocating: schemes are short.
    if scheme.eq_ignore_ascii_case("http") {
        Some("http")
    } else if scheme.eq_ignore_ascii_case("https") {
        Some("https")
    } else {
        // Return a static marker; the caller only needs non-http(s).
        Some("other")
    }
}

/// Short scheme label for [`WebError::InvalidScheme`]; never the full URL.
fn describe_scheme(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, _)) if !scheme.is_empty() => {
            scheme.chars().take(16).collect::<String>().to_lowercase()
        }
        _ => "(missing)".to_string(),
    }
}

/// reqwest error text with any embedded URL stripped (the URL may carry
/// query secrets). Keeps only the first line, capped at 200 chars.
fn redact_reqwest(message: &str) -> String {
    let first = message.lines().next().unwrap_or("request failed");
    // Drop anything that looks like a URL echo.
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

fn map_reqwest_error(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return "request timed out".to_string();
    }
    if error.is_connect() {
        return "connection failed".to_string();
    }
    redact_reqwest(&error.to_string())
}

/// OpenAI function-calling schema for `web_fetch` (task 71).
///
/// Constructor only: no code path registers this into any [`ToolRegistry`]
/// (task 75).
pub fn web_fetch_schema() -> Value {
    json!({
        "name": "web_fetch",
        "description": "Fetch a URL over http(s) and return its text body (2 MiB cap).",
        "parameters": {
            "type": "object",
            "properties": {
                "url": {
                    "type": "string",
                    "description": "http(s) URL to fetch."
                }
            },
            "required": ["url"],
            "additionalProperties": false
        }
    })
}
