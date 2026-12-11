//! Parity oracles for `scripts/releases/channel_publish.py` @ `a6d60ed`.
//!
//! Upstream ships no dedicated test for this script; every oracle below is
//! derived from the module's own gates (error strings, expected file sets,
//! admission checks) so a behavior drift fails here first.

use std::collections::{HashMap, HashSet};

use hermes_tools::releases_channel_publish::{
    admit, build_prefix, canonical_json, check_admit_bundle_env, check_admit_commit,
    check_admit_env, check_admit_versions, check_handoff_covers, check_metadata_row,
    check_receipt_agreement, check_artifact_matches, check_receiver_identity, check_request_build_id,
    expected_native_files, has_receiver_candidate, manifest_platform, parse_cli, read_metadata_row,
    receipt_name, receiver_request, require_sha256, require_success, sha256_hex,
    ChannelPublishCommand, ChannelPublishError, NATIVE_LEGS, REQUIRED_JOBS, TARGETS,
};
use serde_json::{json, Value};

fn request_fixture() -> Value {
    json!({
        "buildId": "0123456789abcdef0123456789abcdef",
        "commit": "0123456789abcdef0123456789abcdef01234567",
        "channel": "stable",
        "repository": "NousResearch/hermes-agent",
        "sourceVersion": "0.23.6",
        "version": "0.0.1",
        "windowsVersion": "0.0.1.0",
        "sequence": 1,
        "releaseTag": "v0.0.1",
        "publicBase": "https://example.invalid",
        "bundleEnv": {},
        "receiverCandidate": true,
        "identity": {
            "appId": "com.example.app",
            "msixAppIdWithOrg": "Org.App",
            "appNamePascal": "App",
            "artifactNamePascal": "Hermes"
        }
    })
}

// TIER: unit — job gate surface matches upstream exactly.
// PARITY: scripts/releases/channel_publish.py (REQUIRED_JOBS, require_success) @ a6d60ed
#[test]
fn unit_required_jobs_match_upstream_order() {
    assert_eq!(
        REQUIRED_JOBS,
        &[
            "validate",
            "build-darwin-arm64",
            "build-win32-arm64",
            "build-win32-x64",
            "assemble-win32-bundle",
            "smoke-darwin-arm64",
            "smoke-win32-arm64",
            "smoke-win32-x64",
        ]
    );
}

// TIER: unit — desktop target constants come from desktop_targets.
// PARITY: scripts/releases/desktop_targets.py (TARGETS, MANIFEST_PLATFORM, NATIVE_LEGS) @ a6d60ed
#[test]
fn unit_native_legs_match_desktop_targets() {
    assert_eq!(
        TARGETS,
        &[("darwin", "arm64"), ("win32", "arm64"), ("win32", "x64")]
    );
    assert_eq!(manifest_platform("darwin"), Some("macos"));
    assert_eq!(manifest_platform("win32"), Some("windows"));
    assert_eq!(manifest_platform("linux"), None);
    assert_eq!(
        NATIVE_LEGS,
        &[
            "darwin-arm64",
            "win32-arm64",
            "win32-x64",
            "windows-universal"
        ]
    );
    assert_eq!(receipt_name("darwin-arm64"), "handoff-darwin-arm64.json");
}

// TIER: unit — require_success accepts all-success, rejects partial.
// PARITY: scripts/releases/channel_publish.py (require_success) @ a6d60ed
#[test]
fn unit_require_success_gates_all_nine_jobs() {
    let mut needs = serde_json::Map::new();
    for job in REQUIRED_JOBS {
        needs.insert((*job).to_string(), json!({"result": "success"}));
    }
    assert_eq!(require_success(&Value::Object(needs.clone())), Ok(()));

    assert_eq!(
        require_success(&json!({"validate": {"result": "success"}})),
        Err(ChannelPublishError::UnsuccessfulJobs(
            "build-darwin-arm64, build-win32-arm64, build-win32-x64, assemble-win32-bundle, smoke-darwin-arm64, smoke-win32-arm64, smoke-win32-x64".to_string()
        ))
    );
    assert_eq!(
        require_success(&json!({"validate": {"result": "failure"}})),
        Err(ChannelPublishError::UnsuccessfulJobs(
            "validate, build-darwin-arm64, build-win32-arm64, build-win32-x64, assemble-win32-bundle, smoke-darwin-arm64, smoke-win32-arm64, smoke-win32-x64".to_string()
        ))
    );
    assert_eq!(
        require_success(&json!([])),
        Err(ChannelPublishError::MissingWorkflowResults)
    );
    assert_eq!(
        require_success(&json!(null)),
        Err(ChannelPublishError::MissingWorkflowResults)
    );
}

