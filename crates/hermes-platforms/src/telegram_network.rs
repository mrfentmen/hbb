//! Telegram network helpers: a hostname-preserving fallback transport and
//! DoH-based fallback-IP discovery, ported from
//! `plugins/platforms/telegram/telegram_network.py` @ `a6d60ed`.
//!
//! The upstream transport rewrites the request host to an IPv4 literal while
//! keeping `Host` and SNI on `api.telegram.org`. reqwest cannot set SNI
//! independently of the URL host, so the Rust path keeps the URL and pins DNS
//! with `ClientBuilder::resolve`: same TCP target, same Host header, same SNI.
//!
//! Divergences from the Python module: PTB/httpx client construction is
//! represented by [`TransportConfig`] data, not by building a Python client;
//! the classic-X25519 TLS option has no rustls equivalent and is not exposed;
//! the system-resolver leg only fed a log line upstream and is omitted; the
//! RLIMIT_NOFILE pool cap needs a libc dependency and is not applied.

use reqwest::blocking::Client;
use serde_json::Value;
use std::io::Read;
use std::net::Ipv4Addr;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Bot API host kept in the request URL, `Host` header and TLS SNI.
pub const TELEGRAM_API_HOST: &str = "api.telegram.org";
/// Fallback IPs that never count toward [`MAX_FALLBACK_IPS`].
pub const SEED_FALLBACK_IPS: [&str; 2] = ["149.154.166.110", "149.154.167.220"];
/// Maximum number of non-seed fallback IPs kept by [`cap_fallback_ips`].
pub const MAX_FALLBACK_IPS: usize = 4;
/// One request's whole fallback walk shares this CONNECT budget.
pub const WALK_CONNECT_BUDGET: Duration = Duration::from_secs(15);
/// Timeout for one DoH provider.
pub const DOH_TIMEOUT: Duration = Duration::from_secs(4);
/// Body cap for one DoH answer; a larger answer is a failed provider.
pub const DOH_MAX_BODY_BYTES: usize = 64 * 1024;

/// One DoH provider's fixed request shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DohProvider {
    pub url: &'static str,
    pub accept: Option<&'static str>,
}

/// Google and Cloudflare DNS-JSON providers, in upstream order.
pub const DOH_PROVIDERS: [DohProvider; 2] = [
    DohProvider {
        url: "https://dns.google/resolve",
        accept: None,
    },
    DohProvider {
        url: "https://cloudflare-dns.com/dns-query",
        accept: Some("application/dns-json"),
    },
];

/// `ipaddress.ip_address` + the upstream private/loopback/link-local filter.
fn usable_public_ipv4(raw: &str) -> Option<Ipv4Addr> {
    let addr = Ipv4Addr::from_str(raw.trim()).ok()?;
    let o = addr.octets();
    let internal = o[0] == 0
        || o[0] == 10
        || o[0] == 127
        || (o[0] == 100 && (64..=127).contains(&o[1]))
        || (o[0] == 169 && o[1] == 254)
        || (o[0] == 172 && (16..=31).contains(&o[1]))
        || (o[0] == 192 && o[1] == 168)
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
        || (o[0] == 198 && o[1] == 51 && o[2] == 100)
        || (o[0] == 203 && o[1] == 0 && o[2] == 113)
        || o[0] >= 240;
    (!internal).then_some(addr)
}

fn dedupe(values: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for value in values {
        if !out.contains(&value) {
            out.push(value);
        }
    }
    out
}

/// Validate and normalize fallback IPs, keeping duplicates and order.
pub fn normalize_fallback_ips<I, S>(values: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out = Vec::new();
    for value in values {
        let raw = value.as_ref().trim();
        if let Some(addr) = usable_public_ipv4(raw) {
            out.push(addr.to_string());
        }
    }
    out
}

