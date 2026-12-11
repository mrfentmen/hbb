//! Read the real-profile browser's saved logins for the vault's read-only `browser:` backend.
//!
//! PARITY: `browser/real_profile_logins.py` @ a6d60ed (whole module, 337 LOC).
//!
//! NO decryption happens here. Two decryption-free reads, both from the already-running
//! real-profile browser Hermes owns (the same mechanism PR #150283 used for cookies):
//!
//! - **list metadata** — `origin_url` and `username_value` are PLAINTEXT columns in the
//!   profile's `Login Data` (only `password_value` is encrypted). They come from the
//!   Hermes-owned snapshot copy the real-profile consent already makes, opened read-only.
//! - **resolve a password** — Chrome's DevTools protocol exposes NO command that reads a saved
//!   password. The reachable mechanism is the browser's own autofill: over CDP we open the
//!   item's saved login URL, dispatch a click gesture on the sign-in form, and Chrome's own
//!   PasswordAutofillAgent fills the password into the DOM. We read that value back over
//!   `Runtime.evaluate`. The agent never sees it unredacted: the fill registers it with the
//!   redaction boundary before it touches a page.
//!
//! Chrome autofills only on an EXACT-origin page and only after a user-style gesture, so the
//! password is resolved against the real-profile browser on the credential's true origin.
//! Two safety checks happen in the same read that pulls the value back, before the caller
//! ever sees it: the final page's origin must equal the handle's saved origin, and, when the
//! handle carries a username, the autofilled username must match it.
//!
//! PORT SEAMS (documented divergences until their home crates land):
//! - Upstream uses `websockets.sync.client.connect` plus
//!   `agent.proxy_bypass.loopback_connect_kwargs`; the Rust port injects the same transport
//!   as [`CdpDialer`]/[`CdpChannel`] so tests drive the real resolver against a CDP-level
//!   fake with no browser and no network (mirrors
//!   `tests/agent/test_vault_backend_browser.py`). The real dialer (TLS + loopback) lands
//!   with `browser.session_real_profile`.
//! - Upstream `agent.vault_store.normalize_origin` / `VaultError` are ported here as
//!   [`normalize_origin`]/[`VaultError`] (same default-port stripping, case folding, IPv6
//!   serialization, and fail-closed errors) until the vault crate owns them.
//! - Rust opens the snapshot SQLite path directly with `SQLITE_OPEN_READ_ONLY` (WAL still
//!   honored, no `immutable=1`). There is no `Path.as_uri()` `ValueError` hazard, so `#`,
//!   `?`, spaces, and relative copy dirs work natively; relative paths never escape as an
//!   error.
//! - `FORM_JS_HELPER` is a `const`; the two composed scripts are `fn` (`field_point_js`,
//!   `read_password_value_js`) because Rust `const` cannot concatenate at compile time.
//!   The composed text is byte-exact with upstream.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};

/// PARITY: `_CDP_TIMEOUT_S` (upstream line 40).
pub const CDP_TIMEOUT_S: f64 = 20.0;
/// PARITY: `_FORM_WAIT_S` (upstream line 43).
pub const FORM_WAIT_S: f64 = 6.0;
/// PARITY: `_AUTOFILL_WAIT_S` (upstream line 45).
pub const AUTOFILL_WAIT_S: f64 = 6.0;
/// PARITY: `_POLL_INTERVAL_S` (upstream line 47).
pub const POLL_INTERVAL_S: f64 = 0.15;

/// One saved-login row: full saved sign-in URL (path preserved) plus username.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LoginMetadata {
    pub origin_url: String,
    pub username: String,
}

/// PARITY: `_login_data_paths` (upstream lines 52-57). Both stores live under the copy's
/// `Default`; Chrome keeps account-scoped logins in `Login Data For Account`.
pub fn login_data_paths(copy_dir: &Path) -> Vec<PathBuf> {
    let base = copy_dir.join("Default");
    [base.join("Login Data"), base.join("Login Data For Account")]
        .into_iter()
        .filter(|p| p.is_file())
        .collect()
}

