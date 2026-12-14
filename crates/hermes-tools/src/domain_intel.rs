//! Domain intelligence — passive OSINT (subdomains, SSL, WHOIS, DNS).
//!
//! PARITY: `optional-skills/research/domain-intel/scripts/domain_intel.py`
//! @ a6d60ed (397 LOC, ported 1:1 in behavior; skill `domain-intel` 1.0.0).
//! All output shapes mirror the upstream JSON dicts exactly (same keys,
//! same status strings including em dashes, same `{"error": ...}` shapes).
//!
//! Transports use workspace deps only (`reqwest` blocking + rustls for
//! HTTPS, `std::net` for DNS/WHOIS TCP): crt.sh over HTTPS, MX/NS/TXT/CNAME
//! via Google DNS-over-HTTPS, A/AAAA via system DNS, WHOIS via TCP port 43.
//!
//! DOCUMENTED SEAM (not invented here): the live TLS peer-certificate fetch
//! (`ssl` command's handshake + `check_available`'s reachability probe) needs
//! TLS-certificate introspection, which no current `hermes-tools` dependency
//! exposes (`reqwest` negotiates TLS internally without surfacing the peer
//! cert; adding a TLS/X.509 crate is a port-coordinator decision — reported).
//! Until it lands: [`fetch_peer_cert`] returns typed
//! [`DomainIntelError::TlsUnavailable`] instead of fake data, [`check_ssl`]
//! surfaces that typed error, and [`check_available`] probes TCP port 443
//! (port-open) rather than completing a TLS handshake. Every pure step —
//! OpenSSL date parsing, expiry thresholds, subject/issuer flattening, SAN
//! shaping, report keys — is fully ported and pinned by tests.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use chrono::{DateTime, NaiveDateTime, Utc};
use regex::RegexBuilder;
use serde_json::{json, Value};
use thiserror::Error;

/// User-Agent sent on crt.sh and DNS-over-HTTPS requests.
/// PARITY: `"domain-intel-skill/1.0"`.
pub const USER_AGENT: &str = "domain-intel-skill/1.0";

/// Commands this module serves.
/// PARITY: `COMMAND_MAP` keys plus `bulk`.
pub const COMMANDS: &[&str] = &["subdomains", "ssl", "whois", "dns", "available"];

/// Default checks for [`bulk_check`] when none are given.
/// PARITY: `["ssl", "whois", "dns"]`.
pub const DEFAULT_BULK_CHECKS: &[&str] = &["ssl", "whois", "dns"];

/// Default DNS record types when none are given (also when empty: upstream
/// `if not types` treats both `None` and `[]` as default).
/// PARITY: `["A", "AAAA", "MX", "NS", "TXT", "CNAME"]`.
pub const DEFAULT_DNS_TYPES: &[&str] = &["A", "AAAA", "MX", "NS", "TXT", "CNAME"];

/// Usage text. PARITY: the script `__doc__` (commands + bulk `--checks`).
pub const USAGE: &str = "Domain Intelligence — Passive OSINT.\n\nUsage:\n    domain_intel subdomains <domain>\n    domain_intel ssl <host>\n    domain_intel whois <domain>\n    domain_intel dns <domain>\n    domain_intel available <domain>\n    domain_intel bulk <domain...> [--checks ssl,dns]\n\nAll output is structured JSON.";

const CRT_TIMEOUT_SECS: u64 = 15;
const SSL_TIMEOUT_SECS: u64 = 10;
const WHOIS_TIMEOUT_SECS: u64 = 10;
const DOH_TIMEOUT_SECS: u64 = 10;
const AVAIL_SSL_PROBE_SECS: u64 = 3;

/// Hard cap on parallel workers. PARITY: `min(max_workers, 10)`.
pub const MAX_BULK_WORKERS: usize = 10;
/// Hard cap on domains per bulk run. PARITY: `domains[:20]`.
pub const MAX_BULK_DOMAINS: usize = 20;
/// Default subdomain result limit. PARITY: `limit=200`.
pub const DEFAULT_SUBDOMAIN_LIMIT: usize = 200;

