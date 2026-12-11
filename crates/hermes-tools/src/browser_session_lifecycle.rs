//! Browser session lifecycle: inactivity janitor, orphan reap, per-session
//! teardown, and the `cleanup_*` entry points.
//!
//! PARITY: `browser/session_lifecycle.py` @ a6d60ed (whole module, 370 LOC).
//!
//! Teardown order per session kind (upstream docstring): CDP supervisor is
//! stopped first so our WebSocket closes before the backend tears the
//! endpoint down; cloud closes via the provider; Lightpanda stops by session
//! name; launcher Chromium stops by launcher key (a shared persistent profile
//! only once no other session uses it); sandbox stops via SIGTERM inside the
//! sandbox once no other session uses it; real profile is shared per profile
//! home and is terminated at exit / on consent-off, never here; a CDP
//! override stops nothing (the user's browser).
//!
//! PORT SEAMS (the owning `browser/session.py` maps are PENDING, so this
//! crate owns the store until that module ports):
//! - The process-global `_active_sessions`, `_session_last_activity`,
//!   `_session_owner_homes`, `_cleanup_failures`, and `_cleanup_done` live
//!   here as [`LifecycleState`] (one `Mutex<Inner>`, mirroring upstream's
//!   single `_cleanup_lock`). The future `browser/session.py` port adopts
//!   this store instead of duplicating it.
//! - Every sibling backend (`browser/session_cloud.py`,
//!   `browser/launcher.py`, `browser/lightpanda.py`,
//!   `browser/session_sandbox.py`, `browser/session_cdp.py`,
//!   `browser/supervisor.py`, `tools/browser_use_cli.py`,
//!   `agent/secret_scope`, `hermes_cli/env_loader`) is injected as
//!   [`LifecycleBackends`]. Tests script the answers; production wires the
//!   real backends when those modules land. No fake success is produced:
//!   teardown always clears local tracking, backend calls always delegate.
//! - `BROWSER_SESSION_INACTIVITY_TIMEOUT` defaults to 120 s (upstream
//!   `DEFAULT_SESSION_INACTIVITY_TIMEOUT`); the 30 s floor in
//!   `session_cloud.inactivity_timeout` applies when the config reader
//!   lands, set via [`LifecycleState::set_inactivity_timeout_secs`].
//!
//! DIVERGENCES:
//! - Rust threads are never joined with a timeout: the 1 s sleep
//!   granularity bounds [`JanitorHandle::stop`], so the 5 s timed join is
//!   unnecessary. A panicking janitor is swallowed with a debug log, matching
//!   upstream swallowing `SystemExit`/`KeyboardInterrupt` on the second
//!   Ctrl+C.
//! - Expiry parsing uses `chrono` (`DateTime::parse_from_rfc3339` plus naive
//!   `%Y-%m-%dT%H:%M:%S%.f` / space-separated / date-only fallbacks, naive
//!   assumed UTC). Invalid stamps log a warning and return `None`, exactly
//!   like upstream.
//! - `hermes_home_key()` is unported, so `home_key` is carried verbatim on
//!   the session record (set by the future publisher); key matching reads
//!   `info["home_key"]` as a plain string.

use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

/// Suffix forcing a local browser even with a cloud provider configured.
pub const LOCAL_SUFFIX: &str = "::local";
/// Janitor failures before a session is force-reaped (#100738).
pub const MAX_INACTIVITY_CLEANUP_FAILURES: u32 = 3;
/// Default inactivity timeout (upstream `DEFAULT_SESSION_INACTIVITY_TIMEOUT`).
pub const DEFAULT_INACTIVITY_TIMEOUT_SECS: u64 = 120;
/// Orphan reap cadence for a long-lived process.
pub const ORPHAN_REAP_INTERVAL_SECS: u64 = 300;
/// Janitor tick period; the loop sleeps in 1 s steps so stop is quick.
pub const JANITOR_POLL_SECS: u64 = 30;

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Whether `key` forces a local browser (`endswith("::local")`).
pub fn is_local_sidecar_key(key: &str) -> bool {
    key.ends_with(LOCAL_SUFFIX)
}

/// The task a session key belongs to: strips the `::local` sidecar suffix,
/// then the `@<home>` served-profile tag `browser_exec` adds.
pub fn owner_task_id(key: &str) -> String {
    let base = key.strip_suffix(LOCAL_SUFFIX).unwrap_or(key);
    match base.rfind('@') {
        Some(i) => base[..i].to_string(),
        None => base.to_string(),
    }
}

