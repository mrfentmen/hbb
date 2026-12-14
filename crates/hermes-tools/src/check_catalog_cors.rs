//! Docs catalog CORS probe, ported from
//! `scripts/ci/check_catalog_cors.py` @ a6d60ed.
//!
//! The Desktop renderer fetches `/docs/api/plugins.json` cross-origin (a
//! packaged build sends `Origin: null`), and a browser checks CORS on every
//! hop of a redirect chain. `curl -L` never checks, so this probe checks each
//! hop the way a browser would.
//!
//! Transport (`urllib` opener, 20s timeout, 3 attempts with 10s sleeps) stays
//! with the CI script. This module ports the offline decision logic so it is
//! testable without the network: which statuses are redirects, which
//! `Access-Control-Allow-Origin` values a browser accepts, how a hop is
//! classified, how the final body is validated, how `Location` resolves
//! against the hop URL (`urljoin`), and the exit-code / retry policy of
//! `main` (blocked `1` never retried, unreachable `2` retried to
//! [`ATTEMPTS`]).
//!
//! DOCUMENTED DIVERGENCE: `None` header rendering. Python formats the raw
//! header with `{allowed!r}` (`None` / `'...'`). [`blocked_here`] reproduces
//! exactly that spelling so workflow output matches.

use serde_json::Value;

/// URL checked when the caller passes no argument (`main(argv)` default).
pub const DEFAULT_URL: &str = "https://hermes-agent.nousresearch.com/docs/api/plugins.json";
/// `Origin` the packaged Desktop build sends.
pub const ORIGIN: &str = "null";
/// Maximum redirects followed before giving up (`more than {MAX_HOPS} redirects`).
pub const MAX_HOPS: u32 = 5;
/// Per-hop fetch timeout, seconds (transport budget, kept for parity).
pub const TIMEOUT_SECS: u64 = 20;
/// Fetch attempts for unreachable hosts before exiting `2`.
pub const ATTEMPTS: u32 = 3;
/// Sleep between unreachable attempts, seconds (transport budget).
pub const RETRY_DELAY_SECS: u64 = 10;

/// A browser would refuse to hand this response to the renderer (exit `1`).
/// Transport failure / 5xx that `main` retries (exit `2`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CheckError {
    /// Browser blocks the fetch here.
    #[error("{0}")]
    Blocked(String),
    /// Host unreachable after retries.
    #[error("{0}")]
    Unreachable(String),
}

impl CheckError {
    /// Exit status of `main`: blocked `1`, unreachable `2`.
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Blocked(_) => 1,
            Self::Unreachable(_) => 2,
        }
    }

    /// Only unreachable errors are retried; a block returns immediately.
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::Unreachable(_))
    }
}

/// What a fetched hop means after its CORS header is checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HopOutcome {
    /// Follow the resolved `Location`.
    Follow(String),
    /// Final `200` with a valid catalog body; carries the row count.
    Done(usize),
}

/// `True` for the redirect statuses the probe steps through (no 304/305).
pub fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

/// A browser hands the response over only for `*` or the `null` origin.
pub fn cors_allows(allowed: Option<&str>) -> bool {
    matches!(allowed, Some("*") | Some(ORIGIN))
}

/// `True` when an HTTP failure status is a transport problem (retried).
/// Mirrors `_fetch`: `>= 500` raises `OSError`, anything else is returned
/// for the per-hop CORS/body checks.
pub fn status_is_unreachable(status: u16) -> bool {
    status >= 500
}

/// Message for a hop whose CORS header would make a browser stop here.
/// Spelling matches Python `{allowed!r}`: `None` or single-quoted.
pub fn blocked_here(status: u16, url: &str, allowed: Option<&str>) -> CheckError {
    let rendered = match allowed {
        None => "None".to_string(),
        Some(value) => format!("'{value}'"),
    };
    CheckError::Blocked(format!(
        "{status} from {url} sends Access-Control-Allow-Origin {rendered}, so a browser blocks the fetch here"
    ))
}