/// PARITY: `login_data_present` (upstream lines 60-64).
pub fn login_data_present(copy_dir: &Path) -> bool {
    !login_data_paths(copy_dir).is_empty()
}

/// PARITY: `read_login_metadata` (upstream lines 66-104). `[{origin_url, username}, …]`
/// for every non-blocklisted saved login, deduped on `(origin_url, username)`.
/// Reads plaintext columns only; never the encrypted `password_value`.
pub fn read_login_metadata(copy_dir: &Path) -> Vec<LoginMetadata> {
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut out: Vec<LoginMetadata> = Vec::new();
    for db in login_data_paths(copy_dir) {
        let conn = match Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY) {
            Ok(conn) => conn,
            Err(err) => {
                log::debug!("real-profile logins: cannot open {}: {err}", db.display());
                continue;
            }
        };
        let rows: Vec<(String, String)> = (|| -> Result<Vec<(String, String)>, rusqlite::Error> {
            let mut stmt = conn.prepare(
                "SELECT origin_url, username_value FROM logins \
                 WHERE blacklisted_by_user = 0 AND origin_url <> ''",
            )?;
            let mapped = stmt.query_map(rusqlite::params![], |row| {
                let origin: Option<String> = row.get(0)?;
                let user: Option<String> = row.get(1)?;
                Ok((origin.unwrap_or_default(), user.unwrap_or_default()))
            })?;
            let mut rows = Vec::new();
            for item in mapped {
                match item {
                    Ok(pair) => rows.push(pair),
                    Err(err) => {
                        log::debug!("real-profile logins: bad login row in {}: {err}", db.display());
                    }
                }
            }
            Ok(rows)
        })()
        .unwrap_or_else(|err| {
            log::debug!("real-profile logins: cannot query {}: {err}", db.display());
            Vec::new()
        });
        for (origin_url, username) in rows {
            // Python: `url, user = str(origin_url or ""), str(username or "")`.
            // NULL already maps to "" above; keep the same truthiness guard.
            if origin_url.is_empty() {
                continue;
            }
            let key = (origin_url.clone(), username.clone());
            if seen.insert(key) {
                out.push(LoginMetadata {
                    origin_url,
                    username,
                });
            }
        }
    }
    out
}

// ── shared JS: sign-in form field discovery ────────────────────────────────────
// Upstream `_FORM_JS_HELPER` (lines 157-197), byte-exact: only VISIBLE inputs are
// eligible; an EXPLICIT username hint wins first; else position, filled, first.

/// PARITY: `_FORM_JS_HELPER` (upstream lines 157-197).
pub const FORM_JS_HELPER: &str = concat!(
    "const texty = el => {",
    "  if (!el || el.tagName !== 'INPUT') return false;",
    "  const t = (el.type || 'text').toLowerCase();",
    "  return !['password','hidden','submit','button','checkbox','radio','image','file','range','color'].includes(t);",
    "};",
    "const visible = el => {",
    "  if (!el) return false;",
    "  const r = el.getBoundingClientRect();",
    "  if (r.width <= 0 || r.height <= 0) return false;",
    "  const win = el.ownerDocument && el.ownerDocument.defaultView;",
    "  const s = win ? win.getComputedStyle(el) : null;",
    "  return !s || (s.visibility !== 'hidden' && s.display !== 'none');",
    "};",
    "const usernameHint = el => {",
    "  const ac = (el.getAttribute('autocomplete') || '').toLowerCase().split(/\\s+/);",
    "  if (ac.includes('username')) return true;",
    "  if ((el.type || '').toLowerCase() === 'email') return true;",
    "  return /user|email|login/.test(((el.name || '') + ' ' + (el.id || '')).toLowerCase());",
    "};",
    "const pwFields = Array.from(document.querySelectorAll('input[type=password]'))",
    "  .filter(visible);",
    "const pw = pwFields.find(p => p.value) || pwFields[0] || null;",
    "const usernameFor = p => {",
    "  if (!p) return null;",
    "  const form = p.form;",
    "  const scope = form ? Array.from(form.elements) : Array.from(document.querySelectorAll('input'));",
    "  const idx = scope.indexOf(p);",
    "  const cutoff = idx < 0 ? scope.length : idx;",
    "  const eligible = scope.filter(e => texty(e) && visible(e));",
    "  const before = eligible.filter(e => scope.indexOf(e) < cutoff);",
    "  const hintedBefore = before.filter(usernameHint);",
    "  if (hintedBefore.length) return hintedBefore[hintedBefore.length - 1];",
    "  if (before.length) return before[before.length - 1];",
    "  const hintedAny = eligible.filter(usernameHint);",
    "  if (hintedAny.length) return hintedAny[0];",
    "  const filled = eligible.filter(e => e.value);",
    "  if (filled.length) return filled[0];",
    "  return eligible.length ? eligible[0] : null;",
    "};",
);

