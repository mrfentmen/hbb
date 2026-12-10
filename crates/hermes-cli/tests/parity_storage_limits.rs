//! Source-derived parity oracle for `storage_limits.py` @ a6d60ed.
//!
//! Tier: unit. Real YAML files exercise the config path; no environment
//! mutation or live service is involved.

use hermes_cli::storage_limits::{configured_transcript_limit_at_path, MAX_SAFE_MESSAGES};
use std::fs;
use tempfile::tempdir;

fn limit(yaml: &str, key: &str) -> usize {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.yaml");
    fs::write(&path, yaml).unwrap();
    configured_transcript_limit_at_path(&path, key, MAX_SAFE_MESSAGES)
}

#[test]
fn reads_sessions_limits_and_allows_zero_to_disable() {
    assert_eq!(
        limit(
            "sessions:\n  max_resume_messages: 5\n  max_export_messages: 0\n",
            "max_resume_messages",
        ),
        5
    );
    assert_eq!(
        limit(
            "sessions:\n  max_resume_messages: 5\n  max_export_messages: 0\n",
            "max_export_messages",
        ),
        0
    );
    assert_eq!(
        limit(
            "sessions:\n  max_resume_messages: \"7\"\n",
            "max_resume_messages"
        ),
        7
    );
}

#[test]
fn missing_invalid_and_negative_values_use_the_fallback() {
    for yaml in [
        "",
        "sessions: {}\n",
        "sessions:\n  max_resume_messages: -1\n",
        "sessions:\n  max_resume_messages: nope\n",
        "sessions: not-a-mapping\n",
        "other:\n  max_resume_messages: 4\n",
    ] {
        assert_eq!(
            limit(yaml, "max_resume_messages"),
            MAX_SAFE_MESSAGES,
            "{yaml:?}"
        );
    }
}
