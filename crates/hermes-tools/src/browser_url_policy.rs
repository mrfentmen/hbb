//! URL safety for `browser_exec` (pre-scan of URL literals, hybrid local routing).
//!
//! PARITY: `tools/browser_url_policy.py` @ a6d60ed (202 LOC, ported 1:1 in
//! behavior for the ASCII/no-config paths).
//!
//! Ordered floors: cloud metadata / IMDS refused unconditionally; private
//! addresses refused unless the backend is local, the URL is served by the
//! hybrid local sidecar, or `allow_private_urls`; then the website allow/deny
//! policy.
//!
//! DIVERGENCES (each at an unported import seam; values below are supplied by
//! the caller instead of read from the missing module):
//! - `utils/url_safety.py` (unported): the always-blocked floor
//!   (`_BLOCKED_HOSTNAMES`, metadata IPs, `169.254.0.0/16`,
//!   `fd00:ec2::254`, `_authority_ambiguity(floor)`, `_url_hostname`,
//!   `_parse_ip`, `_is_always_blocked_ip`) is re-implemented here for the
//!   ASCII paths. Full `is_safe_url` needs the `security.*` toggle stack;
//!   [`is_safe_url_with_allow`] takes the resolved `allow_private` flag
//!   explicitly (default upstream is `false`). The proxy-delegation branch
//!   (DNS failure + proxy env set -> allow, proxy-side resolution) is kept.
//!   Declared fake-ip ranges (`security.fake_ip_ranges`) are empty: no host
//!   claims the exemption until the config lane lands.
//! - `agent/redact._PREFIX_RE` (unported): [`contains_secret_token`] covers
//!   the high-signal vendor prefixes from upstream `_PREFIX_PATTERNS`
//!   (`sk-`, `ctx7sk-`, `ghp_`/`github_pat_`/`gho_`/`ghu_`/`ghs_`/`ghr_`,
//!   Slack `xox*`, Google `AIza`/`GOCSPX-`/`ya29.`/`AQ.`/`1//0`, `AKIA`,
//!   Stripe `sk_live_`/`sk_test_`, `hf_`, `glpat-`, `npm_`, `xai-`, plus the
//!   same families). The full
//!   table lives in `agent/redact`; this subset is the URL-relevant part.
//!   Raw and percent-decoded forms are both scanned, catching `%2D` tricks.
//! - `browser/session_cloud.py` + `browser/session_cdp.py` (unported):
//!   [`BrowserBackend`] carries the five reads (`is_local_backend`,
//!   `allow_private_urls`, cloud provider present, CDP override present,
//!   `auto_local_for_private_urls`). Same pattern as the `ProxyConfig` seam.
//! - `tools/website_policy.py` (stub): [`WebsitePolicy`] carries the parsed
//!   blocklist (`enabled` + `pattern`/`source` rules) and
//!   [`check_website_access`] mirrors its match semantics (`*.` glob,
//!   exact-or-parent-domain, schemeless retry, fail-open left to caller).
//! - `normalize_url_for_request`: trim plus the model-whitespace repair after
//!   `://` is exact; IDNA encoding and non-ASCII percent-encoding need an
//!   `idna` crate (not a dependency), so non-ASCII hosts fold only the
//!   ideographic dots upstream also maps on IDNA failure.

use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::str::FromStr;
use std::sync::LazyLock;

use fancy_regex::Regex as FancyRegex;
use regex::Regex;

// ── Constants ────────────────────────────────────────────────────────────────

/// Host suffixes treated as private without DNS (upstream
/// `_PRIVATE_HOST_SUFFIXES`).
const PRIVATE_HOST_SUFFIXES: [&str; 4] = [".localhost", ".local", ".lan", ".internal"];

/// Hostnames always blocked (upstream `_BLOCKED_HOSTNAMES`).
const BLOCKED_HOSTNAMES: [&str; 2] = ["metadata.google.internal", "metadata.goog"];

/// Exact HTTPS hostname allowed to resolve to private/benchmark space
/// (upstream `_TRUSTED_PRIVATE_IP_HOSTS`).
const TRUSTED_PRIVATE_IP_HOST: &str = "multimedia.nt.qq.com.cn";