/// PARITY: `_FIELD_POINT_JS` (upstream lines 203-211). Returns the viewport-centre of the
/// field to click (username tied to the form when present, else the password field), or `''`
/// while no password field has rendered yet.
pub fn field_point_js() -> String {
    let mut s = String::from("(() => {");
    s.push_str(FORM_JS_HELPER);
    s.push_str(" if (!pw) return '';");
    s.push_str(" const target = usernameFor(pw) || pw;");
    s.push_str(" const r = target.getBoundingClientRect();");
    s.push_str(" return JSON.stringify({x: r.x + r.width / 2, y: r.y + r.height / 2});");
    s.push_str("})()");
    s
}

/// PARITY: `_READ_PASSWORD_VALUE_JS` (upstream lines 216-222). Reads the autofilled
/// password AND the tied username AND the page's own origin in ONE evaluate, so the
/// origin guard sees the same page the value came from.
pub fn read_password_value_js() -> String {
    let mut s = String::from("(() => {");
    s.push_str(FORM_JS_HELPER);
    s.push_str(" const u = usernameFor(pw);");
    s.push_str(" return JSON.stringify({password: pw ? String(pw.value || '') : '',");
    s.push_str("   username: u ? String(u.value || '') : '', origin: String(location.origin || '')}); })()");
    s
}

// ── origin normalization (ported from agent/vault_store.py) ───────────────────

/// PARITY: `agent.vault_store.VaultError` — a vault failure safe to surface (never
/// contains secret values).
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("{0}")]
pub struct VaultError(pub String);

fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    }
}

/// PARITY: `agent.vault_store._serialized_ipv6` — a browser-serialized IPv6 host:
/// lowercase hex groups without leading zeros, first longest run of 2+ zero groups as
/// `::`, never a dotted IPv4 tail. Non-addresses (zone ids) pass through unchanged.
pub fn serialized_ipv6(host: &str) -> String {
    let addr: std::net::Ipv6Addr = match host.parse() {
        Ok(addr) => addr,
        Err(_) => return host.to_string(),
    };
    let groups = addr.segments();
    let mut start: isize = -1;
    let mut length: usize = 1;
    let mut i = 0usize;
    while i < 8 {
        let mut j = i;
        while j < 8 && groups[j] == 0 {
            j += 1;
        }
        if j - i > length {
            start = i as isize;
            length = j - i;
        }
        i = std::cmp::max(j, i + 1);
    }
    let text: Vec<String> = groups.iter().map(|g| format!("{g:x}")).collect();
    if start < 0 {
        return text.join(":");
    }
    let start = start as usize;
    let head = text[..start].join(":");
    let tail = text[start + length..].join(":");
    format!("{head}::{tail}")
}

