//! Proxy selection and error redaction for Matrix `whoami` failures.
//!
//! PARITY: `plugins/platforms/matrix/session_proxy.py` @ a6d60ed, plus the
//! log-safety helpers it calls (`gateway/platforms/base_log_safety.py`:
//! `describe_proxy_error`, `env_proxy_for_redaction`,
//! `safe_proxy_url_for_log`). When `aiohttp_socks` is absent a SOCKS
//! `MATRIX_PROXY` is ignored and the `trust_env` session reads the proxy
//! environment itself, so the failure must be redacted against that
//! environment value. Credentials never reach a log line: only
//! `scheme://host[:port]` is rendered, and an unparseable URL becomes a
//! fixed marker.
//!
//! The environment is read through an injected getter, matching the
//! upstream seam (`monkeypatch.setenv`) without mutating process state.

const PROXY_ENV_KEYS: [&str; 7] = [
    "https_proxy",
    "http_proxy",
    "all_proxy",
    "wss_proxy",
    "ws_proxy",
    "socks_proxy",
    "grpc_proxy",
];
const UNSAFE_URL_MARKER: &str = "<unparseable URL redacted>";

/// Trim to `max_len` with an ellipsis, on ASCII-only renderings.
fn fit(text: String, max_len: usize) -> String {
    if text.len() <= max_len {
        return text;
    }
    if max_len <= 3 {
        return ".".repeat(max_len);
    }
    let cut = max_len - 3;
    if text.is_char_boundary(cut) {
        format!("{}...", &text[..cut])
    } else {
        ".".repeat(max_len)
    }
}

/// Split a proxy value into a validated `host[:port]` pair. Userinfo is
/// rejected rather than stripped: any `@` means the value carries a
/// credential that rendering must not partial-print.
fn authority_parts(authority: &str) -> Option<(String, Option<String>)> {
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
        let end = inner.find(']')?;
        let host = &inner[..end];
        if host.is_empty() || !host.bytes().all(|b| b.is_ascii_hexdigit() || b == b':') {
            return None;
        }
        let tail = &inner[end + 1..];
        let port = if tail.is_empty() {
            None
        } else {
            Some(tail.strip_prefix(':')?)
        };
        (format!("[{host}]"), port)
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        (host.to_string(), Some(port))
    } else {
        (authority.to_string(), None)
    };
    let host_ok = host.starts_with('[')
        || (!host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')));
    if !host_ok {
        return None;
    }
    let port = match port {
        Some(p) => {
            if p.is_empty() || p.len() > 5 || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let number: u32 = p.parse().ok()?;
            if number > u16::MAX as u32 {
                return None;
            }
            Some(number.to_string())
        }
        None => None,
    };
    Some((host, port))
}

/// Canonical `scheme://host[:port]` of a proxy value. `None` means the
/// value cannot be rendered without risking a credential leak. Bare
/// `host:port` is read as `http://` like requests/httpx do.
fn canonical_proxy(proxy: &str) -> Option<String> {
    let full = if proxy.contains("://") {
        proxy.to_string()
    } else {
        format!("http://{proxy}")
    };
    let (scheme, rest) = full.split_once("://")?;
    if scheme.is_empty()
        || !scheme.as_bytes()[0].is_ascii_alphabetic()
        || !scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    let (host, port) = authority_parts(authority)?;
    let mut out = format!(
        "{}://{}",
        scheme.to_ascii_lowercase(),
        host.to_ascii_lowercase()
    );
    if let Some(port) = port {
        out.push(':');
        out.push_str(&port);
    }
    Some(out)
}

/// Proxy URL safe for a log line: no userinfo, path, query or fragment.
pub fn safe_proxy_url_for_log(proxy: &str, max_len: usize) -> String {
    match canonical_proxy(proxy) {
        Some(canonical) => fit(canonical, max_len),
        None => fit(UNSAFE_URL_MARKER.to_string(), max_len),
    }
}

/// True when rendering prints every part of the proxy value, so keeping
/// the transport's own error text cannot echo hidden credentials.
fn shown_in_full(proxy: &str) -> bool {
    let Some(canonical) = canonical_proxy(proxy) else {
        return false;
    };
    safe_proxy_url_for_log(proxy, proxy.len() + 64) == canonical
}

fn proxy_scheme(value: &str) -> String {
    match value.split_once("://") {
        Some((scheme, _)) => scheme.to_ascii_lowercase(),
        None => "http".to_string(),
    }
}

fn env_values(get: &impl Fn(&str) -> Option<String>) -> Vec<String> {
    PROXY_ENV_KEYS
        .iter()
        .filter_map(|key| get(key))
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect()
}

fn target_hosts(targets: &[&str]) -> Option<Vec<(String, String)>> {
    let mut hosts = Vec::new();
    for target in targets.iter().copied().filter(|t| !t.is_empty()) {
        let rest = target.split_once("://").map_or(target, |(_, rest)| rest);
        let netloc = rest.split(['/', '?', '#']).next()?;
        let (host, _) = authority_parts(netloc)?;
        hosts.push((
            host.trim_matches(['[', ']']).to_ascii_lowercase(),
            netloc.to_ascii_lowercase(),
        ));
    }
    Some(hosts)
}

