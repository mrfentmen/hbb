//! Parity oracles for `tools/browser_session.py` @ a6d60ed (shim) whose real
//! behavior lives in `browser/session.py` (key helpers, session records,
//! task lookup) and `browser/session_lifecycle.py::cleanup_browser` (key
//! selection). Covered upstream: `tests/tools/test_browser_hybrid_routing.py`
//! (sidecar routing, task lookup, sidecar creation, cleanup of both keys).

use hermes_tools::browser_session::{
    self, BROWSER_ORPHAN_REAP_INTERVAL_SECS, DEFAULT_SESSION_INACTIVITY_TIMEOUT_SECS,
    LOCAL_SUFFIX, MAX_INACTIVITY_CLEANUP_FAILURES, STALE_ENDPOINT_RETRIES, SessionFeatures,
    SessionRecord,
};
use indexmap::IndexMap;

fn local_features() -> SessionFeatures {
    SessionFeatures {
        local: true,
        ..Default::default()
    }
}

fn record_named(name: &str) -> SessionRecord {
    browser_session::session_record_with_suffix("h", "0123456789", None, local_features())
        .published(name, "home")
}

// Oracle: browser/session.py LOCAL_SUFFIX plus the hybrid-routing sidecar keys.
#[test]
fn sidecar_suffix_detection() {
    assert_eq!(LOCAL_SUFFIX, "::local");
    assert!(browser_session::is_local_sidecar_key("default::local"));
    assert!(!browser_session::is_local_sidecar_key("default"));
    assert!(!browser_session::is_local_sidecar_key("default::localx"));
    // A bare task id routes to cloud; the sidecar routes to a local browser.
    assert_ne!("default", "default::local");
}

// Oracle: browser/session.py owner_task_id (strip sidecar, then last "@").
#[test]
fn owner_strips_sidecar_then_profile_tag() {
    assert_eq!(browser_session::owner_task_id("default"), "default");
    assert_eq!(browser_session::owner_task_id("default::local"), "default");
    assert_eq!(browser_session::owner_task_id("task@home"), "task");
    assert_eq!(browser_session::owner_task_id("task@home::local"), "task");
    assert_eq!(
        browser_session::owner_task_id("task::local"),
        "task",
        "sidecar strips before the profile tag splits"
    );
}

// Oracle: browser/session.py _session_record shape.
#[test]
fn record_shape_matches_session_record() {
    let record = browser_session::session_record_with_suffix(
        "h",
        "0123456789",
        Some("ws://127.0.0.1:9442/devtools/browser/sidecar"),
        local_features(),
    );
    assert_eq!(record.session_name, "h_0123456789");
    assert_eq!(record.bb_session_id, None);
    assert_eq!(
        record.cdp_url.as_deref(),
        Some("ws://127.0.0.1:9442/devtools/browser/sidecar")
    );
    assert!(record.features.local);
    assert!(!record.features.lightpanda);
}

// Oracle: _session_record random "<prefix>_<hex10>" naming.
#[test]
fn generated_names_keep_prefix_hex10_shape_and_vary() {
    for prefix in ["h", "lp", "rp", "cdp"] {
        let record = browser_session::new_session_record(prefix, None, local_features());
        let (head, tail) = record
            .session_name
            .rsplit_once('_')
            .expect("session name carries a suffix");
        assert_eq!(head, prefix);
        assert_eq!(tail.len(), 10);
        assert!(tail.chars().all(|ch| ch.is_ascii_hexdigit()));
        assert_eq!(tail, tail.to_ascii_lowercase());
    }
    let first = browser_session::new_session_record("h", None, local_features());
    let second = browser_session::new_session_record("h", None, local_features());
    assert_ne!(first.session_name, second.session_name);
}

// Oracle: browser/session.py _publish setdefault lines.
#[test]
fn publish_fills_session_key_owner_and_home() {
    let record = browser_session::session_record_with_suffix(
        "h",
        "0123456789",
        None,
        local_features(),
    )
    .published("default::local", "home-key");
    assert_eq!(record.session_key.as_deref(), Some("default::local"));
    assert_eq!(record.owner_task_id.as_deref(), Some("default"));
    assert_eq!(record.home_key.as_deref(), Some("home-key"));

    let explicit = SessionRecord {
        session_key: Some("kept".to_string()),
        owner_task_id: Some("kept-owner".to_string()),
        home_key: Some("kept-home".to_string()),
        ..browser_session::session_record_with_suffix("h", "0123456789", None, local_features())
    }
    .published("default", "home-key");
    assert_eq!(explicit.session_key.as_deref(), Some("kept"));
    assert_eq!(explicit.owner_task_id.as_deref(), Some("kept-owner"));
    assert_eq!(explicit.home_key.as_deref(), Some("kept-home"));
}