/// PARITY: `agent.vault_store.normalize_origin` — `scheme://host[:port]` with default
/// ports stripped. Raises [`VaultError`] for values without a scheme + host.
pub fn normalize_origin(url_or_origin: &str) -> Result<String, VaultError> {
    let value = url_or_origin.trim();
    if value.is_empty() {
        return Err(VaultError("origin is required".to_string()));
    }
    let Some(scheme_end) = value.find("://") else {
        return Err(VaultError(format!(
            "origin must include a scheme (got {value:?})"
        )));
    };
    let scheme = value[..scheme_end].to_lowercase();
    let rest = &value[scheme_end + 3..];
    let netloc_end = rest
        .find(|c| c == '/' || c == '?' || c == '#')
        .unwrap_or(rest.len());
    let mut netloc = &rest[..netloc_end];
    if netloc.is_empty() {
        return Err(VaultError(format!("could not parse origin from {value:?}")));
    }
    // Strip userinfo like Python's hostname does.
    if let Some(at) = netloc.rfind('@') {
        netloc = &netloc[at + 1..];
    }
    if netloc.is_empty() {
        return Err(VaultError(format!("could not parse origin from {value:?}")));
    }
    let (host, port): (String, Option<u16>) = if netloc.starts_with('[') {
        let Some(close) = netloc.find(']') else {
            return Err(VaultError(format!("could not parse origin from {value:?}")));
        };
        let inside = &netloc[1..close];
        if inside.is_empty() {
            return Err(VaultError(format!("could not parse origin from {value:?}")));
        }
        let host = format!("[{}]", serialized_ipv6(&inside.to_lowercase()));
        let after = &netloc[close + 1..];
        let port = if after.is_empty() {
            None
        } else if let Some(stripped) = after.strip_prefix(':') {
            if stripped.is_empty() {
                return Err(VaultError(format!("invalid port in origin {value:?}")));
            }
            Some(stripped.parse::<u16>().map_err(|_| {
                VaultError(format!("invalid port in origin {value:?}"))
            })?)
        } else {
            return Err(VaultError(format!("could not parse origin from {value:?}")));
        };
        (host, port)
    } else {
        let colons = netloc.matches(':').count();
        if colons == 0 {
            let host = netloc.to_lowercase();
            if host.is_empty() {
                return Err(VaultError(format!("could not parse origin from {value:?}")));
            }
            (host, None)
        } else if colons == 1 {
            let colon = netloc.find(':').expect("one colon");
            let host = netloc[..colon].to_lowercase();
            let port_str = &netloc[colon + 1..];
            if host.is_empty() {
                return Err(VaultError(format!("could not parse origin from {value:?}")));
            }
            if port_str.is_empty() {
                return Err(VaultError(format!("invalid port in origin {value:?}")));
            }
            let port = port_str.parse::<u16>().map_err(|_| {
                VaultError(format!("invalid port in origin {value:?}"))
            })?;
            (host, Some(port))
        } else {
            // Bare IPv6 without brackets: never a serialized origin; bracket it.
            (format!("[{}]", serialized_ipv6(&netloc.to_lowercase())), None)
        }
    };
    if host.is_empty() || host == "[]" {
        return Err(VaultError(format!("could not parse origin from {value:?}")));
    }
    if scheme.is_empty() {
        return Err(VaultError(format!("could not parse origin from {value:?}")));
    }
    if let Some(port) = port {
        if Some(port) == default_port(&scheme) {
            return Ok(format!("{scheme}://{host}"));
        }
        return Ok(format!("{scheme}://{host}:{port}"));
    }
    Ok(format!("{scheme}://{host}"))
}

