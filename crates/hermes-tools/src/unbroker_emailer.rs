//! Programmatic opt-out email (Mode B) via injected SMTP/IMAP sessions.
//!
//! PARITY: `optional-skills/security/unbroker/scripts/emailer.py` @ a6d60ed
//! (385 LOC, whole module).
//!
//! `send()` delivers the rendered request to the broker's own opt-out
//! address and `find_verification_link()` polls the inbox for the broker's
//! confirmation mail. The agent still opens the link in its own browser.
//!
//! DOCUMENTED DIVERGENCES:
//! - Transport seam: upstream calls `smtplib`/`imaplib` directly (tests
//!   inject `_smtp_factory`/`_imap_factory`). This crate owns the
//!   security-critical behavior (recipient lock, settings inference, MIME
//!   build, TLS-required login, retry classification, rate limiting, inbox
//!   parsing, domain-scoped link scoring) and takes the socket as an
//!   [`SmtpSession`]/[`ImapSession`]. There is no default socket: adding a
//!   real SMTP/IMAP stack would need a new dependency. The caller supplies a
//!   verified-TLS transport; a session that is not TLS must complete
//!   STARTTLS before login or the send fails closed.
//! - `email_modes.extract_verification_link` is inlined here with the same
//!   link pattern, hint list, and +2/+3 scoring (`email_modes` is its own
//!   ledger row, not a dependency of this crate).
//! - `paths.data_dir()` is mirrored by [`unbroker_data_dir`] with the same
//!   `PDD_DATA_DIR` override and `HERMES_HOME`/`~/.hermes` fallback.
//! - `Date` uses `chrono::Local`, `Message-ID` uses nanos+pid (stdlib
//!   `email.utils` has no Rust equivalent here).
//! - Empty `mailto:` targets are dropped (upstream would keep the empty
//!   string); sending to nothing must fail with [`EmailerError::NoRecipient`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use chrono::Datelike;

/// Provider defaults `(domain, smtp_host, smtp_port, imap_host, imap_port)`.
pub const PROVIDERS: [(&str, &str, u16, &str, u16); 9] = [
    ("gmail.com", "smtp.gmail.com", 587, "imap.gmail.com", 993),
    (
        "googlemail.com",
        "smtp.gmail.com",
        587,
        "imap.gmail.com",
        993,
    ),
    (
        "outlook.com",
        "smtp-mail.outlook.com",
        587,
        "outlook.office365.com",
        993,
    ),
    (
        "hotmail.com",
        "smtp-mail.outlook.com",
        587,
        "outlook.office365.com",
        993,
    ),
    (
        "live.com",
        "smtp-mail.outlook.com",
        587,
        "outlook.office365.com",
        993,
    ),
    (
        "yahoo.com",
        "smtp.mail.yahoo.com",
        587,
        "imap.mail.yahoo.com",
        993,
    ),
    (
        "icloud.com",
        "smtp.mail.me.com",
        587,
        "imap.mail.me.com",
        993,
    ),
    ("me.com", "smtp.mail.me.com", 587, "imap.mail.me.com", 993),
    (
        "fastmail.com",
        "smtp.fastmail.com",
        587,
        "imap.fastmail.com",
        993,
    ),
];

/// `(smtp_host, smtp_port, imap_host, imap_port)` for a lowercased domain.
pub fn provider_lookup(domain: &str) -> Option<(&'static str, u16, &'static str, u16)> {
    PROVIDERS.iter().find(|(d, _, _, _, _)| *d == domain).map(
        |(_, smtp_host, smtp_port, imap_host, imap_port)| {
            (*smtp_host, *smtp_port, *imap_host, *imap_port)
        },
    )
}

/// Lowercased domain after the last `@`, or `""` with no `@`.
pub fn domain_of(address: &str) -> String {
    match address.rsplit_once('@') {
        Some((_, domain)) => domain.to_lowercase(),
        None => String::new(),
    }
}

/// Outgoing connection settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmtpSettings {
    pub host: String,
    pub port: u16,
    pub address: String,
    pub password: String,
}

/// Incoming connection settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImapSettings {
    pub host: String,
    pub port: u16,
    pub address: String,
    pub password: String,
}

fn env_str(env: &BTreeMap<String, String>, key: &str) -> Option<String> {
    env.get(key).filter(|v| !v.is_empty()).cloned()
}

fn parse_port(raw: Option<String>, fallback: u16) -> u16 {
    raw.and_then(|v| v.parse::<u16>().ok()).unwrap_or(fallback)
}

