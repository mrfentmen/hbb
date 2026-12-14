//! Parity oracles for `releases_distance`.
//!
//! Mirrors upstream `tests/scripts/test_install_stamp_distance.py` @ `a6d60ed`
//! plus the `version_from_tag` contract in `scripts/releases/versioning.py`
//! (via `hermes_cli.update_channel.STABLE_TAG_RE`).
//!
//! The git-backed cases build real temp repos with the real `git` binary —
//! the same fixture shape upstream uses — never a stubbed git layer.

use hermes_tools::releases_distance::{
    dev_version, format_dev_version, highest_release, version_from_tag, DistanceError,
};
use std::path::Path;
use std::process::Command;

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .expect("git must run");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// Upstream fixture: release tag plus a later `-rc` claim tag on the same
/// commit, then two commits of distance.
fn claimed_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let repo = dir.path();
    git(repo, &["init", "--initial-branch=main", "--quiet"]);
    git(repo, &["config", "user.name", "Test"]);
    git(repo, &["config", "user.email", "test@example.test"]);
    std::fs::write(repo.join("README"), "x\n").unwrap();
    git(repo, &["add", "README"]);
    git(repo, &["commit", "--quiet", "-m", "released"]);
    let released = git(repo, &["rev-parse", "HEAD"]);
    git(repo, &["tag", "-a", "v1.4.0", &released, "-m", "release"]);
    git(repo, &["tag", "-a", "v1.4.0-rc", &released, "-m", "claim"]);
    git(repo, &["commit", "--allow-empty", "--quiet", "-m", "one"]);
    git(repo, &["commit", "--allow-empty", "--quiet", "-m", "two"]);
    dir
}

// ── version_from_tag ────────────────────────────────────────────────────

#[test]
fn accepts_a_final_release_tag() {
    assert_eq!(version_from_tag("v1.4.0"), Some("1.4.0".to_string()));
}

#[test]
fn rejects_prerelease_and_build_identities() {
    assert_eq!(version_from_tag("v1.4.0-rc"), None);
    assert_eq!(version_from_tag("canary.20260101T000000Z-v1.4.0"), None);
    assert_eq!(version_from_tag("commit.20260101T000000Z-v1.4.0"), None);
    assert_eq!(version_from_tag("v1.4.0+canary.20260101T000000Z"), None);
}

#[test]
fn rejects_calver_and_non_v_namespaces() {
    assert_eq!(version_from_tag("v2026.9.24"), None);
    assert_eq!(version_from_tag("rc.1-v1.4.0"), None);
    assert_eq!(version_from_tag("1.4.0"), None);
    assert_eq!(version_from_tag(""), None);
}

#[test]
fn rejects_leading_zeros_and_bad_shapes() {
    assert_eq!(version_from_tag("v01.4.0"), None);
    assert_eq!(version_from_tag("v1.04.0"), None);
    assert_eq!(version_from_tag("v1.4"), None);
    assert_eq!(version_from_tag("v1.4.0.1"), None);
}

// ── highest_release ─────────────────────────────────────────────────────

#[test]
fn highest_release_compares_numerically_not_lexicographically() {
    assert_eq!(
        highest_release(["v1.4.0", "v1.10.0", "v1.9.0"]),
        Some("1.10.0".to_string())
    );
}

#[test]
fn highest_release_ignores_non_final_tags() {
    assert_eq!(
        highest_release(["v1.4.0-rc", "v1.3.9"]),
        Some("1.3.9".to_string())
    );
    assert_eq!(highest_release(["v1.4.0-rc"]), None);
    let empty: Vec<&str> = Vec::new();
    assert_eq!(highest_release(empty), None);
}

// ── format_dev_version ──────────────────────────────────────────────────

#[test]
fn zero_distance_returns_the_bare_release() {
    assert_eq!(format_dev_version("1.4.0", 0, "abcdefg"), "1.4.0");
}

#[test]
fn nonzero_distance_appends_count_and_short() {
    assert_eq!(
        format_dev_version("1.4.0", 2, "abcdefg"),
        "1.4.0+2.gabcdefg"
    );
}

// ── dev_version against real git ────────────────────────────────────────

#[test]
fn distance_ignores_the_prerelease_tag_on_the_same_commit() {
    let dir = claimed_repo();
    let short = git(dir.path(), &["rev-parse", "--short=7", "HEAD"]);
    assert_eq!(
        dev_version(dir.path()).expect("dev version"),
        format!("1.4.0+2.g{short}")
    );
}

#[test]
fn distance_is_zero_on_the_release_commit() {
    let dir = claimed_repo();
    git(dir.path(), &["checkout", "--quiet", "v1.4.0"]);
    assert_eq!(dev_version(dir.path()).expect("dev version"), "1.4.0");
}

#[test]
fn no_reachable_release_tag_is_typed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let repo = dir.path();
    git(repo, &["init", "--initial-branch=main", "--quiet"]);
    git(repo, &["config", "user.name", "Test"]);
    git(repo, &["config", "user.email", "test@example.test"]);
    std::fs::write(repo.join("README"), "x\n").unwrap();
    git(repo, &["add", "README"]);
    git(repo, &["commit", "--quiet", "-m", "only"]);
    assert_eq!(
        dev_version(repo).expect_err("must fail"),
        DistanceError::NoReleaseTag
    );
}
