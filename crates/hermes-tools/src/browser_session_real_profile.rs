//! Real-profile local browsing: snapshot the default Chromium profile and
//! launch the user's real browser binary on the copy.
//!
//! PARITY: `browser/session_real_profile.py` @ a6d60ed (whole module, 238
//! LOC). One shared browser per Hermes home serves every session of that
//! home; consent-off stops the copy-browser and deletes the snapshot store.
//!
//! PORT SEAMS (unported peers, PENDING): `hermes_cli.browser_connect`
//! (`chromium_executable`, `snapshot_real_profile`, `detect_default_chromium`),
//! `browser.launcher` (`launch_chromium`, `get_browser`, `stop_browser`),
//! `browser.session` (`ensure_screen_for_headed_chromium`),
//! `browser.session_cloud` (`use_real_profile`), `browser.lightpanda`
//! (`using_lightpanda_engine`), and the CDP `Storage.getCookies` websocket
//! probe. Each is injected as a settable hook; with no hook installed the
//! port fails closed with the same `browser.use_real_profile is on, but …`
//! message shape instead of a fake success (RULES.md no-mock rule).
//!
//! DIVERGENCES (same names as in module docs):
//! - `hermes_home_key()` is not yet ported in `hermes-constants`; this crate
//!   derives the per-home key via [`hermes_home_key_for`] (canonicalized
//!   path when on disk, else the lexical `norm_home_path`, lowercased on
//!   Windows — the same `os.path.normcase` rule upstream uses). Explicit-home
//!   forms (`*_at`) are the pure core; the process forms delegate to
//!   `get_hermes_home()`, matching the crate's layered-form convention.
//! - `prepare`/`verify` run around the launch seam rather than inside the
//!   launcher's cross-process step until `browser.launcher` ports. The
//!   observable order is unchanged: snapshot → launch → cookie-survival
//!   check under the per-home lock.
//! - The lock is an in-process per-home `Mutex`; the cross-process step
//!   rides the launcher seam when it lands.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hermes_constants::{get_hermes_home, norm_home_path};
use rusqlite::{params, Connection, OpenFlags};

/// PARITY: `_RP` (upstream line 24).
pub const REAL_PROFILE_PREFIX: &str = "browser.use_real_profile is on, but ";
/// PARITY: `_LOCK_TIMEOUT_S` (upstream line 27).
pub const LOCK_TIMEOUT_S: f64 = 30.0;
/// PARITY: `_LOCK_TIMEOUT_S` as a `Duration`.
pub const LOCK_TIMEOUT: Duration = Duration::from_secs(30);
/// PARITY: `_REAL_PROFILE_EXTRA_FLAGS` (upstream lines 36-37).
pub const REAL_PROFILE_EXTRA_FLAGS: [&str; 4] = [
    "--disable-hang-monitor",
    "--disable-popup-blocking",
    "--disable-prompt-on-repost",
    "--disable-features=KeychainKeyProviderUserDataDirProtection",
];
/// PARITY: `_MIN_SURVIVING_COOKIE_SHARE` (upstream line 42).
pub const MIN_SURVIVING_COOKIE_SHARE: f64 = 0.1;
/// PARITY: `_CHROME_EPOCH_OFFSET_S` (upstream line 43).
pub const CHROME_EPOCH_OFFSET_S: i64 = 11644473600;
/// PARITY: `_JAR_QUERY_TIMEOUT_S` (upstream line 44).
pub const JAR_QUERY_TIMEOUT_S: f64 = 10.0;
/// PARITY: `_JAR_QUERY_TIMEOUT_S` as a `Duration`.
pub const JAR_QUERY_TIMEOUT: Duration = Duration::from_secs(10);
/// PARITY: `UNSUPPORTED_CHANNEL` in `hermes_cli.browser_connect`.
pub const UNSUPPORTED_CHANNEL: &str = "__unsupported_channel__";
/// PARITY: `_PROFILE_LOCKED_PREFIX` in `hermes_cli.browser_connect`.
pub const PROFILE_LOCKED_PREFIX: &str = "[profile-locked] ";
/// PARITY: `_SNAPSHOT_DONE_MARKER` in `hermes_cli.browser_connect`.
pub const SNAPSHOT_DONE_MARKER: &str = ".hermes-snapshot-complete";
/// Timeout for the real-binary launch step (upstream `timeout=30.0`).
pub const LAUNCH_TIMEOUT: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------------------
// Home key + launcher key
// ---------------------------------------------------------------------------

