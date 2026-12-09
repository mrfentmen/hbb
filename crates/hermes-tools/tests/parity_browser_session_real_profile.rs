// Tier: unit — mirrors `browser/session_real_profile.py` @ a6d60ed (no
// dedicated oracle test file; cases derive from the module's docstrings and
// message branches). Filesystem cases use a temp Hermes home; launcher and
// browser_connect peers ride the injected seams (no browser, no network).

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hermes_constants::set_hermes_home_override;
use hermes_tools::browser_session_real_profile::{
    cleanup_real_profile_snapshots_at, consent_revoked, cookies_survived, hermes_home_key_for,
    home_lock_for, launch_real_profile, purged_copy_error, real_profile_cdp_with_timeout,
    real_profile_copy_dir_at, real_profile_fallback_note, real_profile_key,
    real_profile_key_at, reset_real_profile_hooks_for_tests, set_chromium_executable_hook,
    set_detect_browser_hook, set_ensure_screen_hook, set_launch_hook, set_lightpanda_hook,
    set_live_cookie_hook, set_running_browser_hook, set_snapshot_hook, set_stop_browser_hook,
    set_use_real_profile_hook, snapshot_cookie_rows, snapshot_error, unsupported_reason,
    CHROME_EPOCH_OFFSET_S, JAR_QUERY_TIMEOUT, JAR_QUERY_TIMEOUT_S, LAUNCH_TIMEOUT, LOCK_TIMEOUT,
    LOCK_TIMEOUT_S, MIN_SURVIVING_COOKIE_SHARE, PROFILE_LOCKED_PREFIX, REAL_PROFILE_EXTRA_FLAGS,
    REAL_PROFILE_PREFIX, SNAPSHOT_DONE_MARKER, UNSUPPORTED_CHANNEL, LaunchedBrowser, LaunchParams,
};

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn chrome_micros(unix_secs: i64) -> i64 {
    (unix_secs + CHROME_EPOCH_OFFSET_S) * 1_000_000
}

fn write_cookie_db(path: &std::path::Path, expiries: &[i64]) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute("CREATE TABLE cookies (expires_utc INTEGER)", [])
        .unwrap();
    for expiry in expiries {
        conn.execute("INSERT INTO cookies (expires_utc) VALUES (?)", [expiry])
            .unwrap();
    }
}

// Oracle: module constants (upstream lines 24-44 + browser_connect markers).
#[test]
fn constants_match_upstream() {
    assert_eq!(REAL_PROFILE_PREFIX, "browser.use_real_profile is on, but ");
    assert_eq!(LOCK_TIMEOUT_S, 30.0);
    assert_eq!(LOCK_TIMEOUT, Duration::from_secs(30));
    assert_eq!(
        REAL_PROFILE_EXTRA_FLAGS,
        [
            "--disable-hang-monitor",
            "--disable-popup-blocking",
            "--disable-prompt-on-repost",
            "--disable-features=KeychainKeyProviderUserDataDirProtection"
        ]
    );
    assert_eq!(MIN_SURVIVING_COOKIE_SHARE, 0.1);
    assert_eq!(CHROME_EPOCH_OFFSET_S, 11644473600);
    assert_eq!(JAR_QUERY_TIMEOUT_S, 10.0);
    assert_eq!(JAR_QUERY_TIMEOUT, Duration::from_secs(10));
    assert_eq!(LAUNCH_TIMEOUT, Duration::from_secs(30));
    assert_eq!(UNSUPPORTED_CHANNEL, "__unsupported_channel__");
    assert_eq!(PROFILE_LOCKED_PREFIX, "[profile-locked] ");
    assert_eq!(SNAPSHOT_DONE_MARKER, ".hermes-snapshot-complete");
}

// Oracle: `real_profile_fallback_note` (upstream lines 47-52).
#[test]
fn fallback_note_names_signed_out_browser() {
    let note = real_profile_fallback_note("oops. ");
    assert_eq!(
        note,
        "oops.  Using a fresh browser without the user's logins for this session instead; \
         tell the user if the task needs their accounts."
    );
}