/// Cap non-seed IPs at [`MAX_FALLBACK_IPS`]; seeds keep their place.
pub fn cap_fallback_ips<I, S>(values: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let ips = dedupe(normalize_fallback_ips(values));
    let mut out = Vec::new();
    let mut non_seed = 0;
    for ip in ips {
        if SEED_FALLBACK_IPS.contains(&ip.as_str()) {
            out.push(ip);
        } else if non_seed < MAX_FALLBACK_IPS {
            out.push(ip);
            non_seed += 1;
        }
    }
    out
}

/// `TELEGRAM_FALLBACK_IPS` CSV form: invalid and non-IPv4 parts are dropped.
pub fn parse_fallback_ip_env(value: Option<&str>) -> Vec<String> {
    value
        .map(|v| normalize_fallback_ips(v.split(',')))
        .unwrap_or_default()
}

/// The hosts checked against `NO_PROXY` before a Bot API request is sent.
pub fn proxy_target_hosts(base_url: Option<&str>, fallback_ips: &[String]) -> Vec<String> {
    if let Some(base) = base_url.filter(|v| !v.trim().is_empty()) {
        let trimmed = base.trim();
        let candidate = if trimmed.contains("://") {
            trimmed.to_string()
        } else {
            format!("https://{trimmed}")
        };
        if let Ok(parsed) = reqwest::Url::parse(&candidate) {
            if let Some(host) = parsed.host_str() {
                let port = parsed
                    .port()
                    .unwrap_or(if parsed.scheme() == "http" { 80 } else { 443 });
                let host = if host.contains(':') {
                    format!("[{host}]")
                } else {
                    host.to_string()
                };
                return vec![format!("{host}:{port}")];
            }
        }
    }
    let mut hosts = vec![TELEGRAM_API_HOST.to_string()];
    hosts.extend_from_slice(fallback_ips);
    hosts
}

/// Normalized `extra.base_url` / `extra.base_file_url` for PTB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotApiUrls {
    pub base_url: String,
    pub base_file_url: String,
}

fn bot_api_path(url: &str) -> String {
    if url.contains("://") {
        if let Ok(parsed) = reqwest::Url::parse(url) {
            return parsed.path().to_string();
        }
    }
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let before_query = rest.split(['?', '#']).next().unwrap_or(rest);
    before_query
        .find('/')
        .map_or_else(String::new, |i| before_query[i..].to_string())
}

fn norm_bot_api_url(url: &str, suffix: &str) -> String {
    let url = url.trim();
    if matches!(bot_api_path(url).as_str(), "" | "/") {
        format!("{}{}", url.trim_end_matches('/'), suffix)
    } else {
        url.to_string()
    }
}

/// A bare server URL gains the Bot API path; a configured path is kept as-is.
pub fn bot_api_urls(extra: Option<&Value>) -> Option<BotApiUrls> {
    let base = extra?.get("base_url")?.as_str()?;
    if base.trim().is_empty() {
        return None;
    }
    let file = extra
        .and_then(|e| e.get("base_file_url"))
        .and_then(Value::as_str)
        .filter(|v| !v.trim().is_empty())
        .unwrap_or(base);
    Some(BotApiUrls {
        base_url: norm_bot_api_url(base, "/bot"),
        base_file_url: norm_bot_api_url(file, "/file/bot"),
    })
}

fn env_number<T: FromStr>(key: &str, default: T) -> T {
    std::env::var(key)
        .ok()
        .and_then(|raw| {
            let raw = raw.trim();
            (!raw.is_empty()).then(|| raw.parse::<T>().ok()).flatten()
        })
        .unwrap_or(default)
}

fn positive_env_f64(key: &str, default: f64) -> f64 {
    let value = env_number(key, default);
    if value > 0.0 {
        value
    } else {
        default
    }
}

/// PTB `HTTPXRequest` sizing and timeouts (`HERMES_TELEGRAM_HTTP_*` overrides).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PtbRequestKwargs {
    pub connection_pool_size: i64,
    pub pool_timeout: f64,
    pub connect_timeout: f64,
    pub read_timeout: f64,
    pub write_timeout: f64,
    pub media_write_timeout: f64,
}

