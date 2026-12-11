//! Browser session identity and key helpers.
//!
//! PARITY: `tools/browser_session.py` @ a6d60ed is a shim that forwards to
//! `browser/session.py` (395 LOC). This module ports the session-identity
//! layer of `browser/session.py`: the `::local` sidecar suffix, task
//! ownership, fresh session records, publish defaults, task lookup, the
//! profile note, and the per-turn cleanup key selection from
//! `browser/session_lifecycle.py::cleanup_browser`.
//!
//! What is NOT ported (no fake browser): Chromium/Lightpanda launch, cloud
//! providers, CDP overrides and supervisors, the inactivity janitor, and
//! process teardown. [`crate::browser`] stays schema-only until a real
//! backend exists; this module never launches anything and holds no global
//! state. Callers own an [`indexmap::IndexMap`] (insertion-ordered like the
//! upstream `_active_sessions` dict) and pass it to the lookup helpers.
//!
//! DOCUMENTED DIVERGENCE: upstream `_session_record` names sessions
//! `<prefix>_<uuid4-hex10>`; here [`new_session_record`] uses a
//! process-unique counter plus wall-clock time hashed to 10 lowercase hex
//! chars (same `<prefix>_<hex10>` shape, no new `rand`/`uuid` dependency,
//! which `crates/hermes-tools` does not declare).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Suffix forcing a local browser even with a cloud provider configured
/// (upstream `LOCAL_SUFFIX`; hybrid `::local` sidecar).
pub const LOCAL_SUFFIX: &str = "::local";

/// Idle seconds before the janitor closes a session
/// (upstream `DEFAULT_SESSION_INACTIVITY_TIMEOUT`; config default 120).
pub const DEFAULT_SESSION_INACTIVITY_TIMEOUT_SECS: u64 = 120;

/// Orphan reap cadence in seconds (upstream `BROWSER_ORPHAN_REAP_INTERVAL`).
pub const BROWSER_ORPHAN_REAP_INTERVAL_SECS: u64 = 300;

/// Consecutive janitor failures before a session is force-reaped
/// (upstream `MAX_INACTIVITY_CLEANUP_FAILURES`).
pub const MAX_INACTIVITY_CLEANUP_FAILURES: u32 = 3;

/// Rebuilds when a live `/browser connect` lands mid-creation
/// (upstream `_STALE_ENDPOINT_RETRIES`).
pub const STALE_ENDPOINT_RETRIES: u32 = 2;

/// Whether `session_key` forces a local browser (upstream `is_local_sidecar_key`).
pub fn is_local_sidecar_key(session_key: &str) -> bool {
    session_key.ends_with(LOCAL_SUFFIX)
}

/// Task owning `session_key`: strips the `::local` sidecar suffix, then the
/// served-profile tag at the last `@` (upstream `owner_task_id`).
/// Per-turn cleanup calls this with the bare task id.
pub fn owner_task_id(session_key: &str) -> &str {
    let base = session_key
        .strip_suffix(LOCAL_SUFFIX)
        .unwrap_or(session_key);
    match base.rfind('@') {
        Some(idx) => &base[..idx],
        None => base,
    }
}

/// Feature flags carried on a session record (upstream `features` dict).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SessionFeatures {
    /// Hermes-launched local browser.
    pub local: bool,
    /// Lightpanda engine session.
    pub lightpanda: bool,
    /// Consented real-profile session.
    pub real_profile: bool,
    /// User-supplied CDP endpoint session.
    pub cdp_override: bool,
    /// Sandboxed (terminal-placement) browser session.
    pub sandbox: bool,
}

/// Fresh session record (upstream `_session_record` plus `_publish` fields).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRecord {
    /// `<prefix>_<hex10>` session name (log / Lightpanda identity).
    pub session_name: String,
    /// Cloud provider session id; `None` for local sessions.
    pub bb_session_id: Option<String>,
    /// WebSocket endpoint for the session.
    pub cdp_url: Option<String>,
    /// Cache key this record is stored under (set by [`SessionRecord::published`]).
    pub session_key: Option<String>,
    /// Owning task (set by [`SessionRecord::published`]).
    pub owner_task_id: Option<String>,
    /// Owning profile home key (set by [`SessionRecord::published`]).
    pub home_key: Option<String>,
    /// Launcher key for shared persistent-profile browsers.
    pub launcher_key: Option<String>,
    /// True when several cache keys share one browser on a persistent profile.
    pub shared_profile: bool,
    /// Why the consented real profile could not load; the fresh browser
    /// carries this so the first result tells the model it is signed out.
    pub real_profile_unavailable: Option<String>,
    /// True when a cloud failure fell back to a local launcher session.
    pub fallback_from_cloud: bool,
    /// Local / engine / origin flags.
    pub features: SessionFeatures,
}

