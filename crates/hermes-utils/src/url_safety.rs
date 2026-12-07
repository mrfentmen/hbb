//! URL safety: the SSRF verdict and connect-time address policy.
//!
//! PARITY: utils/url_safety.py @ a6d60ed. Upstream tests:
//! tests/utils/test_url_safety.py, tests/utils/test_url_safety_authority.py.
//!
//! PORT SEAMS (all intentional; see PLAN.md §7):
//! - Policy values are passed in as [`UrlPolicy`], not read from config or the
//!   managed scope. Upstream reads `security.allow_private_urls`,
//!   `browser.allow_private_urls` and `security.fake_ip_ranges` itself; those
//!   files belong to the frozen `hermes-config` lane. [`policy_from_inputs`]
//!   applies the same precedence to values supplied by the caller, and
//!   [`UrlPolicy::from_process`] handles the process env for callers that have
//!   no config scope. No config value is invented or defaulted to a fake.
//! - There is no httpx in Rust. The transport lane owns its HTTP client and
//!   calls [`resolved_http_connect_ips`] at connect time; this crate provides
//!   the real verdict primitives, not a client wrapper.
//! - DNS is behind [`DnsResolver`]. [`StdResolver`] resolves with the OS;
//!   tests inject answers the way upstream patches `socket.getaddrinfo`.
//! - `async_is_safe_url` is not a separate API: verdicts are synchronous and
//!   pure; a caller that needs them off an async thread uses its own executor.

use std::error::Error;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};

use url::Url;

/// Identifying User-Agent for Hermes-owned direct downloads.
pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (compatible; HermesAgent/1.0)";

/// Cap on dialable answers returned by the connect-time check. Every answer is
/// validated, including answers past this cap.
pub const MAX_SSRF_CONNECT_IPS: usize = 8;

const PROXY_ENV_KEYS: [&str; 6] = [
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "ALL_PROXY",
    "all_proxy",
];
const BLOCKED_HOSTNAMES: [&str; 2] = ["metadata.google.internal", "metadata.goog"];
const TRUSTED_PRIVATE_IP_HOSTS: [&str; 1] = ["multimedia.nt.qq.com.cn"];

/// The effective SSRF policy for one resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlPolicy {
    /// `security.allow_private_urls` (including the legacy browser key).
    pub allow_private_urls: bool,
    /// `security.fake_ip_ranges` entries as CIDR strings.
    pub fake_ip_ranges: Vec<String>,
    /// A proxy is configured: DNS failures delegate resolution to the proxy.
    pub proxy_configured: bool,
}

impl Default for UrlPolicy {
    fn default() -> Self {
        Self {
            allow_private_urls: false,
            fake_ip_ranges: Vec::new(),
            proxy_configured: false,
        }
    }
}

impl UrlPolicy {
    /// Process-env policy for callers without a config scope. The config and
    /// managed-scope values are intentionally absent (see PORT SEAMS).
    pub fn from_process() -> Self {
        let env = std::env::var("HERMES_ALLOW_PRIVATE_URLS").ok();
        policy_from_inputs(None, env.as_deref(), None, None, &[], proxy_is_configured())
    }
}

/// True when a proxy env var is set, so DNS may be delegated to the proxy.
pub fn proxy_is_configured() -> bool {
    PROXY_ENV_KEYS
        .iter()
        .any(|key| std::env::var(key).map(|v| !v.is_empty()).unwrap_or(false))
}