/// Stable registry key for a Hermes home dir.
///
/// PARITY: `hermes_constants.hermes_home_key` — canonicalized path when the
/// dir exists, else the lexical absolute path; `normcase` (lowercase) on
/// Windows, identity on POSIX.
pub fn hermes_home_key_for(path: &Path) -> String {
    if let Ok(canonical) = fs::canonicalize(path) {
        let s = canonical.to_string_lossy().into_owned();
        if cfg!(windows) {
            return s.to_lowercase();
        }
        return s;
    }
    norm_home_path(Some(&path.to_string_lossy()))
}

/// Process-home form of [`hermes_home_key_for`].
pub fn current_home_key() -> String {
    hermes_home_key_for(&get_hermes_home())
}

/// Launcher key of a home's real-profile browser.
///
/// PARITY: `real_profile_key` — `f"hermes-real-profile@{hermes_home_key()}"`.
/// Per home: one process serves many profiles, so a consent-off profile must
/// never stop another's browser.
pub fn real_profile_key_at(home_key: &str) -> String {
    format!("hermes-real-profile@{home_key}")
}

/// Process-home form of [`real_profile_key_at`].
pub fn real_profile_key() -> String {
    real_profile_key_at(&current_home_key())
}

// ---------------------------------------------------------------------------
// Per-home launch lock
// ---------------------------------------------------------------------------

static HOME_LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();

fn home_locks() -> &'static Mutex<HashMap<String, Arc<Mutex<()>>>> {
    HOME_LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// One launch lock per profile home (upstream `_locks`).
