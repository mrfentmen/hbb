//! Parity oracles for `scripts/bundles/desktop_inputs.py` @ a6d60ed.
//!
//! Upstream coverage is `tests/scripts/test_desktop_preparation.py` (admitted
//! preparation round-trips) plus the bundle smoke/channel suites. The tests
//! below pin the observable contract of the five behaviors owned here:
//! canonical JSON identity keys, commit/stable/channel identity branches,
//! builder-identity refusal, darwin HOME selection, variant selection, the
//! `.build` lock, and the tool-selection tail.

use hermes_tools::desktop_inputs::{
    BuildLock, BuildRequest, DesktopInputsError, apply_tool_selection, bundle_env_json,
    channel_for_tag, channel_request_json, identity_environment, is_commit_tag, lock_file_path,
    packaging_environment, select_variant, validate_builder_identity,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn bundle_env() -> BTreeMap<String, Option<String>> {
    BTreeMap::from([
        ("B".to_string(), Some("2".to_string())),
        ("A".to_string(), Some("1".to_string())),
        ("N".to_string(), None),
    ])
}

fn commit_request() -> BuildRequest {
    BuildRequest {
        commit: "abcdef1234567890abcdef1234567890abcdef12".to_string(),
        tag: None,
        version: "0.9.0".to_string(),
        variant: "light".to_string(),
        bundle_env: bundle_env(),
        channel_request: None,
        release_epoch: None,
    }
}

fn channel_map() -> BTreeMap<String, Value> {
    BTreeMap::from([
        ("zeta".to_string(), json!(1)),
        (
            "repository".to_string(),
            Value::String("owner/repo".to_string()),
        ),
        (
            "commit".to_string(),
            Value::String("abcdef1234567890abcdef1234567890abcdef12".to_string()),
        ),
        ("version".to_string(), Value::String("1.2.3".to_string())),
        ("bundleEnv".to_string(), json!({"HERMES_FOO": "bar"})),
        ("alpha".to_string(), json!(true)),
    ])
}

fn channel_request() -> BuildRequest {
    BuildRequest {
        commit: "abcdef1234567890abcdef1234567890abcdef12".to_string(),
        tag: None,
        version: "1.2.3".to_string(),
        variant: "bundled".to_string(),
        bundle_env: BTreeMap::from([("HERMES_FOO".to_string(), Some("bar".to_string()))]),
        channel_request: Some(channel_map()),
        release_epoch: None,
    }
}

fn inherited(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn bundle_env_json_sorts_keys_with_python_separators() {
    assert_eq!(
        bundle_env_json(&bundle_env()),
        r#"{"A": "1", "B": "2", "N": null}"#
    );
}

#[test]
fn channel_request_json_sorts_keys_with_python_separators() {
    assert_eq!(
        channel_request_json(&channel_map()),
        r#"{"alpha": true, "bundleEnv": {"HERMES_FOO": "bar"}, "commit": "abcdef1234567890abcdef1234567890abcdef12", "repository": "owner/repo", "version": "1.2.3", "zeta": 1}"#
    );
}

#[test]
fn canonical_json_escapes_like_python_ensure_ascii() {
    let env = BTreeMap::from([(
        "K".to_string(),
        Some("a\"b\nc\u{00e9}\u{1f600}".to_string()),
    )]);
    assert_eq!(
        bundle_env_json(&env),
        "{\"K\": \"a\\\"b\\nc\\u00e9\\ud83d\\ude00\"}"
    );
}

#[test]
fn is_commit_tag_matrix() {
    assert!(is_commit_tag("commit.20260829T010203Z-v1.2.4"));
    assert!(is_commit_tag("  commit.20260829T010203Z-v1.2.4  "));
    assert!(!is_commit_tag("v1.2.4"));
    assert!(!is_commit_tag("canary.20260831T120000Z-v1.2.3"));
    assert!(!is_commit_tag("commit.20260829T010203Z-v1.2"));
    assert!(!is_commit_tag("commit.20260829T010203Z-v2026.7.20"));
    assert!(!is_commit_tag(""));
}

#[test]
fn channel_for_tag_matrix() {
    assert_eq!(channel_for_tag("v1.2.4").unwrap(), "stable");
    assert_eq!(
        channel_for_tag("canary.20260831T120000Z-v1.2.3").unwrap(),
        "canary"
    );
    assert_eq!(
        channel_for_tag("commit.20260829T010203Z-v1.2.4").unwrap(),
        "commit"
    );
    let err = channel_for_tag("bogus").unwrap_err();
    assert_eq!(
        err.to_string(),
        "malformed release tag 'bogus': expected v<MAJOR>.<MINOR>.<PATCH> or canary|commit.<UTC timestamp>-v<MAJOR>.<MINOR>.<PATCH>"
    );
}

#[test]
fn identity_tagless_commit_build_pins_commit_and_drops_ci_keys() {
    let env = identity_environment(
        &commit_request(),
        "light",
        &inherited(&[
            ("BUILD_NUMBER", "7"),
            ("GITHUB_HEAD_REF", "feature"),
            ("_HERMES_CHANNEL_REQUEST_JSON", "stale"),
            ("HERMES_RELEASE_EPOCH", "stale"),
            ("KEEP", "1"),
        ]),
    )
    .unwrap();
    assert_eq!(env["CI"], "true");
    assert_eq!(env["PYTHONUTF8"], "1");
    assert_eq!(env["GITHUB_SHA"], "abcdef1234567890abcdef1234567890abcdef12");
    assert_eq!(env["HERMES_DESKTOP_VARIANT"], "light");
    assert_eq!(env["HERMES_PAYLOAD_VERSION"], "0.9.0");
    assert_eq!(
        env["HERMES_BUNDLE_ENV_JSON"],
        r#"{"A": "1", "B": "2", "N": null}"#
    );
    assert_eq!(
        env["HERMES_BUILD_COMMIT"],
        "abcdef1234567890abcdef1234567890abcdef12"
    );
    assert!(!env.contains_key("HERMES_PAYLOAD_TAG"));
    assert!(!env.contains_key("GITHUB_REF_NAME"));
    assert!(!env.contains_key("BUILD_NUMBER"));
    assert!(!env.contains_key("GITHUB_HEAD_REF"));
    assert!(!env.contains_key("_HERMES_CHANNEL_REQUEST_JSON"));
    assert!(!env.contains_key("HERMES_RELEASE_EPOCH"));
    assert_eq!(env["KEEP"], "1");
}

#[test]
fn identity_stable_tag_sets_payload_tag_and_ref() {
    let mut request = commit_request();
    request.tag = Some("v1.2.4".to_string());
    request.version = "1.2.4".to_string();
    request.release_epoch = Some(1787965323);
    let env = identity_environment(
        &request,
        "bundled",
        &inherited(&[("HERMES_RELEASE_EPOCH", "1"), ("HERMES_BUILD_COMMIT", "stale")]),
    )
    .unwrap();
    assert!(!env.contains_key("HERMES_BUILD_COMMIT"));
    assert_eq!(env["HERMES_PAYLOAD_TAG"], "v1.2.4");
    assert_eq!(env["GITHUB_REF_NAME"], "v1.2.4");
    assert_eq!(env["HERMES_RELEASE_EPOCH"], "1787965323");
}

#[test]
fn identity_commit_claim_tag_keeps_build_commit() {
    let mut request = commit_request();
    request.tag = Some("commit.20260829T010203Z-v1.2.4".to_string());
    let env = identity_environment(&request, "bundled", &inherited(&[])).unwrap();
    assert_eq!(
        env["HERMES_BUILD_COMMIT"],
        "abcdef1234567890abcdef1234567890abcdef12"
    );
    assert_eq!(env["HERMES_PAYLOAD_TAG"], "commit.20260829T010203Z-v1.2.4");
    assert_eq!(
        env["GITHUB_REF_NAME"],
        "commit.20260829T010203Z-v1.2.4"
    );
}

#[test]
fn identity_channel_request_pins_repository_and_json() {
    let request = channel_request();
    let env = identity_environment(
        &request,
        "bundled",
        &inherited(&[
            ("HERMES_BUILD_COMMIT", "stale"),
            ("HERMES_PAYLOAD_TAG", "stale"),
            ("GITHUB_REF_NAME", "stale"),
            ("GITHUB_REPOSITORY", "stale/repo"),
        ]),
    )
    .unwrap();
    assert_eq!(
        env["_HERMES_CHANNEL_REQUEST_JSON"],
        channel_request_json(&channel_map())
    );
    assert_eq!(env["GITHUB_REPOSITORY"], "owner/repo");
    assert!(!env.contains_key("HERMES_BUILD_COMMIT"));
    assert!(!env.contains_key("HERMES_PAYLOAD_TAG"));
    assert!(!env.contains_key("GITHUB_REF_NAME"));
    // The channel document round-trips through sorted canonical JSON.
    let parsed: BTreeMap<String, Value> =
        serde_json::from_str(&env["_HERMES_CHANNEL_REQUEST_JSON"]).unwrap();
    assert_eq!(parsed, channel_map());
}

#[test]
fn identity_channel_rejects_non_bundled_variant() {
    let err = identity_environment(&channel_request(), "store", &inherited(&[])).unwrap_err();
    assert_eq!(err, DesktopInputsError::ChannelVariant);
    assert_eq!(
        err.to_string(),
        "channel builds currently support only the bundled variant"
    );
}

#[test]
fn identity_channel_drift_is_rejected() {
    let mut request = channel_request();
    request.version = "9.9.9".to_string();
    let err = identity_environment(&request, "bundled", &inherited(&[])).unwrap_err();
    assert_eq!(err, DesktopInputsError::ChannelDrift);
    assert_eq!(
        err.to_string(),
        "prepared build differs from admitted channel request"
    );
}

#[test]
fn validate_builder_identity_refuses_channel_version_overrides() {
    let request = channel_request();
    let err =
        validate_builder_identity(&request, &["-c.extraMetadata.version=9.9.9"]).unwrap_err();
    assert_eq!(err, DesktopInputsError::ChannelVersions);
    assert_eq!(
        err.to_string(),
        "channel package versions come only from the admitted request"
    );
    let err = validate_builder_identity(
        &request,
        &["--config.extraMetadata.shortVersionWindows=9.9.9"],
    )
    .unwrap_err();
    assert_eq!(err, DesktopInputsError::ChannelVersions);
    validate_builder_identity(&request, &["--config", "other=1"]).unwrap();
    validate_builder_identity(&request, &["-c.extraMetadata.other=1"]).unwrap();
    // Tagless builds pass anything through.
    validate_builder_identity(&commit_request(), &["-c.extraMetadata.version=1"]).unwrap();
}

#[test]
fn packaging_darwin_restores_login_home_with_real_home_first() {
    let build = inherited(&[("HOME", "/build/home"), ("X", "1")]);
    let out = packaging_environment(
        &build,
        &inherited(&[("HERMES_REAL_HOME", "/real"), ("HOME", "/inherited")]),
        "darwin-arm64",
    );
    assert_eq!(out["HOME"], "/real");
    assert_eq!(out["X"], "1");
    let out = packaging_environment(
        &build,
        &inherited(&[("HERMES_REAL_HOME", ""), ("HOME", "/inherited")]),
        "darwin-arm64",
    );
    assert_eq!(out["HOME"], "/inherited");
}

#[test]
fn packaging_darwin_falls_back_to_process_home() {
    let build = inherited(&[("HOME", "/build/home")]);
    let out = packaging_environment(&build, &inherited(&[]), "darwin-x64");
    let expected: Option<String> = std::env::var("HOME").ok().filter(|v| !v.is_empty());
    assert_eq!(out.get("HOME"), expected.as_ref());
}

#[test]
fn packaging_non_darwin_keeps_build_home() {
    let build = inherited(&[("HOME", "/build/home")]);
    let out = packaging_environment(
        &build,
        &inherited(&[("HERMES_REAL_HOME", "/real")]),
        "win32-x64",
    );
    assert_eq!(out["HOME"], "/build/home");
    let out = packaging_environment(&build, &inherited(&[]), "linux-x64");
    assert_eq!(out["HOME"], "/build/home");
}

#[test]
fn select_variant_matrix() {
    let prepared = commit_request();
    assert_eq!(select_variant(&prepared, None).unwrap(), "light");
    assert_eq!(select_variant(&prepared, Some("")).unwrap(), "light");
    assert_eq!(select_variant(&prepared, Some("light")).unwrap(), "light");
    assert_eq!(
        select_variant(&prepared, Some("bundled")).unwrap_err(),
        DesktopInputsError::VariantNotPrepared
    );
    let mut stable = commit_request();
    stable.variant = "bundled".to_string();
    stable.tag = Some("v1.2.4".to_string());
    assert_eq!(select_variant(&stable, Some("store")).unwrap(), "store");

    let mut store = stable.clone();
    store.variant = "store".to_string();
    assert_eq!(select_variant(&store, Some("bundled")).unwrap(), "bundled");

    let mut canary = commit_request();
    canary.variant = "bundled".to_string();
    canary.tag = Some("canary.20260831T120000Z-v1.2.3".to_string());
    assert_eq!(select_variant(&canary, Some("store")).unwrap(), "store");

    let mut claim = commit_request();
    claim.variant = "bundled".to_string();
    claim.tag = Some("commit.20260829T010203Z-v1.2.4".to_string());
    assert_eq!(
        select_variant(&claim, Some("store")).unwrap_err(),
        DesktopInputsError::VariantNotPrepared
    );

    let mut broken = commit_request();
    broken.variant = "bundled".to_string();
    broken.tag = Some("bogus".to_string());
    assert!(matches!(
        select_variant(&broken, Some("store")).unwrap_err(),
        DesktopInputsError::MalformedTag(_)
    ));
}

#[test]
fn apply_tool_selection_records_python_on_match() {
    let mut env = inherited(&[("PATH", "/usr/bin")]);
    apply_tool_selection(
        std::path::Path::new("/prep/python"),
        std::path::Path::new("/prep/node"),
        std::path::Path::new("/prep/python"),
        std::path::Path::new("/prep/node"),
        &mut env,
    )
    .unwrap();
    assert_eq!(env["HERMES_PYTHON"], "/prep/python");
    assert_eq!(env["PATH"], "/usr/bin");
    let err = apply_tool_selection(
        std::path::Path::new("/prep/python"),
        std::path::Path::new("/prep/node"),
        std::path::Path::new("/prep/python"),
        std::path::Path::new("/other/node"),
        &mut env,
    )
    .unwrap_err();
    assert_eq!(err, DesktopInputsError::ToolMismatch);
    assert_eq!(
        err.to_string(),
        "prepared Python/Node paths do not match selected tools; prepare again"
    );
}

#[test]
fn error_messages_match_upstream_value_errors() {
    assert_eq!(
        DesktopInputsError::BuildScratchSymlink.to_string(),
        "desktop build scratch must not be a symlink"
    );
    assert_eq!(
        DesktopInputsError::BuildInUse.to_string(),
        "another desktop build or preparation is using this source checkout"
    );
    assert_eq!(
        DesktopInputsError::VariantNotPrepared.to_string(),
        "requested variant was not prepared"
    );
    assert_eq!(
        DesktopInputsError::ChannelField("repository".to_string()).to_string(),
        "desktop channel request is missing field: repository"
    );
}

#[cfg(unix)]
#[test]
fn build_lock_admits_one_holder_and_releases() {
    let dir = tempfile::TempDir::new().unwrap();
    let source = dir.path();
    assert_eq!(
        lock_file_path(source),
        source.join(".build").join(".desktop-build.lock")
    );
    let first = BuildLock::acquire(source).unwrap();
    assert!(source.join(".build").is_dir());
    assert!(lock_file_path(source).is_file());
    let err = BuildLock::acquire(source).unwrap_err();
    assert_eq!(err, DesktopInputsError::BuildInUse);
    drop(first);
    BuildLock::acquire(source).unwrap();
}

#[cfg(unix)]
#[test]
fn build_lock_rejects_symlinked_scratch() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::TempDir::new().unwrap();
    let source = dir.path();
    let target = tempfile::TempDir::new().unwrap();
    symlink(target.path(), source.join(".build")).unwrap();
    let err = BuildLock::acquire(source).unwrap_err();
    assert_eq!(err, DesktopInputsError::BuildScratchSymlink);
}
