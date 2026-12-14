//! Polite stdlib-HTTP helper port, from
//! `optional-skills/research/osint-investigation/scripts/_http.py` @ a6d60ed
//! (82 LOC, no dedicated upstream test; contract observed in the module
//! itself and its callers `fetch_*.py`).
//!
//! Upstream `get` appends `params` via `urllib.parse.urlencode`, sends a
//! `User-Agent` (explicit arg, else `HERMES_OSINT_UA`, else `DEFAULT_UA`),
//! retries 5xx (500/502/503/504) honoring a numeric `Retry-After` and
//! otherwise sleeping `backoff ** (attempt + 1)`, raises 429 immediately
//! with the host plus a body snippet, and retries transport (`URLError`)
//! failures the same exponential way. `get_json` decodes UTF-8 strictly
//! then parses JSON.
//!
//! DOCUMENTED DIVERGENCES:
//! - Transport is `reqwest` blocking with rustls (already a workspace
//!   dependency, same client family as [`crate::web`]); waits use
//!   `std::thread::sleep`, mirroring upstream `time.sleep`. Callers that
//!   need async must run [`get`]/[`get_json`] on a blocking thread.
//! - Error variants carry the host (429) or the status code only, never
//!   the full URL: upstream `HTTPError` echoes the URL, which can leak
//!   API keys carried in query params.
//! - `Retry-After` is honored only when all-ASCII-digits (upstream
//!   `str.isdigit`); HTTP-date forms fall back to the backoff delay.
//! - Header override is exact-match on `User-Agent`, mirroring the
//!   upstream `dict.update` (a lowercase `user-agent` key does not
//!   replace the default in either implementation).

use std::time::Duration;

/// Default `User-Agent` sent when neither an explicit value nor
/// [`UA_ENV_VAR`] provides one. Byte-identical to upstream `DEFAULT_UA`.
pub const DEFAULT_UA: &str = "hermes-osint-investigation/0.2 \
    (+https://github.com/NousResearch/hermes-agent; \
    set HERMES_OSINT_UA env var to identify yourself per \
    Wikimedia / SEC fair-use guidance)";

/// Env var overriding [`DEFAULT_UA`] (upstream parity).
pub const UA_ENV_VAR: &str = "HERMES_OSINT_UA";

/// Upstream `max_retries` default: 3 retries after the first attempt.
pub const DEFAULT_MAX_RETRIES: u32 = 3;
/// Upstream `backoff` default in seconds.
pub const DEFAULT_BACKOFF_SECS: f64 = 1.5;
/// Upstream `timeout` default in seconds.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
/// Upstream 429 body read cap in bytes.
pub const RATE_LIMIT_BODY_CAP: usize = 2048;
/// Upstream 429 message body snippet cap in chars.
pub const RATE_LIMIT_SNIPPET_CHARS: usize = 300;

/// Options for [`get`], mirroring the upstream keyword arguments.
#[derive(Debug, Clone)]
pub struct GetOptions {
    /// Appended via [`build_url`] (upstream `urllib.parse.urlencode`).
    pub params: Vec<(String, String)>,
    /// Merged over the `User-Agent` via [`merge_headers`].
    pub headers: Vec<(String, String)>,
    /// Explicit `User-Agent`; else env, else [`DEFAULT_UA`].
    pub user_agent: Option<String>,
    /// Retries after the first attempt (upstream `max_retries`).
    pub max_retries: u32,
    /// Base for `backoff ** (attempt + 1)` sleeps in seconds.
    pub backoff_secs: f64,
    /// Per-request timeout.
    pub timeout: Duration,
}

impl Default for GetOptions {
    fn default() -> Self {
        Self {
            params: Vec::new(),
            headers: Vec::new(),
            user_agent: None,
            max_retries: DEFAULT_MAX_RETRIES,
            backoff_secs: DEFAULT_BACKOFF_SECS,
            timeout: DEFAULT_TIMEOUT,
        }
    }
}

