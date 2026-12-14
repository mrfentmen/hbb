//! Record each verified R2 upload for the GitHub job summary.
//!
//! PARITY: scripts/releases/upload_summary.py @ a6d60ed (81 LOC, ported 1:1).
//!
//! The record is a log. A missing summary file or a public-URL failure must
//! not fail an upload that already landed. The process exit writes the table,
//! so a step that uploads and then exits still reports its objects.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream registers `flush` with `atexit` on the first `note` while
//!   `GITHUB_STEP_SUMMARY` is set, so the table lands at process exit. Rust
//!   has no `atexit` seam here: `note` records the opt-in in
//!   `auto_flush_registered` but the host must call `flush` explicitly
//!   (the caller that owns process exit).
//! - Upstream `rows` catches `ValueError` from `r2.public_url_for`. The
//!   pinned builder never raises for string keys, so that branch is dead in
//!   practice; Rust keeps the contract through the `rows_with` /
//!   `render_with` seam, which maps an injected builder failure to an empty
//!   cell. A bad key is named, never dropped.
//! - Scope validation is fail-closed like upstream (`R2Scope.configured`):
//!   an invalid `R2_DISPOSABLE_RUN` / `GITHUB_REPOSITORY_ID` pair is a typed
//!   `ScopeError`, never a silent fallback to the production root.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

/// Documented production origin for public download URLs. CI supplies the
/// authoritative value as `CLOUDFLARE_R2_PUBLIC_URL`; this fallback lets a
/// local command name a page it is about to publish.
pub const DEFAULT_PUBLIC_URL: &str = "https://hermes-assets.nousresearch.com";

/// Exact upstream rejection for a malformed `R2_UPLOAD_KEYS` payload.
pub const UPLOAD_KEYS_ERROR: &str = "R2_UPLOAD_KEYS must be a JSON list of object keys";

fn notes_lock() -> &'static Mutex<Vec<String>> {
    static NOTES: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    NOTES.get_or_init(|| Mutex::new(Vec::new()))
}

static AUTO_FLUSH_REGISTERED: AtomicBool = AtomicBool::new(false);

/// Fail-closed disposable-scope validation, mirroring
/// `scripts/releases/r2_scope.py @ a6d60ed` (`require_run` + repository id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopeError {
    /// `R2_DISPOSABLE_RUN` is set but is not a `<run-id>` lease.
    InvalidRun(String),
    /// A disposable run requires the numeric `GITHUB_REPOSITORY_ID`.
    InvalidRepositoryId(String),
}

impl fmt::Display for ScopeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRun(v) => write!(f, "Disposable R2 run must be <run-id>, got {v:?}"),
            Self::InvalidRepositoryId(v) => {
                write!(f, "Disposable R2 requires the GitHub repository ID, got {v:?}")
            }
        }
    }
}

impl std::error::Error for ScopeError {}

fn is_lease(value: &str) -> bool {
    // `[1-9][0-9]{0,19}`: nonzero leading digit, at most 20 digits.
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > 20 || bytes[0] == b'0' {
        return false;
    }
    bytes.iter().all(u8::is_ascii_digit)
}

fn disposable_prefix() -> Result<Option<String>, ScopeError> {
    let run = std::env::var("R2_DISPOSABLE_RUN").unwrap_or_default();
    if run.is_empty() {
        return Ok(None);
    }
    if !is_lease(&run) {
        return Err(ScopeError::InvalidRun(run));
    }
    let repo = std::env::var("GITHUB_REPOSITORY_ID").unwrap_or_default();
    if !is_lease(&repo) {
        return Err(ScopeError::InvalidRepositoryId(repo));
    }
    Ok(Some(format!("ci-disposable/{repo}/{run}")))
}

/// Public download origin: explicit value, then `CLOUDFLARE_R2_PUBLIC_URL`,
/// then the documented production default. A configured disposable run
/// scopes the root to its namespace, exactly like `r2.public_base_url`.
pub fn public_base_url(explicit: Option<&str>) -> Result<String, ScopeError> {
    let candidate = match explicit {
        Some(v) if !v.is_empty() => v.to_string(),
        _ => match std::env::var("CLOUDFLARE_R2_PUBLIC_URL") {
            Ok(v) if !v.is_empty() => v,
            _ => DEFAULT_PUBLIC_URL.to_string(),
        },
    };
    let root = candidate.trim_end_matches('/').to_string();
    match disposable_prefix()? {
        Some(prefix) => Ok(format!("{root}/{prefix}")),
        None => Ok(root),
    }
}

fn is_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~')
}