/// Provider-authoritative expiry as epoch seconds; `None` when absent or
/// malformed (upstream `_session_expiry_timestamp`).
pub fn session_expiry_timestamp(info: &Value) -> Option<f64> {
    let value = info.get("expires_at")?;
    if let Some(n) = value.as_f64() {
        return Some(n);
    }
    let raw = value.as_str()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut normalized = trimmed.to_string();
    if normalized.ends_with('Z') || normalized.ends_with('z') {
        normalized.pop();
        normalized.push_str("+00:00");
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(&normalized) {
        return Some(dt.timestamp() as f64 + f64::from(dt.timestamp_subsec_nanos()) / 1e9);
    }
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
    ] {
        if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(&normalized, fmt) {
            let utc = naive.and_utc();
            return Some(utc.timestamp() as f64 + f64::from(utc.timestamp_subsec_nanos()) / 1e9);
        }
    }
    if let Ok(date) = chrono::NaiveDate::parse_from_str(&normalized, "%Y-%m-%d") {
        if let Some(dt) = date.and_hms_opt(0, 0, 0).map(|t| t.and_utc()) {
            return Some(dt.timestamp() as f64);
        }
    }
    log::warn!("Ignoring invalid cloud browser session expiry timestamp");
    None
}

/// Whether a cached session crossed its provider deadline.
pub fn session_has_expired_at(info: &Value, now: f64) -> bool {
    session_expiry_timestamp(info).is_some_and(|exp| now >= exp)
}

/// [`session_has_expired_at`] with the current clock.
pub fn session_has_expired(info: &Value) -> bool {
    session_has_expired_at(info, now_secs())
}

/// Run `run()`; log and swallow any panic. Teardown must never abort.
pub fn best_effort(label: &str, run: impl FnOnce()) {
    if let Err(e) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        if let Some(s) = e.downcast_ref::<&str>() {
            log::debug!("{label} failed: {s}");
        } else if let Some(s) = e.downcast_ref::<String>() {
            log::debug!("{label} failed: {s}");
        } else {
            log::debug!("{label} failed");
        }
    }
}

/// Join a janitor thread, swallowing a panicking worker (upstream swallows
/// the second Ctrl+C during the timed join).
pub fn join_swallowing_panic(handle: std::thread::JoinHandle<()>) {
    if handle.join().is_err() {
        log::debug!("browser janitor join failed");
    }
}

fn panic_message(e: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = e.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = e.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown failure".to_string()
    }
}

/// Every backend `session_lifecycle.py` late-imports. Implement with the real
/// module; tests script the answers.
pub trait LifecycleBackends: Send + Sync {
    /// Close our WebSocket before the backend tears the endpoint down.
    fn stop_cdp_supervisor(&self, cache_key: &str);
    /// Close a cloud session by provider id (no-op when unconfigured;
    /// failures are swallowed with a warning, never abort teardown).
    fn close_cloud_session(&self, bb_session_id: &str);
    /// Stop the Lightpanda server for a session name.
    fn stop_lightpanda(&self, session_name: &str);
    /// SIGTERM the Chromium inside the sandbox once its last session ends.
    fn stop_sandbox_browser(&self, session_info: &Value);
    /// Stop a launched Chromium by launcher key.
    fn stop_browser(&self, launcher_key: &str);
    /// Stop CDP supervisors for one profile home.
    fn stop_home_supervisors(&self, home_key: &str);
    /// Stop every CDP supervisor this process launched.
    fn stop_all_supervisors(&self);
    /// Stop Browser Use harness daemons (one home, or all when `None`).
    fn stop_harness_daemons(&self, home_key: Option<&str>);
    /// Stop every Chromium this process launched.
    fn stop_all_browsers(&self);
    /// Stop every Lightpanda server this process started.
    fn stop_all_lightpanda(&self);
    /// Drop cached config/provider reads (all homes, or one).
    fn reset_caches(&self, home_key: Option<&str>);
    /// Kill orphaned `lightpanda serve` processes; returns the count.
    fn reap_lightpanda(&self) -> usize;
    /// Kill orphaned Chromium processes; returns the count.
    fn reap_chromium(&self, session_homes: &[String]) -> usize;
    /// True while a human holds the Bot Desktop lease over the browser the
    /// session shares (janitor treats that as activity).
    fn human_holds_shared_browser(&self, session_info: &Value) -> bool;
    /// Run under the Hermes home + secret scope owning `owner_home`
    /// (no-op when `None`; the janitor is process-global, so each teardown
    /// re-enters its own profile, never `os.environ`).
    fn with_owner_scope(&self, owner_home: Option<&str>, run: &dyn Fn());
}