fn config_truthy(value: &str) -> bool {
    matches!(
        value.trim().to_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// Resolve the effective policy from the active scope's values.
///
/// Order matches upstream: a managed pin outranks the environment and the
/// profile; an explicit false in the environment stops the fall-through; the
/// profile's `security` key is preferred over the legacy `browser` key.
pub fn policy_from_inputs(
    managed: Option<&str>,
    env: Option<&str>,
    security: Option<&str>,
    legacy: Option<&str>,
    fake_ranges: &[String],
    proxy_configured: bool,
) -> UrlPolicy {
    if let Some(pinned) = managed {
        if !pinned.trim().is_empty() {
            return UrlPolicy {
                allow_private_urls: config_truthy(pinned),
                fake_ip_ranges: fake_ranges.to_vec(),
                proxy_configured,
            };
        }
    }
    if let Some(raw) = env {
        match raw.trim().to_lowercase().as_str() {
            "true" | "1" | "yes" => {
                return UrlPolicy {
                    allow_private_urls: true,
                    fake_ip_ranges: fake_ranges.to_vec(),
                    proxy_configured,
                }
            }
            "false" | "0" | "no" => {
                return UrlPolicy {
                    allow_private_urls: false,
                    fake_ip_ranges: fake_ranges.to_vec(),
                    proxy_configured,
                }
            }
            _ => {}
        }
    }
    let allow = security
        .filter(|v| config_truthy(v))
        .is_some()
        || legacy.filter(|v| config_truthy(v)).is_some();
    UrlPolicy {
        allow_private_urls: allow,
        fake_ip_ranges: fake_ranges.to_vec(),
        proxy_configured,
    }
}

/// Error raised when a connect-time address violates the policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsrfConnectionBlocked(pub String);

impl fmt::Display for SsrfConnectionBlocked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for SsrfConnectionBlocked {}

/// DNS resolution for URL checks. Production uses the OS resolver; tests
/// inject answers the way upstream patches `socket.getaddrinfo`.
pub trait DnsResolver {
    fn resolve(&self, host: &str, port: Option<u16>) -> Result<Vec<String>, ()>;
}

/// The real OS resolver (`socket.getaddrinfo` equivalent).
#[derive(Debug, Clone, Copy, Default)]
pub struct StdResolver;

impl DnsResolver for StdResolver {
    fn resolve(&self, host: &str, port: Option<u16>) -> Result<Vec<String>, ()> {
        (host, port.unwrap_or(0))
            .to_socket_addrs()
            .map(|addrs| addrs.map(|addr| addr.ip().to_string()).collect())
            .map_err(|_| ())
    }
}

fn edge_trim(s: &str) -> &str {
    s.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{0b}' | '\u{0c}'))
}

fn scheme_char_first(c: char) -> bool {
    c.is_ascii_alphabetic()
}

fn scheme_char_rest(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')
}

/// Minimal `urlsplit` shape: lowercase scheme, raw authority, suffix.
fn split_url(url: &str) -> Option<(String, &str, &str)> {
    let s = edge_trim(url);
    let colon = s.find(':')?;
    let scheme = &s[..colon];
    if !scheme.chars().next().is_some_and(scheme_char_first)
        || !scheme.chars().all(scheme_char_rest)
    {
        return None;
    }
    let after = &s[colon + 1..];
    if !after.starts_with("//") {
        return Some((scheme.to_lowercase(), "", after));
    }
    let rest = &after[2..];
    let auth_end = rest
        .find(|c| matches!(c, '/' | '?' | '#'))
        .unwrap_or(rest.len());
    Some((scheme.to_lowercase(), &rest[..auth_end], &rest[auth_end..]))
}

fn is_http_scheme(scheme: &str) -> bool {
    matches!(scheme, "http" | "https")
}

fn host_port(authority: &str) -> (&str, Option<&str>) {
    let after_user = authority
        .rfind('@')
        .map(|i| &authority[i + 1..])
        .unwrap_or(authority);
    if let Some(open) = after_user.find('[') {
        if let Some(close) = after_user[open..].find(']') {
            let host = &after_user[open + 1..open + close];
            let tail = &after_user[open + close + 1..];
            let port = tail.strip_prefix(':').filter(|p| !p.is_empty());
            return (host, port);
        }
    }
    match after_user.rfind(':') {
        Some(i) => (&after_user[..i], Some(&after_user[i + 1..])),
        None => (after_user, None),
    }
}

fn valid_port(port: Option<&str>) -> bool {
    match port {
        None => true,
        Some(raw) => raw.parse::<u16>().is_ok(),
    }
}

/// Why another client could read a different authority, else `None`.
fn authority_ambiguity(url: &str, floor: bool) -> Option<&'static str> {
    let s = edge_trim(url);
    let (scheme, authority, _) = split_url(s)?;
    if !is_http_scheme(&scheme) {
        return None;
    }
    if s.chars().any(|c| (c as u32) < 0x20 || c == '\u{7f}') {
        return Some("control character in URL");
    }
    if authority.is_empty() {
        return Some("authority not introduced by //");
    }
    if authority.contains('\\') {
        return Some("backslash in authority");
    }
    if floor {
        return None;
    }
    if authority.contains('@') {
        return Some("userinfo in authority");
    }
    let (host, port) = host_port(authority);
    if host.contains('%') {
        return Some("percent-encoding in host");
    }
    if host.chars().any(char::is_whitespace) {
        return Some("whitespace in host");
    }
    if !valid_port(port) {
        return Some("invalid port");
    }
    None
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("00");
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                out.push(value as char);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn idna_encode(host: &str) -> String {
    if host.is_ascii() {
        return host.to_string();
    }
    match Url::parse(&format!("http://{host}/")) {
        Ok(parsed) => parsed.host_str().unwrap_or(host).to_string(),
        Err(_) => host.replace(['。', '．', '｡'], "."),
    }
}

fn normalize_hostname(host: &str) -> String {
    host.trim().to_lowercase().trim_end_matches('.').to_string()
}

fn url_hostname(url: &str, percent_decode_host: bool) -> String {
    let Some((_, authority, _)) = split_url(url) else {
        return String::new();
    };
    let (host, _) = host_port(authority);
    let decoded = if percent_decode_host {
        percent_decode(host)
    } else {
        host.to_string()
    };
    normalize_hostname(&idna_encode(&decoded))
}

fn parse_ip(raw: &str) -> Option<IpAddr> {
    let stripped = raw.split('%').next().unwrap_or(raw);
    stripped.parse::<IpAddr>().ok()
}

/// The IPv4 an IPv6 wrapper stands for, or the input unchanged.
fn embedded_ipv4(ip: IpAddr) -> IpAddr {
    if let IpAddr::V6(v6) = ip {
        if let Some(v4) = v6.to_ipv4() {
            return IpAddr::V4(v4);
        }
        let b = v6.octets();
        if b[8] == 0xff && b[9] == 0xff && b[10] == 0 && b[11] == 0 {
            return IpAddr::V4(Ipv4Addr::new(b[12], b[13], b[14], b[15]));
        }
    }
    ip
}

fn in_v4_net(ip: Ipv4Addr, base: [u8; 4], prefix: u8) -> bool {
    let a = ip.octets();
    let full = (prefix / 8) as usize;
    if a[..full] != base[..full] {
        return false;
    }
    let rem = prefix % 8;
    if rem == 0 {
        return true;
    }
    let mask = 0xffu8 << (8 - rem);
    (a[full] ^ base[full]) & mask == 0
}

/// Cloud metadata and credential endpoints: never excused by config.
pub fn is_always_blocked_ip(ip: IpAddr) -> bool {
    match embedded_ipv4(ip) {
        IpAddr::V4(v4) => {
            matches!(
                v4,
                Ipv4Addr::new(169, 254, 169, 254)
                    | Ipv4Addr::new(169, 254, 170, 2)
                    | Ipv4Addr::new(169, 254, 169, 253)
                    | Ipv4Addr::new(100, 100, 100, 200)
            ) || in_v4_net(v4, [169, 254, 0, 0], 16)
        }
        IpAddr::V6(v6) => v6 == Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254),
    }
}

/// Private/internal/reserved classes blocked when private URLs are not allowed.
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    let ip = embedded_ipv4(ip);
    if is_always_blocked_ip(ip) {
        return true;
    }
    match ip {
        IpAddr::V4(v4) => {
            if v4.is_loopback() || v4.is_unspecified() || v4.is_multicast() || v4.is_broadcast() {
                return true;
            }
            let nets: [([u8; 4], u8); 12] = [
                ([10, 0, 0, 0], 8),
                ([172, 16, 0, 0], 12),
                ([192, 168, 0, 0], 16),
                ([0, 0, 0, 0], 8),
                ([100, 64, 0, 0], 10),
                ([198, 18, 0, 0], 15),
                ([192, 0, 0, 0], 24),
                ([192, 0, 2, 0], 24),
                ([198, 51, 100, 0], 24),
                ([203, 0, 113, 0], 24),
                ([224, 0, 0, 0], 4),
                ([240, 0, 0, 0], 4),
            ];
            nets.iter().any(|(base, prefix)| in_v4_net(v4, *base, *prefix))
        }
        IpAddr::V6(v6) => {
            if v6.is_loopback() || v6.is_unspecified() {
                return true;
            }
            let b = v6.octets();
            let ula = (b[0] & 0xfe) == 0xfc;
            let link_local = b[0] == 0xfe && (b[1] & 0xc0) == 0x80;
            let discard = b[0] == 0x01 && b[1] == 0x00 && b[2..8].iter().all(|x| *x == 0);
            let benchmark = b[0] == 0x20
                && b[1] == 0x01
                && b[2] == 0x00
                && b[3] == 0x02
                && b[4..6] == [0, 0];
            let orchid =
                b[0] == 0x20 && b[1] == 0x01 && b[2] == 0x00 && (b[3] & 0xf0) == 0x20;
            let site_local = b[0] == 0xfe && (b[1] & 0xc0) == 0xc0;
            ula || link_local || discard || benchmark || orchid || site_local
        }
    }
}