/// SMTP settings, or `None` when sending is not configured.
pub fn smtp_settings(env: &BTreeMap<String, String>) -> Option<SmtpSettings> {
    let address = env_str(env, "EMAIL_ADDRESS")?;
    let password = env_str(env, "EMAIL_PASSWORD")?;
    if address.is_empty() || password.is_empty() {
        return None;
    }
    let inferred = provider_lookup(&domain_of(&address));
    let host = env_str(env, "EMAIL_SMTP_HOST").or_else(|| inferred.map(|v| v.0.to_string()))?;
    if host.is_empty() {
        return None;
    }
    let port = parse_port(
        env.get("EMAIL_SMTP_PORT").cloned(),
        inferred.map(|v| v.1).unwrap_or(587),
    );
    Some(SmtpSettings {
        host,
        port,
        address,
        password,
    })
}

/// IMAP settings, or `None` when inbox reading is not configured.
pub fn imap_settings(env: &BTreeMap<String, String>) -> Option<ImapSettings> {
    let address = env_str(env, "EMAIL_ADDRESS")?;
    let password = env_str(env, "EMAIL_PASSWORD")?;
    if address.is_empty() || password.is_empty() {
        return None;
    }
    let inferred = provider_lookup(&domain_of(&address));
    let host = env_str(env, "EMAIL_IMAP_HOST").or_else(|| inferred.map(|v| v.2.to_string()))?;
    if host.is_empty() {
        return None;
    }
    let port = parse_port(
        env.get("EMAIL_IMAP_PORT").cloned(),
        inferred.map(|v| v.3).unwrap_or(993),
    );
    Some(ImapSettings {
        host,
        port,
        address,
        password,
    })
}

fn process_env_map() -> BTreeMap<String, String> {
    std::env::vars().collect()
}

/// [`smtp_settings`] against the process environment.
pub fn smtp_settings_from_process_env() -> Option<SmtpSettings> {
    smtp_settings(&process_env_map())
}

/// [`imap_settings`] against the process environment.
pub fn imap_settings_from_process_env() -> Option<ImapSettings> {
    imap_settings(&process_env_map())
}

/// Which directions of programmatic mail are configured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmailAvailability {
    pub smtp: bool,
    pub imap: bool,
}

/// `{"smtp": .., "imap": ..}` in struct form.
pub fn available(env: &BTreeMap<String, String>) -> EmailAvailability {
    EmailAvailability {
        smtp: smtp_settings(env).is_some(),
        imap: imap_settings(env).is_some(),
    }
}

/// [`available`] against the process environment.
pub fn available_from_process_env() -> EmailAvailability {
    available(&process_env_map())
}

// --- broker record ----------------------------------------------------------

/// One `{"url": ...}` link entry on the broker record.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrokerLink {
    pub url: String,
}

/// The right-to-delete lane's addresses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrokerDeletion {
    pub email: Option<String>,
}

/// The broker's declared opt-out surface (the ONLY valid recipients).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrokerOptout {
    pub email: Option<String>,
    pub deletion: Option<BrokerDeletion>,
    pub links: Vec<BrokerLink>,
    pub url: Option<String>,
}

/// The broker's searchable web surface.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrokerSearch {
    pub url: Option<String>,
}

/// Minimal broker view this module reads: ids plus opt-out/search surface.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Broker {
    pub id: String,
    pub optout: BrokerOptout,
    pub search: Option<BrokerSearch>,
}

/// Every address the broker record itself declares (the ONLY valid recipients).
pub fn broker_addresses(broker: &Broker) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(email) = broker.optout.email.as_ref().filter(|e| !e.is_empty()) {
        out.push(email.clone());
    }
    if let Some(email) = broker
        .optout
        .deletion
        .as_ref()
        .and_then(|d| d.email.as_ref())
        .filter(|e| !e.is_empty())
    {
        out.push(email.clone());
    }
    for link in &broker.optout.links {
        if link.url.to_lowercase().starts_with("mailto:") {
            let target = link.url[7..].split('?').next().unwrap_or("").to_string();
            if !target.is_empty() {
                out.push(target);
            }
        }
    }
    let mut seen = BTreeSet::new();
    let mut deduped = Vec::new();
    for addr in out {
        if seen.insert(addr.to_lowercase()) {
            deduped.push(addr);
        }
    }
    deduped
}

/// Templates start with a `Subject: ...` line; split it out for the header.
pub fn split_subject_body(text: &str) -> (String, String) {
    let mut lines = text.lines();
    match lines.next() {
        Some(first) if first.to_lowercase().starts_with("subject:") => {
            let subject = first.split_once(':').map(|(_, s)| s.trim()).unwrap_or("");
            let body = lines.collect::<Vec<_>>().join("\n");
            (
                subject.to_string(),
                body.trim_start_matches('\n').to_string(),
            )
        }
        _ => ("Data removal request".to_string(), text.to_string()),
    }
}