/// Typed failures. Network fallibility mirrors upstream, where socket/HTTP
/// errors propagate out of `subdomains`/`check_ssl` and are caught per-check
/// by `bulk_check` into `{"error": ...}`.
#[derive(Debug, Error)]
pub enum DomainIntelError {
    /// TCP/DNS transport failure (hostname, port 43, port 443 probes).
    #[error("network error: {0}")]
    Network(String),
    /// HTTPS fetch failure (crt.sh, DNS-over-HTTPS).
    #[error("http error: {0}")]
    Http(String),
    /// Live TLS peer-certificate fetch: no TLS-introspection dependency
    /// available (see module docs). Pure report shaping is unaffected.
    #[error("tls certificate inspection unavailable: {0}")]
    TlsUnavailable(String),
    /// CLI misuse. PARITY: usage / unknown-command messages on stderr + exit 1.
    #[error("{0}")]
    Usage(String),
}

fn net_err(e: impl std::fmt::Display) -> DomainIntelError {
    DomainIntelError::Network(e.to_string())
}

fn http_client(timeout_secs: u64) -> Result<reqwest::blocking::Client, DomainIntelError> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| DomainIntelError::Http(e.to_string()))
}

/// Percent-encode a domain/query the way `urllib.parse.quote` does for these
/// inputs (unreserved bytes pass through, everything else `%XX`).
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

// ─── Subdomain discovery (crt.sh) ──────────────────────────────────────────

/// One crt.sh log entry. PARITY: the `name_value` / `issuer_name` /
/// `not_after` fields read upstream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrtRecord {
    /// Raw `name_value` (newline-separated names, any case).
    pub name_value: String,
    /// Raw `issuer_name`.
    pub issuer_name: String,
    /// Raw `not_after` (`""` when absent).
    pub not_after: String,
}

/// Fetch raw crt.sh entries for `%25.{domain}`.
/// PARITY: the `urlopen` GET with the skill User-Agent and 15 s timeout.
pub fn fetch_crt_records(domain: &str) -> Result<Vec<CrtRecord>, DomainIntelError> {
    let url = format!(
        "https://crt.sh/?q=%25.{}&output=json",
        percent_encode(domain)
    );
    let body = http_client(CRT_TIMEOUT_SECS)?
        .get(&url)
        .header("Accept", "application/json")
        .send()
        .map_err(|e| DomainIntelError::Http(e.to_string()))?
        .text()
        .map_err(|e| DomainIntelError::Http(e.to_string()))?;
    let entries: Vec<Value> =
        serde_json::from_str(&body).map_err(|e| DomainIntelError::Http(e.to_string()))?;
    Ok(entries
        .iter()
        .map(|e| CrtRecord {
            name_value: e
                .get("name_value")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            issuer_name: e
                .get("issuer_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            not_after: e
                .get("not_after")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        })
        .collect())
}

/// Parse a crt.sh `not_after` (`%Y-%m-%dT%H:%M:%S` prefix).
fn parse_crt_date(s: &str) -> Option<DateTime<Utc>> {
    if s.len() < 19 {
        return None;
    }
    NaiveDateTime::parse_from_str(&s[..19], "%Y-%m-%dT%H:%M:%S")
        .ok()
        .map(|dt| dt.and_utc())
}

/// Filter, dedupe, sort, and cap crt.sh entries.
/// PARITY: expired certs dropped unless `include_expired` (unparsable
/// `not_after` kept, mirroring upstream's `except ValueError: pass`);
/// names stripped + lowercased, first-seen order deduped; wildcards sort
/// last then alphabetical; `count` is `min(len, limit)`.
pub fn select_subdomains(
    domain: &str,
    records: &[CrtRecord],
    include_expired: bool,
    limit: usize,
    now: DateTime<Utc>,
) -> Value {
    let mut seen = std::collections::HashSet::new();
    let mut results: Vec<Value> = Vec::new();
    for e in records {
        let expired = !include_expired
            && !e.not_after.is_empty()
            && parse_crt_date(&e.not_after).is_some_and(|dt| dt <= now);
        if expired {
            continue;
        }
        for name in e.name_value.split('\n') {
            let name = name.trim().to_lowercase();
            if name.is_empty() || !seen.insert(name.clone()) {
                continue;
            }
            results.push(json!({
                "subdomain": name,
                "issuer": e.issuer_name,
                "not_after": e.not_after,
            }));
        }
    }
    results.sort_by(|a, b| {
        let ka = (
            a["subdomain"].as_str().is_some_and(|s| s.starts_with('*')),
            a["subdomain"].as_str().unwrap_or(""),
        );
        let kb = (
            b["subdomain"].as_str().is_some_and(|s| s.starts_with('*')),
            b["subdomain"].as_str().unwrap_or(""),
        );
        ka.cmp(&kb)
    });
    let count = results.len().min(limit);
    results.truncate(limit);
    json!({"domain": domain, "count": count, "subdomains": results})
}

/// Live subdomain discovery: fetch crt.sh then select.
/// PARITY: `subdomains(domain, include_expired=False, limit=200)`.
pub fn subdomains(
    domain: &str,
    include_expired: bool,
    limit: usize,
) -> Result<Value, DomainIntelError> {
    Ok(select_subdomains(
        domain,
        &fetch_crt_records(domain)?,
        include_expired,
        limit,
        Utc::now(),
    ))
}

// ─── SSL certificate inspection ────────────────────────────────────────────

/// Peer-certificate fields as Python's `ssl.getpeercert()` + `cipher()` /
/// `version()` provide them; [`ssl_report`] shapes the output from these.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PeerCert {
    /// `subject`: RDN sequence of `(name, value)` pairs.
    pub subject: Vec<(String, String)>,
    /// `issuer`: RDN sequence of `(name, value)` pairs.
    pub issuer: Vec<(String, String)>,
    /// `subjectAltName`: `(type, value)` pairs.
    pub san: Vec<(String, String)>,
    /// Raw `notBefore` (OpenSSL format, e.g. `"Jun  9 00:00:00 2025 GMT"`).
    pub not_before: String,
    /// Raw `notAfter`.
    pub not_after: String,
    /// `s.version()` (e.g. `"TLSv1.3"`).
    pub tls_version: Option<String>,
    /// `s.cipher()[0]` (e.g. `"TLS_AES_256_GCM_SHA384"`).
    pub cipher_suite: Option<String>,
    /// `serialNumber`.
    pub serial_number: String,
}