/// An IPv4/IPv6 CIDR block from `security.fake_ip_ranges`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IpNet {
    addr: IpAddr,
    prefix: u8,
}

impl IpNet {
    pub fn parse(raw: &str) -> Option<Self> {
        let (addr, prefix) = raw.trim().split_once('/')?;
        let addr: IpAddr = addr.parse().ok()?;
        let prefix: u8 = prefix.parse().ok()?;
        let max = if addr.is_ipv4() { 32 } else { 128 };
        if prefix > max {
            return None;
        }
        Some(Self { addr, prefix })
    }

    fn bytes(ip: IpAddr) -> Vec<u8> {
        match ip {
            IpAddr::V4(v4) => v4.octets().to_vec(),
            IpAddr::V6(v6) => v6.octets().to_vec(),
        }
    }

    fn contains(&self, ip: IpAddr) -> bool {
        if self.addr.is_ipv4() != ip.is_ipv4() {
            return false;
        }
        let a = Self::bytes(self.addr);
        let b = Self::bytes(ip);
        let full = (self.prefix / 8) as usize;
        if a[..full] != b[..full] {
            return false;
        }
        let rem = self.prefix % 8;
        if rem == 0 {
            return true;
        }
        let mask = 0xffu8 << (8 - rem);
        (a[full] ^ b[full]) & mask == 0
    }