/// Recipient-locked payload for the browser-webmail lane (no network here).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserPayload {
    pub to: String,
    pub subject: String,
    pub body: String,
}

/// Build the `{to, subject, body}` the agent sends via browser webmail.
pub fn browser_send_payload(
    broker: &Broker,
    body_text: &str,
    to: Option<&str>,
) -> Result<BrowserPayload, EmailerError> {
    let allowed = broker_addresses(broker);
    if allowed.is_empty() {
        return Err(EmailerError::NoRecipient(broker.id.clone()));
    }
    let recipient = match to {
        Some(t) => t.to_string(),
        None => allowed[0].clone(),
    };
    if !allowed.iter().any(|a| a.eq_ignore_ascii_case(&recipient)) {
        return Err(EmailerError::RecipientNotAllowed { recipient, allowed });
    }
    let (subject, body) = split_subject_body(body_text);
    Ok(BrowserPayload {
        to: recipient,
        subject,
        body,
    })
}

// --- rate limiting ----------------------------------------------------------

/// Per-subject data dir mirror (`paths.data_dir`: `PDD_DATA_DIR` wins).
pub fn unbroker_data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("PDD_DATA_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    let home = std::env::var("HERMES_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            let fallback = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
            PathBuf::from(fallback).join(".hermes")
        });
    home.join("unbroker")
}

/// `email-rate.json` path pacing sends across CLI invocations.
pub fn default_rate_state_path() -> PathBuf {
    unbroker_data_dir().join("email-rate.json")
}

/// Pace sends across invocations; a runaway loop must not torch the account.
pub fn respect_rate_limit(
    min_interval_secs: f64,
    sleep: &mut dyn FnMut(f64),
    now: &mut dyn FnMut() -> f64,
    state_path: Option<&Path>,
) {
    if min_interval_secs <= 0.0 {
        return;
    }
    let path = match state_path {
        Some(p) => p.to_path_buf(),
        None => default_rate_state_path(),
    };
    let mut last = 0.0;
    if let Ok(raw) = std::fs::read_to_string(&path) {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
            last = value.get("last").and_then(|v| v.as_f64()).unwrap_or(0.0);
        }
    }
    let wait = min_interval_secs - (now() - last);
    if wait > 0.0 {
        sleep(wait.min(min_interval_secs));
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let stamp = now();
    let _ = std::fs::write(&path, format!("{{\"last\": {stamp}}}"));
}

// --- errors and transport seams ---------------------------------------------

/// Failures the SMTP session itself reports (classified by the transport).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmtpError {
    /// Auth, recipient/sender refused, data errors: retrying will not help.
    Permanent(String),
    /// Transient server/network failures: retried with backoff.
    Transient(String),
    /// Plaintext server will not STARTTLS: password must never go out.
    TlsNotOffered(String),
    /// Certificate did not verify: retrying the same host will not help.
    CertFailed(String),
}

impl std::fmt::Display for SmtpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Permanent(m)
            | Self::Transient(m)
            | Self::TlsNotOffered(m)
            | Self::CertFailed(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for SmtpError {}

/// Failures the IMAP session reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImapError(pub String);

impl std::fmt::Display for ImapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ImapError {}

/// Public send/fetch failures (recipient lock and TLS policy are fail-closed).
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EmailerError {
    /// `EMAIL_ADDRESS`/`EMAIL_PASSWORD` (or explicit host) missing.
    #[error("programmatic email not configured (need EMAIL_ADDRESS + EMAIL_PASSWORD, and EMAIL_SMTP_HOST for non-mainstream providers); fall back to `render-email` drafts")]
    SmtpNotConfigured,
    /// Same shape for the inbox lane.
    #[error("IMAP not configured (need EMAIL_ADDRESS + EMAIL_PASSWORD, and EMAIL_IMAP_HOST for non-mainstream providers)")]
    ImapNotConfigured,
    /// Broker declares no opt-out address at all.
    #[error("broker {0:?} declares no opt-out email address")]
    NoRecipient(String),
    /// Target is not an address the broker record declares.
    #[error("refusing to send to {recipient:?}: not an address the broker record declares (allowed: {allowed:?})")]
    RecipientNotAllowed {
        recipient: String,
        allowed: Vec<String>,
    },
    /// Plaintext server refused STARTTLS; nothing was sent or logged in.
    #[error("{0}")]
    TlsNotOffered(String),
    /// Permanent SMTP refusal (auth, recipient refused).
    #[error("SMTP permanently refused: {0}")]
    SmtpPermanent(String),
    /// Certificate presented by the SMTP host did not verify.
    #[error("SMTP certificate verification failed: {0}")]
    CertVerificationFailed(String),
    /// Transient failures exhausted `max_retries`.
    #[error("SMTP send failed after {attempts} attempts: {message}")]
    SmtpFailed { attempts: u32, message: String },
    /// IMAP lane failure.
    #[error("IMAP failed: {0}")]
    Imap(String),
}

/// An SMTP conversation; the caller supplies verified TLS underneath.
pub trait SmtpSession {
    /// `EHLO` greeting.
    fn ehlo(&mut self) -> Result<(), SmtpError>;
    /// Upgrade a plaintext connection; must verify the certificate.
    fn starttls(&mut self) -> Result<(), SmtpError>;
    /// Authenticate (only ever called over TLS).
    fn login(&mut self, user: &str, password: &str) -> Result<(), SmtpError>;
    /// Deliver the rendered RFC5322 message.
    fn send_message(&mut self, raw: &str) -> Result<(), SmtpError>;
    /// True when already running over TLS (implicit-TLS connections).
    fn is_tls(&self) -> bool;
}

/// An IMAP conversation; the caller supplies a verified-TLS connection.
pub trait ImapSession {
    /// Authenticate.
    fn login(&mut self, user: &str, password: &str) -> Result<(), ImapError>;
    /// `SELECT INBOX` read-only.
    fn select_inbox_readonly(&mut self) -> Result<(), ImapError>;
    /// Message ids `SINCE <since>` (IMAP `DD-Mon-YYYY`).
    fn search_since(&mut self, since: &str) -> Result<Vec<String>, ImapError>;
    /// Raw RFC822 bytes for one id, or `None` when skipped.
    fn fetch_rfc822(&mut self, id: &str) -> Result<Option<Vec<u8>>, ImapError>;
    /// Always called (errors ignored, like upstream's `finally`).
    fn logout(&mut self);
}

/// Knobs mirroring upstream `send()` defaults.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SendOptions {
    /// Pace sends across invocations (seconds); `0.0` disables.
    pub min_interval_secs: f64,
    /// Retries for transient failures (total tries = `max_retries + 1`).
    pub max_retries: u32,
}