// Oracle: `_unsupported_reason` (upstream lines 55-63).
#[test]
fn unsupported_reason_branches() {
    let none = unsupported_reason(None).unwrap();
    assert!(none.starts_with(REAL_PROFILE_PREFIX));
    assert!(none.contains("not a supported Chromium browser"));

    let channel = unsupported_reason(Some(UNSUPPORTED_CHANNEL)).unwrap();
    assert!(channel.starts_with(REAL_PROFILE_PREFIX));
    assert!(channel.contains("pre-release Chromium channel"));

    assert_eq!(unsupported_reason(Some("chrome")), None);
    assert_eq!(unsupported_reason(Some("edge")), None);
}

// Oracle: `_snapshot_error` (upstream lines 66-73).
#[test]
fn snapshot_error_branches() {
    let locked = snapshot_error("[profile-locked] browser is running");
    assert!(locked.starts_with("browser is running"));
    assert!(locked.contains("`hermes browser close-profile`"));

    let plain = snapshot_error("boom");
    assert_eq!(plain, format!("{REAL_PROFILE_PREFIX}boom"));
}

// Oracle: `real_profile_key` (upstream lines 88-91).
#[test]
fn launcher_key_is_per_home() {
    let _serial = serial();
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();
    let _guard_a = set_hermes_home_override(Some(dir_a.path()));
    let key_a = real_profile_key();
    assert!(key_a.starts_with("hermes-real-profile@"));
    assert_eq!(key_a, real_profile_key_at(&hermes_home_key_for(dir_a.path())));
    drop(_guard_a);
    let _guard_b = set_hermes_home_override(Some(dir_b.path()));
    let key_b = real_profile_key();
    assert_ne!(key_a, key_b);
}

// Oracle: `_home_lock` per-home isolation (upstream lines 76-78).
#[test]
fn home_locks_are_per_home() {
    let same_a = home_lock_for("home-1");
    let same_b = home_lock_for("home-1");
    assert!(Arc::ptr_eq(&same_a, &same_b));
    let other = home_lock_for("home-2");
    assert!(!Arc::ptr_eq(&same_a, &other));
}

// Oracle: `_snapshot_cookie_rows` (upstream lines 99-113).
#[test]
fn snapshot_cookie_rows_counts_only_unexpired() {
    let temp = tempfile::tempdir().unwrap();
    let copy_dir = temp.path().join("copy");
    let default = copy_dir.join("Default");
    std::fs::create_dir_all(&default).unwrap();
    // Missing DB reads as 0.
    assert_eq!(snapshot_cookie_rows(&copy_dir), 0);

    let unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let db = default.join("Cookies");
    write_cookie_db(
        &db,
        &[
            chrome_micros(unix + 3600),
            chrome_micros(unix + 7200),
            chrome_micros(unix - 3600),
            0,
        ],
    );
    assert_eq!(snapshot_cookie_rows(&copy_dir), 2);
}

// Oracle: `Default/Network/Cookies` wins over `Default/Cookies`.
#[test]
fn snapshot_cookie_rows_prefers_network_cookies() {
    let temp = tempfile::tempdir().unwrap();
    let copy_dir = temp.path().join("copy");
    let default = copy_dir.join("Default");
    std::fs::create_dir_all(default.join("Network")).unwrap();
    let unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    write_cookie_db(&default.join("Cookies"), &[chrome_micros(unix + 3600)]);
    write_cookie_db(
        &default.join("Network").join("Cookies"),
        &[
            chrome_micros(unix + 3600),
            chrome_micros(unix + 7200),
        ],
    );
    assert_eq!(snapshot_cookie_rows(&copy_dir), 2);
}

// Oracle: `cookies_survived` threshold (upstream `jar_survived`, lines 160-169).
#[test]
fn cookie_survival_threshold_is_ten_percent() {
    assert!(cookies_survived(0, Some(0)));
    assert!(cookies_survived(100, None));
    assert!(cookies_survived(100, Some(10)));
    assert!(!cookies_survived(100, Some(9)));
}

