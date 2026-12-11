//! Upstream-derived parity oracles for `browser/session_cloud.py` @ a6d60ed.
//!
//! Sources:
//! - `tests/tools/test_multiplex_tool_memo_scope.py` (per-profile
//!   `command_timeout`, cache keyed by home, hot slots).
//! - `tests/tools/test_multiplex_turn_parity.py` (engine `chrome` alias,
//!   headed flags per profile).
//! - `tests/tools/test_browser_config_effective.py` (effective `browser:`
//!   reads; managed overlay wins — here the setter seam stands in for the
//!   P3 config-effective loader).
//! - `tests/tools/test_browser_ssrf_local.py` (`allow_private_urls`
//!   string coercion, profile-scoped guard).
//! - Module docstrings for floors, defaults, and provider precedence
//!   (CDP > explicit > auto-detect > local).

use std::sync::{Mutex, MutexGuard};

use hermes_tools::browser_session_cloud::{
    allow_private_urls, auto_local_for_private_urls, browser_backend_name, browser_section,
    chromium_args, clear_cloud_providers_for_test, command_timeout, executable_path,
    get_browser_engine, get_cloud_provider, inactivity_timeout, is_headed_mode, is_local_backend,
    register_cloud_provider_for_test, reset_all_for_test, reset_caches,
    set_autodetect_providers_for_test, set_browser_section_for_test, set_cdp_override_raw_for_test,
    set_provider_instantiation_fails_for_test, set_registry_generation_for_test,
    set_terminal_env_for_test, use_real_profile, user_data_dir, CloudProvider,
    DEFAULT_COMMAND_TIMEOUT,
};
use serde_json::json;

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn setup() {
    reset_all_for_test();
    clear_cloud_providers_for_test();
    set_autodetect_providers_for_test(&[]);
    set_registry_generation_for_test(0);
    hermes_constants::home::reset_override_for_tests();
}

fn teardown() {
    reset_all_for_test();
    clear_cloud_providers_for_test();
    set_autodetect_providers_for_test(&[]);
    set_registry_generation_for_test(0);
    hermes_constants::home::reset_override_for_tests();
}

fn set_section(section: serde_json::Value) {
    set_browser_section_for_test(Some(section));
}

// ── command_timeout ──────────────────────────────────────────────────────────

#[test]
fn command_timeout_defaults_and_floors() {
    let _g = lock();
    setup();
    // Absent section → default.
    set_section(json!({}));
    reset_caches(None);
    assert_eq!(command_timeout(), DEFAULT_COMMAND_TIMEOUT);
    assert_eq!(DEFAULT_COMMAND_TIMEOUT, 30);

    // Explicit value passes through.
    set_section(json!({"command_timeout": 45}));
    reset_caches(None);
    assert_eq!(command_timeout(), 45);

    // Floor at 5 s (module docstring: floor of the Chromium launch timeout).
    set_section(json!({"command_timeout": 1}));
    reset_caches(None);
    assert_eq!(command_timeout(), 5);
    set_section(json!({"command_timeout": 0}));
    reset_caches(None);
    assert_eq!(command_timeout(), 5);

    // Null → default (upstream `v is None` branch).
    set_section(json!({"command_timeout": null}));
    reset_caches(None);
    assert_eq!(command_timeout(), 30);

    // Unparseable → default (upstream ValueError/TypeError → default).
    set_section(json!({"command_timeout": "not-a-number"}));
    reset_caches(None);
    assert_eq!(command_timeout(), 30);
    teardown();
}

#[test]
fn command_timeout_memoizes_until_reset() {
    let _g = lock();
    setup();
    set_section(json!({"command_timeout": 33}));
    reset_caches(None);
    assert_eq!(command_timeout(), 33);
    // Change the section without reset: memoized slot wins.
    set_section(json!({"command_timeout": 77}));
    assert_eq!(command_timeout(), 33);
    // Reset drops the slot.
    reset_caches(None);
    assert_eq!(command_timeout(), 77);
    teardown();
}

