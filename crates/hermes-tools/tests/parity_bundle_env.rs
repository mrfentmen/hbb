//! Parity oracles for `scripts/releases/bundle_env.py` @ a6d60ed.
//!
//! Upstream coverage lives in `tests/scripts/test_dispatch_log.py`
//! (`test_bundle_env_round_trips_the_cli_flags`) and the `channel_build` /
//! `commit_build` / `desktop_preparation` suites that thread `bundle_env`
//! through dispatch commands. No dedicated `test_bundle_env.py` exists.

use hermes_tools::bundle_env::{
    decode, is_allowed, parse_assignments, validate, BundleEnvError, ALLOWED_NAMES,
};
use serde_json::json;
use std::collections::BTreeMap;

fn env(pairs: &[(&str, Option<&str>)]) -> BTreeMap<String, Option<String>> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), v.map(str::to_string)))
        .collect()
}

#[test]
fn allowed_names_match_upstream_frozenset() {
    let mut names: Vec<&str> = ALLOWED_NAMES.to_vec();
    names.sort_unstable();
    assert_eq!(
        names,
        vec![
            "HERMES_DATA_DIR_SUFFIX",
            "HERMES_DESKTOP_USER_DATA_DIR",
            "HERMES_HOME",
            "HERMES_PREVIEW_FULL_CONNECTORS",
            "HERMES_SHARED_AUTH_DIR",
        ]
    );
    assert!(is_allowed("HERMES_HOME"));
    assert!(!is_allowed("HERMES_BUNDLE_ENV_JSON"));
    assert!(!is_allowed(""));
}

#[test]
fn decode_empty_string_means_empty_object() {
    assert_eq!(decode("").unwrap(), BTreeMap::new());
    assert_eq!(decode("{}").unwrap(), BTreeMap::new());
}

#[test]
fn decode_accepts_strings_and_nulls() {
    let got = decode(r#"{"HERMES_PREVIEW_FULL_CONNECTORS": "1", "HERMES_HOME": null}"#).unwrap();
    assert_eq!(
        got,
        env(&[
            ("HERMES_PREVIEW_FULL_CONNECTORS", Some("1")),
            ("HERMES_HOME", None),
        ])
    );
}

#[test]
fn validate_rejects_non_objects() {
    for value in [json!([]), json!("x"), json!(1), json!(true), json!(null)] {
        assert_eq!(validate(&value), Err(BundleEnvError::NotAnObject));
    }
}

#[test]
fn validate_rejects_unpermitted_names() {
    let err = validate(&json!({"NOPE": "1"})).unwrap_err();
    assert_eq!(
        err,
        BundleEnvError::NameNotPermitted("NOPE".to_string())
    );
    assert_eq!(
        err.to_string(),
        "Bundle environment name is not permitted: NOPE"
    );
}

#[test]
fn validate_rejects_nul_and_non_string_values() {
    let err = validate(&json!({"HERMES_HOME": "a\0b"})).unwrap_err();
    assert_eq!(err, BundleEnvError::BadValue("HERMES_HOME".to_string()));
    assert_eq!(
        err.to_string(),
        "Bundle environment value for HERMES_HOME must be a string without NUL or null"
    );
    for value in [json!(1), json!(true), json!([]), json!({})] {
        assert_eq!(
            validate(&json!({ "HERMES_HOME": value })).unwrap_err(),
            BundleEnvError::BadValue("HERMES_HOME".to_string())
        );
    }
}

#[test]
fn parse_assignments_builds_values_and_clears() {
    // Mirrors test_bundle_env_round_trips_the_cli_flags baked mapping.
    let got = parse_assignments(&["HERMES_SHARED_AUTH_DIR=/shared"], &["HERMES_HOME"]).unwrap();
    assert_eq!(
        got,
        env(&[
            ("HERMES_SHARED_AUTH_DIR", Some("/shared")),
            ("HERMES_HOME", None),
        ])
    );
}

#[test]
fn parse_assignments_keeps_equals_in_value() {
    let got = parse_assignments(&["HERMES_HOME=a=b"], &[] as &[&str]).unwrap();
    assert_eq!(got, env(&[("HERMES_HOME", Some("a=b"))]));
}

#[test]
fn parse_assignments_requires_equals() {
    let err = parse_assignments(&["HERMES_HOME"], &[] as &[&str]).unwrap_err();
    assert_eq!(err, BundleEnvError::MissingEquals);
    assert_eq!(err.to_string(), "--bundle-env requires NAME=VALUE");
}

#[test]
fn parse_assignments_rejects_duplicates() {
    let err = parse_assignments(&["HERMES_HOME=a", "HERMES_HOME=b"], &[] as &[&str]).unwrap_err();
    assert_eq!(err, BundleEnvError::Duplicate("HERMES_HOME".to_string()));
    assert_eq!(
        err.to_string(),
        "Duplicate bundle environment name: HERMES_HOME"
    );
    let err = parse_assignments(&["HERMES_HOME=a"], &["HERMES_HOME"]).unwrap_err();
    assert_eq!(err, BundleEnvError::Duplicate("HERMES_HOME".to_string()));
}

#[test]
fn parse_assignments_validates_names() {
    let err = parse_assignments(&["NOPE=1"], &[] as &[&str]).unwrap_err();
    assert_eq!(err, BundleEnvError::NameNotPermitted("NOPE".to_string()));
    let err = parse_assignments(&[] as &[&str], &["NOPE"]).unwrap_err();
    assert_eq!(err, BundleEnvError::NameNotPermitted("NOPE".to_string()));
}

#[test]
fn decode_rejects_invalid_json_and_unpermitted_payloads() {
    assert!(matches!(
        decode("{not json}"),
        Err(BundleEnvError::InvalidJson(_))
    ));
    assert_eq!(
        decode(r#"{"NOPE": null}"#).unwrap_err(),
        BundleEnvError::NameNotPermitted("NOPE".to_string())
    );
    assert_eq!(
        decode(r#"{"HERMES_HOME": 1}"#).unwrap_err(),
        BundleEnvError::BadValue("HERMES_HOME".to_string())
    );
}