/// Parse an OpenSSL date (`"Jun  9 00:00:00 2025 GMT"`).
/// PARITY: upstream tries `"%b %d …"` then `"%b  %d …"`; collapsing
/// whitespace first covers both (plus tab variants) with one parse.
/// Unknown timezones and garbage return `None` (upstream `ValueError → None`).
pub fn parse_openssl_date(s: &str) -> Option<DateTime<Utc>> {
    let mut parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() != 5 {
        return None;
    }
    let tz = parts.pop().expect("len checked");
    if !matches!(tz, "GMT" | "UTC" | "UT" | "Z") {
        return None;
    }
    // Zero-pad a space-padded day ("Jun  9" and "Jun 09" both parse).
    let day = if parts[1].len() == 1 {
        format!("0{}", parts[1])
    } else {
        parts[1].to_string()
    };
    let norm = format!("{} {day} {} {}", parts[0], parts[2], parts[3]);
    NaiveDateTime::parse_from_str(&norm, "%b %d %H:%M:%S %Y")
        .ok()
        .map(|dt| dt.and_utc())
}

/// Expiry verdict from days remaining.
/// PARITY: exact strings including em dashes; `None → ("unknown", false)`.
/// `days == 0` is CRITICAL (upstream `days <= 14`).
pub fn expiry_status(days: Option<i64>) -> (bool, String) {
    let Some(days) = days else {
        return (false, "unknown".to_string());
    };
    if days < 0 {
        (true, format!("EXPIRED ({} days ago)", days.abs()))
    } else if days <= 14 {
        (false, format!("CRITICAL — {days} day(s) left"))
    } else if days <= 30 {
        (false, format!("WARNING — {days} day(s) left"))
    } else {
        (false, format!("OK — {days} day(s) remaining"))
    }
}

/// Flatten an RDN sequence to a map; later pairs win.
/// PARITY: `flat()` (`r[item[0]] = item[1]` in order).
pub fn flatten_rdns(rdns: &[(String, String)]) -> Value {
    let mut map = serde_json::Map::new();
    for (k, v) in rdns {
        map.insert(k.clone(), Value::String(v.clone()));
    }
    Value::Object(map)
}

/// Shape the SSL report from already-fetched peer-cert fields.
/// PARITY: `check_ssl`'s return dict, key for key.
pub fn ssl_report(
    host: &str,
    port: u16,
    cert: &PeerCert,
    warning: Option<&str>,
    now: DateTime<Utc>,
) -> Value {
    let not_after = parse_openssl_date(&cert.not_after);
    let days = not_after.map(|dt| (dt - now).num_days());
    let (is_expired, status) = expiry_status(days);
    let not_before = parse_openssl_date(&cert.not_before);
    json!({
        "host": host,
        "port": port,
        "subject": flatten_rdns(&cert.subject),
        "issuer": flatten_rdns(&cert.issuer),
        "subject_alt_names": cert.san.iter().map(|(t, v)| format!("{t}:{v}")).collect::<Vec<_>>(),
        "not_before": not_before.map(|dt| dt.to_rfc3339()).unwrap_or_default(),
        "not_after": not_after.map(|dt| dt.to_rfc3339()).unwrap_or_default(),
        "days_remaining": days,
        "is_expired": is_expired,
        "expiry_status": status,
        "tls_version": cert.tls_version,
        "cipher_suite": cert.cipher_suite,
        "serial_number": cert.serial_number,
        "verification_warning": warning,
    })
}