#[test]
fn command_timeout_follows_active_profile() {
    // Oracle: test_config_caches_are_keyed_by_profile (222/33 vs 888/77).
    let _g = lock();
    setup();
    let tmp = tempfile::TempDir::new().unwrap();
    let a = tmp.path().join("profA");
    let b = tmp.path().join("profB");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();

    let ta = hermes_constants::set_hermes_home_override(Some(a.clone()));
    set_section(json!({"command_timeout": 33}));
    reset_caches(None);
    assert_eq!(command_timeout(), 33);
    hermes_constants::reset_hermes_home_override(ta);

    let tb = hermes_constants::set_hermes_home_override(Some(b.clone()));
    set_section(json!({"command_timeout": 77}));
    // Routed profiles always recompute (upstream `_memo` early return).
    assert_eq!(command_timeout(), 77);
    hermes_constants::reset_hermes_home_override(tb);

    let ta2 = hermes_constants::set_hermes_home_override(Some(a.clone()));
    assert_eq!(command_timeout(), 33);
    hermes_constants::reset_hermes_home_override(ta2);
    teardown();
}

// ── inactivity_timeout (unmemoized, 30 s floor) ──────────────────────────────

#[test]
fn inactivity_timeout_floor_and_default() {
    let _g = lock();
    setup();
    set_section(json!({}));
    assert_eq!(inactivity_timeout(120), 120);
    set_section(json!({"inactivity_timeout": 10}));
    assert_eq!(inactivity_timeout(120), 30);
    set_section(json!({"inactivity_timeout": 90}));
    assert_eq!(inactivity_timeout(120), 90);
    set_section(json!({"inactivity_timeout": null}));
    assert_eq!(inactivity_timeout(120), 120);
    set_section(json!({"inactivity_timeout": "bad"}));
    assert_eq!(inactivity_timeout(120), 120);
    // Unmemoized: section change is visible without reset.
    set_section(json!({"inactivity_timeout": 60}));
    assert_eq!(inactivity_timeout(120), 60);
    set_section(json!({"inactivity_timeout": 61}));
    assert_eq!(inactivity_timeout(120), 61);
    teardown();
}

// ── chromium_args ────────────────────────────────────────────────────────────

#[test]
fn chromium_args_string_splits_commas_and_newlines() {
    let _g = lock();
    setup();
    // Oracle: test_user_data_dir_and_chromium_args_expand_env_references.
    set_section(json!({"chromium_args": ["--lang=de"]}));
    assert_eq!(chromium_args(), vec!["--lang=de".to_string()]);
    set_section(json!({"chromium_args": "--a=1,\n--b=2 , --c=3"}));
    assert_eq!(
        chromium_args(),
        vec!["--a=1".to_string(), "--b=2".to_string(), "--c=3".to_string()]
    );
    set_section(json!({}));
    assert!(chromium_args().is_empty());
    set_section(json!({"chromium_args": ""}));
    assert!(chromium_args().is_empty());
    set_section(json!({"chromium_args": ["  ", "--x  ", ""]}));
    assert_eq!(chromium_args(), vec!["--x".to_string()]);
    teardown();
}

// ── executable_path / user_data_dir ──────────────────────────────────────────

#[test]
fn executable_path_trims_and_defaults_empty() {
    let _g = lock();
    setup();
    set_section(json!({}));
    assert_eq!(executable_path(), "");
    set_section(json!({"executable_path": "  /usr/bin/chromium  "}));
    assert_eq!(executable_path(), "/usr/bin/chromium");
    set_section(json!({"executable_path": null}));
    assert_eq!(executable_path(), "");
    teardown();
}