// Oracle: `_purged_copy_error` (upstream lines 172-183).
#[test]
fn purged_copy_error_drops_the_done_marker() {
    let temp = tempfile::tempdir().unwrap();
    let copy_dir = temp.path().join("copy");
    std::fs::create_dir_all(&copy_dir).unwrap();
    std::fs::write(copy_dir.join(SNAPSHOT_DONE_MARKER), "Default").unwrap();
    let msg = purged_copy_error("chrome", &copy_dir, 100, 3);
    assert!(!copy_dir.join(SNAPSHOT_DONE_MARKER).exists());
    assert!(msg.starts_with(REAL_PROFILE_PREFIX));
    assert!(msg.contains("chrome deleted the copied cookies"));
    assert!(msg.contains("(3 of 100 left)"));
}

// Oracle: `real_profile_copy_dir` + `cleanup_real_profile_snapshots`.
#[test]
fn copy_dir_and_cleanup_are_home_scoped() {
    let temp = tempfile::tempdir().unwrap();
    assert_eq!(
        real_profile_copy_dir_at(temp.path(), "chrome"),
        temp.path().join("browser-profile").join("chrome")
    );
    let nested = temp.path().join("browser-profile").join("chrome");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("Cookies"), "x").unwrap();
    cleanup_real_profile_snapshots_at(temp.path());
    assert!(!temp.path().join("browser-profile").exists());
}

// Oracle: `_consent_revoked` stops the browser and deletes the store.
#[test]
fn consent_revoked_stops_and_cleans() {
    let _serial = serial();
    reset_real_profile_hooks_for_tests();
    let temp = tempfile::tempdir().unwrap();
    let _guard = set_hermes_home_override(Some(temp.path()));
    let store = temp.path().join("browser-profile").join("chrome");
    std::fs::create_dir_all(&store).unwrap();

    let calls = Arc::new(Mutex::new(Vec::<String>::new()));
    let calls_clone = Arc::clone(&calls);
    set_stop_browser_hook(Some(Arc::new(move |key: &str| {
        calls_clone
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(key.to_string());
    })));
    let (cdp, err) = consent_revoked();
    assert_eq!((cdp, err), (None, None));
    assert_eq!(calls.lock().unwrap().len(), 1);
    assert!(calls.lock().unwrap()[0].starts_with("hermes-real-profile@"));
    assert!(!temp.path().join("browser-profile").exists());
    reset_real_profile_hooks_for_tests();
}

// Oracle: `real_profile_cdp` consent-off returns `(None, None)`.
#[test]
fn cdp_consent_off_falls_back_without_error() {
    let _serial = serial();
    reset_real_profile_hooks_for_tests();
    let temp = tempfile::tempdir().unwrap();
    let _guard = set_hermes_home_override(Some(temp.path()));
    set_use_real_profile_hook(Some(Arc::new(|| false)));
    let (cdp, err) = real_profile_cdp_with_timeout(Duration::from_millis(50));
    assert_eq!((cdp, err), (None, None));
    reset_real_profile_hooks_for_tests();
}

// Oracle: Lightpanda rejection precedes browser detection.
#[test]
fn cdp_rejects_lightpanda_before_detection() {
    let _serial = serial();
    reset_real_profile_hooks_for_tests();
    let temp = tempfile::tempdir().unwrap();
    let _guard = set_hermes_home_override(Some(temp.path()));
    set_use_real_profile_hook(Some(Arc::new(|| true)));
    set_lightpanda_hook(Some(Arc::new(|| true)));
    let detected = Arc::new(Mutex::new(false));
    let detected_clone = Arc::clone(&detected);
    set_detect_browser_hook(Some(Arc::new(move || {
        *detected_clone.lock().unwrap_or_else(|e| e.into_inner()) = true;
        Some("chrome".to_string())
    })));
    let (cdp, err) = real_profile_cdp_with_timeout(Duration::from_millis(50));
    assert_eq!(cdp, None);
    assert!(err.unwrap().contains("browser.engine is set to 'lightpanda'"));
    assert!(!*detected.lock().unwrap());
    reset_real_profile_hooks_for_tests();
}