/// Metadata IPv4 literals (upstream `_METADATA_V4`).
const METADATA_V4: [[u8; 4]; 4] = [
    [169, 254, 169, 254],
    [169, 254, 170, 2],
    [169, 254, 169, 253],
    [100, 100, 100, 200],
];

/// `browser.allow_private_urls` legacy + `security.allow_private_urls`
/// proxy env names (upstream `_PROXY_ENV_VARS`).
const PROXY_ENV_VARS: [&str; 6] = [
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "ALL_PROXY",
    "all_proxy",
];

// ── URL literal regexes (upstream patterns verbatim; `(?i)` = re.IGNORECASE) ─

const URL_BODY_SRC: &str = r##"(?=[^\s'"`)\]<>])(?:[^\s'"`)\[\]<>]*\[[^\s'"`)\[\]<>]*\])?[^\s'"`)\]<>]*"##;

static JS_URL_LITERAL_RE: LazyLock<FancyRegex> = LazyLock::new(|| {
    FancyRegex::new(&format!(r"(?i)https?://{URL_BODY_SRC}")).expect("js url literal re")
});

static URL_OR_SCHEME_RELATIVE_RE: LazyLock<FancyRegex> = LazyLock::new(|| {
    FancyRegex::new(&format!(
        r"(?i)(?:https?://|(?<![\w:/\\])[/\\]{{2,}}(?=[^/\\\s])){URL_BODY_SRC}"
    ))
    .expect("url or scheme-relative re")
});

static URL_BODY_RE: LazyLock<FancyRegex> =
    LazyLock::new(|| FancyRegex::new(URL_BODY_SRC).expect("url body re"));

static USERINFO_TAIL_RE: LazyLock<FancyRegex> = LazyLock::new(|| {
    FancyRegex::new(r##"[^\s'"`/?#\\]*@"##).expect("userinfo tail re")
});

static LITERAL_HEAD_RE: LazyLock<FancyRegex> = LazyLock::new(|| {
    FancyRegex::new(r"(?i)(?:https?:)?[/\\]+").expect("literal head re")
});

/// High-signal vendor prefixes from upstream `_PREFIX_PATTERNS` (URL-relevant
/// subset; full table lives in `agent/redact.py`).
static SECRET_TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?:^|[^A-Za-z0-9_-])(?:sk-[A-Za-z0-9_.\-]{10,}|ctx7sk-[A-Za-z0-9_-]{10,}|ghp_[A-Za-z0-9]{10,}|github_pat_[A-Za-z0-9_]{10,}|gho_[A-Za-z0-9]{10,}|ghu_[A-Za-z0-9]{10,}|ghs_[A-Za-z0-9]{10,}|ghr_[A-Za-z0-9]{10,}|xapp-\d+-[A-Za-z0-9-]{10,}|xox[baprs]-[A-Za-z0-9-]{10,}|AIza[A-Za-z0-9_-]{30,}|GOCSPX-[A-Za-z0-9_-]{8,}|ya29\.[A-Za-z0-9_.\-]{20,}|AQ\.[A-Za-z0-9_-]{40,}|1//0[A-Za-z0-9_-]{20,}|pplx-[A-Za-z0-9]{10,}|fal_[A-Za-z0-9_-]{10,}|fc-[A-Za-z0-9]{10,}|bb_live_[A-Za-z0-9_-]{10,}|gAAAA[A-Za-z0-9_=-]{20,}|AKIA[A-Z0-9]{16}|sk_live_[A-Za-z0-9]{10,}|sk_test_[A-Za-z0-9]{10,}|rk_live_[A-Za-z0-9]{10,}|hf_[A-Za-z0-9]{10,}|r8_[A-Za-z0-9]{10,}|npm_[A-Za-z0-9]{10,}|pypi-[A-Za-z0-9_-]{10,}|dop_v1_[A-Za-z0-9]{10,}|am_(?:org_)?[A-Za-z0-9]{20,}|sk_[A-Za-z0-9_]{10,}|tvly-(?:[A-Za-z0-9]{1,8}-){0,3}[A-Za-z0-9]{10,}|exa_[A-Za-z0-9]{10,}|gsk_[A-Za-z0-9]{10,}|xai-[A-Za-z0-9]{30,}|ntn_[A-Za-z0-9]{10,}|fw-[A-Za-z0-9]{30,}|fw_[A-Za-z0-9]{30,}|fpk_[A-Za-z0-9]{30,}|glpat-[A-Za-z0-9_-]{10,}|glsa_[A-Za-z0-9]{10,})",
    )
    .expect("secret token re")
});