fn bypasses(no_proxy: &str, host: &str, netloc: &str) -> bool {
    if no_proxy == "*" {
        return true;
    }
    if host.is_empty()
        || no_proxy.contains('*')
        || !host.is_ascii()
        || !netloc.is_ascii()
        || !no_proxy.is_ascii()
        || host.to_ascii_lowercase().contains("xn--")
    {
        return false;
    }
    no_proxy.split(',').any(|entry| {
        entry == host
            || entry == netloc
            || (entry.starts_with('.') && host.ends_with(entry) && host != &entry[1..])
    })
}

/// `NO_PROXY` only suppresses redaction when every target bypasses every
/// spelling of it. An unparseable proxy value is kept redacted: libraries
/// parse it before reading `NO_PROXY`.
fn no_proxy_bypasses_all(
    values: &[String],
    targets: &[&str],
    get: &impl Fn(&str) -> Option<String>,
) -> bool {
    if values.iter().any(|v| {
        let with_scheme = if v.contains("://") {
            v.clone()
        } else {
            format!("http://{v}")
        };
        safe_proxy_url_for_log(&with_scheme, with_scheme.len() + 64) == UNSAFE_URL_MARKER
    }) {
        return false;
    }
    if values.iter().any(|v| {
        let scheme = proxy_scheme(v);
        !shown_in_full(v) && scheme != "http" && scheme != "https"
    }) {
        return false;
    }
    let Some(hosts) = target_hosts(targets) else {
        return false;
    };
    let no_proxies: Vec<String> = ["no_proxy", "NO_PROXY"]
        .iter()
        .filter_map(|key| get(key))
        .filter(|value| !value.is_empty())
        .collect();
    !no_proxies.is_empty()
        && no_proxies.iter().all(|np| {
            hosts
                .iter()
                .all(|(host, netloc)| bypasses(np, host, netloc))
        })
}

/// The environment proxy used for redaction of a session that reads the
/// proxy environment itself. A value with hidden parts wins over a
/// secret-free one; `trust_env = false` means no environment is read.
pub fn env_proxy_for_redaction(
    targets: &[&str],
    trust_env: bool,
    get: &impl Fn(&str) -> Option<String>,
) -> Option<String> {
    if !trust_env {
        return None;
    }
    let values = env_values(get);
    if !targets.is_empty() && no_proxy_bypasses_all(&values, targets, get) {
        return None;
    }
    values
        .iter()
        .find(|value| !shown_in_full(value))
        .or_else(|| values.first())
        .cloned()
}

/// Which proxy an error from `_create_matrix_session` must be redacted
/// against: the configured proxy when the session dials it, else the
/// environment the `trust_env` session reads.
pub fn matrix_redaction_proxy(
    proxy_url: Option<&str>,
    homeserver: Option<&str>,
    socks_connector_available: bool,
    trust_env: bool,
    get: &impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let socks = proxy_url.is_some_and(|url| {
        url.split_once("://")
            .is_some_and(|(scheme, _)| scheme.to_ascii_lowercase().starts_with("socks"))
    });
    if let Some(url) = proxy_url {
        if !url.is_empty() && !(socks && !socks_connector_available) {
            return Some(url.to_string());
        }
    }
    let targets: Vec<&str> = homeserver.into_iter().collect();
    env_proxy_for_redaction(&targets, trust_env, get)
}

/// Session selection made by `_create_matrix_session`: an ignored SOCKS
/// proxy leaves no explicit proxy on the session, which then trusts the
/// environment for every request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatrixSessionConfig {
    pub trust_env: bool,
    pub explicit_proxy: Option<String>,
}

pub fn matrix_session_config(
    proxy_url: Option<&str>,
    socks_connector_available: bool,
    trust_env: bool,
) -> MatrixSessionConfig {
    let socks = proxy_url.is_some_and(|url| {
        url.split_once("://")
            .is_some_and(|(scheme, _)| scheme.to_ascii_lowercase().starts_with("socks"))
    });
    let explicit_proxy = proxy_url
        .filter(|url| !url.is_empty() && !(socks && !socks_connector_available))
        .map(str::to_string);
    MatrixSessionConfig {
        trust_env,
        explicit_proxy,
    }
}

/// Log line for a failed `whoami`. When the proxy holds hidden parts, the
/// transport's error text is replaced by a type plus a log-safe URL: no
/// substring redaction can cover every encoding a transport may echo.
pub fn whoami_failure_log(error_type: &str, raw_error: &str, proxy: Option<&str>) -> String {
    let detail = describe_proxy_error(error_type, proxy).unwrap_or_else(|| raw_error.to_string());
    format!("Matrix: whoami failed — check MATRIX_ACCESS_TOKEN and MATRIX_HOMESERVER: {detail}")
}

pub fn describe_proxy_error(error_type: &str, proxy_url: Option<&str>) -> Option<String> {
    let proxy = proxy_url.unwrap_or("");
    if proxy.is_empty() || shown_in_full(proxy) {
        return None;
    }
    Some(format!(
        "{error_type} via {}",
        safe_proxy_url_for_log(proxy, proxy.len() + 64)
    ))
}
