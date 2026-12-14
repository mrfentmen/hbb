//! Parity oracles for `scripts/write_install_stamp.py` @ a6d60ed.
//!
//! Upstream: `tests/scripts/test_write_install_stamp.py` (107 LOC) and the
//! unstamped-tree case in `tests/scripts/test_install_stamp_distance.py`.
//! The CLI-subprocess halves of the upstream tests are not reproduced here:
//! this crate ports `build_stamp` / `write_stamp`, not the `argparse`
//! `main()`. Every assertion below pins a message or stamp field the
//! upstream test checks through the CLI.

use std::path::Path;

use hermes_tools::write_install_stamp::{
    build_stamp_with_env, is_canary_tag, is_commit_tag, require_commit,
    require_commit_tag_pairing, summary_line, write_stamp_with_env, StampEnv, StampOptions,
    FALLBACK_COMMIT, STAMP_SCHEMA_VERSION,
};
use serde_json::Value;
use tempfile::TempDir;

fn repo_dir() -> TempDir {
    TempDir::new().expect("temp dir")
}

fn env_with(variant: &str, tag: Option<&str>) -> StampEnv {
    StampEnv {
        github_sha: None,
        github_ref_name: None,
        github_head_ref: None,
        build_commit: None,
        payload_tag: tag.map(str::to_string),
        desktop_variant: variant.to_string(),
    }
}

fn committed_options(mechanism: &str, distribution: Option<&str>) -> StampOptions {
    let mut options = StampOptions::new(mechanism);
    options.commit = Some("d".repeat(40));
    options.source = Some("ci".to_string());
    options.base_version = Some("0.18.0".to_string());
    options.distance = Some(0);
    options.dirty = Some(false);
    options.distribution = distribution.map(str::to_string);
    options
}

fn str_field(stamp: &Value, key: &str) -> String {
    stamp
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
    }

// test_cli_stamp_roundtrip, cases 1-2: bootstrap carries no tag.
#[test]
fn bootstrap_stamp_has_no_tag() {
    for variant in ["", "bootstrap"] {
        let dir = repo_dir();
        let env = env_with(variant, Some("v0.18.0"));
        let stamp = build_stamp_with_env(
            &committed_options("self", None),
            &env,
            dir.path(),
        )
        .expect("bootstrap stamp builds");
        assert_eq!(stamp.get("schemaVersion"), Some(&Value::from(STAMP_SCHEMA_VERSION)));
        assert_eq!(str_field(&stamp, "source"), "ci");
        assert!(stamp.get("distribution").is_some_and(Value::is_null));
        assert_eq!(str_field(&stamp, "updateMechanism"), "self");
        assert_eq!(str_field(&stamp, "payload"), "bootstrap");
        assert!(stamp.get("tag").is_some_and(Value::is_null));
        assert_eq!(str_field(&stamp, "commit"), "d".repeat(40));
        assert_eq!(str_field(&stamp, "baseVersion"), "0.18.0");
        assert_eq!(str_field(&stamp, "displayVersion"), "0.18.0");
    }
}

// test_cli_stamp_roundtrip, case 3: docker distribution still bootstraps.
#[test]
fn docker_distribution_stamp_stays_bootstrap() {
    let dir = repo_dir();
    let env = env_with("bootstrap", Some("v0.18.0"));
    let stamp = build_stamp_with_env(
        &committed_options("external", Some("docker")),
        &env,
        dir.path(),
    )
    .expect("docker stamp builds");
    assert_eq!(str_field(&stamp, "distribution"), "docker");
    assert_eq!(str_field(&stamp, "payload"), "bootstrap");
    assert!(stamp.get("tag").is_some_and(Value::is_null));
    assert_eq!(str_field(&stamp, "updateMechanism"), "external");
}

