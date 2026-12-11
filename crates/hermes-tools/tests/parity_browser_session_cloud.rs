//! Parity oracles for `browser/session_cloud.py` @ a6d60ed (reached via the
//! `tools/browser_session_cloud.py` shim).
//!
//! Upstream behavior is pinned by
//! `tests/tools/test_browser_ssrf_local.py` (local-backend mode,
//! `allow_private_urls` string coercion, profile scoping),
//! `tests/tools/test_tool_backend_helpers.py:90-94`
//! (`normalize_browser_cloud_provider(None) == "local"`), and the module
//! docstring/line-level contracts cited per test.

use std::path::PathBuf;

use hermes_tools::browser_session_cloud::{
    allow_private_urls_enabled, auto_local_for_private_urls, browser_backend_name,
    classify_cloud_selection, chromium_args, command_timeout, executable_path,
    explicit_provider_error, headed_enabled, inactivity_timeout, is_local_backend,
    map_managed_provider_key, normalize_browser_engine, resolve_user_data_dir, use_real_profile,
    CloudSelection, COMMAND_TIMEOUT_FLOOR, DEFAULT_COMMAND_TIMEOUT, INACTIVITY_TIMEOUT_FLOOR,
};
use serde_json::{json, Value};

fn val(v: Value) -> Option<Value> {
    Some(v)
}

// ── command_timeout (upstream lines 86-90) ──────────────────────────────

#[test]
fn command_timeout_defaults_and_floors() {
    assert_eq!(command_timeout(None), DEFAULT_COMMAND_TIMEOUT);
    assert_eq!(command_timeout(val(Value::Null)), DEFAULT_COMMAND_TIMEOUT);
    assert_eq!(command_timeout(val(json!(30))), 30);
    // Floor of 5 s.
    assert_eq!(command_timeout(val(json!(2))), COMMAND_TIMEOUT_FLOOR);
    assert_eq!(command_timeout(val(json!(0))), COMMAND_TIMEOUT_FLOOR);
    assert_eq!(command_timeout(val(json!(-100))), COMMAND_TIMEOUT_FLOOR);
}

#[test]
fn command_timeout_parses_strings_and_rejects_garbage() {
    assert_eq!(command_timeout(val(json!("45"))), 45);
    assert_eq!(command_timeout(val(json!("  3  "))), COMMAND_TIMEOUT_FLOOR);
    // `int(v)` raises upstream -> caught -> default.
    assert_eq!(command_timeout(val(json!("abc"))), DEFAULT_COMMAND_TIMEOUT);
}

// ── inactivity_timeout (upstream lines 93-95) ───────────────────────────

#[test]
fn inactivity_timeout_floors_at_30_and_keeps_default() {
    assert_eq!(inactivity_timeout(None, 60), 60);
    assert_eq!(inactivity_timeout(val(Value::Null), 60), 60);
    assert_eq!(inactivity_timeout(val(json!(10)), 60), INACTIVITY_TIMEOUT_FLOOR);
    assert_eq!(inactivity_timeout(val(json!(120)), 60), 120);
    assert_eq!(inactivity_timeout(val(json!("nope")), 60), 60);
}

// ── chromium_args (upstream lines 98-104) ───────────────────────────────

#[test]
fn chromium_args_splits_strings_and_lists() {
    assert!(chromium_args(None).is_empty());
    assert_eq!(
        chromium_args(val(json!("--a, --b\n--c"))),
        vec!["--a", "--b", "--c"]
    );
    assert_eq!(
        chromium_args(val(json!([" --a ", "", "--b"]))),
        vec!["--a", "--b"]
    );
}

// ── executable_path (upstream lines 107-109) ────────────────────────────

#[test]
fn executable_path_trims_and_defaults_empty() {
    assert_eq!(executable_path(None), "");
    assert_eq!(executable_path(val(json!("  /bin/chrome  "))), "/bin/chrome");
    // `str(v or "")`: falsy non-strings give "", truthy ones stringify.
    assert_eq!(executable_path(val(json!(0))), "");
    assert_eq!(executable_path(val(json!(false))), "");
}

// ── user_data_dir (upstream lines 112-123) ──────────────────────────────

#[test]
fn user_data_dir_empty_absolute_tilde_and_relative() {
    let home = PathBuf::from("/tmp/hermes-home");
    assert_eq!(resolve_user_data_dir("", &home), "");
    assert_eq!(resolve_user_data_dir("  ", &home), "");
    assert_eq!(resolve_user_data_dir("/data/profiles/x", &home), "/data/profiles/x");
    assert_eq!(
        resolve_user_data_dir("~/profiles/x", &home),
        "/tmp/hermes-home/profiles/x"
    );
    assert_eq!(
        resolve_user_data_dir("profiles/x", &home),
        "/tmp/hermes-home/profiles/x"
    );
}