/// Read the effective PTB request sizing and timeouts.
pub fn ptb_request_kwargs() -> PtbRequestKwargs {
    PtbRequestKwargs {
        connection_pool_size: env_number("HERMES_TELEGRAM_HTTP_POOL_SIZE", 512),
        pool_timeout: env_number("HERMES_TELEGRAM_HTTP_POOL_TIMEOUT", 8.0),
        connect_timeout: env_number("HERMES_TELEGRAM_HTTP_CONNECT_TIMEOUT", 10.0),
        read_timeout: env_number("HERMES_TELEGRAM_HTTP_READ_TIMEOUT", 20.0),
        write_timeout: env_number("HERMES_TELEGRAM_HTTP_WRITE_TIMEOUT", 20.0),
        media_write_timeout: 60.0,
    }
}

/// Reused sockets for the getUpdates long poll (none on Windows).
pub fn getupdates_keepalive_connections() -> usize {
    if cfg!(windows) {
        0
    } else {
        1
    }
}

/// TCP keepalive knobs: always SO_KEEPALIVE, plus idle/interval/count where
/// the OS exposes them (Windows exposes none).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepAliveOptions {
    pub keep_alive: bool,
    pub idle_secs: Option<u32>,
    pub interval_secs: Option<u32>,
    pub count: Option<u32>,
}

/// Effective TCP keepalive settings for Telegram pools.
pub fn tcp_keepalive_socket_options() -> KeepAliveOptions {
    let supported = !cfg!(windows);
    KeepAliveOptions {
        keep_alive: true,
        idle_secs: supported.then_some(30),
        interval_secs: supported.then_some(10),
        count: supported.then_some(3),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolLimits {
    pub max_connections: usize,
    pub max_keepalive_connections: usize,
    pub keepalive_expiry: Duration,
}

/// The transport settings built for one PTB client.
#[derive(Debug, Clone, PartialEq)]
pub struct TransportConfig {
    pub kwargs: PtbRequestKwargs,
    pub fallback_ips: Vec<String>,
    pub proxy_url: Option<String>,
    pub connect_budget: Duration,
    pub keepalive: KeepAliveOptions,
    pub limits: PoolLimits,
}

/// Build the (general, getUpdates) settings. A proxy disables the IP walk.
pub fn build_ptb_requests(
    fallback_ips: &[String],
    proxy_url: Option<&str>,
) -> (TransportConfig, TransportConfig) {
    let kwargs = ptb_request_kwargs();
    let ips = if proxy_url.is_some() {
        Vec::new()
    } else {
        cap_fallback_ips(fallback_ips.iter().cloned())
    };
    let keepalive = tcp_keepalive_socket_options();
    let max_keepalive = env_number("HERMES_GATEWAY_HTTPX_MAX_KEEPALIVE", 10_usize);
    let keepalive_expiry =
        Duration::from_secs_f64(positive_env_f64("HERMES_GATEWAY_HTTPX_KEEPALIVE_EXPIRY", 2.0));
    let max_connections = kwargs.connection_pool_size.max(0) as usize;
    let general_limits = PoolLimits {
        max_connections,
        max_keepalive_connections: max_keepalive.min(max_connections),
        keepalive_expiry,
    };
    let updates_limits = PoolLimits {
        max_connections,
        max_keepalive_connections: getupdates_keepalive_connections().min(max_connections),
        keepalive_expiry,
    };
    let config = |limits| TransportConfig {
        kwargs,
        fallback_ips: ips.clone(),
        proxy_url: proxy_url.map(str::to_string),
        connect_budget: WALK_CONNECT_BUDGET,
        keepalive,
        limits,
    };
    (config(general_limits), config(updates_limits))
}

/// Where a request's TCP connection is actually made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttemptPath {
    Ip(Ipv4Addr),
    Host,
}

impl AttemptPath {
    /// Upstream path label used in diagnostics.
    pub fn label(&self) -> String {
        match self {
            Self::Ip(ip) => ip.to_string(),
            Self::Host => TELEGRAM_API_HOST.to_string(),
        }
    }
}

/// The observable request handed to a transport: URL, Host header, SNI and
/// the resolved TCP target stay separate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportRequest {
    pub method: String,
    pub url: String,
    pub host_header: String,
    pub sni_hostname: String,
    pub path: AttemptPath,
    /// CONNECT timeout already configured for this request.
    pub configured_connect: Option<Duration>,
    /// This walk path's share of the whole-walk budget.
    pub connect_budget: Option<Duration>,
}