pub fn home_lock_for(home_key: &str) -> Arc<Mutex<()>> {
    let mut map = home_locks()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    map.entry(home_key.to_string())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

// ---------------------------------------------------------------------------
// Pure messages
// ---------------------------------------------------------------------------

/// PARITY: `real_profile_fallback_note` (upstream lines 47-52).
pub fn real_profile_fallback_note(err: &str) -> String {
    format!(
        "{err} Using a fresh browser without the user's logins for this session instead; \
         tell the user if the task needs their accounts."
    )
}

/// PARITY: `_unsupported_reason` (upstream lines 55-63).
pub fn unsupported_reason(browser: Option<&str>) -> Option<String> {
    match browser {
        None => Some(format!(
            "{REAL_PROFILE_PREFIX}your default browser is not a supported Chromium browser (Chrome, Edge, Brave, \
             Brave Origin, Chromium). Real-profile browsing requires a Chromium default; set one or turn the toggle off."
        )),
        Some(name) if name == UNSUPPORTED_CHANNEL => Some(format!(
            "{REAL_PROFILE_PREFIX}your default browser is a pre-release Chromium channel (Beta / Dev / Canary), which \
             real-profile browsing does not support. Set your default to a \
             stable Chrome / Edge / Brave / Brave Origin / Chromium, or turn the toggle off."
        )),
        Some(_) => None,
    }
}

/// PARITY: `_snapshot_error` (upstream lines 66-73).
pub fn snapshot_error(err: &str) -> String {
    if !err.is_empty() && err.starts_with(PROFILE_LOCKED_PREFIX) {
        format!(
            "{} To close it (only after the user approves \u{2014} it \
             quits their browser and loses unsaved tabs), run: `hermes browser close-profile`; the next \
             browser session then uses the profile.",
            &err[PROFILE_LOCKED_PREFIX.len()..]
        )
    } else {
        format!("{REAL_PROFILE_PREFIX}{err}")
    }
}

/// Whether the launched cookie jar survived Chromium's decrypt-or-delete
/// startup pass.
///
/// PARITY: the `jar_survived` check (upstream lines 160-169): no snapshot
/// cookies or an unreadable jar means "survived" (proceed); otherwise the
/// live count must cover at least [`MIN_SURVIVING_COOKIE_SHARE`] of the
/// snapshot count.
pub fn cookies_survived(copied: u64, live: Option<u64>) -> bool {
    match live {
        None => true,
        Some(live) => (live as f64) >= (copied as f64) * MIN_SURVIVING_COOKIE_SHARE,
    }
}

/// PARITY: `_purged_copy_error` (upstream lines 172-183). Drops the
/// snapshot's done marker so a later locked-profile launch can't reuse the
/// signed-out copy as if it held the user's logins.
pub fn purged_copy_error(browser_name: &str, copy_dir: &Path, copied: u64, live: u64) -> String {
    let _ = fs::remove_file(copy_dir.join(SNAPSHOT_DONE_MARKER));
    format!(
        "{REAL_PROFILE_PREFIX}{browser_name} deleted the copied cookies when it started on the copy ({live} of {copied} \
         left): it could not decrypt them, because the copy's encryption key differs from your own \
         profile's (Chrome's app-bound cookie encryption on Windows does this). The copy would be signed \
         out of every site. To browse signed in, start your browser with a debugging port and attach it \
         with /browser connect, or turn the toggle off."
    )
}

// ---------------------------------------------------------------------------
// Snapshot store paths (real filesystem, no seam)
// ---------------------------------------------------------------------------

/// Hermes-owned snapshot dir for `browser`'s real profile.
///
/// PARITY: `real_profile_copy_dir` — `get_hermes_home() / "browser-profile" / browser`.
pub fn real_profile_copy_dir_at(home: &Path, browser: &str) -> PathBuf {
    home.join("browser-profile").join(browser)
}

/// Process-home form of [`real_profile_copy_dir_at`].
pub fn real_profile_copy_dir(browser: &str) -> PathBuf {
    real_profile_copy_dir_at(&get_hermes_home(), browser)
}

/// Delete the whole snapshot store (copies of cookies/logins).
///
/// PARITY: `cleanup_real_profile_snapshots` — idempotent `rmtree` with
/// `ignore_errors`.
pub fn cleanup_real_profile_snapshots_at(home: &Path) {
    let root = home.join("browser-profile");
    if root.is_dir() {
        let _ = fs::remove_dir_all(&root);
        log::info!("real-profile: removed snapshot store {} (consent off)", root.display());
    }
}

/// Process-home form of [`cleanup_real_profile_snapshots_at`].
pub fn cleanup_real_profile_snapshots() {
    cleanup_real_profile_snapshots_at(&get_hermes_home());
}

// ---------------------------------------------------------------------------
// Snapshot cookie count (real sqlite, no seam)
// ---------------------------------------------------------------------------

/// Unexpired persistent cookies in the snapshot the copy-browser will open.
///
/// PARITY: `_snapshot_cookie_rows` (upstream lines 99-113). Prefers
/// `Default/Network/Cookies`, falls back to `Default/Cookies`; 0 when
/// missing/unreadable. Session cookies (expiry 0) are excluded: a fresh
/// start does not load them.
pub fn snapshot_cookie_rows(copy_dir: &Path) -> u64 {
    let default = copy_dir.join("Default");
    let db = [
        default.join("Network").join("Cookies"),
        default.join("Cookies"),
    ]
    .into_iter()
    .find(|p| p.is_file());
    let Some(db) = db else { return 0 };
    let now = (SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + CHROME_EPOCH_OFFSET_S)
        * 1_000_000;
    let conn = match Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY) {
        Ok(conn) => conn,
        Err(e) => {
            log::debug!("real-profile: could not count the snapshot's cookies in {}: {}", db.display(), e);
            return 0;
        }
    };
    match conn.query_row(
        "SELECT count(*) FROM cookies WHERE expires_utc > ?",
        params![now],
        |row| row.get::<_, i64>(0),
    ) {
        Ok(n) => n.max(0) as u64,
        Err(e) => {
            log::debug!("real-profile: could not count the snapshot's cookies in {}: {}", db.display(), e);
            0
        }
    }
}

// ---------------------------------------------------------------------------
// Seams (PENDING peers)
// ---------------------------------------------------------------------------