    fn overlaps(&self, other: IpNet) -> bool {
        if self.addr.is_ipv4() != other.addr.is_ipv4() {
            return false;
        }
        let a = Self::bytes(self.addr);
        let b = Self::bytes(other.addr);
        let shared = self.prefix.min(other.prefix);
        let full = (shared / 8) as usize;
        if a[..full] != b[..full] {
            return false;
        }
        let rem = shared % 8;
        if rem == 0 {
            return true;
        }
        let mask = 0xffu8 << (8 - rem);
        (a[full] ^ b[full]) & mask == 0
    }
}

const UNDECLARABLE: [&str; 10] = [
    "0.0.0.0/32",
    "127.0.0.0/8",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "169.254.0.0/16",
    "100.64.0.0/10",
    "::/128",
    "::1/128",
    "fc00::/7",
];

fn declared_fake_nets(policy: &UrlPolicy) -> Vec<IpNet> {
    let undeclared: Vec<IpNet> = UNDECLARABLE
        .iter()
        .filter_map(|s| IpNet::parse(s))
        .collect();
    policy
        .fake_ip_ranges
        .iter()
        .filter_map(|s| IpNet::parse(s))
        .filter(|net| !undeclared.iter().any(|reserved| reserved.overlaps(*net)))
        .collect()
}