impl TransportRequest {
    /// Build a Telegram request whose Host header and SNI are the API host.
    pub fn telegram(method: &str, url: &str) -> Self {
        let host = reqwest::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_else(|| TELEGRAM_API_HOST.to_string());
        Self {
            method: method.to_string(),
            url: url.to_string(),
            host_header: host.clone(),
            sni_hostname: host,
            path: AttemptPath::Host,
            configured_connect: None,
            connect_budget: None,
        }
    }
}

/// Re-target a request to an IPv4 literal without changing Host or SNI.
pub fn rewrite_request_for_ip(request: &TransportRequest, ip: Ipv4Addr) -> TransportRequest {
    let mut rewritten = request.clone();
    rewritten.path = AttemptPath::Ip(ip);
    rewritten
}

/// A configured connect timeout is never widened by the walk budget.
pub fn narrowed_connect_budget(
    configured: Option<Duration>,
    share: Option<Duration>,
) -> Option<Duration> {
    match (configured, share) {
        (Some(configured), Some(share)) => Some(configured.min(share)),
        (Some(configured), None) => Some(configured),
        (None, share) => share,
    }
}

/// This path's slice of the remaining walk budget. The first path keeps all
/// but one average share; later paths split what is left evenly.
pub fn connect_share(
    budget: Duration,
    order_len: usize,
    index: usize,
    elapsed: Duration,
) -> Option<Duration> {
    let remaining = budget.as_secs_f64() - elapsed.as_secs_f64();
    let paths_left = order_len.saturating_sub(index);
    if paths_left == 0 {
        return None;
    }
    let share = if remaining <= 0.0 {
        Duration::ZERO
    } else if index == 0 && paths_left > 1 {
        Duration::from_secs_f64(remaining - remaining / paths_left as f64)
    } else {
        Duration::from_secs_f64(remaining / paths_left as f64)
    };
    Some(share)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
}

/// Connect failures are retryable; other failures end the walk immediately.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportError {
    ConnectTimeout,
    ConnectError,
    Other,
}

impl TransportError {
    pub fn is_retryable(self) -> bool {
        matches!(self, Self::ConnectTimeout | Self::ConnectError)
    }

    /// Secret-free description used in diagnostics.
    pub fn description(self) -> &'static str {
        match self {
            Self::ConnectTimeout => "connect timeout",
            Self::ConnectError => "connect error",
            Self::Other => "request error",
        }
    }
}

pub trait TelegramTransport: Send {
    fn send(&self, request: &TransportRequest) -> Result<HttpResponse, TransportError>;
}

pub trait TransportFactory: Send + Sync {
    fn create(&self, path: &AttemptPath) -> Box<dyn TelegramTransport>;
}

fn classify(reqwest_error: reqwest::Error) -> TransportError {
    if reqwest_error.is_timeout() && reqwest_error.is_connect() {
        TransportError::ConnectTimeout
    } else if reqwest_error.is_connect() {
        TransportError::ConnectError
    } else {
        TransportError::Other
    }
}

/// Real blocking transport. `resolve` pins the TCP target while leaving the
/// URL (and therefore SNI) on the Telegram host.
#[derive(Debug, Default)]
pub struct ReqwestTransport;