impl Default for SendOptions {
    fn default() -> Self {
        Self {
            min_interval_secs: 0.0,
            max_retries: 3,
        }
    }
}

/// What a successful SMTP handoff returns (handoff, not proof of delivery).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendReceipt {
    pub to: String,
    pub subject: String,
    pub message_id: String,
    pub from: String,
    pub attempts: u32,
    pub delivery_note: &'static str,
}

/// Delivery note: acceptance is not delivery; the due-queue re-scan confirms.
pub const DELIVERY_NOTE: &str = "SMTP accepted; not proof of delivery - a bounce would arrive as inbound mail. The due-queue re-scan is the real confirmation.";

fn make_message_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("<{nanos}.{}@hermes>", std::process::id())
}

fn format_rfc2822_now() -> String {
    chrono::Local::now()
        .format("%a, %d %b %Y %H:%M:%S %z")
        .to_string()
}

fn render_message(
    from: &str,
    to: &str,
    subject: &str,
    date: &str,
    message_id: &str,
    body: &str,
) -> String {
    format!("From: {from}\r\nTo: {to}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: {message_id}\r\n\r\n{body}")
}

fn backoff_secs(attempts: u32) -> f64 {
    (1u64
        .checked_shl(attempts.saturating_sub(1).min(5))
        .unwrap_or(32) as f64)
        .min(30.0)
}

fn smtp_talk<S: SmtpSession>(
    smtp: &mut S,
    settings: &SmtpSettings,
    raw: &str,
) -> Result<(), SmtpError> {
    smtp.ehlo()?;
    if !smtp.is_tls() {
        smtp.starttls()?;
        smtp.ehlo()?;
    }
    smtp.login(&settings.address, &settings.password)?;
    smtp.send_message(raw)?;
    Ok(())
}

/// Test/network seams for [`send`]: sleep, clock, and the rate-file path.
pub struct SendSeams<'a> {
    /// `time.sleep` equivalent; records backoff in tests.
    pub sleep: &'a mut dyn FnMut(f64),
    /// `time.time` equivalent.
    pub now: &'a mut dyn FnMut() -> f64,
    /// Override for `email-rate.json` (`None` uses the data dir).
    pub rate_state: Option<&'a Path>,
}