// ── Caller-supplied seams ────────────────────────────────────────────────────

/// Backend reads `browser_url_policy` needs from the unported session/cloud
/// modules (same seam pattern as `ProxyConfig` in `docker_egress`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrowserBackend {
    /// Upstream `browser.session_cloud.is_local_backend()`.
    pub is_local: bool,
    /// Upstream `browser.session_cloud.allow_private_urls()`.
    pub allow_private_urls: bool,
    /// Upstream `browser.session_cloud.get_cloud_provider() is not None`.
    pub has_cloud_provider: bool,
    /// Upstream `browser.session_cdp.get_cdp_override_raw()` non-empty.
    pub cdp_override_present: bool,
    /// Upstream `browser.session_cloud.auto_local_for_private_urls()`.
    pub auto_local_for_private: bool,
}

/// One parsed website blocklist rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebsiteRule {
    pub pattern: String,
    pub source: String,
}

/// Parsed website blocklist (upstream `load_website_blocklist` shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebsitePolicy {
    pub enabled: bool,
    pub rules: Vec<WebsiteRule>,
}

impl WebsitePolicy {
    /// Disabled policy allows everything (upstream default).
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            rules: Vec::new(),
        }
    }

    /// Upstream `check_website_access` host matching (no I/O here; the caller
    /// parsed the file-backed policy already).
    pub fn check(&self, url: &str) -> Option<PolicyBlock> {
        check_website_access(url, self)
    }
}

/// Website block metadata (upstream `check_website_access` return shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyBlock {
    pub url: String,
    pub host: String,
    pub rule: String,
    pub source: String,
}

/// Error dict (upstream `_err`: `{"success": False, "error", ...}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlPolicyError {
    pub error: String,
    pub blocked_by_policy: Option<PolicyBlock>,
}

fn policy_err(message: impl Into<String>) -> UrlPolicyError {
    UrlPolicyError {
        error: message.into(),
        blocked_by_policy: None,
    }
}

// ── Small URL helpers ────────────────────────────────────────────────────────

const EDGE_WS: [char; 6] = [' ', '\t', '\n', '\r', '\u{0b}', '\u{0c}'];

fn strip_edge(url: &str) -> &str {
    url.trim_matches(|c| EDGE_WS.contains(&c))
}

fn scheme_of(url: &str) -> String {
    match url.find("://") {
        Some(i) => url[..i].to_ascii_lowercase(),
        None => String::new(),
    }
}

fn netloc_of(url: &str) -> &str {
    let Some(pos) = url.find("://") else {
        return "";
    };
    let rest = &url[pos + 3..];
    let end = rest
        .find(['/', '?', '#'])
        .map_or(rest.len(), |i| i);
    &rest[..end]
}

/// Host of `url` in WHATWG-dialed form for ASCII names (lowercase, no
/// trailing dot). Non-ASCII maps only the ideographic dots upstream maps on
/// IDNA failure; full IDNA is deferred (no `idna` dependency).
fn host_of(url: &str) -> String {
    let authority: &str = if url.contains("://") {
        netloc_of(url)
    } else {
        // Schemeless retry (`example.com/x` parsed as `//example.com/x`).
        let t = url.trim_start_matches('/');
        let end = t.find(['/', '?', '#']).map_or(t.len(), |i| i);
        &t[..end]
    };
    let after_at = authority.rsplit('@').next().unwrap_or("");
    let raw = if let Some(rest) = after_at.strip_prefix('[') {
        rest.split(']').next().unwrap_or("").to_string()
    } else if after_at.contains(':') {
        match after_at.rsplit_once(':') {
            Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => h.to_string(),
            _ => after_at.to_string(),
        }
    } else {
        after_at.to_string()
    };
    normalize_host(&raw)
}

fn normalize_host(raw: &str) -> String {
    raw.trim().to_lowercase().trim_end_matches('.').to_string()
}