/// Segment-wise percent-encoding of an object key (`/` preserved), matching
/// `urllib.parse.quote(key, safe='/')`: every non-unreserved byte becomes an
/// uppercase `%XX` triplet over the UTF-8 encoding.
pub fn encode_key(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for &byte in key.as_bytes() {
        if byte == b'/' || is_unreserved(byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Public download URL of an object key under `base_url`.
pub fn public_url_for(base_url: &str, key: &str) -> String {
    format!("{}/{}", base_url.trim_end_matches('/'), encode_key(key))
}

/// Public URL for each key, in upload order. A builder failure names the key
/// with an empty cell instead of dropping it.
pub fn rows_with<F, E>(keys: &[String], base: &str, url_for: F) -> Vec<(String, String)>
where
    F: Fn(&str, &str) -> Result<String, E>,
{
    keys.iter()
        .map(|key| {
            let url = url_for(base, key).unwrap_or_default();
            (key.clone(), url)
        })
        .collect()
}

/// Public URL for each key, in upload order, under the configured base.
pub fn rows(keys: &[String]) -> Result<Vec<(String, String)>, ScopeError> {
    let base = public_base_url(None)?;
    Ok(rows_with(keys, &base, |b, k| Ok::<String, String>(public_url_for(b, k))))
}

/// One markdown table with an injected URL builder. Empty when the step
/// uploaded nothing.
pub fn render_with<F, E>(keys: &[String], base: &str, url_for: F) -> String
where
    F: Fn(&str, &str) -> Result<String, E>,
{
    if keys.is_empty() {
        return String::new();
    }
    let mut text = String::from("\n### R2 uploads\n\n| Object | URL |\n|---|---|\n");
    for (key, url) in rows_with(keys, base, url_for) {
        let cell = if url.is_empty() {
            "—".to_string()
        } else {
            format!("[download]({url})")
        };
        text.push_str(&format!("| `{key}` | {cell} |\n"));
    }
    text
}

/// One markdown table. Empty when the step uploaded nothing.
pub fn render(keys: &[String]) -> Result<String, ScopeError> {
    if keys.is_empty() {
        return Ok(String::new());
    }
    let base = public_base_url(None)?;
    Ok(render_with(keys, &base, |b, k| Ok::<String, String>(public_url_for(b, k))))
}

/// Remember one object key that a verified upload just wrote. Non-string,
/// empty, and duplicate keys are ignored, exactly like upstream.
pub fn note(key: &str) {
    if key.is_empty() {
        return;
    }
    let mut notes = notes_lock().lock().expect("upload notes lock");
    if notes.iter().any(|k| k == key) {
        return;
    }
    notes.push(key.to_string());
    // Mirror the upstream `atexit.register(flush)` opt-in; the host owns
    // process exit and must call `flush` itself (see module docs).
    if !AUTO_FLUSH_REGISTERED.load(Ordering::SeqCst)
        && std::env::var("GITHUB_STEP_SUMMARY")
            .map(|v| !v.is_empty())
            .unwrap_or(false)
    {
        AUTO_FLUSH_REGISTERED.store(true, Ordering::SeqCst);
    }
}

/// Keys currently held for the next flush, oldest first.
pub fn pending_keys() -> Vec<String> {
    notes_lock().lock().expect("upload notes lock").clone()
}

/// Whether a summary path was observed by `note` (the `atexit` opt-in).
pub fn auto_flush_registered() -> bool {
    AUTO_FLUSH_REGISTERED.load(Ordering::SeqCst)
}

/// Drop all held keys and clear the flush opt-in. Test seam mirroring the
/// upstream fixture that clears `_KEYS` / `_REGISTERED`.
pub fn clear_notes() {
    notes_lock().lock().expect("upload notes lock").clear();
    AUTO_FLUSH_REGISTERED.store(false, Ordering::SeqCst);
}

/// Append the table once. A second call, a missing summary, an invalid
/// disposable scope, or an I/O error writes nothing. Held keys are cleared
/// once a table is rendered, even if the append itself fails; a scope error
/// keeps the notes for a correctly configured retry.
pub fn flush() {
    let summary = std::env::var("GITHUB_STEP_SUMMARY").unwrap_or_default();
    if summary.is_empty() {
        return;
    }
    let keys: Vec<String> = {
        let notes = notes_lock().lock().expect("upload notes lock");
        if notes.is_empty() {
            return;
        }
        notes.clone()
    };
    let text = match render(&keys) {
        Ok(text) => text,
        Err(_) => return,
    };
    clear_notes();
    if text.is_empty() {
        return;
    }
    // Fail-open on purpose: a missing summary file must not fail an upload
    // that already landed.
    if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(&summary) {
        use std::io::Write as _;
        let _ = file.write_all(text.as_bytes());
    }
}

/// Parse the `R2_UPLOAD_KEYS` payload: a JSON list of object keys.
pub fn parse_upload_keys(raw: &str) -> Result<Vec<String>, String> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let value: serde_json::Value =
        serde_json::from_str(raw).map_err(|_| UPLOAD_KEYS_ERROR.to_string())?;
    match value {
        serde_json::Value::Array(items) => {
            let mut keys = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    serde_json::Value::String(key) => keys.push(key),
                    _ => return Err(UPLOAD_KEYS_ERROR.to_string()),
                }
            }
            Ok(keys)
        }
        _ => Err(UPLOAD_KEYS_ERROR.to_string()),
    }
}

/// Render the table for keys a caller already recorded, reading
/// `R2_UPLOAD_KEYS` from the environment like `main`.
pub fn main_output() -> Result<String, String> {
    let raw = std::env::var("R2_UPLOAD_KEYS").unwrap_or_default();
    let keys = parse_upload_keys(&raw)?;
    render(&keys).map_err(|err| err.to_string())
}