impl TelegramTransport for ReqwestTransport {
    fn send(&self, request: &TransportRequest) -> Result<HttpResponse, TransportError> {
        let mut builder = Client::builder();
        if let Some(budget) = request.connect_budget {
            builder = builder.connect_timeout(budget);
        }
        if let AttemptPath::Ip(ip) = request.path {
            builder = builder.resolve(TELEGRAM_API_HOST, std::net::IpAddr::V4(ip));
        }
        let client = builder.build().map_err(|_| TransportError::Other)?;
        let method = reqwest::Method::from_bytes(request.method.as_bytes())
            .map_err(|_| TransportError::Other)?;
        let response = client
            .request(method, &request.url)
            .header(reqwest::header::HOST, request.host_header.as_str())
            .send()
            .map_err(classify)?;
        Ok(HttpResponse {
            status: response.status().as_u16(),
        })
    }
}

/// Default factory: each path gets a fresh client with a fresh connection.
#[derive(Debug, Default)]
pub struct ReqwestTransportFactory;

impl TransportFactory for ReqwestTransportFactory {
    fn create(&self, _path: &AttemptPath) -> Box<dyn TelegramTransport> {
        Box::new(ReqwestTransport)
    }
}

pub trait Clock: Send + Sync {
    fn now(&self) -> Instant;
}

#[derive(Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub level: LogLevel,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct WalkOutcome {
    pub response: Option<HttpResponse>,
    pub error: Option<TransportError>,
    pub logs: Vec<LogEntry>,
}

impl WalkOutcome {
    pub fn is_success(&self) -> bool {
        self.response.is_some()
    }
}

