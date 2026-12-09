//! Durable cron failure incidents with signature dedup and ack.
//!
//! PARITY: `cron/incidents.py` @ a6d60ed. Upstream tests:
//! `tests/cron/test_cron_incidents.py`, `tests/cron/test_cron_incidents_resolve.py`.
//!
//! The executions ledger records every attempt; this module groups failures
//! into incidents keyed by `(job_id, error signature)` so the same job failing
//! with the same error does not re-ping the operator every run once
//! acknowledged. Lifecycle: `detected` -> `alerted` -> `closed`, with `resolved`
//! as the auto state after a green run. Only `closed` is terminal.
//!
//! Divergences (RULES §2 — forced by the frozen root `Cargo.lock`):
//! - The ledger is a JSONL file (`<home>/cron/incidents.jsonl`), not the
//!   `cron_incidents` SQLite table inside `cron/executions.db`. No SQLite crate
//!   is a dependency of `hermes-cron`, and the root lockfile is owned by
//!   Buffy. Rows, keys, ordering, dedup and lifecycle match upstream; only the
//!   container differs. Sharing `executions.db` is a later dependency-policy
//!   package.
//! - The injected clock and redactor replace upstream's module globals. The
//!   default clock is the server-local aware time (`hermes_time.now()`
//!   fallback); callers that own timezone config pass their own.
//! - Full upstream secret-redaction lives in `hermes-logging`; this module
//!   implements the prefix-token and `key=value` subset inline because that
//!   crate is also not a dependency here. Secrets are always scrubbed before
//!   persistence, never logged.
//! - Upstream's unused `job_name` argument is omitted.

use std::fmt;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Datelike, FixedOffset, Local, Timelike};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// `INCIDENT_STATES` (cron/incidents.py:32).
pub const INCIDENT_STATES: [&str; 4] = ["detected", "alerted", "resolved", "closed"];
/// `MAX_ERROR_CHARS` (cron/incidents.py:42).
pub const MAX_ERROR_CHARS: usize = 500;
/// `_MAX_SIGNATURE_ERROR_CHARS` (cron/incidents.py:43).
pub const MAX_SIGNATURE_ERROR_CHARS: usize = 200;

/// `_FAILURE_TYPE_ORDER` (cron/incidents.py:33-41). `\b` entries are compiled
/// word-boundary matches; the rest are literal substrings of normalized text.
const FAILURE_TYPE_PATTERNS: [(&str, &[&str]); 7] = [
    (
        "rate_limit",
        &[r"\b429\b", "rate limit", "usage limit", "quota"],
    ),
    ("timeout", &["timeout", "timed out"]),
    (
        "auth",
        &[r"\b401\b", "unauthorized", "authentication", "auth"],
    ),
    ("delivery", &["delivery", "deliver", "delivering"]),
    ("config", &["config", "configuration", "validation"]),
    ("script", &["script", "no_agent"]),
    ("agent", &["agent", "model", "provider", "inference"]),
];

/// Token prefixes redacted before an error is persisted. Mirrors the literal
/// prefixes of `hermes_logging::redact::PREFIX_PATTERNS` that occur in cron
/// failure text (GitHub, OpenAI, Slack, Google, cloud keys).
const SECRET_PREFIXES: [&str; 12] = [
    "ghp_",
    "github_pat_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "sk-",
    "sk_live_",
    "sk_test_",
    "xoxb-",
    "xoxa-",
    "AIza",
];