/// Typed failures. 429 carries the full upstream message; every other
/// variant avoids the URL so query-string secrets never reach logs.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum OsintHttpError {
    /// Upstream `RuntimeError("HTTP 429 rate-limited by ...")`.
    #[error("{0}")]
    RateLimited(String),
    /// Non-retryable (or exhausted) HTTP status; host-free, code only.
    #[error("HTTP {status}")]
    HttpStatus { status: u16 },
    /// Connection/timeout/decode-of-transport failure, URL redacted.
    #[error("request failed: {0}")]
    Transport(String),
    /// The client could not be built or the URL unusable; host-free.
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    /// Body was not valid UTF-8 (upstream `bytes.decode("utf-8")` raise).
    #[error("response is not valid utf-8")]
    InvalidUtf8,
    /// UTF-8 body was not JSON (upstream `json.loads` raise).
    #[error("invalid JSON: {0}")]
    InvalidJson(String),
}

impl OsintHttpError {
    /// Build the 429 error exactly as upstream formats it.
    pub fn rate_limited(url: &str, body: &[u8]) -> Self {
        Self::RateLimited(rate_limit_message(url, body))
    }
}

/// Resolve the `User-Agent`: explicit arg, else `HERMES_OSINT_UA`, else
/// [`DEFAULT_UA`] (upstream `user_agent or os.environ.get(...)`).
pub fn resolve_user_agent(explicit: Option<&str>) -> String {
    resolve_user_agent_with_env(explicit, std::env::var(UA_ENV_VAR).ok().as_deref())
}

/// Pure core of [`resolve_user_agent`] for tests (no env access).
pub fn resolve_user_agent_with_env(explicit: Option<&str>, env: Option<&str>) -> String {
    if let Some(ua) = explicit {
        return ua.to_string();
    }
    if let Some(ua) = env {
        return ua.to_string();
    }
    DEFAULT_UA.to_string()
}

/// Percent-encode one query component like `urllib.parse.quote_plus`:
/// alphanumerics and `-_.~` pass through, space becomes `+`, every other
/// UTF-8 byte becomes uppercase `%XX`.
pub fn encode_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push_str(&format!("{byte:02X}"));
            }
        }
    }
    out
}

/// Append `params` to `base` like upstream: untouched when empty,
/// otherwise `?` or `&` plus `urlencode(params)`.
pub fn build_url(base: &str, params: &[(String, String)]) -> String {
    if params.is_empty() {
        return base.to_string();
    }
    let sep = if base.contains('?') { '&' } else { '?' };
    let query = params
        .iter()
        .map(|(k, v)| format!("{}={}", encode_component(k), encode_component(v)))
        .collect::<Vec<_>>()
        .join("&");
    format!("{base}{sep}{query}")
}

/// Authority (`netloc`) of `url`: text between `://` and the next
/// `/`, `?`, or `#`. Empty when there is no `://`, matching
/// `urllib.parse.urlsplit(url).netloc` for scheme-less input.
pub fn host_of(url: &str) -> &str {
    let Some(after) = url.split_once("://").map(|(_, rest)| rest) else {
        return "";
    };
    let end = after
        .find(['/', '?', '#'])
        .unwrap_or(after.len());
    &after[..end]
}

/// Merge caller headers over the resolved `User-Agent`. An exact-match
/// `User-Agent` entry wins, mirroring the upstream `dict.update`.
pub fn merge_headers(user_agent: &str, extra: &[(String, String)]) -> Vec<(String, String)> {
    let mut merged = vec![("User-Agent".to_string(), user_agent.to_string())];
    for (name, value) in extra {
        if let Some(slot) = merged.iter_mut().find(|(n, _)| n == name) {
            slot.1.clone_from(value);
        } else {
            merged.push((name.clone(), value.clone()));
        }
    }
    merged
}

/// Upstream 429 message: host plus the first 2048 body bytes decoded
/// lossy (`errors="replace"`), snippeted to 300 chars.
pub fn rate_limit_message(url: &str, body: &[u8]) -> String {
    let capped = &body[..body.len().min(RATE_LIMIT_BODY_CAP)];
    let text = String::from_utf8_lossy(capped);
    let snippet: String = text.chars().take(RATE_LIMIT_SNIPPET_CHARS).collect();
    format!(
        "HTTP 429 rate-limited by {}. Slow down or supply a real API key. Body: {snippet}",
        host_of(url)
    )
}

/// Numeric `Retry-After` seconds (upstream `isdigit` gate); HTTP dates
/// and garbage return `None` so the caller falls back to backoff.
pub fn parse_retry_after_seconds(value: Option<&str>) -> Option<u64> {
    let raw = value?;
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u64>().ok()
}