/// Error when the redirect chain is longer than [`MAX_HOPS`].
pub fn too_many_redirects() -> CheckError {
    CheckError::Blocked(format!("more than {MAX_HOPS} redirects"))
}

/// Validate a final `200` body: must be a non-empty JSON array; returns the
/// row count for the `ok:` summary line.
pub fn validate_body(url: &str, body: &str) -> Result<usize, CheckError> {
    let parsed: Value = serde_json::from_str(body)
        .map_err(|e| CheckError::Blocked(format!("{url} is not JSON: {e}")))?;
    match &parsed {
        Value::Array(rows) if !rows.is_empty() => Ok(rows.len()),
        _ => Err(CheckError::Blocked(format!(
            "{url} is not a non-empty JSON array"
        ))),
    }
}

/// Classify one fetched hop. `location` is the raw `Location` header value
/// (`None`/empty means absent); `body` is only read on a final `200`.
pub fn decide_hop(
    status: u16,
    allowed: Option<&str>,
    location: Option<&str>,
    url: &str,
    body: Option<&str>,
) -> Result<HopOutcome, CheckError> {
    if !cors_allows(allowed) {
        return Err(blocked_here(status, url, allowed));
    }
    if is_redirect(status) {
        if let Some(target) = location.filter(|v| !v.is_empty()) {
            return Ok(HopOutcome::Follow(resolve_redirect(url, target)));
        }
    }
    if status != 200 {
        return Err(CheckError::Blocked(format!("{url} answered {status}")));
    }
    Ok(HopOutcome::Done(validate_body(url, body.unwrap_or(""))?))
}

/// Resolve a redirect `Location` against the hop URL (`urljoin` parity):
/// absolute `http(s)` URLs pass through, absolute paths keep the hop's
/// scheme+authority, anything else merges onto the hop's directory.
pub fn resolve_redirect(base: &str, location: &str) -> String {
    if location.starts_with("http://") || location.starts_with("https://") {
        return location.to_string();
    }
    if let Some(path) = location.strip_prefix('/') {
        return format!("{}://{}/{}", scheme_of(base), authority_of(base), path);
    }
    let (_, dir) = split_dir(base);
    format!("{dir}{location}")
}

/// `ok:` summary line: `"{rows} rows after {hops} redirect(s)"`.
pub fn summarize(rows: usize, hops: u32) -> String {
    format!("{rows} rows after {hops} redirect(s)")
}

/// Workflow lines printed by `main`.
pub fn ok_line(summary: &str) -> String {
    format!("ok: {summary}")
}

/// Workflow line for a blocked fetch.
pub fn blocked_line(error: &CheckError) -> String {
    format!("blocked: {error}")
}

/// Workflow line for an unreachable host.
pub fn unreachable_line(url: &str, error: &CheckError) -> String {
    format!("unreachable: {url}: {error}")
}

fn scheme_of(url: &str) -> &str {
    match url.split_once("://") {
        Some((scheme, _)) => scheme,
        None => "http",
    }
}

fn authority_of(url: &str) -> &str {
    let after = match url.split_once("://") {
        Some((_, rest)) => rest,
        None => url,
    };
    match after.find('/') {
        Some(i) => &after[..i],
        None => after,
    }
}

// Split `base` into (scheme+authority, directory-with-trailing-slash).
fn split_dir(base: &str) -> (String, String) {
    let scheme = scheme_of(base).to_string();
    let authority = authority_of(base).to_string();
    let root = format!("{scheme}://{authority}/");
    let after = match base.split_once("://") {
        Some((_, rest)) => rest,
        None => base,
    };
    let path = match after.find('/') {
        Some(i) => &after[i..],
        None => "/",
    };
    // Drop query/fragment, keep the directory part.
    let path = match path.find(['?', '#']) {
        Some(i) => &path[..i],
        None => path,
    };
    let dir = match path.rfind('/') {
        Some(i) => &path[..=i],
        None => "/",
    };
    (format!("{scheme}://{authority}"), format!("{root}{}", &dir[1..]))
}
