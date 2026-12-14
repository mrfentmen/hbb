//! Unbroker static-page scan helper, ported from
//! `optional-skills/security/unbroker/scripts/scan.py` @ a6d60ed (32 LOC).
//!
//! Chosen Rust module name: `unbroker_scan` (leaf `scan` is too generic for
//! `crates/hermes-tools`; no `scan.rs` collision exists today but `search.rs`
//! and `threat_patterns::scan_for_threats` make bare `scan` ambiguous).
//!
//! Upstream contract:
//! - `USER_AGENT` is sent on every fetch.
//! - `fetch(url, timeout)` returns `(status, body)`; HTTP errors return
//!   `(code, "")`; transport / URL errors return `(0, "")`.
//! - `looks_listed(html, match_signal)` is a naive case-insensitive
//!   substring check; empty html or empty/`None` signal is `False`.
//!
//! DOCUMENTED DIVERGENCE:
//! - Charset: upstream decodes with the `Content-Type` charset or UTF-8 with
//!   `errors="replace"`. This port decodes UTF-8 lossily (`from_utf8_lossy`,
//!   same replace semantics) and does not bundle a legacy-charset decoder;
//!   non-UTF-8 pages may differ char-for-char from Python's output.

use std::time::Duration;

/// `USER_AGENT` sent by upstream `fetch`.
pub const USER_AGENT: &str = "Mozilla/5.0 (compatible; unbroker/1.0; data opt-out)";

/// Default timeout (seconds) matching upstream `fetch(url, timeout=20)`.
pub const DEFAULT_TIMEOUT_SECS: u64 = 20;

/// Fetch a static page. Returns `(status, body)`.
///
/// - Success (2xx/3xx after redirects): `(status, decoded body)`.
/// - HTTP error status (4xx/5xx): `(status, "")`, mirroring upstream
///   `HTTPError -> (code, "")`.
/// - Transport failure or bad URL: `(0, "")`, mirroring upstream
///   `(URLError | TimeoutError | ValueError) -> (0, "")`.
pub fn fetch(url: &str, timeout_secs: u64) -> (u16, String) {
    let client = match reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
    {
        Ok(client) => client,
        Err(_) => return (0, String::new()),
    };
    let response = match client
        .get(url)
        .header(reqwest::header::USER_AGENT, USER_AGENT)
        .send()
    {
        Ok(response) => response,
        Err(_) => return (0, String::new()),
    };
    let status = response.status().as_u16();
    if response.status().is_client_error() || response.status().is_server_error() {
        return (status, String::new());
    }
    let bytes = match response.bytes() {
        Ok(bytes) => bytes,
        Err(_) => return (0, String::new()),
    };
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

/// Naive confirmation heuristic for static pages: does the match signal appear?
///
/// `false` when `html` is empty or `signal` is `None`/empty; otherwise a
/// Unicode case-insensitive substring check, mirroring
/// `match_signal.lower() in html.lower()`.
pub fn looks_listed(html: &str, signal: Option<&str>) -> bool {
    let needle = match signal {
        Some(s) if !s.is_empty() => s,
        _ => return false,
    };
    if html.is_empty() {
        return false;
    }
    html.to_lowercase().contains(&needle.to_lowercase())
}