/// Upstream `_url_hostname(url, percent_decode)`.
pub fn url_hostname(url: &str, percent_decode: bool) -> String {
    let raw = host_of(&strip_edge(url).to_string());
    if raw.is_empty() {
        return String::new();
    }
    let decoded = if percent_decode {
        percent_decode_str(&raw)
    } else {
        raw
    };
    if decoded.is_ascii() {
        return normalize_host(&decoded);
    }
    // Deferred IDNA: map only the dots upstream maps on UnicodeError.
    let mapped: String = decoded
        .chars()
        .map(|c| match c {
            '。' | '．' | '｡' => '.',
            _ => c,
        })
        .collect();
    normalize_host(&mapped.to_lowercase())
}

fn percent_decode_str(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 <= bytes.len().saturating_sub(1) {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push(h << 4 | l);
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

/// Upstream `_authority_ambiguity(url, floor)`.
pub fn authority_ambiguity(url: &str, floor: bool) -> Option<String> {
    let url = strip_edge(url);
    let scheme = scheme_of(url);
    if scheme != "http" && scheme != "https" {
        return None;
    }
    if url.chars().any(|c| (c as u32) < 0x20 || (c as u32) == 0x7F) {
        return Some("control character in URL".to_string());
    }
    let netloc = netloc_of(url);
    if netloc.is_empty() {
        return Some("authority not introduced by //".to_string());
    }
    if netloc.contains('\\') {
        return Some("backslash in authority".to_string());
    }
    if floor {
        return None;
    }
    let (_, _, host) = split_userinfo(netloc);
    if netloc.contains('@') {
        let _ = host;
        return Some("userinfo in authority".to_string());
    }
    if host.contains('%') {
        return Some("percent-encoding in host".to_string());
    }
    if host.chars().any(|c| c.is_whitespace()) {
        return Some("whitespace in host".to_string());
    }
    if let Some(port_err) = invalid_port(netloc) {
        return Some(port_err);
    }
    None
}

fn split_userinfo(netloc: &str) -> (&str, bool, &str) {
    match netloc.rsplit_once('@') {
        Some((user, host)) => (user, true, host),
        None => ("", false, netloc),
    }
}

fn invalid_port(netloc: &str) -> Option<String> {
    let host = netloc.rsplit('@').next().unwrap_or(netloc);
    let port = if let Some(rest) = host.strip_prefix('[') {
        match rest.split_once(']') {
            Some((_, tail)) => tail.strip_prefix(':').unwrap_or(""),
            None => return Some("invalid port".to_string()),
        }
    } else if host.contains(':') {
        match host.rsplit_once(':') {
            Some((_, p)) => p,
            None => "",
        }
    } else {
        return None;
    };
    if port.is_empty() || port.bytes().all(|b| b.is_ascii_digit()) {
        None
    } else {
        Some("invalid port".to_string())
    }
}

/// ASCII-safe request URL (trim + `:// ` repair). Non-ASCII IDNA/percent
/// encoding is deferred (no `idna` dependency); ASCII output is exact.
pub fn normalize_url_for_request(url: &str) -> String {
    let raw = url.trim();
    if raw.is_empty() {
        return raw.to_string();
    }
    let repaired = if let Some(pos) = raw.find("://") {
        let (scheme, rest) = raw.split_at(pos);
        let valid = !scheme.is_empty()
            && scheme.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
            && scheme.bytes().all(|b| {
                b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')
            });
        if valid {
            let after = rest[3..].trim_start();
            if after.len() != rest[3..].len() {
                format!("{scheme}://{after}")
            } else {
                raw.to_string()
            }
        } else {
            raw.to_string()
        }
    } else {
        raw.to_string()
    };
    if scheme_of(&repaired) != "http" && scheme_of(&repaired) != "https" {
        return repaired;
    }
    repaired
}

// ── IP helpers ───────────────────────────────────────────────────────────────

fn embedded_ipv4(ip: &IpAddr) -> IpAddr {
    let IpAddr::V6(v6) = ip else {
        return *ip;
    };
    let s = v6.segments();
    // `::ffff:a.b.c.d` (mapped) or `::ffff:0:a.b.c.d` (translated).
    let mapped = s[0] == 0 && s[1] == 0 && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0xffff;
    let translated =
        s[0] == 0 && s[1] == 0 && s[2] == 0 && s[3] == 0 && s[4] == 0xffff && s[5] == 0;
    if mapped || translated {
        let hi = s[6];
        let lo = s[7];
        return IpAddr::V4(Ipv4Addr::new(
            (hi >> 8) as u8,
            (hi & 0xff) as u8,
            (lo >> 8) as u8,
            (lo & 0xff) as u8,
        ));
    }
    *ip
}

fn is_cgnat(ip: &IpAddr) -> bool {
    match embedded_ipv4(ip) {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 100 && (o[1] & 0xc0) == 0x40
        }
        IpAddr::V6(_) => false,
    }
}

fn is_link_local(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 169 && o[1] == 254
        }
        IpAddr::V6(v6) => (v6.segments()[0] & 0xffc0) == 0xfe80,
    }
}