fn is_declared_fake_ip(ip: IpAddr, nets: &[IpNet]) -> bool {
    let ip = embedded_ipv4(ip);
    nets.iter().any(|net| net.contains(ip))
}

fn block_reason(ip: IpAddr, allow_private: bool, nets: &[IpNet]) -> Option<&'static str> {
    if is_always_blocked_ip(ip) {
        return Some("cloud metadata address");
    }
    if !allow_private && is_blocked_ip(ip) && !is_declared_fake_ip(ip, nets) {
        return Some("private/internal address");
    }
    None
}

/// The narrower floor used by callers that bypass the full check.
pub fn is_always_blocked_url_with(url: &str, resolver: &dyn DnsResolver) -> bool {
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
    if let Some(ip) = parse_ip(&hostname) {
        return is_always_blocked_ip(ip);
    }
    let Ok(answers) = resolver.resolve(&hostname, None) else {
        return false;
    };
    for raw in answers {
        if let Some(ip) = parse_ip(&raw) {
            if is_always_blocked_ip(ip) {
                return true;
            }
        }
    }
    false
}

/// Full pre-flight SSRF verdict. Fails closed on DNS errors and parse errors.
pub fn is_safe_url_with(url: &str, policy: &UrlPolicy, resolver: &dyn DnsResolver) -> bool {
    let (scheme, _, _) = match split_url(url) {
        Some(parts) => parts,
        None => return false,
    };
    if !is_http_scheme(&scheme) {
        return false;
    }
    if authority_ambiguity(url, false).is_some() {
        return false;
    }
    let hostname = url_hostname(url, false);
    if hostname.is_empty() || BLOCKED_HOSTNAMES.contains(&hostname.as_str()) {
        return false;
    }
    let nets = declared_fake_nets(policy);
    let allow_private = policy.allow_private_urls
        || (scheme == "https" && TRUSTED_PRIVATE_IP_HOSTS.contains(&hostname.as_str()));
    let answers = match resolver.resolve(&hostname, None) {
        Ok(answers) => answers,
        Err(_) => {
            return parse_ip(&hostname).is_none() && policy.proxy_configured;
        }
    };
    for raw in answers {
        let Some(ip) = parse_ip(&raw) else {
            return false;
        };
        if block_reason(ip, allow_private, &nets).is_some() {
            return false;
        }
    }
    true
}

/// Process-policy convenience wrapper. See PORT SEAMS for the config gap.
pub fn is_safe_url(url: &str) -> bool {
    is_safe_url_with(url, &UrlPolicy::from_process(), &StdResolver)
}

/// Process-policy convenience wrapper for the narrower floor.
pub fn is_always_blocked_url(url: &str) -> bool {
    is_always_blocked_url_with(url, &StdResolver)
}