#[derive(Default)]
struct Inner {
    active: HashMap<String, Value>,
    last_activity: HashMap<String, f64>,
    owner_homes: HashMap<String, String>,
    failures: HashMap<String, u32>,
    done: bool,
}

/// The upstream module globals, owned here until `browser/session.py` ports.
pub struct LifecycleState {
    inner: Mutex<Inner>,
    inactivity_timeout_secs: Mutex<u64>,
}

impl Default for LifecycleState {
    fn default() -> Self {
        Self::new()
    }
}

impl LifecycleState {
    /// Empty store with the default 120 s inactivity timeout.
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            inactivity_timeout_secs: Mutex::new(DEFAULT_INACTIVITY_TIMEOUT_SECS),
        }
    }

    /// Inactivity timeout the janitor compares against (tests set `0` to
    /// reap immediately, mirroring the upstream monkeypatch).
    pub fn inactivity_timeout_secs(&self) -> u64 {
        *self
            .inactivity_timeout_secs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Override the inactivity timeout.
    pub fn set_inactivity_timeout_secs(&self, secs: u64) {
        *self
            .inactivity_timeout_secs
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = secs;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Insert a session record (the future `browser/session.py` publisher;
    /// tests use this to build isolated state).
    pub fn insert_session(&self, cache_key: &str, info: Value) {
        self.lock().active.insert(cache_key.to_string(), info);
    }

    /// Set an activity timestamp directly (tests backdate it to force idle).
    pub fn set_last_activity(&self, cache_key: &str, when: f64) {
        self.lock()
            .last_activity
            .insert(cache_key.to_string(), when);
    }

    /// Record the owning Hermes home directly.
    pub fn set_owner_home(&self, cache_key: &str, home: &str) {
        self.lock()
            .owner_homes
            .insert(cache_key.to_string(), home.to_string());
    }

    /// Touch activity and record the owning Hermes home on first sight.
    pub fn update_session_activity(&self, cache_key: &str) {
        let home = hermes_constants::get_hermes_home()
            .to_string_lossy()
            .into_owned();
        let mut inner = self.lock();
        inner
            .last_activity
            .insert(cache_key.to_string(), now_secs());
        inner
            .owner_homes
            .entry(cache_key.to_string())
            .or_insert(home);
    }

    /// Mirror `_forget_session_tracking`: drop activity and/or the session
    /// record, always dropping the owner home and failure count.
    pub fn forget_tracking(&self, cache_key: &str, activity: bool, session: bool) {
        let mut inner = self.lock();
        if session {
            inner.active.remove(cache_key);
        }
        if activity {
            inner.last_activity.remove(cache_key);
        }
        inner.owner_homes.remove(cache_key);
        inner.failures.remove(cache_key);
    }

    /// Owning Hermes home recorded for `cache_key`, if any.
    pub fn owner_home_of(&self, cache_key: &str) -> Option<String> {
        self.lock().owner_homes.get(cache_key).cloned()
    }

    /// Whether another live session still uses `launcher_key`.
    pub fn launcher_key_in_use(&self, launcher_key: &str, except_key: &str) -> bool {
        let inner = self.lock();
        inner.active.iter().any(|(key, info)| {
            key != except_key
                && info.get("launcher_key").and_then(Value::as_str) == Some(launcher_key)
        })
    }

    /// Whether `cache_key` has a live session record.
    pub fn has_session(&self, cache_key: &str) -> bool {
        self.lock().active.contains_key(cache_key)
    }

    /// Whether `cache_key` has activity tracking.
    pub fn has_activity(&self, cache_key: &str) -> bool {
        self.lock().last_activity.contains_key(cache_key)
    }

    /// Consecutive janitor failure count for `cache_key`.
    pub fn failure_count(&self, cache_key: &str) -> u32 {
        self.lock().failures.get(cache_key).copied().unwrap_or(0)
    }

    /// Whether the atexit sweep already ran.
    pub fn is_cleanup_done(&self) -> bool {
        self.lock().done
    }

    fn human_holds(&self, backends: &dyn LifecycleBackends, cache_key: &str) -> bool {
        let info = self.lock().active.get(cache_key).cloned();
        info.is_some_and(|info| backends.human_holds_shared_browser(&info))
    }

    /// Release a session's browser by object (an unpublished session
    /// releases through this alone).
    pub fn release_session_backend(
        &self,
        backends: &dyn LifecycleBackends,
        cache_key: &str,
        session_info: &Value,
    ) {
        if let Some(bb_id) = session_info
            .get("bb_session_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                backends.close_cloud_session(bb_id);
            }));
            if let Err(e) = result {
                if let Some(s) = e.downcast_ref::<&str>() {
                    log::warn!("Could not close cloud browser session: {s}");
                } else if let Some(s) = e.downcast_ref::<String>() {
                    log::warn!("Could not close cloud browser session: {s}");
                } else {
                    log::warn!("Could not close cloud browser session");
                }
            }
        }
        let features = session_info.get("features");
        let is_lightpanda = features
            .and_then(|f| f.get("lightpanda"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if is_lightpanda {
            let name = session_info
                .get("session_name")
                .and_then(Value::as_str)
                .unwrap_or("");
            backends.stop_lightpanda(name);
        }
        let launcher_key = session_info
            .get("launcher_key")
            .and_then(Value::as_str)
            .unwrap_or("");
        if launcher_key.is_empty() || self.launcher_key_in_use(launcher_key, cache_key) {
            return;
        }
        let is_sandbox = features
            .and_then(|f| f.get("sandbox"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let is_real_profile = features
            .and_then(|f| f.get("real_profile"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if is_sandbox {
            backends.stop_sandbox_browser(session_info);
        } else if !is_real_profile {
            backends.stop_browser(launcher_key);
        }
    }

    /// Tear down one session by its exact key.
    pub fn cleanup_single_session(
        &self,
        backends: &dyn LifecycleBackends,
        cache_key: &str,
    ) {
        backends.stop_cdp_supervisor(cache_key);
        let session_info = self.lock().active.remove(cache_key);
        self.forget_tracking(cache_key, true, false);
        if let Some(info) = session_info {
            self.release_session_backend(backends, cache_key, &info);
            log::debug!("Closed browser session {cache_key}");
        }
    }

    /// Close the sessions serving `task_id`: its exact key, its hybrid
    /// `::local` sidecar, and the served-profile-tagged `<task>@<home>` keys.
    pub fn cleanup_browser(
        &self,
        backends: &dyn LifecycleBackends,
        task_id: Option<&str>,
    ) {
        let task = match task_id {
            Some(t) if !t.is_empty() => t.to_string(),
            _ => "default".to_string(),
        };
        let keys: Vec<String> = {
            let inner = self.lock();
            if is_local_sidecar_key(&task) {
                if inner.active.contains_key(&task) {
                    vec![task.clone()]
                } else {
                    Vec::new()
                }
            } else {
                inner
                    .active
                    .keys()
                    .filter(|k| *k == &task || owner_task_id(k) == task)
                    .cloned()
                    .collect()
            }
        };
        for key in &keys {
            self.cleanup_single_session(backends, key);
        }
        if keys.is_empty() {
            self.forget_tracking(&task, true, false);
        }
    }

    /// Close one profile home's sessions, CDP supervisors, and harness
    /// daemons, and drop its cached config.
    pub fn cleanup_profile_browsers(
        &self,
        backends: &dyn LifecycleBackends,
        home_key: &str,
    ) {
        let keys: Vec<String> = {
            let inner = self.lock();
            inner
                .active
                .iter()
                .filter(|(_, info)| {
                    info.get("home_key").and_then(Value::as_str) == Some(home_key)
                })
                .map(|(k, _)| k.clone())
                .collect()
        };
        for key in &keys {
            self.cleanup_single_session(backends, key);
        }
        best_effort("CDP supervisor stop", || {
            backends.stop_home_supervisors(home_key);
        });
        best_effort("Browser Use harness daemon stop", || {
            backends.stop_harness_daemons(Some(home_key));
        });
        backends.reset_caches(Some(home_key));
    }

    fn cleanup_in_owner_scope(
        &self,
        backends: &dyn LifecycleBackends,
        cache_key: &str,
    ) {
        let owner = self.owner_home_of(cache_key);
        let key = cache_key.to_string();
        backends.with_owner_scope(owner.as_deref(), &|| {
            self.cleanup_single_session(backends, &key);
        });
    }

    /// Close every session (gateway shutdown), stop every browser this
    /// process launched, and reset caches. Each session closes under its
    /// owning profile.
    pub fn cleanup_all_browsers(&self, backends: &dyn LifecycleBackends) {
        let keys: Vec<String> = self.lock().active.keys().cloned().collect();
        for key in keys {
            let owner = self.owner_home_of(&key);
            best_effort(&format!("browser cleanup for {key}"), || {
                backends.with_owner_scope(owner.as_deref(), &|| {
                    self.cleanup_single_session(backends, &key);
                });
            });
        }
        best_effort("CDP supervisor stop", || {
            backends.stop_all_supervisors();
        });
        best_effort("Browser Use harness daemon stop", || {
            backends.stop_harness_daemons(None);
        });
        best_effort("Chromium stop", || {
            backends.stop_all_browsers();
        });
        best_effort("Lightpanda stop", || {
            backends.stop_all_lightpanda();
        });
        backends.reset_caches(None);
    }

    /// atexit: close this process's browsers, then reap orphans left by
    /// crashed Hermes processes. Idempotent.
    pub fn emergency_cleanup_all_sessions(&self, backends: &dyn LifecycleBackends) {
        {
            let mut inner = self.lock();
            if inner.done {
                return;
            }
            inner.done = true;
            if !inner.active.is_empty() {
                log::info!(
                    "Emergency cleanup: closing {} active session(s)...",
                    inner.active.len()
                );
            }
        }
        best_effort("Browser cleanup on exit", || {
            self.cleanup_all_browsers(backends);
        });
        {
            let mut inner = self.lock();
            inner.active.clear();
            inner.last_activity.clear();
            inner.owner_homes.clear();
            inner.failures.clear();
        }
        best_effort("Orphan reap on exit", || {
            self.reap_orphaned(backends);
        });
    }

    /// Stop Chromium / `lightpanda serve` processes whose owning Hermes
    /// process is gone. Returns the reaped count.
    pub fn reap_orphaned(&self, backends: &dyn LifecycleBackends) -> usize {
        let homes: Vec<String> = self.lock().owner_homes.values().cloned().collect();
        let mut reaped = 0;
        reaped += backends.reap_lightpanda();
        reaped += backends.reap_chromium(&homes);
        if reaped > 0 {
            log::info!("Reaped {reaped} orphaned browser process(es) from previous run(s)");
        }
        reaped
    }

    /// Janitor last resort after repeated failures (#100738): drop the
    /// record, release the backend.
    fn force_reap(&self, backends: &dyn LifecycleBackends, cache_key: &str) {
        backends.stop_cdp_supervisor(cache_key);
        let session_info = self.lock().active.get(cache_key).cloned();
        self.forget_tracking(cache_key, true, true);
        if let Some(info) = session_info {
            self.release_session_backend(backends, cache_key, &info);
        }
    }

    fn cleanup_one_inactive(
        &self,
        backends: &dyn LifecycleBackends,
        cache_key: &str,
        elapsed: u64,
    ) {
        log::info!("Cleaning up inactive session {cache_key} (inactive for {elapsed}s)");
        let owner = self.owner_home_of(cache_key);
        let key = cache_key.to_string();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            backends.with_owner_scope(owner.as_deref(), &|| {
                self.cleanup_single_session(backends, &key);
            });
            self.forget_tracking(&key, true, false);
        }));
        if let Err(e) = result {
            let detail = panic_message(&e);
            let failures = {
                let mut inner = self.lock();
                let count = inner.failures.entry(cache_key.to_string()).or_insert(0);
                *count += 1;
                *count
            };
            if failures < MAX_INACTIVITY_CLEANUP_FAILURES {
                log::warn!(
                    "Error cleaning up inactive session {cache_key} (attempt {failures}/{}): {detail}",
                    MAX_INACTIVITY_CLEANUP_FAILURES
                );
                return;
            }
            log::error!(
                "Browser cleanup failed {failures} times for {cache_key}; force-reaping: {detail}"
            );
        let owner = self.owner_home_of(cache_key);
        let key = cache_key.to_string();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            backends.with_owner_scope(owner.as_deref(), &|| {
                self.force_reap(backends, &key);
            });
        }));
        self.forget_tracking(cache_key, false, false);
    }

    /// Close sessions idle past the inactivity timeout, each under its owner
    /// profile's scope. A human holding the Bot Desktop lease counts as
    /// activity.
    pub fn cleanup_inactive_sessions(&self, backends: &dyn LifecycleBackends) {
        let now = now_secs();
        let timeout = self.inactivity_timeout_secs() as f64;
        let idle: Vec<(String, u64)> = {
            let inner = self.lock();
            inner
                .last_activity
                .iter()
                .filter(|(_, last)| now - **last > timeout)
                .map(|(key, last)| (key.clone(), (now - *last) as u64))
                .collect()
        };
        for (key, elapsed) in idle {
            let owner = self.owner_home_of(&key);
            let held = std::cell::Cell::new(false);
            backends.with_owner_scope(owner.as_deref(), &|| {
                if self.human_holds(backends, &key) {
                    self.update_session_activity(&key);
                    held.set(true);
                }
            });
            if held.get() {
                continue;
            }
            self.cleanup_one_inactive(backends, &key, elapsed);
        }
    }

    /// One janitor tick: reap orphans on cadence, always sweep idle
    /// sessions. `cycle` counts ticks since start.
    pub fn janitor_once(
        &self,
        backends: &dyn LifecycleBackends,
        cycle: u64,
    ) {
        if cycle % reap_every_cycles(ORPHAN_REAP_INTERVAL_SECS, JANITOR_POLL_SECS) == 0 {
            best_effort("Orphan reap", || {
                self.reap_orphaned(backends);
            });
        }
        best_effort("Inactive browser cleanup", || {
            self.cleanup_inactive_sessions(backends);
        });
    }
}