/// PARITY: `_same_origin` (upstream lines 225-232) — compare through the vault's own
/// normalizer so `:443` / case differences never false-mismatch; unparseable origins
/// fail closed to `false`.
pub fn same_origin(page_origin: &str, saved_origin: &str) -> bool {
    match (normalize_origin(page_origin), normalize_origin(saved_origin)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

// ── CDP transport ─────────────────────────────────────────────────────────────

/// CDP transport failures. Timeouts and RPC errors propagate as `Err` (like upstream's
/// `RuntimeError`); guard refusals (wrong origin, wrong account, empty fill) are `Ok(None)`.
#[derive(Debug, thiserror::Error)]
pub enum CdpError {
    #[error("cdp transport: {0}")]
    Transport(String),
    #[error("{0} timed out")]
    Timeout(String),
    #[error("{0} failed: {1}")]
    Rpc(String, String),
    #[error("invalid cdp response: {0}")]
    InvalidResponse(String),
}

/// A single open WebSocket to a CDP endpoint. The real dialer (TLS + loopback) lands with
/// `browser.session_real_profile`; tests inject a CDP-level fake.
pub trait CdpChannel {
    fn send(&mut self, payload: &str);
    fn recv(&mut self, timeout: Duration) -> Result<String, CdpError>;
}

/// Dials CDP endpoints. Upstream opens `websockets.sync.client.connect(cdp_url, ...,
/// **loopback_connect_kwargs(cdp_url))`; the loopback kwargs travel with the real
/// dialer implementation.
pub trait CdpDialer {
    fn connect(&self, url: &str) -> Result<Box<dyn CdpChannel>, CdpError>;
}

fn cdp_timeout() -> Duration {
    Duration::from_secs_f64(CDP_TIMEOUT_S)
}

/// Build a JSON-RPC request frame. Upstream sends
/// `{"id", "method", "params": params or {}}`.
pub fn build_cdp_request(msg_id: u64, method: &str, params: Option<&Value>) -> String {
    json!({
        "id": msg_id,
        "method": method,
        "params": params.cloned().unwrap_or_else(|| json!({})),
    })
    .to_string()
}

/// PARITY: `_cdp_call` (upstream lines 109-118) with an explicit timeout (the default
/// form uses [`CDP_TIMEOUT_S`]). Skips stray messages with other ids; surfaces the
/// endpoint's `error.message`; times out past the deadline.
pub fn cdp_call_with_timeout(
    channel: &mut dyn CdpChannel,
    msg_id: u64,
    method: &str,
    params: Option<&Value>,
    timeout: Duration,
) -> Result<Value, CdpError> {
    channel.send(&build_cdp_request(msg_id, method, params));
    let deadline = Instant::now() + timeout;
    loop {
        let raw = channel.recv(timeout)?;
        let msg: Value = serde_json::from_str(&raw)
            .map_err(|err| CdpError::InvalidResponse(err.to_string()))?;
        if msg.get("id").and_then(|v| v.as_u64()) == Some(msg_id) {
            if let Some(err) = msg.get("error") {
                let message = err
                    .get("message")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| err.to_string());
                return Err(CdpError::Rpc(method.to_string(), message));
            }
            return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
        }
        if Instant::now() >= deadline {
            return Err(CdpError::Timeout(format!("{method} timed out")));
        }
    }
}

/// PARITY: `_cdp_call` with the production [`CDP_TIMEOUT_S`].
pub fn cdp_call(
    channel: &mut dyn CdpChannel,
    msg_id: u64,
    method: &str,
    params: Option<&Value>,
) -> Result<Value, CdpError> {
    cdp_call_with_timeout(channel, msg_id, method, params, cdp_timeout())
}

/// PARITY: the per-tab debugger URL derivation in `_page_target` (upstream line 135):
/// the browser-level URL's host plus `/devtools/page/<target>`.
pub fn page_url_for_target(cdp_url: &str, target_id: &str) -> String {
    let base = cdp_url
        .rsplit_once("/devtools/")
        .map(|(head, _)| head)
        .unwrap_or(cdp_url);
    format!("{base}/devtools/page/{target_id}")
}

/// PARITY: `_page_target` open half (upstream lines 121-137) — `Target.createTarget`
/// with message id 1 on a fresh browser-level connection.
pub fn open_page_target(
    dialer: &dyn CdpDialer,
    cdp_url: &str,
    target_url: &str,
) -> Result<(String, Option<String>), CdpError> {
    let mut ws = dialer.connect(cdp_url)?;
    let created = cdp_call(
        &mut *ws,
        1,
        "Target.createTarget",
        Some(&json!({"url": target_url})),
    )?;
    let target_id = created
        .get("targetId")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let Some(ref target_id) = target_id else {
        return Err(CdpError::InvalidResponse(
            "Target.createTarget missing targetId".to_string(),
        ));
    };
    Ok((page_url_for_target(cdp_url, target_id), Some(target_id.clone())))
}

/// PARITY: `_page_target` close half (upstream lines 138-145) — `Target.closeTarget`
/// with message id 99, best-effort: failures only `debug`-log and never mask the
/// resolve result or its error.
pub fn close_page_target(dialer: &dyn CdpDialer, cdp_url: &str, target_id: &str) {
    let result = (|| -> Result<(), CdpError> {
        let mut ws = dialer.connect(cdp_url)?;
        cdp_call(
            &mut *ws,
            99,
            "Target.closeTarget",
            Some(&json!({"targetId": target_id})),
        )?;
        Ok(())
    })();
    if let Err(err) = result {
        log::debug!("real-profile logins: could not close autofill tab {target_id}: {err}");
    }
}

// ── resolve: the browser autofills its own password ────────────────────────────

/// Viewport-centre point of the clickable sign-in field.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldPoint {
    pub x: f64,
    pub y: f64,
}