fn is_rfc1918_or_ula(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 10
                || (o[0] == 172 && (16..=31).contains(&o[1]))
                || (o[0] == 192 && o[1] == 168)
        }
        IpAddr::V6(v6) => (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// Upstream `_private_ip` classes: private/loopback/link-local/CGNAT.
/// Declared fake-ip ranges are empty (no exemption yet).
fn ip_is_private_addr(ip: &IpAddr) -> bool {
    ip.is_loopback() || is_rfc1918_or_ula(ip) || is_link_local(ip) || is_cgnat(ip)
}

/// Upstream `_private_ip(host)`: `None` when not an IP literal.
pub fn private_ip(host: &str) -> Option<bool> {
    match IpAddr::from_str(host) {
        Err(_) => None,
        Ok(ip) => Some(ip_is_private_addr(&ip)),
    }
}

fn is_metadata_v4(o: &[u8; 4]) -> bool {
    METADATA_V4.iter().any(|m| m == o)
}

fn is_always_blocked_ip(ip: &IpAddr) -> bool {
    match embedded_ipv4(ip) {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            is_metadata_v4(&o) || (o[0] == 169 && o[1] == 254)
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            (s == [0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254])
                || (s[0] == 0x0100 && s[1] == 0 && s[2] == 0 && s[3] == 0)
                || (s[0] == 0x2001 && s[1] == 0x0002 && s[2] == 0)
                || (s[0] == 0x2001 && (s[1] & 0xfff0) == 0x0020)
                || ((s[0] & 0xffc0) == 0xfec0)
        }
    }
}

fn is_blocked_ip(ip: &IpAddr) -> bool {
    let ip = embedded_ipv4(ip);
    if is_always_blocked_ip(&ip) {
        return true;
    }
    if ip.is_loopback() || ip.is_multicast() || ip.is_unspecified() {
        return true;
    }
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            is_rfc1918_or_ula(&ip)
                || is_link_local(&ip)
                || is_cgnat(&ip)
                || o[0] >= 240
                || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
                || (o[0] == 192 && o[1] == 0 && o[2] == 2)
                || (o[0] == 198 && o[1] == 51 && o[2] == 100)
                || (o[0] == 203 && o[1] == 0 && o[2] == 113)
                || o[0] == 0
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            is_rfc1918_or_ula(&ip)
                || is_link_local(&ip)
                || (s[0] == 0x0100 && s[1] == 0 && s[2] == 0 && s[3] == 0)
                || (s[0] == 0x2001 && s[1] == 0x0002 && s[2] == 0)
                || (s[0] == 0x2001 && (s[1] & 0xfff0) == 0x0020)
                || ((s[0] & 0xffc0) == 0xfec0)
        }
    }
}

fn resolve_ips(host: &str) -> Vec<IpAddr> {
    let h = host.split('%').next().unwrap_or(host);
    if h.is_empty() {
        return Vec::new();
    }
    let target = if h.contains(':') {
        format!("[{h}]:80")
    } else {
        format!("{h}:80")
    };
    match target.to_socket_addrs() {
        Ok(addrs) => addrs.map(|a| a.ip()).collect(),
        Err(_) => Vec::new(),
    }
}

fn proxy_configured() -> bool {
    PROXY_ENV_VARS.iter().any(|k| {
        std::env::var_os(k).is_some_and(|v| !v.to_string_lossy().trim().is_empty())
    })
}

// ── Public policy ────────────────────────────────────────────────────────────