// Oracle: lock contention reports retry (upstream lines 250-252).
#[test]
fn cdp_lock_contention_reports_retry() {
    let _serial = serial();
    reset_real_profile_hooks_for_tests();
    let temp = tempfile::tempdir().unwrap();
    let _guard = set_hermes_home_override(Some(temp.path()));
    set_use_real_profile_hook(Some(Arc::new(|| true)));
    set_lightpanda_hook(Some(Arc::new(|| false)));
    let key = hermes_home_key_for(temp.path());
    let lock = home_lock_for(&key);
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    let (cdp, err) = real_profile_cdp_with_timeout(Duration::from_millis(50));
    assert_eq!(cdp, None);
    assert!(err.unwrap().contains("already being prepared by another call"));
    reset_real_profile_hooks_for_tests();
}

// Oracle: running browser short-circuits detection + launch.
#[test]
fn cdp_running_browser_wins() {
    let _serial = serial();
    reset_real_profile_hooks_for_tests();
    let temp = tempfile::tempdir().unwrap();
    let _guard = set_hermes_home_override(Some(temp.path()));
    set_use_real_profile_hook(Some(Arc::new(|| true)));
    set_lightpanda_hook(Some(Arc::new(|| false)));
    set_running_browser_hook(Some(Arc::new(|_: &str| {
        Some("ws://running/cdp".to_string())
    })));
    set_detect_browser_hook(Some(Arc::new(|| panic!("must not detect"))));
    let (cdp, err) = real_profile_cdp_with_timeout(Duration::from_secs(2));
    assert_eq!(cdp, Some("ws://running/cdp".to_string()));
    assert_eq!(err, None);
    reset_real_profile_hooks_for_tests();
}

// Oracle: unsupported default + missing binary branches.
#[test]
fn cdp_unsupported_and_missing_binary() {
    let _serial = serial();
    reset_real_profile_hooks_for_tests();
    let temp = tempfile::tempdir().unwrap();
    let _guard = set_hermes_home_override(Some(temp.path()));
    set_use_real_profile_hook(Some(Arc::new(|| true)));
    set_lightpanda_hook(Some(Arc::new(|| false)));
    set_running_browser_hook(Some(Arc::new(|_: &str| None)));

    set_detect_browser_hook(Some(Arc::new(|| None)));
    let (cdp, err) = real_profile_cdp_with_timeout(Duration::from_secs(2));
    assert_eq!(cdp, None);
    assert!(err.unwrap().contains("not a supported Chromium browser"));

    set_detect_browser_hook(Some(Arc::new(|| Some(UNSUPPORTED_CHANNEL.to_string()))));
    let (cdp, err) = real_profile_cdp_with_timeout(Duration::from_secs(2));
    assert_eq!(cdp, None);
    assert!(err.unwrap().contains("pre-release Chromium channel"));

    set_detect_browser_hook(Some(Arc::new(|| Some("chrome".to_string()))));
    set_chromium_executable_hook(Some(Arc::new(|_: &str| None)));
    let (cdp, err) = real_profile_cdp_with_timeout(Duration::from_secs(2));
    assert_eq!(cdp, None);
    assert!(err.unwrap().contains("could not be found"));
    reset_real_profile_hooks_for_tests();
}

// Oracle: `_launch` snapshot failure surfaces `snapshot_error`.
#[test]
fn launch_snapshot_failure_is_verbatim() {
    let _serial = serial();
    reset_real_profile_hooks_for_tests();
    let temp = tempfile::tempdir().unwrap();
    let _guard = set_hermes_home_override(Some(temp.path()));
    set_chromium_executable_hook(Some(Arc::new(|_: &str| Some("/usr/bin/chrome".to_string()))));
    set_snapshot_hook(Some(Arc::new(|_: &str| {
        (None, Some("locked oops".to_string()))
    })));
    let launched_called = Arc::new(Mutex::new(false));
    let launched_flag = Arc::clone(&launched_called);
    set_launch_hook(Some(Arc::new(move |_: &LaunchParams| {
        *launched_flag.lock().unwrap_or_else(|e| e.into_inner()) = true;
        (None, Some("unreached".to_string()))
    })));
    let (cdp, err) = launch_real_profile("chrome");
    assert_eq!(cdp, None);
    assert_eq!(err, Some(snapshot_error("locked oops")));
    assert!(!*launched_called.lock().unwrap());
    reset_real_profile_hooks_for_tests();
}