/// Re-resolve and validate at TCP connect time; return dialable IP strings.
///
/// Every answer is validated, even past [`MAX_SSRF_CONNECT_IPS`]. Host/SNI
/// stay on the caller's original hostname.
pub fn resolved_http_connect_ips(
    host: &str,
    port: u16,
    scheme: &str,
    policy: &UrlPolicy,
    resolver: &dyn DnsResolver,
) -> Result<Vec<String>, SsrfConnectionBlocked> {
    let hostname = normalize_hostname(host);
    if hostname.is_empty() {
        return Err(SsrfConnectionBlocked(
            "Blocked request with empty hostname".to_string(),
        ));
    }
    if BLOCKED_HOSTNAMES.contains(&hostname.as_str()) {
        return Err(SsrfConnectionBlocked(format!(
            "Blocked request to internal hostname: {hostname}"
        )));
    }
    let nets = declared_fake_nets(policy);
    let allow_private = policy.allow_private_urls
        || (scheme == "https" && TRUSTED_PRIVATE_IP_HOSTS.contains(&hostname.as_str()));
    let answers = resolver.resolve(&hostname, Some(port)).map_err(|_| {
        SsrfConnectionBlocked(format!(
            "Blocked request - DNS resolution failed for: {hostname}"
        ))
    })?;
    let mut safe: Vec<String> = Vec::new();
    for raw in answers {
        let ip = parse_ip(&raw).ok_or_else(|| {
            SsrfConnectionBlocked(format!(
                "Blocked request - unparseable IP address {raw:?} for hostname {hostname}"
            ))
        })?;
        if let Some(reason) = block_reason(ip, allow_private, &nets) {
            return Err(SsrfConnectionBlocked(format!(
                "Blocked request to {reason} during connect: {hostname} -> {raw}"
            )));
        }
        if !safe.contains(&raw) && safe.len() < MAX_SSRF_CONNECT_IPS {
            safe.push(raw);
        }
    }
    if safe.is_empty() {
        return Err(SsrfConnectionBlocked(
            "Blocked request - DNS returned no results for: {hostname}".to_string(),
        ));
    }
    Ok(safe)
}

fn quote_with_safe(s: &str, safe: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let safe_bytes = safe.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            out.push('%' as char);
            out.push(bytes[i + 1] as char);
            out.push(bytes[i + 2] as char);
            i += 3;
            continue;
        }
        if b.is_ascii_alphanumeric()
            || matches!(b, b'_' | b'.' | b'-' | b'~')
            || safe_bytes.contains(&b)
        {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
        i += 1;
    }
    out
}

/// ASCII-safe HTTP URL for Hermes-owned URL tool inputs (IRI to URI).
pub fn normalize_url_for_request(url: &str) -> String {
    let raw = edge_trim(url);
    if raw.is_empty() {
        return String::new();
    }
    // Repair model-emitted whitespace between the scheme separator and authority.
    let repaired = if let Some(idx) = raw.find("://") {
        let start = idx + 3;
        let rest = &raw[start..];
        let skip = rest.len() - rest.trim_start().len();
        if skip > 0 {
            format!("{}{}", &raw[..start], &raw[start + skip..])
        } else {
            raw.to_string()
        }
    } else {
        raw.to_string()
    };
    let Some((scheme, authority, suffix)) = split_url(&repaired) else {
        return repaired;
    };
    if !is_http_scheme(&scheme) {
        return repaired;
    }
    let (host, _) = host_port(authority);
    let netloc = if host.is_empty() {
        authority.to_string()
    } else {
        authority.replacen(host, &idna_encode(host), 1)
    };
    let (without_fragment, fragment) = match suffix.split_once('#') {
        Some((a, b)) => (a, Some(b)),
        None => (suffix, None),
    };
    let (path, query) = match without_fragment.split_once('?') {
        Some((a, b)) => (a, Some(b)),
        None => (without_fragment, None),
    };
    let safe = "/%:@!$&'()*+,;=";
    let mut out = format!("{scheme}://{netloc}{}", quote_with_safe(path, safe));
    if let Some(q) = query {
        out.push('?');
        out.push_str(&quote_with_safe(q, &format!("{safe}?")));
    }
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(&quote_with_safe(f, &format!("{safe}?")));
    }
    out
}

/// Redirect target visible from inside a response hook. `Location` is tried
/// first because `next_request` is often still `None` inside the hook.
pub fn redirect_target_from_response(
    is_redirect: bool,
    location: Option<&str>,
    response_url: &str,
    next_request_url: Option<&str>,
) -> Option<String> {
    if !is_redirect {
        return None;
    }
    if let Some(target) = location.filter(|s| !s.is_empty()) {
        return match Url::parse(response_url) {
            Ok(base) => Some(
                base.join(target)
                    .map(|u| u.to_string())
                    .unwrap_or_else(|_| target.to_string()),
            ),
            Err(_) => Some(target.to_string()),
        };
    }
    next_request_url.map(str::to_string)
}