static LOCK: Mutex<()> = Mutex::new(());
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Errors from the on-disk incident ledger.
#[derive(Debug, Error)]
pub enum IncidentError {
    #[error("incident ledger I/O: {0}")]
    Io(#[from] io::Error),
    #[error("incident ledger row: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, IncidentError>;

/// One `cron_incidents` row (all twelve upstream columns).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Incident {
    pub id: String,
    pub job_id: String,
    pub error_sig: String,
    pub state: String,
    pub failure_type: String,
    pub first_seen_at: String,
    pub last_seen_at: String,
    pub acked_at: Option<String>,
    pub alerted_at: Option<String>,
    pub closed_at: Option<String>,
    pub error: String,
    pub output_file: Option<String>,
}

/// Durable incident ledger. Construct with the path of the ledger file; no
/// fixture path or implicit default is selected by production code.
pub struct IncidentStore {
    path: PathBuf,
    clock: Arc<dyn Fn() -> DateTime<FixedOffset> + Send + Sync>,
}

impl fmt::Debug for IncidentStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IncidentStore")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl IncidentStore {
    /// Store at `path`, using server-local aware time for stamps.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self::with_clock(path, || Local::now().fixed_offset())
    }

    /// Store at `path` with an injected clock (`_hermes_now` seam).
    pub fn with_clock<F>(path: impl Into<PathBuf>, clock: F) -> Self
    where
        F: Fn() -> DateTime<FixedOffset> + Send + Sync + 'static,
    {
        Self {
            path: path.into(),
            clock: Arc::new(clock),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Canonical profile path for the incident ledger. Upstream shares
    /// `cron/executions.db`; see the module divergence note.
    pub fn default_path() -> PathBuf {
        let home = std::env::var("HERMES_HOME")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                if cfg!(windows) {
                    std::env::var("LOCALAPPDATA")
                        .ok()
                        .filter(|v| !v.trim().is_empty())
                        .map(|v| PathBuf::from(v).join("hermes"))
                } else {
                    std::env::var("HOME")
                        .ok()
                        .filter(|v| !v.trim().is_empty())
                        .map(|v| PathBuf::from(v).join(".hermes"))
                }
            })
            .unwrap_or_else(|| PathBuf::from("."));
        let home = std::fs::canonicalize(&home).unwrap_or(home);
        home.join("cron").join("incidents.jsonl")
    }

    /// `upsert_incident`: returns `(incident_id, is_new)`. An existing row for
    /// the signature refreshes activity and keeps its state; `resolved`
    /// re-opens as `detected` and clears the close stamps.
    pub fn upsert_incident(
        &self,
        job_id: &str,
        error: &str,
        failure_type: Option<&str>,
        output_file: Option<&str>,
    ) -> Result<(String, bool)> {
        let _guard = lock();
        let sig = error_signature(job_id, error);
        let stored_error = redact_error(error);
        let id = incident_id(job_id, &sig);
        let now = py_isoformat(&(self.clock)());
        let kind = failure_type
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| classify_failure_type(error));
        let mut rows = self.load()?;
        if let Some(row) = rows.iter_mut().find(|row| row.id == id) {
            let reopened = row.state == "resolved";
            row.last_seen_at = now;
            row.error = stored_error;
            row.failure_type = kind;
            row.output_file = output_file.map(str::to_owned);
            if reopened {
                row.state = "detected".to_owned();
                row.alerted_at = None;
                row.closed_at = None;
            }
            self.save(&rows)?;
            return Ok((id, reopened));
        }
        rows.push(Incident {
            id: id.clone(),
            job_id: job_id.to_owned(),
            error_sig: sig,
            state: "detected".to_owned(),
            failure_type: kind,
            first_seen_at: now.clone(),
            last_seen_at: now,
            acked_at: None,
            alerted_at: None,
            closed_at: None,
            error: stored_error,
            output_file: output_file.map(str::to_owned),
        });
        self.save(&rows)?;
        Ok((id, true))
    }

    /// `set_incident_state`: transition lifecycle state; `false` for unknown
    /// state, missing/closed row, or a no-op transition. `alerted` re-stamps
    /// `alerted_at` every time so the repeat-alert window restarts.
    pub fn set_incident_state(&self, id: &str, state: &str) -> Result<bool> {
        if !INCIDENT_STATES.contains(&state) {
            return Ok(false);
        }
        let _guard = lock();
        let now = py_isoformat(&(self.clock)());
        let mut rows = self.load()?;
        let Some(row) = rows.iter_mut().find(|row| row.id == id) else {
            return Ok(false);
        };
        if row.state == "closed" {
            return Ok(false);
        }
        if state == "alerted" {
            row.state = state.to_owned();
            row.alerted_at = Some(now);
            self.save(&rows)?;
            return Ok(true);
        }
        if row.state == state {
            return Ok(false);
        }
        row.state = state.to_owned();
        if state == "closed" {
            row.closed_at = Some(now.clone());
            row.acked_at = Some(now);
        }
        self.save(&rows)?;
        Ok(true)
    }

    /// `ack_incident`: close an incident; `false` when missing or closed.
    pub fn ack_incident(&self, id: &str) -> Result<bool> {
        self.set_incident_state(id, "closed")
    }

    /// `close_incidents_for_recovered_job`: resolve every open incident of a
    /// job after a green run. `closed` (operator ack) is never touched.
    pub fn close_incidents_for_recovered_job(&self, job_id: &str) -> Result<usize> {
        let _guard = lock();
        let now = py_isoformat(&(self.clock)());
        let mut rows = self.load()?;
        let mut changed = 0;
        for row in rows.iter_mut() {
            if row.job_id == job_id && (row.state == "detected" || row.state == "alerted") {
                row.state = "resolved".to_owned();
                row.closed_at = Some(now.clone());
                changed += 1;
            }
        }
        if changed > 0 {
            self.save(&rows)?;
        }
        Ok(changed)
    }

    /// `list_incidents`: newest activity first, optionally filtered by state.
    /// Invalid states return no rows, matching upstream.
    pub fn list_incidents(&self, state: Option<&str>) -> Result<Vec<Incident>> {
        if state.is_some_and(|s| !INCIDENT_STATES.contains(&s)) {
            return Ok(Vec::new());
        }
        let _guard = lock();
        let mut rows: Vec<Incident> = self
            .load()?
            .into_iter()
            .filter(|row| state.is_none_or(|s| row.state == s))
            .collect();
        // `ORDER BY julianday(last_seen_at) DESC, last_seen_at DESC, id DESC`:
        // order by instant, not by the stamped offset text.
        rows.sort_by(|a, b| {
            instant(&b.last_seen_at)
                .cmp(&instant(&a.last_seen_at))
                .then_with(|| b.last_seen_at.cmp(&a.last_seen_at))
                .then_with(|| b.id.cmp(&a.id))
        });
        Ok(rows)
    }

    /// `get_incident`: the row for an id, or `None`.
    pub fn get_incident(&self, id: &str) -> Result<Option<Incident>> {
        let _guard = lock();
        Ok(self.load()?.into_iter().find(|row| row.id == id))
    }

    /// `count_incidents`, optionally filtered by state.
    pub fn count_incidents(&self, state: Option<&str>) -> Result<usize> {
        if state.is_some_and(|s| !INCIDENT_STATES.contains(&s)) {
            return Ok(0);
        }
        let _guard = lock();
        let rows = self.load()?;
        Ok(rows
            .iter()
            .filter(|row| state.is_none_or(|s| row.state == s))
            .count())
    }

    fn load(&self) -> Result<Vec<Incident>> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut rows = Vec::new();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            rows.push(serde_json::from_str(line)?);
        }
        Ok(rows)
    }

    fn save(&self, rows: &[Incident]) -> Result<()> {
        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent)?;
        let tmp = parent.join(format!(
            ".incidents.{}.{}.tmp",
            std::process::id(),
            TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let write = (|| -> Result<()> {
            let mut file = File::create(&tmp)?;
            for row in rows {
                serde_json::to_writer(&mut file, row)?;
                file.write_all(b"\n")?;
            }
            file.sync_all()?;
            drop(file);
            std::fs::rename(&tmp, &self.path)?;
            if let Ok(dir) = File::open(parent) {
                let _ = dir.sync_all();
            }
            Ok(())
        })();
        if write.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        write
    }
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn instant(stamp: &str) -> i64 {
    DateTime::parse_from_rfc3339(stamp)
        .map(|dt| dt.timestamp_micros())
        .unwrap_or_default()
}

/// Python `datetime.isoformat()` shape used in the ledger: seconds plus
/// six-digit microseconds when non-zero, with a colon-separated offset.
fn py_isoformat(dt: &DateTime<FixedOffset>) -> String {
    let micros = dt.timestamp_subsec_micros();
    let fraction = if micros == 0 {
        String::new()
    } else {
        format!(".{micros:06}")
    };
    let offset = dt.offset().local_minus_utc();
    let sign = if offset < 0 { '-' } else { '+' };
    let abs = offset.unsigned_abs();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{fraction}{}{:02}:{:02}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second(),
        sign,
        abs / 3600,
        (abs % 3600) / 60
    )
}