// test_cli_stamp_roundtrip, cases 4-7: bundled payload keeps its tag.
#[test]
fn bundled_stamp_keeps_tag_and_mechanism() {
    for mechanism in [
        "electron-updater",
        "app-installer",
        "microsoft-store",
        "external",
    ] {
        let dir = repo_dir();
        let env = env_with("bundled", Some("v0.18.0"));
        let stamp = build_stamp_with_env(
            &committed_options(mechanism, Some("desktop-app")),
            &env,
            dir.path(),
        )
        .unwrap_or_else(|error| panic!("bundled stamp builds for {mechanism}: {error}"));
        assert_eq!(str_field(&stamp, "payload"), "bundled");
        assert_eq!(str_field(&stamp, "tag"), "v0.18.0");
        assert_eq!(str_field(&stamp, "updateMechanism"), mechanism);
        assert_eq!(str_field(&stamp, "distribution"), "desktop-app");
        assert_eq!(str_field(&stamp, "commit"), "d".repeat(40));
        assert_eq!(str_field(&stamp, "baseVersion"), "0.18.0");
        assert_eq!(str_field(&stamp, "displayVersion"), "0.18.0");
    }
}

// test_cli_stamp_roundtrip, case 8: runtime payload for the Termux .deb.
#[test]
fn runtime_stamp_keeps_tag() {
    let dir = repo_dir();
    let env = env_with("runtime", Some("v0.18.0"));
    let stamp = build_stamp_with_env(
        &committed_options("external", Some("apt-termux")),
        &env,
        dir.path(),
    )
    .expect("runtime stamp builds");
    assert_eq!(str_field(&stamp, "payload"), "runtime");
    assert_eq!(str_field(&stamp, "tag"), "v0.18.0");
}

// test_missing_or_invalid_mechanism_cannot_emit_stamp.
#[test]
fn invalid_mechanism_is_rejected_with_expected_text() {
    for mechanism in ["", "carrier-pigeon"] {
        let dir = repo_dir();
        let mut options = StampOptions::new(mechanism);
        options.commit = Some("a".repeat(40));
        let error = build_stamp_with_env(&options, &StampEnv::empty(), dir.path())
            .expect_err("mechanism must be rejected");
        assert!(
            error.to_string().contains("invalid --update-mechanism"),
            "unexpected message: {error}"
        );
        // No stamp file is written on this path.
        let out = dir.path().join("install-stamp.json");
        assert!(!out.exists());
    }
}

// test_missing_or_invalid_mechanism_cannot_emit_stamp, direct raise half.
#[test]
fn build_stamp_rejects_invalid_mechanism_directly() {
    let dir = repo_dir();
    let options = StampOptions::new("");
    let error = build_stamp_with_env(&options, &StampEnv::empty(), dir.path())
        .expect_err("empty mechanism rejected");
    assert!(error.to_string().contains("invalid --update-mechanism"));
}

// test_invalid_variant_cannot_emit_stamp.
#[test]
fn invalid_variant_or_missing_tag_is_rejected() {
    for (variant, tag, error_part) in [
        ("bundled", "", "HERMES_PAYLOAD_TAG"),
        ("light", "", "HERMES_PAYLOAD_TAG"),
        ("chonky", "v0.18.0", "unknown HERMES_DESKTOP_VARIANT"),
    ] {
        let dir = repo_dir();
        let env = env_with(variant, if tag.is_empty() { None } else { Some(tag) });
        let mut options = StampOptions::new("self");
        options.commit = Some("d".repeat(40));
        options.base_version = Some("0.18.0".to_string());
        options.dirty = Some(false);
        let error = build_stamp_with_env(&options, &env, dir.path())
            .expect_err(&format!("variant {variant} must fail"));
        assert!(
            error.to_string().contains(error_part),
            "variant {variant}: unexpected message: {error}"
        );
    }
}