/// Upstream `backoff ** (attempt + 1)` sleep for zero-based `attempt`.
pub fn backoff_delay(backoff_secs: f64, attempt: u32) -> Duration {
    Duration::from_secs_f64(backoff_secs.powi(attempt as i32 + 1))
}

/// Retry wait for an HTTP `status`: `Some` only for 500/502/503/504
/// while `attempt < max_retries` (upstream set `{500, 502, 503, 504}`),
/// preferring a numeric `Retry-After`, else the exponential backoff.
pub fn retry_delay_for_status(
    status: u16,
    retry_after: Option<&str>,
    backoff_secs: f64,
    attempt: u32,
    max_retries: u32,
) -> Option<Duration> {
    if attempt >= max_retries || !matches!(status, 500 | 502 | 503 | 504) {
        return None;
    }
    if let Some(secs) = parse_retry_after_seconds(retry_after) {
        return Some(Duration::from_secs(secs));
    }
    Some(backoff_delay(backoff_secs, attempt))
}

/// Transport (`URLError`) failures retry while attempts remain.
pub fn should_retry_transport(attempt: u32, max_retries: u32) -> bool {
    attempt < max_retries
}

/// Decode a body to JSON: strict UTF-8 (upstream `.decode("utf-8")`),
/// then `serde_json` (upstream `json.loads`).
pub fn decode_json_bytes(body: &[u8]) -> Result<serde_json::Value, OsintHttpError> {
    let text = std::str::from_utf8(body).map_err(|_| OsintHttpError::InvalidUtf8)?;
    serde_json::from_str(text)
        .map_err(|e| OsintHttpError::InvalidJson(short_error(&e.to_string())))
}

/// GET with upstream retry semantics. Blocks the calling thread for
/// transport and for backoff sleeps.
pub fn get(url: &str, options: &GetOptions) -> Result<Vec<u8>, OsintHttpError> {
    let target = build_url(url, &options.params);
    let user_agent = resolve_user_agent(options.user_agent.as_deref());
    let headers = merge_headers(&user_agent, &options.headers);
    let client = reqwest::blocking::Client::builder()
        .timeout(options.timeout)
        .build()
        .map_err(|e| OsintHttpError::InvalidRequest(short_error(&e.to_string())))?;
    let mut attempt: u32 = 0;
    loop {
        let mut request = client.get(target.clone());
        for (name, value) in &headers {
            request = request.header(name.as_str(), value.as_str());
        }
        match request.send() {
            Ok(response) => {
                let status = response.status().as_u16();
                let retry_after = response
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                if response.status().is_success() {
                    let bytes = response
                        .bytes()
                        .map_err(|e| OsintHttpError::Transport(short_error(&e.to_string())))?;
                    return Ok(bytes.to_vec());
                }
                if status == 429 {
                    let body = response
                        .bytes()
                        .map_err(|e| OsintHttpError::Transport(short_error(&e.to_string())))?;
                    return Err(OsintHttpError::rate_limited(&target, &body));
                }
                if let Some(wait) = retry_delay_for_status(
                    status,
                    retry_after.as_deref(),
                    options.backoff_secs,
                    attempt,
                    options.max_retries,
                ) {
                    std::thread::sleep(wait);
                    attempt += 1;
                    continue;
                }
                return Err(OsintHttpError::HttpStatus { status });
            }
            Err(e) => {
                if should_retry_transport(attempt, options.max_retries) {
                    std::thread::sleep(backoff_delay(options.backoff_secs, attempt));
                    attempt += 1;
                    continue;
                }
                return Err(OsintHttpError::Transport(map_transport(&e)));
            }
        }
    }
}

/// GET then parse JSON (upstream `get_json`).
pub fn get_json(url: &str, options: &GetOptions) -> Result<serde_json::Value, OsintHttpError> {
    let body = get(url, options)?;
    decode_json_bytes(&body)
}

/// First line of an error, capped at 200 chars, with any embedded URL
/// echo stripped so query secrets never reach logs.
fn short_error(message: &str) -> String {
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

fn map_transport(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return "request timed out".to_string();
    }
    if error.is_connect() {
        return "connection failed".to_string();
    }
    short_error(&error.to_string())
}