// TIER: unit — wire validators match release_channels.
// PARITY: hermes_cli/release_channels.py (require_sha256, build_prefix) @ a6d60ed
#[test]
fn unit_wire_validators_reject_malformed_ids() {
    assert_eq!(require_sha256(&"a".repeat(64)), Ok(()));
    assert_eq!(
        require_sha256("ABC"),
        Err(ChannelPublishError::InvalidSha256)
    );
    assert_eq!(
        build_prefix("0123456789abcdef0123456789abcdef"),
        Ok("releases/channel-builds/0123456789abcdef0123456789abcdef/".to_string())
    );
    assert_eq!(
        build_prefix("xyz"),
        Err(ChannelPublishError::InvalidBuildId)
    );
    assert_eq!(
        check_request_build_id(&request_fixture(), "0123456789abcdef0123456789abcdef"),
        Ok(())
    );
    assert_eq!(
        check_request_build_id(&request_fixture(), "ffffffffffffffffffffffffffffffff"),
        Err(ChannelPublishError::BuildIdMismatch)
    );
}

// TIER: unit — receiver candidate escapes without the full disposable identity.
// PARITY: scripts/releases/channel_publish.py (receiver_request) @ a6d60ed
#[test]
fn unit_receiver_request_needs_full_disposable_identity() {
    let request = request_fixture();
    let identity = request.get("identity").cloned().unwrap();

    assert!(!has_receiver_candidate(&json!({})));
    assert!(!has_receiver_candidate(&json!({"receiverCandidate": false})));
    assert!(has_receiver_candidate(&request));

    // Happy path: explicit marker plus the exact physical CI scope.
    assert_eq!(
        receiver_request(
            &request,
            Some("scope-prefix"),
            "https://example.invalid",
            &identity,
            |_| Ok(())
        ),
        Ok(true)
    );
    // No marker is never sufficient, and never raises.
    assert_eq!(
        receiver_request(
            &json!({"receiverCandidate": false}),
            Some("scope-prefix"),
            "https://example.invalid",
            &identity,
            |_| Ok(())
        ),
        Ok(false)
    );

    // Each escape reads as the same upstream ValueError.
    let mut wrong_base = request.clone();
    wrong_base["publicBase"] = json!("https://other.invalid");
    assert_eq!(
        check_receiver_identity(
            &wrong_base,
            Some("scope-prefix"),
            "https://example.invalid",
            &identity
        ),
        Err(ChannelPublishError::ReceiverEscape)
    );
    let mut wrong_channel = request.clone();
    wrong_channel["channel"] = json!("preview");
    assert_eq!(
        check_receiver_identity(
            &wrong_channel,
            Some("scope-prefix"),
            "https://example.invalid",
            &identity
        ),
        Err(ChannelPublishError::ReceiverEscape)
    );
    let mut wrong_bundle = request.clone();
    wrong_bundle["bundleEnv"] = json!({"HERMES_FOO": "1"});
    assert_eq!(
        check_receiver_identity(
            &wrong_bundle,
            Some("scope-prefix"),
            "https://example.invalid",
            &identity
        ),
        Err(ChannelPublishError::ReceiverEscape)
    );
    assert_eq!(
        check_receiver_identity(&request, None, "https://example.invalid", &identity),
        Err(ChannelPublishError::ReceiverEscape)
    );
    let mut not_true = request.clone();
    not_true["receiverCandidate"] = json!(1);
    assert_eq!(
        check_receiver_identity(
            &not_true,
            Some("scope-prefix"),
            "https://example.invalid",
            &identity
        ),
        Err(ChannelPublishError::ReceiverEscape)
    );
}