/// Send an opt-out/legal request to the broker's own opt-out address.
pub fn send<S, F>(
    broker: &Broker,
    body_text: &str,
    to: Option<&str>,
    env: &BTreeMap<String, String>,
    mut open: F,
    opts: &SendOptions,
    seams: SendSeams<'_>,
) -> Result<SendReceipt, EmailerError>
where
    F: FnMut(&str, u16) -> Result<S, SmtpError>,
    S: SmtpSession,
{
    let settings = smtp_settings(env).ok_or(EmailerError::SmtpNotConfigured)?;
    let allowed = broker_addresses(broker);
    if allowed.is_empty() {
        return Err(EmailerError::NoRecipient(broker.id.clone()));
    }
    let recipient = match to {
        Some(t) => t.to_string(),
        None => allowed[0].clone(),
    };
    if !allowed.iter().any(|a| a.eq_ignore_ascii_case(&recipient)) {
        return Err(EmailerError::RecipientNotAllowed { recipient, allowed });
    }

    let (subject, body) = split_subject_body(body_text);
    let message_id = make_message_id();
    let date = format_rfc2822_now();
    let raw = render_message(
        &settings.address,
        &recipient,
        &subject,
        &date,
        &message_id,
        &body,
    );

    respect_rate_limit(
        opts.min_interval_secs,
        &mut *seams.sleep,
        &mut *seams.now,
        seams.rate_state,
    );

    let mut attempts: u32 = 0;
    loop {
        attempts += 1;
        let opened = open(&settings.host, settings.port);
        let mut smtp = match opened {
            Ok(s) => s,
            Err(SmtpError::Permanent(m)) => return Err(EmailerError::SmtpPermanent(m)),
            Err(SmtpError::TlsNotOffered(m)) => return Err(EmailerError::TlsNotOffered(m)),
            Err(SmtpError::CertFailed(m)) => return Err(EmailerError::CertVerificationFailed(m)),
            Err(SmtpError::Transient(m)) => {
                if attempts > opts.max_retries {
                    return Err(EmailerError::SmtpFailed {
                        attempts,
                        message: m,
                    });
                }
                (seams.sleep)(backoff_secs(attempts));
                continue;
            }
        };
        match smtp_talk(&mut smtp, &settings, &raw) {
            Ok(()) => break,
            Err(SmtpError::Permanent(m)) => return Err(EmailerError::SmtpPermanent(m)),
            Err(SmtpError::TlsNotOffered(m)) => return Err(EmailerError::TlsNotOffered(m)),
            Err(SmtpError::CertFailed(m)) => return Err(EmailerError::CertVerificationFailed(m)),
            Err(SmtpError::Transient(m)) => {
                if attempts > opts.max_retries {
                    return Err(EmailerError::SmtpFailed {
                        attempts,
                        message: m,
                    });
                }
                (seams.sleep)(backoff_secs(attempts));
            }
        }
    }
    Ok(SendReceipt {
        to: recipient,
        subject,
        message_id,
        from: settings.address,
        attempts,
        delivery_note: DELIVERY_NOTE,
    })
}

// --- inbox polling ----------------------------------------------------------

/// One fetched inbox message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxMessage {
    pub from: String,
    pub subject: String,
    pub date: String,
    pub text: String,
}

/// Newest-first fetch cap.
pub const FETCH_LIMIT: usize = 30;

fn header_block_body(raw: &[u8]) -> (&[u8], &[u8]) {
    if let Some(pos) = find_bytes(raw, b"\r\n\r\n") {
        return (&raw[..pos], &raw[pos + 4..]);
    }
    if let Some(pos) = find_bytes(raw, b"\n\n") {
        return (&raw[..pos], &raw[pos + 2..]);
    }
    (raw, &[])
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_headers(block: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(block);
    let text = text.replace("\r\n", "\n");
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.split('\n') {
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some((_, value)) = out.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            out.push((name.trim().to_lowercase(), value.trim().to_string()));
        }
    }
    out
}

fn header_value(headers: &[(String, String)], name: &str) -> String {
    headers
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| decode_rfc2047(v))
        .unwrap_or_default()
}

fn decode_rfc2047(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    loop {
        let Some(start) = rest.find("=?") else {
            out.push_str(rest);
            break;
        };
        let Some(end) = rest[start..].find("?=") else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..start]);
        let word = &rest[start + 2..start + end];
        let mut parts = word.splitn(3, '?');
        let charset = parts.next().unwrap_or("");
        let encoding = parts.next().unwrap_or("");
        let encoded = parts.next().unwrap_or("");
        let decoded = match encoding.to_ascii_lowercase().as_str() {
            "b" => decode_base64_bytes(encoded.as_bytes())
                .map(|b| decode_charset_bytes(&b, Some(charset)))
                .unwrap_or_else(|| encoded.to_string()),
            "q" => {
                let qp = encoded.replace('_', " ");
                decode_charset_bytes(&decode_quoted_printable_bytes(qp.as_bytes()), Some(charset))
            }
            _ => encoded.to_string(),
        };
        out.push_str(&decoded);
        rest = &rest[start + end + 2..];
    }
    out
}