// ── engine normalization (upstream lines 126-136) ───────────────────────

#[test]
fn engine_normalization_accepts_chrome_and_rejects_unknown() {
    assert_eq!(normalize_browser_engine("auto"), "auto");
    assert_eq!(normalize_browser_engine("  LIGHTPANDA "), "lightpanda");
    // `chrome` is accepted as `auto`.
    assert_eq!(normalize_browser_engine("chrome"), "auto");
    assert_eq!(normalize_browser_engine(""), "auto");
    // Unknown engine warns and falls back to `auto`.
    assert_eq!(normalize_browser_engine("firefox"), "auto");
}

// ── bool knobs (upstream lines 139-159) ─────────────────────────────────

#[test]
fn headed_and_allow_private_urls_use_truthy_coercion() {
    // test_browser_ssrf_local.py:138-144: the string "false" stays disabled.
    assert!(!headed_enabled(val(json!("false"))));
    assert!(!allow_private_urls_enabled(val(json!("false"))));
    assert!(headed_enabled(val(json!("true"))));
    assert!(allow_private_urls_enabled(val(json!(true))));
    assert!(!headed_enabled(None));
    assert!(!allow_private_urls_enabled(None));
}

#[test]
fn auto_local_defaults_true_with_plain_bool_coercion() {
    assert!(auto_local_for_private_urls(None));
    assert!(!auto_local_for_private_urls(val(json!(false))));
    // Plain `bool()`, not truthy: any non-empty string is true.
    assert!(auto_local_for_private_urls(val(json!("false"))));
    assert!(!use_real_profile(None));
    assert!(use_real_profile(val(json!(true))));
    assert!(!use_real_profile(val(json!(false))));
}

// ── cloud key classification (upstream lines 215-235) ──────────────────

#[test]
fn cloud_selection_absent_local_explicit_and_empty() {
    assert_eq!(classify_cloud_selection(false, "local"), CloudSelection::AutoDetect);
    assert_eq!(
        classify_cloud_selection(true, "local"),
        CloudSelection::Local
    );
    assert_eq!(
        classify_cloud_selection(true, "camofox"),
        CloudSelection::Local
    );
    assert_eq!(classify_cloud_selection(true, ""), CloudSelection::Empty);
    assert_eq!(
        classify_cloud_selection(true, "browserbase"),
        CloudSelection::Explicit("browserbase".to_string())
    );
}

#[test]
fn managed_nous_subscription_is_served_by_browser_use() {
    assert_eq!(map_managed_provider_key("nous"), "browser-use");
    assert_eq!(map_managed_provider_key("browserbase"), "browserbase");
    assert_eq!(
        classify_cloud_selection(true, "nous"),
        CloudSelection::Explicit("browser-use".to_string())
    );
}

#[test]
fn unregistered_explicit_provider_names_itself() {
    // Upstream raises ValueError (never a silent reroute to auto-detect).
    let err = explicit_provider_error("browsyr");
    assert!(err.contains("'browsyr'"), "{err}");
    assert!(err.contains("no registered browser plugin has that name"), "{err}");
}

// ── backend label and locality (upstream lines 256-283) ────────────────

#[test]
fn backend_name_precedence_cdp_local_engine_provider_engine() {
    assert_eq!(browser_backend_name("ws://x", None, None, "auto"), "cdp");
    assert_eq!(
        browser_backend_name("", Some("lightpanda"), Some("X"), "auto"),
        "lightpanda"
    );
    assert_eq!(
        browser_backend_name("", None, Some("Browserbase"), "auto"),
        "Browserbase"
    );
    assert_eq!(browser_backend_name("", None, Some(""), "auto"), "other");
    assert_eq!(browser_backend_name("", None, None, "lightpanda"), "lightpanda");
    assert_eq!(browser_backend_name("", None, None, "bogus"), "local");
}

#[test]
fn locality_needs_local_terminal_and_no_cloud_or_cdp() {
    // test_browser_ssrf_local.py:123-128: no provider and no CDP is local.
    assert!(is_local_backend("", false, "local"));
    assert!(is_local_backend("", false, ""));
    assert!(is_local_backend("", false, "  LOCAL "));
    assert!(!is_local_backend("ws://x", false, "local"));
    assert!(!is_local_backend("", true, "local"));
    assert!(!is_local_backend("", false, "docker"));
}