fn format_failures(failures: &[(String, String)]) -> String {
    failures
        .iter()
        .map(|(path, failure)| format!("{path} ({failure})"))
        .collect::<Vec<_>>()
        .join("; ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Sticky {
    Unset,
    Host,
    Ip(String),
}

impl Sticky {
    fn for_path(path: &AttemptPath) -> Self {
        match path {
            AttemptPath::Ip(ip) => Self::Ip(ip.to_string()),
            AttemptPath::Host => Self::Host,
        }
    }
}

/// Reach the Bot API via IPv4 literals first and the dual-stack hostname
/// last, sticking to the path that worked.
pub struct TelegramFallbackTransport {
    fallback_ips: Vec<String>,
    connect_budget: Option<Duration>,
    sticky: Sticky,
    last_failure: Option<(String, String)>,
    factory: Box<dyn TransportFactory>,
    clock: Arc<dyn Clock>,
}

impl TelegramFallbackTransport {
    pub fn new<I, S>(fallback_ips: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self::with_options(fallback_ips, None)
    }

    pub fn with_options<I, S>(fallback_ips: I, connect_budget: Option<Duration>) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self {
            fallback_ips: dedupe(normalize_fallback_ips(fallback_ips)),
            connect_budget,
            sticky: Sticky::Unset,
            last_failure: None,
            factory: Box::new(ReqwestTransportFactory),
            clock: Arc::new(SystemClock),
        }
    }

    pub fn with_factory<I, S>(
        fallback_ips: I,
        connect_budget: Option<Duration>,
        factory: Box<dyn TransportFactory>,
    ) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut transport = Self::with_options(fallback_ips, connect_budget);
        transport.factory = factory;
        transport
    }

    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// `None` = no sticky path, `Some(None)` = hostname, `Some(Some(ip))`.
    pub fn sticky_path(&self) -> Option<Option<&str>> {
        match &self.sticky {
            Sticky::Unset => None,
            Sticky::Host => Some(None),
            Sticky::Ip(ip) => Some(Some(ip.as_str())),
        }
    }

    pub fn fallback_ips(&self) -> &[String] {
        &self.fallback_ips
    }

    fn attempt_order(&self) -> Vec<AttemptPath> {
        let mut order = Vec::new();
        match &self.sticky {
            Sticky::Unset => {}
            Sticky::Host => order.push(AttemptPath::Host),
            Sticky::Ip(ip) => {
                if let Ok(parsed) = Ipv4Addr::from_str(ip) {
                    order.push(AttemptPath::Ip(parsed));
                }
            }
        }
        for ip in &self.fallback_ips {
            if let Ok(parsed) = Ipv4Addr::from_str(ip) {
                let path = AttemptPath::Ip(parsed);
                if !order.contains(&path) {
                    order.push(path);
                }
            }
        }
        if !order.contains(&AttemptPath::Host) {
            order.push(AttemptPath::Host);
        }
        order
    }

    fn share_for(&self, order_len: usize, index: usize, started: Instant) -> Option<Duration> {
        self.connect_budget.and_then(|budget| {
            connect_share(
                budget,
                order_len,
                index,
                self.clock.now().duration_since(started),
            )
        })
    }

    /// Run one request's full fallback walk, returning its response and logs.
    pub fn walk(&mut self, request: &TransportRequest) -> WalkOutcome {
        let host = reqwest::Url::parse(&request.url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string));
        if host.as_deref() != Some(TELEGRAM_API_HOST) || self.fallback_ips.is_empty() {
            let mut passthrough = request.clone();
            passthrough.path = AttemptPath::Host;
            passthrough.connect_budget = None;
            return match self.factory.create(&AttemptPath::Host).send(&passthrough) {
                Ok(response) => WalkOutcome {
                    response: Some(response),
                    error: None,
                    logs: Vec::new(),
                },
                Err(error) => WalkOutcome {
                    response: None,
                    error: Some(error),
                    logs: Vec::new(),
                },
            };
        }

        let order = self.attempt_order();
        let started = self.clock.now();
        let mut last_error = None;
        let mut failures: Vec<(String, String)> = Vec::new();
        let mut logs = Vec::new();

        for (index, path) in order.iter().enumerate() {
            let share = self.share_for(order.len(), index, started);
            if share.is_some_and(|d| d.is_zero()) && last_error.is_some() {
                break;
            }
            let mut candidate = if let AttemptPath::Ip(ip) = path {
                rewrite_request_for_ip(request, *ip)
            } else {
                request.clone()
            };
            candidate.path = path.clone();
            candidate.connect_budget = narrowed_connect_budget(request.configured_connect, share);

            match self.factory.create(path).send(&candidate) {
                Ok(response) => {
                    if let Some((failed_path, failure)) = self.last_failure.take() {
                        logs.push(LogEntry {
                            level: LogLevel::Info,
                            message: format!(
                                "Telegram API transport recovered via {} after {failed_path} failed: {failure}",
                                path.label()
                            ),
                        });
                    }
                    if self.sticky != Sticky::for_path(path) {
                        self.sticky = Sticky::for_path(path);
                        logs.push(LogEntry {
                            level: LogLevel::Info,
                            message: format!("Using sticky Telegram API path {}", path.label()),
                        });
                    }
                    return WalkOutcome {
                        response: Some(response),
                        error: None,
                        logs,
                    };
                }
                Err(error) => {
                    last_error = Some(error);
                    let path_label = path.label();
                    let failure = error.description().to_string();
                    if !error.is_retryable() {
                        if !failures.is_empty() {
                            logs.push(LogEntry {
                                level: LogLevel::Warning,
                                message: format!(
                                    "Telegram API failed on {path_label} ({failure}) after earlier paths failed: {}",
                                    format_failures(&failures)
                                ),
                            });
                        }
                        return WalkOutcome {
                            response: None,
                            error: Some(error),
                            logs,
                        };
                    }
                    self.last_failure = Some((path_label.clone(), failure.clone()));
                    failures.push((path_label.clone(), failure));
                    if self.sticky == Sticky::for_path(path) {
                        self.sticky = Sticky::Unset;
                        logs.push(LogEntry {
                            level: LogLevel::Info,
                            message: format!("Sticky Telegram path {path_label} failed; re-walking"),
                        });
                    }
                    logs.push(LogEntry {
                        level: LogLevel::Info,
                        message: format!("Telegram API path {path_label} failed"),
                    });
                }
            }
        }

        let reason = if failures.len() == order.len() {
            "unreachable via all paths"
        } else {
            "connect budget exhausted before all paths were tried"
        };
        logs.push(LogEntry {
            level: LogLevel::Warning,
            message: format!("Telegram API {reason}: {}", format_failures(&failures)),
        });
        WalkOutcome {
            response: None,
            error: last_error,
            logs,
        }
    }

    /// Result-form wrapper over [`Self::walk`] for callers that only need the
    /// response.
    pub fn handle(&mut self, request: &TransportRequest) -> Result<HttpResponse, TransportError> {
        let outcome = self.walk(request);
        match outcome.response {
            Some(response) => Ok(response),
            None => Err(outcome.error.unwrap_or(TransportError::Other)),
        }
    }
}