/// Fetch the live peer certificate. Currently always returns
/// [`DomainIntelError::TlsUnavailable`]: see the module-level seam note.
/// Kept as the single call site so [`check_ssl`] needs no change when a
/// TLS-introspection dependency lands.
pub fn fetch_peer_cert(
    host: &str,
    _port: u16,
    _timeout: Duration,
) -> Result<PeerCert, DomainIntelError> {
    Err(DomainIntelError::TlsUnavailable(format!(
        "no TLS-introspection backend for {host}:443; add an X.509 crate to report peer certs"
    )))
}

/// Live SSL inspection: fetch the peer cert (typed unavailable until the TLS
/// seam lands) then shape the report.
/// PARITY: `check_ssl(host, port=443, timeout=10)` minus the transport seam.
pub fn check_ssl(host: &str, port: u16, timeout: Duration) -> Result<Value, DomainIntelError> {
    let cert = fetch_peer_cert(host, port, timeout)?;
    Ok(ssl_report(host, port, &cert, None, Utc::now()))
}

// ─── WHOIS lookup ──────────────────────────────────────────────────────────

/// Authoritative WHOIS server per TLD (two-part TLDs win over one-part).
/// PARITY: `WHOIS_SERVERS` verbatim (60 entries).
pub const WHOIS_SERVERS: &[(&str, &str)] = &[
    ("com", "whois.verisign-grs.com"),
    ("net", "whois.verisign-grs.com"),
    ("org", "whois.pir.org"),
    ("io", "whois.nic.io"),
    ("co", "whois.nic.co"),
    ("ai", "whois.nic.ai"),
    ("dev", "whois.nic.google"),
    ("app", "whois.nic.google"),
    ("tech", "whois.nic.tech"),
    ("shop", "whois.nic.shop"),
    ("store", "whois.nic.store"),
    ("online", "whois.nic.online"),
    ("site", "whois.nic.site"),
    ("cloud", "whois.nic.cloud"),
    ("digital", "whois.nic.digital"),
    ("media", "whois.nic.media"),
    ("blog", "whois.nic.blog"),
    ("info", "whois.afilias.net"),
    ("biz", "whois.biz"),
    ("me", "whois.nic.me"),
    ("tv", "whois.nic.tv"),
    ("cc", "whois.nic.cc"),
    ("ws", "whois.website.ws"),
    ("uk", "whois.nic.uk"),
    ("co.uk", "whois.nic.uk"),
    ("de", "whois.denic.de"),
    ("nl", "whois.domain-registry.nl"),
    ("fr", "whois.nic.fr"),
    ("it", "whois.nic.it"),
    ("es", "whois.nic.es"),
    ("pl", "whois.dns.pl"),
    ("ru", "whois.tcinet.ru"),
    ("se", "whois.iis.se"),
    ("no", "whois.norid.no"),
    ("fi", "whois.fi"),
    ("ch", "whois.nic.ch"),
    ("at", "whois.nic.at"),
    ("be", "whois.dns.be"),
    ("cz", "whois.nic.cz"),
    ("br", "whois.registro.br"),
    ("ca", "whois.cira.ca"),
    ("mx", "whois.mx"),
    ("au", "whois.auda.org.au"),
    ("jp", "whois.jprs.jp"),
    ("cn", "whois.cnnic.cn"),
    ("in", "whois.inregistry.net"),
    ("kr", "whois.kr"),
    ("sg", "whois.sgnic.sg"),
    ("hk", "whois.hkirc.hk"),
    ("tr", "whois.nic.tr"),
    ("ae", "whois.aeda.net.ae"),
    ("za", "whois.registry.net.za"),
    ("space", "whois.nic.space"),
    ("zone", "whois.nic.zone"),
    ("ninja", "whois.nic.ninja"),
    ("guru", "whois.nic.guru"),
    ("rocks", "whois.nic.rocks"),
    ("live", "whois.nic.live"),
    ("game", "whois.nic.game"),
    ("games", "whois.nic.games"),
];