/// `browser.session_cloud.use_real_profile`.
pub type UseRealProfileHook = dyn Fn() -> bool + Send + Sync;
/// `browser.lightpanda.using_lightpanda_engine`.
pub type LightpandaHook = dyn Fn() -> bool + Send + Sync;
/// `browser.launcher.get_browser(key)` → running CDP URL, if any.
pub type RunningBrowserHook = dyn Fn(&str) -> Option<String> + Send + Sync;
/// `hermes_cli.browser_connect.detect_default_chromium`.
pub type DetectBrowserHook = dyn Fn() -> Option<String> + Send + Sync;
/// `hermes_cli.browser_connect.chromium_executable`.
pub type ChromiumExecutableHook = dyn Fn(&str) -> Option<String> + Send + Sync;
/// `hermes_cli.browser_connect.snapshot_real_profile` → `(dst, err)`.
pub type SnapshotHook = dyn Fn(&str) -> (Option<String>, Option<String>) + Send + Sync;
/// `browser.launcher.stop_browser`.
pub type StopBrowserHook = dyn Fn(&str) + Send + Sync;
/// `browser.session.ensure_screen_for_headed_chromium`.
pub type EnsureScreenHook = dyn Fn() + Send + Sync;
/// CDP `Storage.getCookies` count; `None` when the browser can't be asked.
pub type LiveCookieHook = dyn Fn(&str) -> Option<u64> + Send + Sync;

/// Params for the launcher seam (upstream `launch_chromium` call shape).
#[derive(Debug, Clone)]
pub struct LaunchParams {
    pub key: String,
    pub executable: String,
    pub user_data_dir: PathBuf,
    pub extra_args: Vec<String>,
    pub timeout: Duration,
}

/// Launched-browser surface the port needs (upstream `LaunchedBrowser`).
#[derive(Debug, Clone)]
pub struct LaunchedBrowser {
    pub cdp_url: String,
    pub http_url: String,
    pub user_data_dir: String,
}

/// `browser.launcher.launch_chromium` step.
pub type LaunchHook =
    dyn Fn(&LaunchParams) -> (Option<LaunchedBrowser>, Option<String>) + Send + Sync;

macro_rules! hook_cell {
    ($cell:ident, $get:ident, $ty:ty) => {
        static $cell: OnceLock<Mutex<Option<Arc<$ty>>>> = OnceLock::new();

        fn $get() -> Option<Arc<$ty>> {
            $cell
                .get()
                .and_then(|m| m.lock().ok())
                .and_then(|g| g.clone())
        }
    };
}

hook_cell!(USE_REAL_PROFILE_CELL, use_real_profile_cell, UseRealProfileHook);
hook_cell!(LIGHTPANDA_CELL, lightpanda_cell, LightpandaHook);
hook_cell!(RUNNING_CELL, running_cell, RunningBrowserHook);
hook_cell!(DETECT_CELL, detect_cell, DetectBrowserHook);
hook_cell!(EXECUTABLE_CELL, executable_cell, ChromiumExecutableHook);
hook_cell!(SNAPSHOT_CELL, snapshot_cell, SnapshotHook);
hook_cell!(STOP_CELL, stop_cell, StopBrowserHook);
hook_cell!(ENSURE_SCREEN_CELL, ensure_screen_cell, EnsureScreenHook);
hook_cell!(LIVE_COOKIE_CELL, live_cookie_cell, LiveCookieHook);
hook_cell!(LAUNCH_CELL, launch_cell, LaunchHook);

fn set_hook<T: ?Sized>(cell: &OnceLock<Mutex<Option<Arc<T>>>>, hook: Option<Arc<T>>) {
    let slot = cell.get_or_init(|| Mutex::new(None));
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = hook;
}

/// Install (or clear) the `use_real_profile` seam.
pub fn set_use_real_profile_hook(hook: Option<Arc<UseRealProfileHook>>) {
    set_hook(&USE_REAL_PROFILE_CELL, hook);
}

/// Install (or clear) the `using_lightpanda_engine` seam.
pub fn set_lightpanda_hook(hook: Option<Arc<LightpandaHook>>) {
    set_hook(&LIGHTPANDA_CELL, hook);
}