/// The single-evaluate autofill read: password + tied username + page origin from the
/// SAME page the value came from (so no redirect can slip between two calls).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutofillRead {
    pub password: String,
    pub username: String,
    pub origin: String,
}

/// Parse a non-empty field-point payload (`{"x","y"}`). `None` on invalid JSON —
/// the caller treats it as terminal (mirrors the `except: return None`).
pub fn parse_field_point(point_json: &str) -> Option<FieldPoint> {
    let value: Value = serde_json::from_str(point_json).ok()?;
    Some(FieldPoint {
        x: value.get("x")?.as_f64()?,
        y: value.get("y")?.as_f64()?,
    })
}

/// Parse a value-read payload. `None` only on an unreadable/invalid read; an empty
/// password parses to `Some` so the caller's refusals still run on it.
pub fn parse_autofill_read(raw: &str) -> Option<AutofillRead> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let obj = value.as_object()?;
    Some(AutofillRead {
        password: obj
            .get("password")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        username: obj
            .get("username")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        origin: obj
            .get("origin")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
    })
}

/// PARITY: the three refusals at the end of `resolve_login_password` (upstream lines
/// 283-297): empty fill, off-origin page, or a filled username that is not POSITIVELY
/// the handle's (an empty saved username is a real identity, not a wildcard).
pub fn decide_password(
    filled: Option<&AutofillRead>,
    origin: &str,
    username: &str,
) -> Option<String> {
    let filled = filled?;
    if filled.password.is_empty() {
        return None;
    }
    if !same_origin(&filled.origin, origin) {
        return None;
    }
    if filled.username != username {
        return None;
    }
    Some(filled.password.clone())
}

fn next_id(ids: &mut u64) -> u64 {
    let id = *ids;
    *ids = ids.wrapping_add(1);
    id
}

fn poll_interval() -> Duration {
    Duration::from_secs_f64(POLL_INTERVAL_S)
}