/// Pick the WHOIS server for a domain: two-part TLD first, then one-part.
/// PARITY: `WHOIS_SERVERS.get(".".join(parts[-2:])) or WHOIS_SERVERS.get(parts[-1])`.
pub fn whois_server_for(domain: &str) -> Option<&'static str> {
    let parts: Vec<&str> = domain.split('.').collect();
    if parts.len() >= 2 {
        let two = format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1]);
        if let Some((_, s)) = WHOIS_SERVERS.iter().find(|(t, _)| *t == two.as_str()) {
            return Some(s);
        }
    }
    parts
        .last()
        .and_then(|tld| WHOIS_SERVERS.iter().find(|(t, _)| t == tld))
        .map(|(_, s)| *s)
}

/// Query a WHOIS server over TCP port 43.
/// PARITY: send `domain\r\n`, read to EOF (10 s timeout).
pub fn query_whois(server: &str, domain: &str) -> Result<String, DomainIntelError> {
    let timeout = Duration::from_secs(WHOIS_TIMEOUT_SECS);
    let sock = (server, 43)
        .to_socket_addrs()
        .map_err(net_err)?
        .next()
        .ok_or_else(|| DomainIntelError::Network(format!("no address for {server}")))?;
    let mut stream = TcpStream::connect_timeout(&sock, timeout).map_err(net_err)?;
    stream.set_read_timeout(Some(timeout)).map_err(net_err)?;
    stream
        .write_all(format!("{domain}\r\n").as_bytes())
        .map_err(net_err)?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(net_err)?;
    Ok(String::from_utf8_lossy(&raw).into_owned())
}

/// Normalize a WHOIS date value: first 19 chars tried against the four
/// upstream formats, emitted as RFC 3339 UTC.
/// PARITY: `("%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M:%SZ", "%Y-%m-%d %H:%M:%S",
/// "%Y-%m-%d")` on `result[field][:19]`; unparsable values pass through.
fn normalize_whois_date(s: &str) -> Option<String> {
    let head = s.get(..s.len().min(19)).unwrap_or("");
    for fmt in [
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M:%SZ",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d",
    ] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(head, fmt) {
            return Some(dt.and_utc().to_rfc3339());
        }
    }
    None
}

/// Field patterns. PARITY: the `patterns` dict, order kept.
const WHOIS_PATTERNS: &[(&str, &str)] = &[
    ("registrar", r"(?:Registrar|registrar):\s*(.+)"),
    (
        "creation_date",
        r"(?:Creation Date|Created|created):\s*(.+)",
    ),
    (
        "expiration_date",
        r"(?:Registry Expiry Date|Expiration Date|Expiry Date):\s*(.+)",
    ),
    ("updated_date", r"(?:Updated Date|Last Modified):\s*(.+)"),
    ("name_servers", r"(?:Name Server|nserver):\s*(.+)"),
    ("status", r"(?:Domain Status|status):\s*(.+)"),
    ("dnssec", r"DNSSEC:\s*(.+)"),
];

fn find_all(pattern: &str, raw: &str) -> Vec<String> {
    let re = RegexBuilder::new(pattern)
        .case_insensitive(true)
        .build()
        .expect("domain_intel: whois pattern must compile");
    re.captures_iter(raw)
        .filter_map(|c| c.get(1).map(|m| m.as_str().to_string()))
        .collect()
}

/// Parse raw WHOIS text into the result shape.
/// PARITY: `name_servers`/`status` are lowercased first-seen-deduped lists,
/// other fields are the first match stripped; the three date fields are
/// normalized and `expiration_date` gains `expiration_days_remaining` /
/// `is_expired`.
pub fn parse_whois(domain: &str, server: &str, raw: &str, now: DateTime<Utc>) -> Value {
    let mut result = serde_json::Map::new();
    result.insert("domain".to_string(), json!(domain));
    result.insert("whois_server".to_string(), json!(server));
    for (key, pat) in WHOIS_PATTERNS {
        let matches = find_all(pat, raw);
        if matches.is_empty() {
            continue;
        }
        if *key == "name_servers" || *key == "status" {
            let mut seen = std::collections::HashSet::new();
            let mut deduped = Vec::new();
            for m in matches {
                let v = m.trim().to_lowercase();
                if seen.insert(v.clone()) {
                    deduped.push(Value::String(v));
                }
            }
            result.insert((*key).to_string(), Value::Array(deduped));
        } else {
            result.insert((*key).to_string(), json!(matches[0].trim()));
        }
    }
    for field in ["creation_date", "expiration_date", "updated_date"] {
        if let Some(Value::String(s)) = result.get(field).cloned() {
            if let Some(norm) = normalize_whois_date(&s) {
                if field == "expiration_date" {
                    if let Ok(dt) = norm.parse::<DateTime<Utc>>() {
                        let days = (dt - now).num_days();
                        result.insert("expiration_days_remaining".to_string(), json!(days));
                        result.insert("is_expired".to_string(), json!(days < 0));
                    }
                }
                result.insert(field.to_string(), json!(norm));
            }
        }
    }
    Value::Object(result)
}