/// Pure record constructor with a caller-supplied 10-hex-char suffix;
/// deterministic core of upstream `_session_record`.
pub fn session_record_with_suffix(
    prefix: &str,
    suffix_hex10: &str,
    cdp_url: Option<&str>,
    features: SessionFeatures,
) -> SessionRecord {
    SessionRecord {
        session_name: format!("{prefix}_{suffix_hex10}"),
        bb_session_id: None,
        cdp_url: cdp_url.map(str::to_string),
        session_key: None,
        owner_task_id: None,
        home_key: None,
        launcher_key: None,
        shared_profile: false,
        real_profile_unavailable: None,
        fallback_from_cloud: false,
        features,
    }
}

static SUFFIX_COUNTER: AtomicU64 = AtomicU64::new(0);

fn generate_suffix_hex10() -> String {
    let n = SUFFIX_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let mut hasher = DefaultHasher::new();
    (n, nanos, pid).hash(&mut hasher);
    let value = hasher.finish();
    format!("{value:016x}")[..10].to_string()
}

/// Fresh session record with a generated `<prefix>_<hex10>` name
/// (upstream `_session_record`).
pub fn new_session_record(
    prefix: &str,
    cdp_url: Option<&str>,
    features: SessionFeatures,
) -> SessionRecord {
    session_record_with_suffix(prefix, &generate_suffix_hex10(), cdp_url, features)
}

impl SessionRecord {
    /// Fill publish defaults without overwriting explicit values
    /// (upstream `_publish` setdefault lines for `session_key`,
    /// `owner_task_id`, and `home_key`).
    pub fn published(mut self, cache_key: &str, home_key: &str) -> Self {
        if self.session_key.is_none() {
            self.session_key = Some(cache_key.to_string());
        }
        if self.owner_task_id.is_none() {
            self.owner_task_id = Some(owner_task_id(cache_key).to_string());
        }
        if self.home_key.is_none() {
            self.home_key = Some(home_key.to_string());
        }
        self
    }
}

fn effective_task(task_id: Option<&str>) -> &str {
    match task_id {
        Some(task) if !task.is_empty() => task,
        _ => "default",
    }
}

/// Active session serving `task_id`: its exact key, else the first record in
/// insertion order whose key is owned by the task and is not a `::local`
/// sidecar (upstream `session_for_task`; empty id means `"default"`).
pub fn session_for_task<'a>(
    sessions: &'a indexmap::IndexMap<String, SessionRecord>,
    task_id: Option<&str>,
) -> Option<&'a SessionRecord> {
    let task = effective_task(task_id);
    if let Some(record) = sessions.get(task) {
        return Some(record);
    }
    sessions
        .iter()
        .find(|(key, _)| owner_task_id(key) == task && !is_local_sidecar_key(key))
        .map(|(_, record)| record)
}

/// Real-profile fallback note on `cache_key`'s session; never creates one
/// (upstream `real_profile_note`).
pub fn real_profile_note<'a>(
    sessions: &'a indexmap::IndexMap<String, SessionRecord>,
    cache_key: Option<&str>,
) -> Option<&'a str> {
    let key = cache_key.unwrap_or("default");
    sessions
        .get(key)
        .and_then(|record| record.real_profile_unavailable.as_deref())
}

/// Keys `cleanup_browser` would reap for `task_id`: a `::local` key reaps
/// only itself, a bare task id reaps its exact key plus every key it owns
/// (upstream `browser/session_lifecycle.py::cleanup_browser`).
pub fn cleanup_keys(
    sessions: &indexmap::IndexMap<String, SessionRecord>,
    task_id: Option<&str>,
) -> Vec<String> {
    let task = effective_task(task_id);
    if is_local_sidecar_key(task) {
        return sessions
            .contains_key(task)
            .then(|| task.to_string())
            .into_iter()
            .collect();
    }
    sessions
        .keys()
        .filter(|key| key.as_str() == task || owner_task_id(key) == task)
        .cloned()
        .collect()
}