/// `_normalize_error`: collapse whitespace, strip, lowercase.
pub fn normalize_error(error: &str) -> String {
    error
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || !b.is_ascii()
}

const UNITS: [&str; 16] = [
    "ms", "s", "secs", "sec", "seconds", "second", "m", "mins", "min", "minutes", "minute", "h",
    "hrs", "hr", "hours", "hour",
];

fn unit_end(bytes: &[u8], at: usize) -> Option<usize> {
    for unit in UNITS {
        if bytes[at..].starts_with(unit.as_bytes()) {
            let end = at + unit.len();
            if end == bytes.len() || !is_word_byte(bytes[end]) {
                return Some(end);
            }
        }
    }
    None
}

/// `_DURATION_RE` substitution: measured durations ("idle for 603s") vary
/// between runs, so they are masked before signing. Status codes stay.
fn mask_durations(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() && (i == 0 || !is_word_byte(bytes[i - 1])) {
            let start = i;
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j + 1 < bytes.len() && bytes[j] == b'.' && bytes[j + 1].is_ascii_digit() {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
            }
            let mut k = j;
            while k < bytes.len() && (bytes[k] as char).is_whitespace() {
                k += text[k..].chars().next().map_or(1, char::len_utf8);
            }
            if let Some(end) = unit_end(bytes, k) {
                out.push_str(&text[cursor..start]);
                out.push_str("#s");
                cursor = end;
                i = end;
                continue;
            }
        }
        i += text[i..].chars().next().map_or(1, char::len_utf8);
    }
    out.push_str(&text[cursor..]);
    out
}