fn b64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn decode_base64_bytes(input: &[u8]) -> Option<Vec<u8>> {
    let clean: Vec<u8> = input
        .iter()
        .filter(|b| !b.is_ascii_whitespace())
        .copied()
        .collect();
    if clean.is_empty() {
        return Some(Vec::new());
    }
    if !clean.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for chunk in clean.chunks(4) {
        let pad = chunk.iter().rev().take_while(|b| **b == b'=').count();
        if pad > 2 {
            return None;
        }
        let mut n: u32 = 0;
        for (i, b) in chunk.iter().enumerate() {
            if *b == b'=' {
                if i < 4 - pad {
                    return None;
                }
                n <<= 6;
            } else {
                n = (n << 6) | b64_value(*b)? as u32;
            }
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad == 0 {
            out.push(n as u8);
        }
    }
    Some(out)
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

fn decode_quoted_printable_bytes(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'=' {
            if i + 1 < input.len() && (input[i + 1] == b'\r' || input[i + 1] == b'\n') {
                i += 1;
                if i < input.len() && input[i] == b'\r' {
                    i += 1;
                }
                if i < input.len() && input[i] == b'\n' {
                    i += 1;
                }
                continue;
            }
            if i + 2 < input.len() {
                if let (Some(h), Some(l)) = (hex_val(input[i + 1]), hex_val(input[i + 2])) {
                    out.push(h << 4 | l);
                    i += 3;
                    continue;
                }
            }
            out.push(b'=');
            i += 1;
        } else {
            out.push(input[i]);
            i += 1;
        }
    }
    out
}

fn decode_charset_bytes(bytes: &[u8], charset: Option<&str>) -> String {
    let ascii_ish = charset.is_none()
        || charset.is_some_and(|c| {
            c.eq_ignore_ascii_case("utf-8")
                || c.eq_ignore_ascii_case("utf8")
                || c.eq_ignore_ascii_case("us-ascii")
                || c.eq_ignore_ascii_case("ascii")
        });
    if ascii_ish {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let lower = charset.unwrap_or("").to_ascii_lowercase();
    if lower == "iso-8859-1" || lower == "latin-1" || lower == "latin1" || lower == "windows-1252" {
        return bytes.iter().map(|b| *b as char).collect();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn content_type_params(value: &str) -> (String, Option<String>, Option<String>) {
    let mut parts = value.split(';');
    let mime = parts.next().unwrap_or("").trim().to_lowercase();
    let mut boundary = None;
    let mut charset = None;
    for param in parts {
        let param = param.trim();
        if let Some((k, v)) = param.split_once('=') {
            let v = v.trim().trim_matches('"').to_string();
            match k.trim().to_lowercase().as_str() {
                "boundary" => boundary = Some(v),
                "charset" => charset = Some(v),
                _ => {}
            }
        }
    }
    (mime, boundary, charset)
}

fn decode_part_bytes(payload: &[u8], cte: &str, charset: Option<&str>) -> String {
    let cte = cte.trim().to_lowercase();
    let raw = if cte == "base64" {
        decode_base64_bytes(payload).unwrap_or_else(|| payload.to_vec())
    } else if cte == "quoted-printable" {
        decode_quoted_printable_bytes(payload)
    } else {
        payload.to_vec()
    };
    let text = decode_charset_bytes(&raw, charset);
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn part_headers_cte(part_block: &[u8]) -> (Vec<(String, String)>, &[u8]) {
    let (head, body) = header_block_body(part_block);
    (parse_headers(head), body)
}

fn collect_text(mime: &str, headers: &[(String, String)], body: &[u8], out: &mut Vec<String>) {
    if mime.starts_with("multipart/") {
        let ctype = headers
            .iter()
            .find(|(n, _)| n == "content-type")
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let (_, boundary, _) = content_type_params(&ctype);
        if let Some(boundary) = boundary {
            for part in split_multipart(body, &boundary) {
                let (pheaders, pbody) = part_headers_cte(part);
                let ptype = pheaders
                    .iter()
                    .find(|(n, _)| n == "content-type")
                    .map(|(_, v)| v.clone())
                    .unwrap_or_else(|| "text/plain".to_string());
                let (pmime, _, _) = content_type_params(&ptype);
                collect_text(&pmime, &pheaders, pbody, out);
            }
        }
        return;
    }
    if mime == "text/plain" || mime == "text/html" {
        let cte = headers
            .iter()
            .find(|(n, _)| n == "content-transfer-encoding")
            .map(|(_, v)| v.as_str())
            .unwrap_or("7bit");
        let ctype = headers
            .iter()
            .find(|(n, _)| n == "content-type")
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let (_, _, charset) = content_type_params(&ctype);
        let text = decode_part_bytes(body, cte, charset.as_deref());
        if !text.is_empty() {
            out.push(text);
        }
    }
}

fn split_multipart<'a>(body: &'a [u8], boundary: &str) -> Vec<&'a [u8]> {
    let marker = format!("--{boundary}").into_bytes();
    if marker.is_empty() {
        return Vec::new();
    }
    let mut starts = Vec::new();
    let mut i = 0;
    while i + marker.len() <= body.len() {
        if &body[i..i + marker.len()] == marker.as_slice() {
            starts.push(i);
            i += marker.len();
        } else {
            i += 1;
        }
    }
    let mut parts = Vec::new();
    for (n, start) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(body.len());
        let mut part = &body[start + marker.len()..end];
        while part.starts_with(b"\r") || part.starts_with(b"\n") {
            part = &part[1..];
        }
        // The line break before the delimiter belongs to the boundary, not the
        // part body (matching parsed email payloads, which exclude it).
        if let Some(stripped) = part.strip_suffix(b"\r\n") {
            part = stripped;
        } else if let Some(stripped) = part.strip_suffix(b"\n") {
            part = stripped;
        }
        if part.starts_with(b"--") {
            continue;
        }
        if part.iter().all(|b| b.is_ascii_whitespace()) {
            continue;
        }
        parts.push(part);
    }
    parts
}

/// All `text/plain` + `text/html` content of a raw message.
pub fn message_text(raw: &[u8]) -> String {
    let (head, body) = header_block_body(raw);
    let headers = parse_headers(head);
    let ctype = headers
        .iter()
        .find(|(n, _)| n == "content-type")
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| "text/plain".to_string());
    let (mime, _, _) = content_type_params(&ctype);
    let mut chunks = Vec::new();
    if mime.starts_with("multipart/") {
        collect_text(&mime, &headers, body, &mut chunks);
    } else if mime == "text/plain" || mime == "text/html" || mime.is_empty() {
        collect_text(
            if mime.is_empty() { "text/plain" } else { &mime },
            &headers,
            body,
            &mut chunks,
        );
    } else {
        let cte = headers
            .iter()
            .find(|(n, _)| n == "content-transfer-encoding")
            .map(|(_, v)| v.as_str())
            .unwrap_or("7bit");
        let (_, _, charset) = content_type_params(&ctype);
        let text = decode_part_bytes(body, cte, charset.as_deref());
        if !text.is_empty() {
            chunks.push(text);
        }
    }
    chunks.join("\n")
}

/// Parsed headers plus joined body text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEmail {
    pub from: String,
    pub subject: String,
    pub date: String,
    pub text: String,
}