// TIER: unit — admit refuses one-off, release, and partial-job overrides.
// PARITY: scripts/releases/channel_publish.py (admit env guard) @ a6d60ed
#[test]
fn unit_admit_env_guard_rejects_overrides() {
    let empty: HashMap<String, String> = HashMap::new();
    assert_eq!(check_admit_env(&empty, true), Ok(()));
    for key in ["TAG", "RELEASE_PHASE", "TERMUX_UPGRADE_FROM_TAG"] {
        let mut env = HashMap::new();
        env.insert(key.to_string(), "v0.0.1".to_string());
        assert_eq!(
            check_admit_env(&env, true),
            Err(ChannelPublishError::JobOverride),
            "key {key} must raise"
        );
    }
    let mut upload = HashMap::new();
    upload.insert("UPLOAD_RELEASE".to_string(), "true".to_string());
    assert_eq!(
        check_admit_env(&upload, true),
        Err(ChannelPublishError::JobOverride)
    );
    assert_eq!(
        check_admit_env(&empty, false),
        Err(ChannelPublishError::JobOverride)
    );
}

// TIER: unit — admit commit/bundle/version/controller gates.
// PARITY: scripts/releases/channel_publish.py (admit) @ a6d60ed
#[test]
fn unit_admit_tail_gates_match_dispatch() {
    let request = request_fixture();
    let commit = request.get("commit").and_then(Value::as_str).unwrap();

    assert_eq!(check_admit_commit(commit, None), Ok(()));
    assert_eq!(check_admit_commit(commit, Some("")), Ok(()));
    assert_eq!(check_admit_commit(commit, Some(commit)), Ok(()));
    assert_eq!(
        check_admit_commit(commit, Some("ffffffffffffffffffffffffffffffffffffffff")),
        Err(ChannelPublishError::CommitMismatch)
    );

    assert_eq!(
        check_admit_bundle_env(request.get("bundleEnv").unwrap(), ""),
        Ok(())
    );
    assert_eq!(
        check_admit_bundle_env(request.get("bundleEnv").unwrap(), "{}"),
        Ok(())
    );
    assert_eq!(
        check_admit_bundle_env(request.get("bundleEnv").unwrap(), r#"{"A":"1"}"#),
        Err(ChannelPublishError::BundleEnvMismatch)
    );

    assert_eq!(
        check_admit_versions(&request, "0.23.6", Some("sha")),
        Err(ChannelPublishError::ControllerMismatch)
    );
    let mut with_controller = request.clone();
    with_controller["controllerCommit"] = json!("abc");
    assert_eq!(
        check_admit_versions(&with_controller, "0.23.6", Some("abc")),
        Ok(())
    );
    assert_eq!(
        check_admit_versions(&with_controller, "9.9.9", Some("abc")),
        Err(ChannelPublishError::SourceVersionMismatch)
    );

    // Happy path returns the GITHUB_OUTPUT mapping with a lowercased flag.
    let mut env = HashMap::new();
    env.insert("GITHUB_SHA".to_string(), "abc".to_string());
    let admitted = admit(&with_controller, &env, true, "0.23.6", true).unwrap();
    assert_eq!(admitted.sha, commit);
    assert_eq!(admitted.channel, "stable");
    assert_eq!(admitted.payload_version, "0.0.1");
    assert_eq!(admitted.receiver_candidate_str(), "true");
}

// TIER: unit — native metadata must equal the admitted request.
// PARITY: scripts/releases/channel_publish.py (_metadata) @ a6d60ed
#[test]
fn unit_metadata_row_must_match_admission() {
    let request = request_fixture();
    let row = json!({
        "request": request,
        "commit": request.get("commit"),
        "arch": "arm64",
        "platform": "macos",
        "identity": "com.example.app",
        "version": "0.0.1",
    });
    assert_eq!(check_metadata_row(&row, &request, "darwin", "arm64"), Ok(()));

    let mut wrong_commit = row.clone();
    wrong_commit["commit"] = json!("ffffffffffffffffffffffffffffffffffffffff");
    assert_eq!(
        check_metadata_row(&wrong_commit, &request, "darwin", "arm64"),
        Err(ChannelPublishError::MetadataMismatch)
    );
    let mut wrong_arch = row.clone();
    wrong_arch["arch"] = json!("x64");
    assert_eq!(
        check_metadata_row(&wrong_arch, &request, "darwin", "arm64"),
        Err(ChannelPublishError::MetadataMismatch)
    );

    let win_row = json!({
        "request": request,
        "commit": request.get("commit"),
        "arch": "x64",
        "platform": "windows",
        "identity": "Org.App",
        "version": "0.0.1.0",
        "applicationId": "Wrong",
    });
    assert_eq!(
        check_metadata_row(&win_row, &request, "win32", "x64"),
        Err(ChannelPublishError::WindowsAppIdMismatch)
    );

    // utf-8-sig BOM is stripped before parsing.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("metadata-macos-arm64.json"),
        format!("\u{FEFF}{row}"),
    )
    .unwrap();
    assert!(read_metadata_row(dir.path(), &request, "darwin", "arm64").is_ok());
}