// test_packaged_identity_never_falls_back_to_project_metadata, first half:
// a tagless docker build records the admitted commit as the whole identity.
#[test]
fn tagless_commit_becomes_git_display_version() {
    let dir = repo_dir();
    let out = dir.path().join("install-stamp.json");
    let mut options = StampOptions::new("external");
    options.commit = Some("d".repeat(40));
    options.source = Some("ci".to_string());
    options.dirty = Some(false);
    let stamp = write_stamp_with_env(&out, &options, &StampEnv::empty(), dir.path())
        .expect("tagless stamp writes");
    assert_eq!(str_field(&stamp, "commit"), "d".repeat(40));
    assert!(stamp.get("baseVersion").is_some_and(Value::is_null));
    assert_eq!(str_field(&stamp, "displayVersion"), "git.ddddddd");
    let reread: Value =
        serde_json::from_str(&std::fs::read_to_string(&out).expect("stamp file")).expect("json");
    assert_eq!(reread, stamp);
    assert!(summary_line(&out, &stamp).starts_with("[write_install_stamp] wrote "));
}

// test_packaged_identity_never_falls_back_to_project_metadata, second half.
#[test]
fn explicit_base_with_zero_distance_is_verbatim() {
    let dir = repo_dir();
    let mut options = StampOptions::new("external");
    options.commit = Some("d".repeat(40));
    options.source = Some("ci".to_string());
    options.base_version = Some("1.2.3".to_string());
    options.distance = Some(0);
    options.dirty = Some(false);
    let stamp = build_stamp_with_env(&options, &StampEnv::empty(), dir.path())
        .expect("explicit base builds");
    assert_eq!(str_field(&stamp, "baseVersion"), "1.2.3");
    assert_eq!(str_field(&stamp, "displayVersion"), "1.2.3");
}

// test_install_stamp_distance.py: unstamped local trees stay unstamped.
#[test]
fn unstamped_tree_without_base_version_is_refused() {
    let dir = repo_dir();
    let options = StampOptions::new("external");
    let error = build_stamp_with_env(&options, &StampEnv::empty(), dir.path())
        .expect_err("unstamped tree refused");
    assert!(
        error
            .to_string()
            .contains("leave local development trees unstamped"),
        "unexpected message: {error}"
    );
}

// Commit builds cannot select a release tag; a claim tag needs its commit.
#[test]
fn commit_tag_pairing_rules() {
    let build = "e".repeat(40);
    let error = require_commit_tag_pairing(Some(&build), Some("v1.2.3"))
        .expect_err("release tag with commit build refused");
    assert!(error.to_string().contains("cannot also select a release tag"));
    let error =
        require_commit_tag_pairing(None, Some("commit.20260101T000000Z-v1.2.3"))
            .expect_err("claim tag without commit refused");
    assert!(
        error
            .to_string()
            .contains("requires HERMES_BUILD_COMMIT")
    );
    assert!(require_commit_tag_pairing(Some(&build), Some("commit.20260101T000000Z-v1.2.3")).is_ok());
    assert!(require_commit_tag_pairing(None, Some("v1.2.3")).is_ok());
    assert!(require_commit("g".repeat(40).as_str()).is_err());
    assert_eq!(require_commit(build.as_str()).expect("valid sha"), build);
}

// Tag predicates follow update_channel shapes.
#[test]
fn tag_predicates_match_upstream_shapes() {
    assert!(is_canary_tag(Some("canary.20260101T000000Z-v0.18.0")));
    assert!(!is_canary_tag(Some("v0.18.0")));
    assert!(!is_canary_tag(None));
    assert!(is_commit_tag(Some("commit.20260101T000000Z-v1.2.3")));
    assert!(!is_commit_tag(Some("v1.2.3")));
    assert!(!is_commit_tag(None));
}

// No git identity anywhere: the fallback commit stamps with fallback source.
#[test]
fn fallback_commit_when_nothing_resolves() {
    let dir = repo_dir();
    let mut options = StampOptions::new("self");
    options.base_version = Some("9.9.9".to_string());
    options.dirty = Some(false);
    let stamp = build_stamp_with_env(&options, &StampEnv::empty(), dir.path())
        .expect("fallback stamp builds");
    assert_eq!(str_field(&stamp, "commit"), FALLBACK_COMMIT);
    assert_eq!(str_field(&stamp, "source"), "fallback");
    assert!(summary_line(Path::new("out.json"), &stamp).contains("[FALLBACK]"));
}