/// Upstream `url_is_private`: literal/suffix check first, DNS only for other
/// names; DNS failures are NOT private (the backend surfaces the error).
pub fn url_is_private(url: &str) -> bool {
    let hostname = normalize_host(&host_of(url));
    if hostname.is_empty() {
        return false;
    }
    if let Some(literal) = private_ip(&hostname) {
        return literal;
    }
    if hostname == "localhost" || PRIVATE_HOST_SUFFIXES.iter().any(|s| hostname.ends_with(s)) {
        return true;
    }
    let ips = resolve_ips(&hostname);
    if ips.is_empty() {
        return false;
    }
    ips.iter().any(ip_is_private_addr)
}

/// Upstream `hybrid_routes_locally`.
pub fn hybrid_routes_locally(url: &str, backend: &BrowserBackend) -> bool {
    !backend.cdp_override_present
        && backend.has_cloud_provider
        && backend.auto_local_for_private
        && url_is_private(url)
}

/// Upstream `_secret_url_error` probe: raw and percent-decoded scans.
pub fn contains_secret_token(text: &str) -> bool {
    if SECRET_TOKEN_RE.is_match(text) {
        return true;
    }
    let decoded = percent_decode_str(text);
    decoded != text && SECRET_TOKEN_RE.is_match(&decoded)
}

fn secret_url_error(url: &str) -> Option<UrlPolicyError> {
    if contains_secret_token(url) {
        Some(policy_err(
            "Blocked: URL contains what appears to be an API key or token. Secrets must not be sent in URLs.",
        ))
    } else {
        None
    }
}

/// Upstream `is_always_blocked_url` (metadata floor only; DNS failures and
/// parse errors are NOT the floor).
pub fn is_always_blocked_url(url: &str) -> bool {
    if authority_ambiguity(url, true).is_some() {
        return true;
    }
    let hostname = url_hostname(url, true);
    if hostname.is_empty() {
        return false;
    }
    if BLOCKED_HOSTNAMES.contains(&hostname.as_str()) {
        return true;
    }
    if let Ok(ip) = IpAddr::from_str(&hostname) {
        return is_always_blocked_ip(&ip);
    }
    let ips = resolve_ips(&hostname);
    ips.iter().any(is_always_blocked_ip)
}

/// Upstream `is_safe_url` with the toggle resolved by the caller.
pub fn is_safe_url_with_allow(url: &str, allow_private: bool) -> bool {
    let scheme = scheme_of(strip_edge(url));
    if scheme != "http" && scheme != "https" {
        return false;
    }
    if authority_ambiguity(url, false).is_some() {
        return false;
    }
    let hostname = url_hostname(url, false);
    if hostname.is_empty() {
        return false;
    }
    if BLOCKED_HOSTNAMES.contains(&hostname.as_str()) {
        return false;
    }
    let allow = allow_private || (scheme == "https" && hostname == TRUSTED_PRIVATE_IP_HOST);
    let ips = resolve_ips(&hostname);
    if ips.is_empty() {
        if IpAddr::from_str(&hostname).is_err() && proxy_configured() {
            return true;
        }
        return false;
    }
    for ip in &ips {
        if is_always_blocked_ip(ip) {
            return false;
        }
        if !allow && is_blocked_ip(ip) {
            return false;
        }
    }
    true
}

/// Upstream `url_blocked` (default toggle: private blocked).
pub fn url_blocked(url: &str) -> bool {
    is_always_blocked_url(url) || !is_safe_url_with_allow(url, false)
}

/// Upstream `eval_ssrf_guard_active`.
pub fn ssrf_guard_active(backend: &BrowserBackend) -> bool {
    !backend.is_local && !backend.allow_private_urls
}

fn url_policy_error(
    url: &str,
    auto_local: bool,
    backend: &BrowserBackend,
    website: Option<&WebsitePolicy>,
) -> Option<UrlPolicyError> {
    if is_always_blocked_url(url) {
        return Some(policy_err("Blocked: URL targets a cloud metadata endpoint"));
    }
    if !backend.is_local
        && !auto_local
        && !backend.allow_private_urls
        && !is_safe_url_with_allow(url, false)
    {
        return Some(policy_err("Blocked: URL targets a private or internal address"));
    }
    if let Some(policy) = website {
        if let Some(block) = check_website_access(url, policy) {
            let message = format!(
                "Blocked by website policy: '{}' matched rule '{}' from {}",
                block.host, block.rule, block.source
            );
            return Some(UrlPolicyError {
                error: message,
                blocked_by_policy: Some(block),
            });
        }
    }
    None
}