/// Parse raw RFC822 bytes into headers and body text.
pub fn parse_email_bytes(raw: &[u8]) -> ParsedEmail {
    let (head, _) = header_block_body(raw);
    let headers = parse_headers(head);
    ParsedEmail {
        from: header_value(&headers, "from"),
        subject: header_value(&headers, "subject"),
        date: header_value(&headers, "date"),
        text: message_text(raw),
    }
}

/// Domains this broker legitimately mails from (registrable-ish tails).
pub fn broker_domains(broker: &Broker) -> Vec<String> {
    let mut domains: Vec<String> = Vec::new();
    let mut push_url = |url: &str| {
        let low = url.to_lowercase();
        for scheme in ["http://", "https://"] {
            if let Some(after) = low.split_once(scheme).map(|(_, rest)| rest) {
                let host = after.split('/').next().unwrap_or("").to_string();
                if !host.is_empty() {
                    domains.push(host.strip_prefix("www.").unwrap_or(&host).to_string());
                }
                break;
            }
        }
    };
    if let Some(url) = broker.optout.url.as_deref() {
        push_url(url);
    }
    if let Some(url) = broker.search.as_ref().and_then(|s| s.url.as_deref()) {
        push_url(url);
    }
    if let Some(email) = broker.optout.email.as_deref() {
        if email.contains('@') {
            domains.push(domain_of(email));
        }
    }
    let mut tails = BTreeSet::new();
    for domain in domains.iter().filter(|d| !d.is_empty()) {
        let labels: Vec<&str> = domain.split('.').collect();
        let tail = if labels.len() >= 2 {
            labels[labels.len() - 2..].join(".")
        } else {
            domain.clone()
        };
        tails.insert(tail);
    }
    tails.into_iter().collect()
}

const VERIFY_HINTS: [&str; 8] = [
    "opt",
    "remov",
    "verif",
    "confirm",
    "unsubscrib",
    "suppress",
    "delete",
    "privacy",
];

fn broker_link_domain(broker: &Broker) -> String {
    let url = broker
        .optout
        .url
        .as_deref()
        .or_else(|| broker.search.as_ref().and_then(|s| s.url.as_deref()))
        .unwrap_or("");
    let low = url.to_lowercase();
    for scheme in ["http://", "https://"] {
        if let Some(after) = low.split_once(scheme).map(|(_, rest)| rest) {
            let host = after.split('/').next().unwrap_or("");
            return host.replace("www.", "");
        }
    }
    String::new()
}