#[test]
fn user_data_dir_absolute_relative_and_empty() {
    let _g = lock();
    setup();
    set_section(json!({}));
    assert_eq!(user_data_dir(), "");

    set_section(json!({"user_data_dir": "  "}));
    assert_eq!(user_data_dir(), "");

    // Absolute paths pass through (after ~ expansion).
    set_section(json!({"user_data_dir": "/tmp/chrome-profile"}));
    assert_eq!(user_data_dir(), "/tmp/chrome-profile");

    // Relative paths anchor at the active HERMES_HOME.
    let tmp = tempfile::TempDir::new().unwrap();
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let tok = hermes_constants::set_hermes_home_override(Some(home.clone()));
    set_section(json!({"user_data_dir": "chrome-profile"}));
    assert_eq!(
        user_data_dir(),
        home.join("chrome-profile").to_string_lossy().into_owned()
    );
    hermes_constants::reset_hermes_home_override(tok);
    teardown();
}

// ── engine / headed / consent switches ──────────────────────────────────────

#[test]
fn browser_engine_defaults_aliases_and_validates() {
    // Oracle: test_multiplex_turn_parity ("chrome" is an alias of auto).
    let _g = lock();
    setup();
    set_section(json!({}));
    reset_caches(None);
    assert_eq!(get_browser_engine(), "auto");

    set_section(json!({"engine": "chrome"}));
    reset_caches(None);
    assert_eq!(get_browser_engine(), "auto");

    set_section(json!({"engine": "  LightPanda "}));
    reset_caches(None);
    assert_eq!(get_browser_engine(), "lightpanda");

    set_section(json!({"engine": "firefox"}));
    reset_caches(None);
    assert_eq!(get_browser_engine(), "auto");

    set_section(json!({"engine": ""}));
    reset_caches(None);
    assert_eq!(get_browser_engine(), "auto");
    teardown();
}

#[test]
fn headed_auto_local_real_profile_and_allow_private() {
    let _g = lock();
    setup();
    // Defaults: headed false, auto_local true, real-profile false, allow false.
    set_section(json!({}));
    reset_caches(None);
    assert!(!is_headed_mode());
    assert!(auto_local_for_private_urls());
    assert!(!use_real_profile());
    assert!(!allow_private_urls());

    // Truthy coercion follows the shared "1/true/yes/on" set.
    set_section(json!({"headed": "yes"}));
    reset_caches(None);
    assert!(is_headed_mode());
    set_section(json!({"headed": "false"}));
    reset_caches(None);
    assert!(!is_headed_mode());

    // Oracle: test_browser_config_string_false_stays_disabled.
    set_section(json!({"allow_private_urls": "false"}));
    reset_caches(None);
    assert!(!allow_private_urls());
    set_section(json!({"allow_private_urls": "true"}));
    reset_caches(None);
    assert!(allow_private_urls());

    // `bool()` coercion (not truthy): non-empty "false" is true for these two.
    set_section(json!({"auto_local_for_private_urls": "false"}));
    reset_caches(None);
    assert!(auto_local_for_private_urls());
    set_section(json!({"auto_local_for_private_urls": false}));
    reset_caches(None);
    assert!(!auto_local_for_private_urls());
    set_section(json!({"use_real_profile": "false"}));
    assert!(use_real_profile());

    // use_real_profile is never memoized: visible without reset.
    set_section(json!({"use_real_profile": true}));
    assert!(use_real_profile());
    set_section(json!({"use_real_profile": false}));
    assert!(!use_real_profile());
    teardown();
}

#[test]
fn allow_private_urls_follows_active_profile() {
    // Oracle: TestAllowPrivateUrlsConfig profile-scoped guard.
    let _g = lock();
    setup();
    let tmp = tempfile::TempDir::new().unwrap();
    let allowed = tmp.path().join("allowed");
    let blocked = tmp.path().join("blocked");
    std::fs::create_dir_all(&allowed).unwrap();
    std::fs::create_dir_all(&blocked).unwrap();

    let ta = hermes_constants::set_hermes_home_override(Some(allowed.clone()));
    set_section(json!({"allow_private_urls": true}));
    assert!(allow_private_urls());
    hermes_constants::reset_hermes_home_override(ta);

    let tb = hermes_constants::set_hermes_home_override(Some(blocked.clone()));
    set_section(json!({"allow_private_urls": false}));
    assert!(!allow_private_urls());
    hermes_constants::reset_hermes_home_override(tb);

    for (home, expected) in [(&allowed, true), (&blocked, false)] {
        let tok = hermes_constants::set_hermes_home_override(Some(home.clone()));
        assert_eq!(allow_private_urls(), expected);
        hermes_constants::reset_hermes_home_override(tok);
    }
    teardown();
}