// Oracle: test_browser_hybrid_routing.py::test_task_lookup_ignores_another_tasks_sidecar.
#[test]
fn task_lookup_ignores_another_tasks_sidecar() {
    let mut sessions = IndexMap::new();
    sessions.insert(
        "other-task::local".to_string(),
        record_named("other-task::local"),
    );
    assert!(browser_session::session_for_task(&sessions, Some("default")).is_none());
}

// Oracle: session_for_task exact hit plus owner fallback skipping sidecars.
#[test]
fn task_lookup_prefers_exact_key_then_owner() {
    let mut sessions = IndexMap::new();
    sessions.insert("default".to_string(), record_named("default"));
    sessions.insert(
        "default::local".to_string(),
        record_named("default::local"),
    );
    let found = browser_session::session_for_task(&sessions, Some("default")).expect("exact hit");
    assert_eq!(found.session_key.as_deref(), Some("default"));

    let mut tagged = IndexMap::new();
    tagged.insert("task@home".to_string(), record_named("task@home"));
    let found = browser_session::session_for_task(&tagged, Some("task")).expect("tagged owner");
    assert_eq!(found.session_key.as_deref(), Some("task@home"));

    // Missing and empty task ids share the "default" scope.
    let mut defaults = IndexMap::new();
    defaults.insert("default".to_string(), record_named("default"));
    assert!(browser_session::session_for_task(&defaults, None).is_some());
    assert!(browser_session::session_for_task(&defaults, Some("")).is_some());
    assert!(browser_session::session_for_task(&defaults, Some("nope")).is_none());
}

// Oracle: browser/session.py real_profile_note (read-only, never creates).
#[test]
fn profile_note_reads_without_creating() {
    let mut sessions = IndexMap::new();
    assert_eq!(browser_session::real_profile_note(&sessions, Some("default")), None);
    let mut noted = browser_session::session_record_with_suffix(
        "h",
        "0123456789",
        None,
        local_features(),
    );
    noted.real_profile_unavailable = Some("signed out".to_string());
    sessions.insert("default".to_string(), noted);
    assert_eq!(
        browser_session::real_profile_note(&sessions, Some("default")),
        Some("signed out")
    );
    assert_eq!(browser_session::real_profile_note(&sessions, None), Some("signed out"));
    assert_eq!(browser_session::real_profile_note(&sessions, Some("missing")), None);
}

// Oracle: TestCleanupHybridSessions (both keys for bare id, sidecar alone).
#[test]
fn cleanup_key_selection_matches_lifecycle() {
    let mut sessions = IndexMap::new();
    sessions.insert("default".to_string(), record_named("default"));
    sessions.insert(
        "default::local".to_string(),
        record_named("default::local"),
    );
    sessions.insert("other".to_string(), record_named("other"));

    let mut reaped = browser_session::cleanup_keys(&sessions, Some("default"));
    reaped.sort();
    assert_eq!(reaped, vec!["default".to_string(), "default::local".to_string()]);

    assert_eq!(
        browser_session::cleanup_keys(&sessions, Some("default::local")),
        vec!["default::local".to_string()]
    );
    assert!(browser_session::cleanup_keys(&sessions, Some("missing::local")).is_empty());
    assert!(browser_session::cleanup_keys(&sessions, Some("missing")).is_empty());
}

// Oracle: session.py timeout / janitor / retry constants.
#[test]
fn session_constants_match_upstream() {
    assert_eq!(DEFAULT_SESSION_INACTIVITY_TIMEOUT_SECS, 120);
    assert_eq!(BROWSER_ORPHAN_REAP_INTERVAL_SECS, 300);
    assert_eq!(MAX_INACTIVITY_CLEANUP_FAILURES, 3);
    assert_eq!(STALE_ENDPOINT_RETRIES, 2);
}