/// Parse one DNS-JSON answer into A-record IPs; oversized bodies are failed.
pub fn parse_doh_answer(body: &[u8]) -> Vec<String> {
    if body.len() > DOH_MAX_BODY_BYTES {
        return Vec::new();
    }
    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        return Vec::new();
    };
    let Some(answers) = value.get("Answer").and_then(Value::as_array) else {
        return Vec::new();
    };
    answers
        .iter()
        .filter_map(|answer| {
            if answer.get("type").and_then(Value::as_i64) != Some(1) {
                return None;
            }
            let raw = answer.get("data")?.as_str()?.trim();
            usable_public_ipv4(raw)?;
            Some(raw.to_string())
        })
        .collect()
}

/// Merge provider answers in order, then append the seed IPs as the tail.
pub fn merge_discovery_ips(provider_results: &[Vec<String>]) -> Vec<String> {
    let doh = provider_results
        .iter()
        .flatten()
        .cloned()
        .collect::<Vec<_>>();
    let mut validated = normalize_fallback_ips(dedupe(doh));
    if validated.is_empty() {
        return SEED_FALLBACK_IPS.iter().map(|ip| (*ip).to_string()).collect();
    }
    for seed in SEED_FALLBACK_IPS {
        if !validated.iter().any(|ip| ip == seed) {
            validated.push(seed.to_string());
        }
    }
    validated
}

/// Query both DoH providers and discover fallback IPs with real HTTPS.
pub fn discover_fallback_ips() -> Vec<String> {
    let Ok(client) = Client::builder().timeout(DOH_TIMEOUT).build() else {
        return SEED_FALLBACK_IPS.iter().map(|ip| (*ip).to_string()).collect();
    };
    let mut results = Vec::new();
    for provider in DOH_PROVIDERS {
        let mut url = match reqwest::Url::parse(provider.url) {
            Ok(url) => url,
            Err(_) => {
                results.push(Vec::new());
                continue;
            }
        };
        url.query_pairs_mut()
            .append_pair("name", TELEGRAM_API_HOST)
            .append_pair("type", "A");
        let mut request = client.get(url).header("Accept-Encoding", "identity");
        if let Some(accept) = provider.accept {
            request = request.header("Accept", accept);
        }
        let ips = match request.send() {
            Ok(response) if response.status().is_success() => {
                let mut body = Vec::new();
                // Read at most one byte past the cap: a misbehaving provider
                // is ignored instead of buffered.
                let mut capped = response.take((DOH_MAX_BODY_BYTES + 1) as u64);
                let _ = capped.read_to_end(&mut body);
                parse_doh_answer(&body)
            }
            _ => Vec::new(),
        };
        results.push(ips);
    }
    merge_discovery_ips(&results)
}