#[test]
fn browser_section_returns_object_or_empty() {
    let _g = lock();
    setup();
    set_section(json!({}));
    assert_eq!(browser_section(), json!({}));
    set_section(json!({"engine": "auto"}));
    assert_eq!(browser_section(), json!({"engine": "auto"}));
    // Non-object sections degrade to {} (upstream `isinstance` guard).
    set_browser_section_for_test(Some(json!("browser")));
    assert_eq!(browser_section(), json!({}));
    teardown();
}

// ── reset_caches scoping ─────────────────────────────────────────────────────

#[test]
fn reset_caches_home_scoped_and_global() {
    let _g = lock();
    setup();
    set_section(json!({"command_timeout": 40}));
    reset_caches(None);
    assert_eq!(command_timeout(), 40);
    set_section(json!({"command_timeout": 41}));
    // Cached without reset.
    assert_eq!(command_timeout(), 40);
    // Scoped reset with a non-matching home keeps the slot.
    reset_caches(Some("other-home"));
    assert_eq!(command_timeout(), 40);
    // Global reset drops it.
    reset_caches(None);
    assert_eq!(command_timeout(), 41);
    teardown();
}

// ── cloud provider ───────────────────────────────────────────────────────────

#[test]
fn local_and_camofox_select_no_provider() {
    let _g = lock();
    setup();
    for key in ["local", "camofox", "  LOCAL  "] {
        set_section(json!({"cloud_provider": key}));
        reset_caches(None);
        let resolved = get_cloud_provider().expect("local never errors");
        assert_eq!(resolved, None, "key={key}");
        // Definitive: cached, so a later registry change does not resurrect.
        register_cloud_provider_for_test("browserbase");
        let again = get_cloud_provider().expect("cached local");
        assert_eq!(again, None, "key={key}");
        clear_cloud_providers_for_test();
        reset_caches(None);
    }
    teardown();
}

#[test]
fn nous_maps_to_browser_use() {
    let _g = lock();
    setup();
    register_cloud_provider_for_test("browser-use");
    set_section(json!({"cloud_provider": "nous"}));
    reset_caches(None);
    let resolved = get_cloud_provider().expect("nous maps");
    assert_eq!(resolved, Some(CloudProvider::new("browser-use")));
    teardown();
}

#[test]
fn unknown_explicit_provider_errors_with_tools_guidance() {
    let _g = lock();
    setup();
    set_section(json!({"cloud_provider": "no-such-cloud"}));
    reset_caches(None);
    let err = get_cloud_provider().expect_err("unknown name must raise");
    assert!(err.contains("browser"), "{err}");
    assert!(err.contains("no-such-cloud"), "{err}");
    assert!(err.contains("hermes tools"), "{err}");
    teardown();
}

#[test]
fn transient_instantiation_failure_retries() {
    let _g = lock();
    setup();
    register_cloud_provider_for_test("browserbase");
    set_section(json!({"cloud_provider": "browserbase"}));
    reset_caches(None);
    set_provider_instantiation_fails_for_test(true);
    let first = get_cloud_provider().expect("transient yields None");
    assert_eq!(first, None);
    // Not definitive: not cached, so clearing the failure heals.
    set_provider_instantiation_fails_for_test(false);
    let healed = get_cloud_provider().expect("retry");
    assert_eq!(healed, Some(CloudProvider::new("browserbase")));
    teardown();
}