// Oracle: `_launch` success returns the launched CDP URL.
#[test]
fn launch_success_returns_cdp() {
    let _serial = serial();
    reset_real_profile_hooks_for_tests();
    let temp = tempfile::tempdir().unwrap();
    let _guard = set_hermes_home_override(Some(temp.path()));
    let empty_copy = temp.path().join("empty-copy");
    std::fs::create_dir_all(empty_copy.join("Default")).unwrap();

    set_chromium_executable_hook(Some(Arc::new(|_: &str| Some("/usr/bin/chrome".to_string()))));
    let empty_str = empty_copy.to_string_lossy().into_owned();
    set_snapshot_hook(Some(Arc::new(move |_: &str| (Some(empty_str.clone()), None))));
    set_ensure_screen_hook(Some(Arc::new(|| {})));
    let seen_extra = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_clone = Arc::clone(&seen_extra);
    set_launch_hook(Some(Arc::new(move |params: &LaunchParams| {
        *seen_clone.lock().unwrap_or_else(|e| e.into_inner()) = params.extra_args.clone();
        (
            Some(LaunchedBrowser {
                cdp_url: "ws://copy/cdp".to_string(),
                http_url: "http://copy".to_string(),
                user_data_dir: params.user_data_dir.to_string_lossy().into_owned(),
            }),
            None,
        )
    })));
    let (cdp, err) = launch_real_profile("chrome");
    assert_eq!(cdp, Some("ws://copy/cdp".to_string()));
    assert_eq!(err, None);
    assert_eq!(
        *seen_extra.lock().unwrap(),
        REAL_PROFILE_EXTRA_FLAGS.iter().map(|s| s.to_string()).collect::<Vec<_>>()
    );
    reset_real_profile_hooks_for_tests();
}

// Oracle: `_launch` purged jar reports decrypt failure (upstream `verify`).
#[test]
fn launch_purged_jar_reports_decrypt_failure() {
    let _serial = serial();
    reset_real_profile_hooks_for_tests();
    let temp = tempfile::tempdir().unwrap();
    let _guard = set_hermes_home_override(Some(temp.path()));
    let copy_dir = temp.path().join("browser-profile").join("chrome");
    std::fs::create_dir_all(copy_dir.join("Default")).unwrap();
    let unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let mut expiries = Vec::new();
    for _ in 0..10 {
        expiries.push(chrome_micros(unix + 3600));
    }
    write_cookie_db(&copy_dir.join("Default").join("Cookies"), &expiries);
    std::fs::write(copy_dir.join(SNAPSHOT_DONE_MARKER), "Default").unwrap();

    set_chromium_executable_hook(Some(Arc::new(|_: &str| Some("/usr/bin/chrome".to_string()))));
    let copy_str = copy_dir.to_string_lossy().into_owned();
    set_snapshot_hook(Some(Arc::new(move |_: &str| (Some(copy_str.clone()), None))));
    set_ensure_screen_hook(Some(Arc::new(|| {})));
    set_launch_hook(Some(Arc::new(move |params: &LaunchParams| {
        (
            Some(LaunchedBrowser {
                cdp_url: "ws://purged/cdp".to_string(),
                http_url: "http://purged".to_string(),
                user_data_dir: params.user_data_dir.to_string_lossy().into_owned(),
            }),
            None,
        )
    })));
    set_live_cookie_hook(Some(Arc::new(|_: &str| Some(0))));
    let (cdp, err) = launch_real_profile("chrome");
    assert_eq!(cdp, None);
    let msg = err.unwrap();
    assert!(msg.contains("deleted the copied cookies"));
    assert!(msg.contains("(0 of 10 left)"));
    assert!(!copy_dir.join(SNAPSHOT_DONE_MARKER).exists());
    reset_real_profile_hooks_for_tests();
}
