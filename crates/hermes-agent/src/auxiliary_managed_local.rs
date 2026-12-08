//! Which endpoint is the llama-server this Hermes manages (sibling of
//! `auxiliary_client`).
//!
//! PARITY: `agent/auxiliary_managed_local.py` @ a6d60ed (whole module, lines
//! 1-44). The supervisor state file (`hermes_cli.local_runtime.supervisor`
//! state_path — that row's seam) is read with a short TTL; provider
//! resolution reads the same file, so the two stay consistent.
//!
//! Divergences: the URL parse is a hand-rolled netloc extraction (scheme,
//! userinfo-strip, host:port, lowercased) covering the shapes a base_url
//! takes; upstream defers to `urllib.parse.urlparse`. The 15-second TTL
//! cache is process-global like upstream; `time.monotonic()` maps to
//! [`std::time::Instant`].

use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// PARITY: `_MANAGED_LOCAL_STATE_TTL_S` (upstream line 10).
pub const MANAGED_LOCAL_STATE_TTL: std::time::Duration = std::time::Duration::from_secs(15);

/// `(read_at, netloc)` — the module-global TTL cache (upstream line 11).
static MANAGED_LOCAL_CACHE: LazyLock<Mutex<(Option<Instant>, String)>> =
    LazyLock::new(|| Mutex::new((None, String::new())));

fn cache() -> MutexGuard<'static, (Option<Instant>, String)> {
    MANAGED_LOCAL_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Extract the netloc (host:port, lowercased, userinfo stripped) from a URL;
/// empty when there is no scheme or no authority. Stands in for
/// `urllib.parse.urlparse(...).netloc` on the shapes a base_url takes.
pub fn parse_netloc(url: &str) -> String {
    let Some((_, rest)) = url.split_once("://") else {
        return String::new();
    };
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    let host = match authority.rsplit_once('@') {
        Some((_userinfo, host)) => host,
        None => authority,
    };
    host.to_lowercase()
}

/// `host:port` of the managed local llama-server ("" when none), read with a
/// short TTL from the supervisor state file provider resolution also uses
/// (exact match).
///
/// PARITY: `_managed_local_netloc` (upstream lines 14-31): the fresh read
/// parses the state JSON's `base_url`; a missing file, bad JSON, or a
/// non-object document reads as "" (the `except` arm). `read_state` returns
/// the state file's text (`None` = no state file).
pub fn managed_local_netloc(read_state: impl FnOnce() -> Option<String>) -> String {
    managed_local_netloc_at(read_state, Instant::now())
}

/// The cache mechanics with the clock injected (test seam).
#[doc(hidden)]
pub fn managed_local_netloc_at(
    read_state: impl FnOnce() -> Option<String>,
    now: Instant,
) -> String {
    {
        let cache = cache();
        if let Some(read_at) = cache.0 {
            if now.duration_since(read_at) < MANAGED_LOCAL_STATE_TTL {
                return cache.1.clone();
            }
        }
    }
    let netloc = match read_state() {
        Some(raw) => {
            let parsed: Result<serde_json::Value, _> = serde_json::from_str(&raw);
            match parsed {
                Ok(value) => {
                    let base = value.get("base_url").and_then(|v| v.as_str()).unwrap_or("");
                    parse_netloc(base)
                }
                Err(_) => String::new(),
            }
        }
        None => String::new(),
    };
    let mut cache = cache();
    cache.0 = Some(now);
    cache.1 = netloc.clone();
    netloc
}

/// True when `base_url` targets the llama-server this Hermes manages.
///
/// PARITY: `_is_managed_local_endpoint` (upstream lines 34-44): a falsy
/// base_url or an empty managed netloc is `false`; the comparison is on the
/// parsed, lowercased netlocs.
pub fn is_managed_local_endpoint(base_url: Option<&str>, managed_netloc: &str) -> bool {
    let Some(base_url) = base_url.filter(|url| !url.is_empty()) else {
        return false;
    };
    if managed_netloc.is_empty() {
        return false;
    }
    parse_netloc(base_url) == managed_netloc
}

/// Test reset: drop the cached netloc so the next read re-reads.
#[doc(hidden)]
pub fn _reset_managed_local_cache_for_tests() {
    let mut cache = cache();
    cache.0 = None;
    cache.1 = String::new();
}