/// Install (or clear) the `get_browser` seam.
pub fn set_running_browser_hook(hook: Option<Arc<RunningBrowserHook>>) {
    set_hook(&RUNNING_CELL, hook);
}

/// Install (or clear) the `detect_default_chromium` seam.
pub fn set_detect_browser_hook(hook: Option<Arc<DetectBrowserHook>>) {
    set_hook(&DETECT_CELL, hook);
}

/// Install (or clear) the `chromium_executable` seam.
pub fn set_chromium_executable_hook(hook: Option<Arc<ChromiumExecutableHook>>) {
    set_hook(&EXECUTABLE_CELL, hook);
}

/// Install (or clear) the `snapshot_real_profile` seam.
pub fn set_snapshot_hook(hook: Option<Arc<SnapshotHook>>) {
    set_hook(&SNAPSHOT_CELL, hook);
}

/// Install (or clear) the `stop_browser` seam.
pub fn set_stop_browser_hook(hook: Option<Arc<StopBrowserHook>>) {
    set_hook(&STOP_CELL, hook);
}

/// Install (or clear) the `ensure_screen_for_headed_chromium` seam.
pub fn set_ensure_screen_hook(hook: Option<Arc<EnsureScreenHook>>) {
    set_hook(&ENSURE_SCREEN_CELL, hook);
}

/// Install (or clear) the live-cookie-count seam.
pub fn set_live_cookie_hook(hook: Option<Arc<LiveCookieHook>>) {
    set_hook(&LIVE_COOKIE_CELL, hook);
}

/// Install (or clear) the `launch_chromium` seam.
pub fn set_launch_hook(hook: Option<Arc<LaunchHook>>) {
    set_hook(&LAUNCH_CELL, hook);
}

/// Test-only: clear every real-profile seam.
pub fn reset_real_profile_hooks_for_tests() {
    set_use_real_profile_hook(None);
    set_lightpanda_hook(None);
    set_running_browser_hook(None);
    set_detect_browser_hook(None);
    set_chromium_executable_hook(None);
    set_snapshot_hook(None);
    set_stop_browser_hook(None);
    set_ensure_screen_hook(None);
    set_live_cookie_hook(None);
    set_launch_hook(None);
}

// ---------------------------------------------------------------------------
// Orchestration
// ---------------------------------------------------------------------------

/// Stop this profile's real-profile browser (idempotent).
///
/// PARITY: `terminate_real_profile_browser` — `stop_browser(real_profile_key())`.
pub fn terminate_real_profile_browser() {
    let key = real_profile_key();
    if let Some(hook) = stop_cell() {
        hook(&key);
    }
}

/// Consent off: stop the copy-browser and delete the snapshot store.
///
/// PARITY: `_consent_revoked` — returns `(None, None)` so callers fall back
/// without an error message.
pub fn consent_revoked() -> (Option<String>, Option<String>) {
    terminate_real_profile_browser();
    cleanup_real_profile_snapshots();
    (None, None)
}