/// PARITY: `_wait_for_field_point` (upstream lines 300-314) with explicit bounds.
pub fn wait_for_field_point_with(
    channel: &mut dyn CdpChannel,
    ids: &mut u64,
    form_wait: Duration,
    poll: Duration,
) -> Result<Option<FieldPoint>, CdpError> {
    let deadline = Instant::now() + form_wait;
    loop {
        let id = next_id(ids);
        let result = cdp_call(
            channel,
            id,
            "Runtime.evaluate",
            Some(&json!({"expression": field_point_js(), "returnByValue": true})),
        )?;
        let point = result
            .get("result")
            .and_then(|r| r.get("value"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !point.is_empty() {
            return Ok(parse_field_point(point));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        std::thread::sleep(poll);
    }
}

/// PARITY: `_wait_for_field_point` with the production [`FORM_WAIT_S`] bound.
pub fn wait_for_field_point(
    channel: &mut dyn CdpChannel,
    ids: &mut u64,
) -> Result<Option<FieldPoint>, CdpError> {
    wait_for_field_point_with(
        channel,
        ids,
        Duration::from_secs_f64(FORM_WAIT_S),
        poll_interval(),
    )
}

/// PARITY: `_wait_for_autofill` (upstream lines 317-337) with explicit bounds.
/// Returns the LAST read (which may carry an empty password) so the caller's refusals
/// still run; `None` only on an unreadable/invalid read.
pub fn wait_for_autofill_with(
    channel: &mut dyn CdpChannel,
    ids: &mut u64,
    autofill_wait: Duration,
    poll: Duration,
) -> Result<Option<AutofillRead>, CdpError> {
    let deadline = Instant::now() + autofill_wait;
    let mut last: Option<AutofillRead> = None;
    loop {
        let id = next_id(ids);
        let result = cdp_call(
            channel,
            id,
            "Runtime.evaluate",
            Some(&json!({"expression": read_password_value_js(), "returnByValue": true})),
        )?;
        if let Some(raw) = result
            .get("result")
            .and_then(|r| r.get("value"))
            .and_then(|v| v.as_str())
        {
            match parse_autofill_read(raw) {
                None => return Ok(None),
                Some(parsed) => {
                    if !parsed.password.is_empty() {
                        return Ok(Some(parsed));
                    }
                    last = Some(parsed);
                }
            }
        }
        if Instant::now() >= deadline {
            return Ok(last);
        }
        std::thread::sleep(poll);
    }
}

/// PARITY: `_wait_for_autofill` with the production [`AUTOFILL_WAIT_S`] bound.
pub fn wait_for_autofill(
    channel: &mut dyn CdpChannel,
    ids: &mut u64,
) -> Result<Option<AutofillRead>, CdpError> {
    wait_for_autofill_with(
        channel,
        ids,
        Duration::from_secs_f64(AUTOFILL_WAIT_S),
        poll_interval(),
    )
}

/// PARITY: `resolve_login_password` (upstream lines 236-297) with explicit poll bounds.
/// Opens the exact saved sign-in URL (`nav_url`, path preserved) in a fresh tab, lands a
/// TRUSTED click (`Input.dispatchMouseEvent`) so PasswordAutofillAgent offers+fills, then
/// reads the value back with the origin/username guards. `Ok(None)` on every refusal;
/// `Err` only on CDP transport/RPC failures. The tab always closes on exit (success or
/// failure) so repeated fills never leak live pages.
pub fn resolve_with_deadlines(
    dialer: &dyn CdpDialer,
    cdp_url: &str,
    nav_url: &str,
    origin: &str,
    username: &str,
    form_wait: Duration,
    autofill_wait: Duration,
) -> Result<Option<String>, CdpError> {
    let (page_url, target_id) = open_page_target(dialer, cdp_url, nav_url)?;
    let outcome = (|| -> Result<Option<String>, CdpError> {
        let mut page = dialer.connect(&page_url)?;
        let mut ids: u64 = 1;
        cdp_call(&mut *page, next_id(&mut ids), "Page.enable", Some(&json!({})))?;
        cdp_call(
            &mut *page,
            next_id(&mut ids),
            "Runtime.enable",
            Some(&json!({})),
        )?;
        let point =
            wait_for_field_point_with(&mut *page, &mut ids, form_wait, poll_interval())?;
        let Some(point) = point else {
            return Ok(None);
        };
        for event in ["mousePressed", "mouseReleased"] {
            cdp_call(
                &mut *page,
                next_id(&mut ids),
                "Input.dispatchMouseEvent",
                Some(&json!({
                    "type": event,
                    "x": point.x,
                    "y": point.y,
                    "button": "left",
                    "clickCount": 1,
                })),
            )?;
        }
        let filled =
            wait_for_autofill_with(&mut *page, &mut ids, autofill_wait, poll_interval())?;
        Ok(decide_password(filled.as_ref(), origin, username))
    })();
    if let Some(target_id) = target_id {
        close_page_target(dialer, cdp_url, &target_id);
    }
    outcome
}

/// PARITY: `resolve_login_password` with the production [`FORM_WAIT_S`] /
/// [`AUTOFILL_WAIT_S`] bounds.
pub fn resolve_login_password_with(
    dialer: &dyn CdpDialer,
    cdp_url: &str,
    nav_url: &str,
    origin: &str,
    username: &str,
) -> Result<Option<String>, CdpError> {
    resolve_with_deadlines(
        dialer,
        cdp_url,
        nav_url,
        origin,
        username,
        Duration::from_secs_f64(FORM_WAIT_S),
        Duration::from_secs_f64(AUTOFILL_WAIT_S),
    )
}