/// Upstream `evaluate_url_safety` with the default secret probe.
pub fn evaluate_url_safety(
    url: &str,
    auto_local: bool,
    backend: &BrowserBackend,
    website: Option<&WebsitePolicy>,
) -> Option<UrlPolicyError> {
    evaluate_url_safety_with(url, auto_local, backend, website, contains_secret_token)
}

/// Upstream `evaluate_url_safety` with an injected secret probe (test seam
/// for the unported `agent/redact._PREFIX_RE` table).
pub fn evaluate_url_safety_with(
    url: &str,
    auto_local: bool,
    backend: &BrowserBackend,
    website: Option<&WebsitePolicy>,
    contains_secret: impl Fn(&str) -> bool,
) -> Option<UrlPolicyError> {
    if contains_secret(url) {
        return secret_url_error(url).or_else(|| {
            Some(policy_err(
                "Blocked: URL contains what appears to be an API key or token. Secrets must not be sent in URLs.",
            ))
        });
    }
    let normalized = normalize_url_for_request(url);
    if contains_secret(&normalized) {
        return Some(policy_err(
            "Blocked: URL contains what appears to be an API key or token. Secrets must not be sent in URLs.",
        ));
    }
    url_policy_error(&normalized, auto_local, backend, website)
}

// ── Website blocklist matching (upstream `tools/website_policy.py`) ─────────

/// Upstream `_normalize_rule`.
pub fn normalize_rule(rule: &str) -> Option<String> {
    let value = rule.trim().to_lowercase();
    if value.is_empty() || value.starts_with('#') {
        return None;
    }
    let mut value = if let Some(pos) = value.find("://") {
        let rest = &value[pos + 3..];
        if rest.is_empty() {
            return None;
        }
        // `netloc or path`: up to the first `/` is the hostish part.
        rest.split('/').next().unwrap_or("").to_string()
    } else {
        value.split('/').next().unwrap_or("").to_string()
    };
    value = value.trim().trim_end_matches('.').to_string();
    value = value.strip_prefix("www.").unwrap_or(&value).to_string();
    if value.is_empty() {
        return None;
    }
    Some(value)
}

/// Upstream `_match_host_against_rule`.
pub fn match_host_against_rule(host: &str, pattern: &str) -> bool {
    if host.is_empty() || pattern.is_empty() {
        return false;
    }
    if let Some(suffix) = pattern.strip_prefix("*.") {
        if suffix.is_empty() {
            return false;
        }
        // `fnmatch("*.example.com")` needs the dot: `example.com` itself
        // does not match.
        return host.ends_with(&format!(".{suffix}"));
    }
    host == pattern || host.ends_with(&format!(".{pattern}"))
}

/// Upstream `check_website_access` (policy already parsed by the caller).
pub fn check_website_access(url: &str, policy: &WebsitePolicy) -> Option<PolicyBlock> {
    if !policy.enabled {
        return None;
    }
    let host = normalize_host(&host_of(url));
    if host.is_empty() {
        return None;
    }
    for rule in &policy.rules {
        if match_host_against_rule(&host, &rule.pattern) {
            return Some(PolicyBlock {
                url: url.to_string(),
                host: host.clone(),
                rule: rule.pattern.clone(),
                source: rule.source.clone(),
            });
        }
    }
    None
}

// ── Literal scanning ─────────────────────────────────────────────────────────

fn find_all(re: &LazyLock<FancyRegex>, text: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    for m in re.find_iter(text) {
        let Ok(m) = m else { continue };
        out.push((m.start(), m.end(), m.as_str().to_string()));
    }
    out
}

fn find_at(re: &LazyLock<FancyRegex>, text: &str, pos: usize) -> Option<(usize, usize, String)> {
    if pos > text.len() || !text.is_char_boundary(pos) {
        return None;
    }
    let slice = &text[pos..];
    let m = re.find(slice).ok()??;
    if m.start() != 0 {
        return None;
    }
    Some((pos + m.start(), pos + m.end(), m.as_str().to_string()))
}