/// Live WHOIS lookup. Unknown TLDs and socket failures return `{"error": …}`
/// (not `Err`).
/// PARITY: `whois_lookup(domain)`.
pub fn whois_lookup(domain: &str) -> Value {
    let parts: Vec<&str> = domain.split('.').collect();
    let Some(server) = whois_server_for(domain) else {
        let tld = parts.last().copied().unwrap_or("");
        return json!({"error": format!("No WHOIS server for .{tld}")});
    };
    match query_whois(server, domain) {
        Ok(raw) => parse_whois(domain, server, &raw, Utc::now()),
        Err(e) => json!({"error": e.to_string()}),
    }
}

// ─── DNS records ───────────────────────────────────────────────────────────

/// Resolve A (or AAAA) via the system resolver, first-seen deduped.
/// PARITY: `socket.getaddrinfo` + failure → `[]`.
pub fn resolve_local(domain: &str, ipv6: bool) -> Vec<String> {
    let Ok(addrs) = (domain, 0u16).to_socket_addrs() else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for a in addrs {
        let ip = a.ip();
        if ipv6 != ip.is_ipv6() {
            continue;
        }
        let s = ip.to_string();
        if seen.insert(s.clone()) {
            out.push(s);
        }
    }
    out
}

/// Parse a Google DoH `resolve` body into answer data with trailing dots
/// stripped. PARITY: `[a["data"].strip().rstrip(".") for a in Answer if data]`.
pub fn parse_doh_answers(body: &Value) -> Vec<String> {
    body.get("Answer")
        .and_then(Value::as_array)
        .map(|answers| {
            answers
                .iter()
                .filter_map(|a| a.get("data").and_then(Value::as_str))
                .filter(|d| !d.is_empty())
                .map(|d| d.trim().trim_end_matches('.').to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// Fetch one non-A/AAAA record type via Google DNS-over-HTTPS.
/// PARITY: failures → `[]`.
pub fn doh_records(domain: &str, qtype: &str) -> Vec<String> {
    let url = format!(
        "https://dns.google/resolve?name={}&type={}",
        percent_encode(domain),
        percent_encode(qtype)
    );
    let Ok(body) = http_client(DOH_TIMEOUT_SECS)
        .and_then(|c| {
            c.get(&url)
                .send()
                .map_err(|e| DomainIntelError::Http(e.to_string()))
        })
        .and_then(|r| r.text().map_err(|e| DomainIntelError::Http(e.to_string())))
        .and_then(|t| serde_json::from_str(&t).map_err(|e| DomainIntelError::Http(e.to_string())))
    else {
        return Vec::new();
    };
    parse_doh_answers(&body)
}

/// Resolve DNS records. `None` or empty `types` selects the default set.
/// PARITY: `dns_records(domain, types=None)`.
pub fn dns_records(domain: &str, types: Option<&[&str]>) -> Value {
    let types: &[&str] = match types {
        Some(t) if !t.is_empty() => t,
        _ => DEFAULT_DNS_TYPES,
    };
    let mut records = serde_json::Map::new();
    for qtype in types {
        let values: Vec<Value> = match *qtype {
            "A" => resolve_local(domain, false)
                .into_iter()
                .map(Value::String)
                .collect(),
            "AAAA" => resolve_local(domain, true)
                .into_iter()
                .map(Value::String)
                .collect(),
            other => doh_records(domain, other)
                .into_iter()
                .map(Value::String)
                .collect(),
        };
        records.insert((*qtype).to_string(), Value::Array(values));
    }
    json!({"domain": domain, "records": records})
}

// ─── Domain availability ───────────────────────────────────────────────────

/// Passive signals behind the availability verdict.
/// PARITY: the `signals` dict in `check_available`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailabilitySignals {
    /// Resolved A addresses (empty when none).
    pub dns_a: Vec<String>,
    /// DoH NS answers (empty when none).
    pub dns_ns: Vec<String>,
    /// Port-443 reachability (TCP connect; see seam note).
    pub ssl_reachable: bool,
    /// WHOIS registered/not-found (`None` = inconclusive or no server).
    pub whois_available: Option<bool>,
    /// Human-readable WHOIS note (`"WHOIS: …"` / `"WHOIS error: …"`).
    pub whois_note: String,
}

/// Verdict + confidence from the three passive signals.
/// PARITY: the four-branch `if/elif` in `check_available`, order kept.
pub fn availability_verdict(
    dns_exists: bool,
    whois_available: Option<bool>,
    ssl_reachable: bool,
) -> (&'static str, &'static str) {
    if !dns_exists && whois_available == Some(true) {
        ("LIKELY AVAILABLE", "high")
    } else if dns_exists || whois_available == Some(false) || ssl_reachable {
        ("REGISTERED / IN USE", "high")
    } else if !dns_exists && whois_available.is_none() {
        ("POSSIBLY AVAILABLE", "medium")
    } else {
        ("UNCERTAIN", "low")
    }
}

/// Probe the WHOIS server for a bare availability signal.
/// PARITY: `no match|not found|no data found|status: free` → available;
/// `registrar:|creation date:` → registered; else inconclusive. `None`
/// server → `(None, "")`.
pub fn whois_availability_probe(domain: &str) -> (Option<bool>, String) {
    let tld = domain.rsplit('.').next().unwrap_or("");
    let server = WHOIS_SERVERS
        .iter()
        .find(|(t, _)| *t == tld)
        .map(|(_, s)| *s);
    let Some(server) = server else {
        return (None, String::new());
    };
    let raw = match query_whois(server, domain) {
        Ok(raw) => raw.to_lowercase(),
        Err(e) => return (None, format!("WHOIS error: {e}")),
    };
    if ["no match", "not found", "no data found", "status: free"]
        .iter()
        .any(|p| raw.contains(p))
    {
        (Some(true), "WHOIS: not found".to_string())
    } else if raw.contains("registrar:") || raw.contains("creation date:") {
        (Some(false), "WHOIS: registered".to_string())
    } else {
        (None, "WHOIS: inconclusive".to_string())
    }
}

/// Live availability check from passive signals.
/// PARITY: `check_available(domain)`; the SSL probe is a TCP port-443
/// connect (see seam note) with a 3 s timeout.
pub fn check_available(domain: &str) -> Value {
    let dns_a = resolve_local(domain, false);
    let dns_ns = doh_records(domain, "NS");
    let dns_exists = !dns_a.is_empty() || !dns_ns.is_empty();
    let ssl_reachable = (domain, 443u16)
        .to_socket_addrs()
        .ok()
        .and_then(|mut it| it.next())
        .is_some_and(|sock| {
            TcpStream::connect_timeout(&sock, Duration::from_secs(AVAIL_SSL_PROBE_SECS)).is_ok()
        });
    let (whois_available, whois_note) = whois_availability_probe(domain);
    let (verdict, confidence) = availability_verdict(dns_exists, whois_available, ssl_reachable);
    json!({
        "domain": domain,
        "verdict": verdict,
        "confidence": confidence,
        "signals": {
            "dns_a": dns_a,
            "dns_ns": dns_ns,
            "ssl_reachable": ssl_reachable,
            "whois_available": whois_available,
            "whois_note": whois_note,
        }
    })
}

// ─── Bulk analysis ─────────────────────────────────────────────────────────

/// Run the check dispatch for one domain, catching per-check failures.
/// PARITY: unknown checks are skipped (`if fn:`); failures → `{"error"}`.
pub fn run_one_domain<F>(domain: &str, checks: &[&str], runner: &F) -> Value
where
    F: Fn(&str, &str) -> Result<Value, DomainIntelError> + Send + Sync,
{
    let mut entry = serde_json::Map::new();
    entry.insert("domain".to_string(), json!(domain));
    for check in checks {
        if !COMMANDS.contains(check) {
            continue;
        }
        match runner(domain, check) {
            Ok(v) => {
                entry.insert((*check).to_string(), v);
            }
            Err(e) => {
                entry.insert((*check).to_string(), json!({"error": e.to_string()}));
            }
        }
    }
    Value::Object(entry)
}

/// Dispatch one live check. PARITY: `COMMAND_MAP` dispatch.
pub fn dispatch_live(domain: &str, check: &str) -> Result<Value, DomainIntelError> {
    match check {
        "subdomains" => subdomains(domain, false, DEFAULT_SUBDOMAIN_LIMIT),
        "ssl" => check_ssl(domain, 443, Duration::from_secs(SSL_TIMEOUT_SECS)),
        "whois" => Ok(whois_lookup(domain)),
        "dns" => Ok(dns_records(domain, None)),
        "available" => Ok(check_available(domain)),
        _ => Err(DomainIntelError::Usage(format!("Unknown command: {check}"))),
    }
}

/// Bulk analysis over up to 20 domains with a capped worker pool.
/// PARITY: `bulk_check(domains, checks=None, max_workers=5)`; default checks
/// `["ssl", "whois", "dns"]`; workers `min(max_workers, 10)`; results arrive
/// in completion order (upstream `as_completed`).
pub fn bulk_check(domains: &[&str], checks: Option<&[&str]>, max_workers: usize) -> Value {
    bulk_check_with(domains, checks, max_workers, &dispatch_live)
}

/// [`bulk_check`] with an injectable runner so tests exercise the fan-out
/// without touching the network. Production always uses [`dispatch_live`].
pub fn bulk_check_with<F>(
    domains: &[&str],
    checks: Option<&[&str]>,
    max_workers: usize,
    runner: &F,
) -> Value
where
    F: Fn(&str, &str) -> Result<Value, DomainIntelError> + Send + Sync,
{
    let checks: Vec<&str> = match checks {
        Some(c) if !c.is_empty() => c.to_vec(),
        _ => DEFAULT_BULK_CHECKS.to_vec(),
    };
    let domains: Vec<&str> = domains.iter().take(MAX_BULK_DOMAINS).copied().collect();
    if domains.is_empty() {
        return json!({"total": 0, "checks": checks, "results": []});
    }
    let workers = max_workers.max(1).min(MAX_BULK_WORKERS).min(domains.len());
    let next = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|s| {
        for _ in 0..workers {
            let next = Arc::clone(&next);
            let tx = tx.clone();
            let domains = &domains;
            let checks = &checks;
            s.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= domains.len() {
                    break;
                }
                let entry = run_one_domain(domains[i], checks, runner);
                if tx.send(entry).is_err() {
                    break;
                }
            });
        }
        drop(tx);
        let mut results = Vec::new();
        for entry in rx {
            results.push(entry);
        }
        json!({"total": results.len(), "checks": checks, "results": results})
    })
}