#[test]
fn autodetect_prefers_first_available() {
    let _g = lock();
    setup();
    // No selection + no credentials → None.
    set_section(json!({}));
    reset_caches(None);
    assert_eq!(get_cloud_provider().expect("empty autodetect"), None);

    set_autodetect_providers_for_test(&["browserbase"]);
    reset_caches(None);
    assert_eq!(
        get_cloud_provider().expect("autodetect"),
        Some(CloudProvider::new("browserbase"))
    );

    // Order matters: first entry wins.
    set_autodetect_providers_for_test(&["browser-use", "browserbase"]);
    reset_caches(None);
    assert_eq!(
        get_cloud_provider().expect("ordered"),
        Some(CloudProvider::new("browser-use"))
    );
    teardown();
}

#[test]
fn provider_cache_keys_by_home_and_generation() {
    let _g = lock();
    setup();
    register_cloud_provider_for_test("browserbase");
    set_section(json!({"cloud_provider": "browserbase"}));
    reset_caches(None);
    assert_eq!(
        get_cloud_provider().expect("v0"),
        Some(CloudProvider::new("browserbase"))
    );
    // Generation bump re-resolves (plugin reload); stale key evicted.
    set_registry_generation_for_test(7);
    register_cloud_provider_for_test("browser-use");
    set_section(json!({"cloud_provider": "browser-use"}));
    assert_eq!(
        get_cloud_provider().expect("v7"),
        Some(CloudProvider::new("browser-use"))
    );
    teardown();
}

// ── backend predicates ───────────────────────────────────────────────────────

#[test]
fn is_local_backend_cdp_and_cloud_win() {
    let _g = lock();
    setup();
    set_cdp_override_raw_for_test(Some(String::new()));
    set_terminal_env_for_test(Some("local".to_string()));
    set_section(json!({}));
    reset_caches(None);
    assert!(is_local_backend());

    // CDP override is never trusted as local.
    set_cdp_override_raw_for_test(Some("ws://127.0.0.1:9222".to_string()));
    assert!(!is_local_backend());
    set_cdp_override_raw_for_test(Some(String::new()));

    // Cloud provider → non-local even with a local terminal.
    register_cloud_provider_for_test("browserbase");
    set_section(json!({"cloud_provider": "browserbase"}));
    reset_caches(None);
    assert!(!is_local_backend());

    // Containerized terminal → non-local.
    set_section(json!({"cloud_provider": "local"}));
    reset_caches(None);
    set_terminal_env_for_test(Some("docker".to_string()));
    assert!(!is_local_backend());
    set_terminal_env_for_test(Some("local".to_string()));
    assert!(is_local_backend());
    teardown();
}

#[test]
fn backend_name_precedence() {
    let _g = lock();
    setup();
    set_cdp_override_raw_for_test(Some(String::new()));
    set_terminal_env_for_test(Some("local".to_string()));

    // CDP override wins over everything.
    set_cdp_override_raw_for_test(Some("ws://x:9222".to_string()));
    set_section(json!({"cloud_provider": "browserbase"}));
    reset_caches(None);
    assert_eq!(
        browser_backend_name(None).expect("cdp"),
        "cdp".to_string()
    );
    set_cdp_override_raw_for_test(Some(String::new()));

    // Explicit local sidecar engine names itself.
    assert_eq!(
        browser_backend_name(Some("local")).expect("sidecar"),
        "local".to_string()
    );
    assert_eq!(
        browser_backend_name(Some("lightpanda")).expect("sidecar"),
        "lightpanda".to_string()
    );

    // Cloud provider name, falling back to "other" when empty.
    register_cloud_provider_for_test("browserbase");
    set_section(json!({"cloud_provider": "browserbase"}));
    reset_caches(None);
    assert_eq!(
        browser_backend_name(None).expect("cloud"),
        "browserbase".to_string()
    );

    // Local engines from config.
    set_section(json!({"cloud_provider": "local", "engine": "lightpanda"}));
    reset_caches(None);
    assert_eq!(
        browser_backend_name(None).expect("lp"),
        "lightpanda".to_string()
    );
    set_section(json!({"cloud_provider": "local", "engine": "auto"}));
    reset_caches(None);
    assert_eq!(
        browser_backend_name(None).expect("local"),
        "local".to_string()
    );
    teardown();
}
