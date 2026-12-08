//! Inventory key: `tests.cron.test_monitor_kind`
//! Upstream case source: `tests/cron/test_monitor_kind.py` @ a6d60ed.
//!
//! Monitor hashing, diffing, and run suppression need the later scheduler
//! package. The upstream create/update source-shape cases are pinned through
//! the real splitter and the real script-path guard.

use hermes_cron::job_args::{split_monitor_arg, validate_cron_script_path};

#[test]
fn create_with_monitor_script_keeps_the_source() {
    let (script, url) = split_monitor_arg(None, Some("mon.sh"), None);
    assert_eq!(script.as_deref(), Some("mon.sh"));
    assert_eq!(url.as_deref(), None);
}

#[test]
fn monitor_script_and_url_stay_mutually_exclusive() {
    let (script, url) = split_monitor_arg(
        Some("https://example.com/status"),
        Some("mon.sh"),
        None,
    );
    assert!(
        script.as_deref().unwrap_or("").is_empty() || url.as_deref().unwrap_or("").is_empty(),
        "at most one monitor source survives: script={script:?}, url={url:?}"
    );
    assert_eq!(url.as_deref(), Some("https://example.com/status"));
}

#[test]
fn url_source_clears_the_script_source() {
    let (script, url) = split_monitor_arg(Some("https://example.com/status"), None, None);
    assert_eq!(script.as_deref(), Some(""));
    assert_eq!(url.as_deref(), Some("https://example.com/status"));
}

#[test]
fn update_clears_monitor_script() {
    let (script, url) = split_monitor_arg(Some(""), Some("mon.sh"), None);
    assert_eq!(script.as_deref(), Some(""));
    assert_eq!(url.as_deref(), Some(""));
}

#[test]
fn unchanged_sources_are_preserved() {
    let (script, url) = split_monitor_arg(None, Some("mon.sh"), None);
    assert_eq!((script.as_deref(), url.as_deref()), (Some("mon.sh"), None));
}

#[test]
fn monitor_script_path_escape_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let scripts = home.path().join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(home.path().join("evil.sh"), "echo pwned\n").unwrap();

    let error = validate_cron_script_path(Some("../evil.sh"), &scripts).unwrap_err();
    assert!(error.contains("escapes the scripts directory"), "{error}");
}