/// Upstream `url_literals`.
pub fn url_literals(text: &str, protocol_relative: bool) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let re = if protocol_relative {
        &URL_OR_SCHEME_RELATIVE_RE
    } else {
        &JS_URL_LITERAL_RE
    };
    let mut found: Vec<String> = Vec::new();
    for (start, end, matched) in find_all(re, text) {
        let _ = start;
        found.push(matched.clone());
        let Some((_, _, head)) = find_at(&LITERAL_HEAD_RE, &matched, 0) else {
            continue;
        };
        if matched[head.len()..].chars().any(|c| matches!(c, '/' | '?' | '#' | '\\')) {
            continue;
        }
        let Some((_, tail_end, _)) = find_at(&USERINFO_TAIL_RE, text, end) else {
            continue;
        };
        if let Some((_, _, host)) = find_at(&URL_BODY_RE, text, tail_end) {
            found.push(format!("{head}{host}"));
        }
    }
    found
        .into_iter()
        .map(|m| {
            m.trim_end_matches(|c| matches!(c, '.' | ',' | ';'))
                .to_string()
        })
        .collect()
}

/// `socket.inet_aton` spelling reader for numeric hosts (decimal, `0x` hex,
/// `0` octal, short forms like `127.1`), as browsers read them.
fn inet_aton_ipv4(text: &str) -> Option<Ipv4Addr> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let mut nums: Vec<u32> = Vec::with_capacity(parts.len());
    for p in &parts {
        if p.is_empty() {
            return None;
        }
        let (radix, digits) = if p.starts_with("0x") || p.starts_with("0X") {
            (16, &p[2..])
        } else if p.len() > 1 && p.starts_with('0') {
            (8, &p[1..])
        } else {
            (10, *p)
        };
        if digits.is_empty() {
            return None;
        }
        nums.push(u32::from_str_radix(digits, radix).ok()?);
    }
    let addr = match nums.len() {
        1 => nums[0],
        2 => {
            if nums[0] > 0xff || nums[1] > 0xff_ffff {
                return None;
            }
            (nums[0] << 24) | nums[1]
        }
        3 => {
            if nums[0] > 0xff || nums[1] > 0xff || nums[2] > 0xffff {
                return None;
            }
            (nums[0] << 24) | (nums[1] << 16) | nums[2]
        }
        4 => {
            if nums.iter().any(|&n| n > 0xff) {
                return None;
            }
            (nums[0] << 24) | (nums[1] << 16) | (nums[2] << 8) | nums[3]
        }
        _ => return None,
    };
    Some(Ipv4Addr::from(addr))
}

fn is_numeric_host(host: &str) -> bool {
    !host.is_empty()
        && host
            .chars()
            .all(|c| matches!(c, '0'..='9' | 'a'..='f' | 'x' | '.'))
}

/// Upstream `literal_targets_metadata`.
pub fn literal_targets_metadata(literal: &str) -> bool {
    if !(literal.starts_with('/') || literal.starts_with('\\')) {
        return is_always_blocked_url(literal);
    }
    let stripped = literal.trim_start_matches(['/', '\\']);
    let url = format!("http://{}", stripped.replace('\\', "/"));
    if authority_ambiguity(&url, true).is_some() {
        return true;
    }
    let host = url_hostname(&url, true);
    if host.is_empty() {
        return false;
    }
    let mut ip = IpAddr::from_str(&host).ok();
    if ip.is_none() && is_numeric_host(&host) {
        // Decimal, hex, octal or short IPv4, read as browsers do; no DNS.
        if let Some(v4) = inet_aton_ipv4(&host) {
            ip = Some(IpAddr::V4(v4));
        }
    }
    match ip {
        None => BLOCKED_HOSTNAMES.contains(&host.as_str()),
        Some(ip) => {
            BLOCKED_HOSTNAMES.contains(&host.as_str()) || is_always_blocked_ip(&ip)
        }
    }
}

/// Upstream `expression_targets_private_url`.
pub fn expression_targets_private_url(
    expression: &str,
    blocked: impl Fn(&str) -> bool,
) -> Option<String> {
    url_literals(expression, false)
        .into_iter()
        .find(|literal| blocked(literal))
}

/// Upstream default (`blocked=url_blocked`).
pub fn expression_targets_private_url_default(expression: &str) -> Option<String> {
    expression_targets_private_url(expression, url_blocked)
}