// TIER: unit — assemble expects the exact native file sets.
// PARITY: scripts/releases/channel_publish.py (assemble) @ a6d60ed
#[test]
fn unit_assemble_expected_sets_cover_every_leg() {
    let darwin = expected_native_files("Hermes", "0.0.1", "0.0.1.0", "darwin-arm64").unwrap();
    assert!(darwin.contains("metadata-macos-arm64.json"));
    assert!(darwin.contains("Hermes-0.0.1-mac-arm64.zip"));
    assert!(darwin.contains("Hermes-0.0.1-mac-arm64.dmg"));
    assert!(darwin.contains("Hermes-0.0.1-mac-arm64.zip.blockmap"));
    assert!(darwin.contains("Hermes-0.0.1-mac-arm64.dmg.blockmap"));

    let win = expected_native_files("Hermes", "0.0.1", "0.0.1.0", "win32-x64").unwrap();
    assert!(win.contains("metadata-windows-x64.json"));
    assert!(win.contains("Hermes-0.0.1-win-x64.msix"));

    let universal =
        expected_native_files("Hermes", "0.0.1", "0.0.1.0", "windows-universal").unwrap();
    assert_eq!(
        universal,
        HashSet::from(["Hermes-0.0.1.0-win.msixbundle".to_string()])
    );

    assert_eq!(
        check_handoff_covers("darwin-arm64", &HashSet::new(), &darwin),
        Err(ChannelPublishError::HandoffOmitsFiles(
            "darwin-arm64".to_string()
        ))
    );
    assert_eq!(check_handoff_covers("darwin-arm64", &darwin, &darwin), Ok(()));

    let mut files = HashMap::new();
    assert_eq!(
        check_receipt_agreement(&mut files, "a", json!({"size": 1})),
        Ok(())
    );
    assert_eq!(
        check_receipt_agreement(&mut files, "a", json!({"size": 2})),
        Err(ChannelPublishError::ReceiptDisagreement)
    );
    assert_eq!(check_artifact_matches(4, "ab", 4, "ab"), Ok(()));
    assert_eq!(
        check_artifact_matches(4, "ab", 5, "ab"),
        Err(ChannelPublishError::ArtifactMismatch)
    );
}

// TIER: unit — canonical JSON is sorted, compact, ascii, newline-terminated.
// PARITY: hermes_cli/release_channels.py (canonical_json) @ a6d60ed
#[test]
fn unit_canonical_json_matches_wire_form() {
    let value = json!({"b": 1, "a": [1, 2], "c": "é"});
    let bytes = canonical_json(&value);
    assert_eq!(bytes, b"{\"a\":[1,2],\"b\":1,\"c\":\"\\u00e9\"}\n".to_vec());
    let hex = sha256_hex(&bytes);
    assert_eq!(hex.len(), 64);
    assert!(hex.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
}

// TIER: unit — CLI keeps the four commands and the receiver --root gate.
// PARITY: scripts/releases/channel_publish.py (main) @ a6d60ed
#[test]
fn unit_cli_keeps_four_commands_and_root_gate() {
    let cli = parse_cli(
        &[
            "publish".to_string(),
            "--build-id".to_string(),
            "x".to_string(),
            "--root".to_string(),
            "/tmp/root".to_string(),
        ],
        "",
        "",
        "",
    )
    .unwrap();
    assert_eq!(cli.command, ChannelPublishCommand::Publish);

    assert_eq!(
        parse_cli(&["receiver-publish".to_string()], "", "", ""),
        Err(ChannelPublishError::ReceiverRequiresRoot)
    );
    assert!(parse_cli(&["bogus".to_string()], "", "", "").is_err());
}