/// Ticks between orphan reaps (`max(1, round(interval / period))`).
pub fn reap_every_cycles(orphan_interval_secs: u64, period_secs: u64) -> u64 {
    let period = period_secs.max(1) as f64;
    std::cmp::max(1, (orphan_interval_secs as f64 / period).round() as u64)
}

/// The janitor loop body: every 30 s close idle sessions; reap orphans on
/// cadence. Sleeps in 1 s steps so stop is quick.
pub fn janitor_loop(
    state: Arc<LifecycleState>,
    backends: Arc<dyn LifecycleBackends>,
    running: Arc<AtomicBool>,
) {
    let reap_every = reap_every_cycles(ORPHAN_REAP_INTERVAL_SECS, JANITOR_POLL_SECS);
    let mut cycle: u64 = 0;
    while running.load(Ordering::SeqCst) {
        if cycle % reap_every == 0 {
            let s = Arc::clone(&state);
            let b = Arc::clone(&backends);
            best_effort("Orphan reap", || {
                s.reap_orphaned(&*b);
            });
        }
        cycle += 1;
        {
            let s = Arc::clone(&state);
            let b = Arc::clone(&backends);
            best_effort("Inactive browser cleanup", || {
                s.cleanup_inactive_sessions(&*b);
            });
        }
        for _ in 0..JANITOR_POLL_SECS {
            if !running.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

/// Process-wide janitor handle. The thread is not a daemon (Rust threads
/// never hold process exit); dropping the process tears it down.
pub struct JanitorHandle {
    running: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl JanitorHandle {
    /// Start the inactivity janitor.
    pub fn start(state: Arc<LifecycleState>, backends: Arc<dyn LifecycleBackends>) -> Self {
        let running = Arc::new(AtomicBool::new(true));
        let thread_running = Arc::clone(&running);
        let handle = std::thread::Builder::new()
            .name("browser-cleanup".to_string())
            .spawn(move || janitor_loop(state, backends, thread_running))
            .expect("spawn browser janitor");
        log::info!(
            "Started browser inactivity janitor (timeout: {}s)",
            DEFAULT_INACTIVITY_TIMEOUT_SECS
        );
        Self {
            running,
            handle: Some(handle),
        }
    }

    /// Stop the janitor; a panicking worker is swallowed, never propagated.
    pub fn stop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            join_swallowing_panic(handle);
        }
    }
}

impl Drop for JanitorHandle {
    fn drop(&mut self) {
        self.stop();
    }
}