/// Snapshot → launch the real binary on the copy (or attach) → its CDP URL.
///
/// PARITY: `_launch` (upstream lines 186-228). `prepare` (snapshot) and
/// `verify` (cookie-survival) run around the launch seam until
/// `browser.launcher` ports; the failure precedence matches upstream:
/// snapshot failure first, else the launcher's error.
pub fn launch_real_profile(browser_name: &str) -> (Option<String>, Option<String>) {
    let executable = executable_cell()
        .as_ref()
        .and_then(|hook| hook(browser_name));
    let Some(executable) = executable else {
        return (
            None,
            Some(format!(
                "{REAL_PROFILE_PREFIX}the real browser binary for '{browser_name}' could not be found. Reinstall it or turn the toggle off."
            )),
        );
    };
    let copy_dir = real_profile_copy_dir(browser_name);
    let (copied_opt, snapshot_err) = snapshot_cell()
        .as_ref()
        .map(|hook| hook(browser_name))
        .unwrap_or((
            None,
            Some(format!("{REAL_PROFILE_PREFIX}snapshot unavailable (browser_connect PENDING)")),
        ));
    let copied_dir = match (copied_opt, snapshot_err) {
        (Some(dir), None) if !dir.is_empty() => dir,
        (_, err_opt) => return (None, Some(snapshot_error(&err_opt.unwrap_or_default()))),
    };
    let copied_cookies = snapshot_cookie_rows(Path::new(&copied_dir));
    if let Some(hook) = ensure_screen_cell() {
        hook();
    }
    let params = LaunchParams {
        key: real_profile_key(),
        executable,
        user_data_dir: copy_dir.clone(),
        extra_args: REAL_PROFILE_EXTRA_FLAGS.iter().map(|s| s.to_string()).collect(),
        timeout: LAUNCH_TIMEOUT,
    };
    let (launched_opt, launch_err) = launch_cell()
        .as_ref()
        .map(|hook| hook(&params))
        .unwrap_or((
            None,
            Some("launcher unavailable (browser.launcher PENDING)".to_string()),
        ));
    let Some(launched) = launched_opt else {
        let detail = launch_err.unwrap_or_else(|| "unknown launch failure".to_string());
        return (
            None,
            Some(format!("{REAL_PROFILE_PREFIX}the real-profile browser failed to start: {detail}")),
        );
    };
    if copied_cookies > 0 {
        let live = live_cookie_cell()
            .as_ref()
            .and_then(|hook| hook(&launched.cdp_url));
        if let Some(live_count) = live {
            if !cookies_survived(copied_cookies, Some(live_count)) {
                log::warn!(
                    "real-profile: {} deleted the snapshot's cookies at startup ({} of {} left)",
                    browser_name,
                    live_count,
                    copied_cookies
                );
                return (None, Some(purged_copy_error(browser_name, &copy_dir, copied_cookies, live_count)));
            }
        }
    }
    log::info!(
        "real-profile browser ready for {} at {} ({})",
        browser_name,
        launched.http_url,
        launched.user_data_dir
    );
    (Some(launched.cdp_url), None)
}

/// `(cdp_url, error)` for consented real-profile browsing.
///
/// PARITY: `real_profile_cdp` (upstream lines 231-265). `(None, None)` when
/// consent is off; `(None, message)` when it can't (callers fall back to a
/// fresh browser); Lightpanda is rejected before default-browser detection.
pub fn real_profile_cdp_with_timeout(timeout: Duration) -> (Option<String>, Option<String>) {
    let consented = use_real_profile_cell()
        .as_ref()
        .map(|hook| hook())
        .unwrap_or(false);
    if !consented {
        return consent_revoked();
    }
    let lightpanda = lightpanda_cell()
        .as_ref()
        .map(|hook| hook())
        .unwrap_or(false);
    if lightpanda {
        return (
            None,
            Some(format!(
                "{REAL_PROFILE_PREFIX}browser.engine is set to 'lightpanda', which cannot load a real Chromium profile. \
                 Set browser.engine to 'auto' to use real-profile browsing, or turn the toggle off."
            )),
        );
    }
    let home_key = current_home_key();
    let lock = home_lock_for(&home_key);
    let deadline = std::time::Instant::now() + timeout;
    let guard = loop {
        match lock.try_lock() {
            Ok(guard) => break Some(guard),
            Err(_) => {
                if std::time::Instant::now() >= deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };
    let _held = match guard {
        Some(held) => held,
        None => {
            return (
                None,
                Some(format!(
                    "{REAL_PROFILE_PREFIX}the real-profile browser is already being prepared by another call that has not \
                     finished. Retry after that call completes, or restart Hermes if it was abandoned."
                )),
            );
        }
    };
    let key = real_profile_key_at(&home_key);
    if let Some(cdp) = running_cell().as_ref().and_then(|hook| hook(&key)) {
        return (Some(cdp), None);
    }
    let browser_name = detect_cell().as_ref().and_then(|hook| hook());
    if let Some(reason) = unsupported_reason(browser_name.as_deref()) {
        return (None, Some(reason));
    }
    let browser_name = browser_name.unwrap_or_default();
    launch_real_profile(&browser_name)
}

/// Process form of the consented real-profile entry point (30 s lock).
pub fn real_profile_cdp() -> (Option<String>, Option<String>) {
    real_profile_cdp_with_timeout(LOCK_TIMEOUT)
}