// ─── CLI entry point ─────────────────────────────────────────────────────────

/// Parsed CLI invocation. PARITY: `main()`'s argv handling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    /// `domain_intel <command> <target>` for the five single-target commands.
    Single { command: String, target: String },
    /// `domain_intel bulk <domains...> [--checks a,b]`.
    Bulk {
        domains: Vec<String>,
        checks: Option<Vec<String>>,
    },
}

/// Parse argv (without the program name).
/// PARITY: fewer than 2 args → usage error (upstream prints `__doc__`, exit
/// 1); `bulk` consumes `--checks <csv>` anywhere; unknown command →
/// `"Unknown command: …\nAvailable: …"` (upstream prints + exit 1).
pub fn parse_cli(args: &[&str]) -> Result<CliCommand, DomainIntelError> {
    if args.len() < 2 {
        return Err(DomainIntelError::Usage(USAGE.to_string()));
    }
    let command = args[0].to_lowercase();
    let rest = &args[1..];
    if command == "bulk" {
        let mut checks = None;
        let mut domains = Vec::new();
        let mut i = 0;
        while i < rest.len() {
            if rest[i] == "--checks" && i + 1 < rest.len() {
                checks = Some(
                    rest[i + 1]
                        .split(',')
                        .map(|c| c.trim().to_string())
                        .collect(),
                );
                i += 2;
            } else {
                domains.push(rest[i].to_string());
                i += 1;
            }
        }
        return Ok(CliCommand::Bulk { domains, checks });
    }
    if COMMANDS.contains(&command.as_str()) {
        return Ok(CliCommand::Single {
            command,
            target: rest[0].to_string(),
        });
    }
    Err(DomainIntelError::Usage(format!(
        "Unknown command: {}\nAvailable: {}, bulk",
        args[0],
        COMMANDS.join(", ")
    )))
}

/// Serialize a report exactly as the CLI prints it.
/// PARITY: `print(json.dumps(result, indent=2))`.
pub fn render_json(result: &Value) -> String {
    serde_json::to_string_pretty(result).unwrap_or_else(|_| "{}".to_string())
}
