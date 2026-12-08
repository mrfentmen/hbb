//! Proxy URL normalization.
//!
//! PARITY: utils/env.py @ a6d60ed (`_PROXY_ENV_KEYS`, `_NO_PROXY_ENV_KEYS`,
//! `normalize_proxy_url`, `_bare_ipv6_literal`, `sanitize_no_proxy_entries`,
//! `normalize_proxy_env_vars`).

use std::net::IpAddr;

/// Supported proxy env keys (uppercase + lowercase forms).
pub const PROXY_ENV_KEYS: [&str; 6] = [
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "ALL_PROXY",
    "https_proxy",
    "http_proxy",
    "all_proxy",
];

/// Normalize proxy URLs for httpx/aiohttp compatibility.
///
/// WSL/Clash-style environments often export SOCKS proxies as
/// `socks://127.0.0.1:PORT`. httpx rejects that alias and expects the
/// explicit `socks5://` scheme instead.
///
/// PARITY: utils.py `normalize_proxy_url` (566–578).
pub fn normalize_proxy_url(proxy_url: Option<&str>) -> Option<String> {
    let candidate = proxy_url.unwrap_or("").trim().to_string();
    if candidate.is_empty() {
        return None;
    }
    if candidate.to_lowercase().starts_with("socks://") {
        return Some(format!("socks5://{}", &candidate["socks://".len()..]));
    }
    Some(candidate)
}

/// Supported NO_PROXY env keys (uppercase + lowercase forms).
pub const NO_PROXY_ENV_KEYS: [&str; 2] = ["NO_PROXY", "no_proxy"];

fn ipv6_chars_only(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.'))
}

/// The bare IPv6 literal a NO_PROXY entry should become, or `None`.
///
/// httpx 0.28.1 cannot compile bracketed IPv6 or IPv6 CIDR bypasses, so both
/// degrade to the bare literal it can compile. Bracketed IPv4 and bracketed
/// junk are left alone; a `[v6]:port` entry loses its port (httpx has no
/// port-scoped IPv6 bypass form).
///
/// PARITY: utils/env.py `_bare_ipv6_literal` @ a6d60ed.
fn bare_ipv6_literal(entry: &str) -> Option<String> {
    let candidate = entry.trim();
    let host = if let Some(rest) = candidate.strip_prefix('[') {
        let (inside, tail) = rest.split_once(']')?;
        if !tail.is_empty() && !(tail.starts_with('/') || tail.starts_with(':')) {
            return None;
        }
        inside
    } else {
        let (host, prefix) = candidate.split_once('/')?;
        if !prefix.chars().all(|c| c.is_ascii_digit()) || prefix.is_empty() {
            return None;
        }
        host
    };
    if !ipv6_chars_only(host) {
        return None;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V6(_)) => Some(host.to_string()),
        _ => None,
    }
}

/// Rewrite NO_PROXY entries httpx cannot compile into bare IPv6 forms.
///
/// Every other entry passes through verbatim; a byte-stable input is returned
/// unchanged (a wildcard bypasses everything and is never rewritten).
///
/// PARITY: utils/env.py `sanitize_no_proxy_entries` @ a6d60ed.
pub fn sanitize_no_proxy_entries(no_proxy_value: Option<&str>) -> String {
    let raw = no_proxy_value.unwrap_or("");
    let entries: Vec<&str> = raw
        .trim()
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|part| !part.is_empty())
        .collect();
    if entries.is_empty() || entries.contains(&"*") {
        return raw.to_string();
    }
    let mut rewritten: Vec<String> = Vec::with_capacity(entries.len());
    for entry in &entries {
        match bare_ipv6_literal(entry) {
            None => rewritten.push(entry.to_string()),
            Some(bare) => {
                if !rewritten.iter().any(|existing| existing == &bare) {
                    rewritten.push(bare);
                }
            }
        }
    }
    if rewritten
        .iter()
        .map(String::as_str)
        .eq(entries.iter().copied())
    {
        return raw.to_string();
    }
    rewritten.join(",")
}

/// Rewrite supported proxy and NO_PROXY env vars in-place.
///
/// PARITY: utils/env.py `normalize_proxy_env_vars` @ a6d60ed.
pub fn normalize_proxy_env_vars() {
    for key in PROXY_ENV_KEYS {
        if let Ok(value) = std::env::var(key) {
            if let Some(normalized) = normalize_proxy_url(Some(&value)) {
                if normalized != value {
                    unsafe { std::env::set_var(key, normalized) };
                }
            }
        }
    }
    for key in NO_PROXY_ENV_KEYS {
        if let Ok(value) = std::env::var(key) {
            let sanitized = sanitize_no_proxy_entries(Some(&value));
            if sanitized != value {
                unsafe { std::env::set_var(key, sanitized) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static ENV_MUTEX: Mutex<()> = Mutex::new(());

    #[test]
    fn socks_alias_rewritten() {
        assert_eq!(
            normalize_proxy_url(Some("socks://127.0.0.1:1080")),
            Some("socks5://127.0.0.1:1080".into())
        );
        assert_eq!(
            normalize_proxy_url(Some("http://proxy:8080")),
            Some("http://proxy:8080".into())
        );
        assert_eq!(normalize_proxy_url(Some("  ")), None);
        assert_eq!(normalize_proxy_url(None), None);
    }

    #[test]
    fn env_normalization_in_place() {
        let _g = ENV_MUTEX.lock().unwrap();
        unsafe { std::env::set_var("ALL_PROXY", "socks://127.0.0.1:1080") };
        unsafe { std::env::set_var("HTTP_PROXY", "http://ok:80") };
        normalize_proxy_env_vars();
        assert_eq!(
            std::env::var("ALL_PROXY").unwrap(),
            "socks5://127.0.0.1:1080"
        );
        assert_eq!(std::env::var("HTTP_PROXY").unwrap(), "http://ok:80");
        unsafe { std::env::remove_var("ALL_PROXY") };
        unsafe { std::env::remove_var("HTTP_PROXY") };
    }
}