/// Best-effort secret scrub before persistence. Prefix tokens are replaced
/// whole; `key=value` pairs with a secret-ish key lose the value.
pub fn redact_error(error: &str) -> String {
    let mut text = String::with_capacity(error.len());
    let bytes = error.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let prefix = SECRET_PREFIXES
            .iter()
            .find(|prefix| bytes[i..].starts_with(prefix.as_bytes()));
        if let Some(prefix) = prefix {
            let mut end = i + prefix.len();
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
            if end > i + prefix.len() {
                text.push_str("[redacted]");
                i = end;
                continue;
            }
        }
        let ch = error[i..]
            .chars()
            .next()
            .expect("byte offset is a char boundary");
        text.push(ch);
        i += ch.len_utf8();
    }
    let mut scrubbed = String::with_capacity(text.len());
    for word in text.split_inclusive(char::is_whitespace) {
        if let Some((key, value)) = word.split_once('=') {
            let lower = key.trim().to_ascii_lowercase();
            if [
                "token",
                "api_key",
                "apikey",
                "client_secret",
                "password",
                "secret",
                "key",
            ]
            .iter()
            .any(|k| lower.contains(k))
                && !value.trim().is_empty()
            {
                scrubbed.push_str(key);
                scrubbed.push_str("=[redacted]");
                let trailing = value.len() - value.trim_end().len();
                for _ in 0..trailing {
                    scrubbed.push(' ');
                }
                continue;
            }
        }
        scrubbed.push_str(word);
    }
    scrubbed.chars().take(MAX_ERROR_CHARS).collect()
}

/// `_error_signature`: sha256(job_id + normalized error prefix), 12 hex chars.
pub fn error_signature(job_id: &str, error: &str) -> String {
    let normalized = mask_durations(&normalize_error(error));
    let prefix: String = normalized.chars().take(MAX_SIGNATURE_ERROR_CHARS).collect();
    let mut input = job_id.as_bytes().to_vec();
    input.extend_from_slice(prefix.as_bytes());
    sha256_hex(&input)[..12].to_owned()
}

/// `_incident_id`: first six characters of the job id plus the signature.
pub fn incident_id(job_id: &str, error_sig: &str) -> String {
    let short: String = job_id.chars().take(6).collect();
    format!("{short}_{error_sig}")
}

/// `_classify_failure_type`: first keyword class in upstream priority order.
pub fn classify_failure_type(error: &str) -> String {
    let text = normalize_error(error);
    if text.is_empty() {
        return "unknown".to_owned();
    }
    for (kind, patterns) in FAILURE_TYPE_PATTERNS {
        for pattern in patterns {
            let hit = if pattern.starts_with("\\b") && pattern.ends_with("\\b") {
                simple_word_search(&text, &pattern[2..pattern.len() - 2])
            } else {
                text.contains(pattern)
            };
            if hit {
                return (*kind).to_owned();
            }
        }
    }
    "unknown".to_owned()
}

/// `\b<literal>\b` for the two numeric status-code patterns. No regex
/// dependency is available in this crate; digits are the only word bytes the
/// upstream patterns use.
fn simple_word_search(text: &str, needle: &str) -> bool {
    let mut from = 0;
    while let Some(offset) = text[from..].find(needle) {
        let start = from + offset;
        let end = start + needle.len();
        let before = start == 0 || !text.as_bytes()[start - 1].is_ascii_alphanumeric();
        let after = end == text.len() || !text.as_bytes()[end].is_ascii_alphanumeric();
        if before && after {
            return true;
        }
        from = start + 1;
        if from >= text.len() {
            break;
        }
    }
    false
}

/// SHA-256 hex digest. Local implementation because no hashing crate is a
/// dependency of `hermes-cron`; used only for the 12-char dedup signature.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h = [
        0x6a09e667u32,
        0xbb67ae85,
        0x3c6ef372,
        0xa54ff53a,
        0x510e527f,
        0x9b05688c,
        0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bits = (msg.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in w[..16].iter_mut().enumerate() {
            *word = u32::from_be_bytes(chunk[4 * i..4 * i + 4].try_into().expect("64-byte chunk"));
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(choose)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(majority);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|word| format!("{word:08x}")).collect()
}