fn find_links(text: &str) -> Vec<String> {
    let pattern = regex::Regex::new(r#"(?i)https?://[^\s"'<>)\]]+"#).expect("link pattern");
    pattern
        .find_iter(text)
        .map(|m| m.as_str().to_string())
        .collect()
}

/// Most likely opt-out/verification link; phishing-shaped links score 0.
pub fn extract_verification_link(email_body: &str, broker: &Broker) -> Option<String> {
    let candidates = find_links(email_body);
    if candidates.is_empty() {
        return None;
    }
    let domain = broker_link_domain(broker);
    let mut best_score = 0;
    let mut best_link = None;
    for link in candidates {
        let low = link.to_lowercase();
        let mut score = 0;
        if VERIFY_HINTS.iter().any(|h| low.contains(h)) {
            score += 2;
        }
        if !domain.is_empty() && low.contains(&domain) {
            score += 3;
        }
        if score > best_score {
            best_score = score;
            best_link = Some(link);
        }
    }
    best_link
}

/// A broker verification link plus the message it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedLink {
    pub link: String,
    pub from: String,
    pub subject: String,
    pub date: String,
}

/// Pure: find the broker's verification link in already-fetched messages.
pub fn link_from_messages(messages: &[InboxMessage], broker: &Broker) -> Option<VerifiedLink> {
    let domains = broker_domains(broker);
    for message in messages {
        let sender = message.from.to_lowercase();
        let text_low = message.text.to_lowercase();
        let sender_match = domains.iter().any(|d| !d.is_empty() && sender.contains(d));
        let body_match = domains
            .iter()
            .any(|d| !d.is_empty() && text_low.contains(d));
        if !(sender_match || body_match) {
            continue;
        }
        if let Some(link) = extract_verification_link(&message.text, broker) {
            return Some(VerifiedLink {
                link,
                from: message.from.clone(),
                subject: message.subject.clone(),
                date: message.date.clone(),
            });
        }
    }
    None
}

fn imap_since_string(since_days: u32) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let today = chrono::Local::now().date_naive();
    let date = today - chrono::Days::new(since_days as u64);
    format!(
        "{:02}-{}-{}",
        date.day(),
        MONTHS[date.month0() as usize],
        date.year()
    )
}

/// Fetch recent inbox messages, newest first.
pub fn fetch_recent<S, F>(
    env: &BTreeMap<String, String>,
    since_days: u32,
    limit: usize,
    open: F,
) -> Result<Vec<InboxMessage>, EmailerError>
where
    F: FnOnce(&str, u16) -> Result<S, ImapError>,
    S: ImapSession,
{
    let settings = imap_settings(env).ok_or(EmailerError::ImapNotConfigured)?;
    let since = imap_since_string(since_days);
    let mut conn =
        open(&settings.host, settings.port).map_err(|e| EmailerError::Imap(e.to_string()))?;
    let result = fetch_recent_inner(&mut conn, &settings, &since, limit);
    conn.logout();
    result
}

fn fetch_recent_inner<S: ImapSession>(
    conn: &mut S,
    settings: &ImapSettings,
    since: &str,
    limit: usize,
) -> Result<Vec<InboxMessage>, EmailerError> {
    conn.login(&settings.address, &settings.password)
        .map_err(|e| EmailerError::Imap(e.to_string()))?;
    conn.select_inbox_readonly()
        .map_err(|e| EmailerError::Imap(e.to_string()))?;
    let ids = conn
        .search_since(since)
        .map_err(|e| EmailerError::Imap(e.to_string()))?;
    let start = if limit == 0 {
        0
    } else {
        ids.len().saturating_sub(limit)
    };
    let mut out = Vec::new();
    for id in ids[start..].iter().rev() {
        let fetched = conn
            .fetch_rfc822(id)
            .map_err(|e| EmailerError::Imap(e.to_string()))?;
        let Some(raw) = fetched else { continue };
        let parsed = parse_email_bytes(&raw);
        out.push(InboxMessage {
            from: parsed.from,
            subject: parsed.subject,
            date: parsed.date,
            text: parsed.text,
        });
    }
    Ok(out)
}

/// Poll the inbox and return the broker's verification link (or `None` yet).
pub fn find_verification_link<S, F>(
    broker: &Broker,
    env: &BTreeMap<String, String>,
    since_days: u32,
    open: F,
) -> Result<Option<VerifiedLink>, EmailerError>
where
    F: FnOnce(&str, u16) -> Result<S, ImapError>,
    S: ImapSession,
{
    let messages = fetch_recent(env, since_days, FETCH_LIMIT, open)?;
    Ok(link_from_messages(&messages, broker))
}
