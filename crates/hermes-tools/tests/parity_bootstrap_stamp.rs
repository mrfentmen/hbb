//! Parity oracles for `scripts/verify-bootstrap-version-stamp.py` @ a6d60ed.
//!
//! Upstream: `tests/scripts/test_verify_bootstrap_version_stamp.py` (115 LOC).
//! The bootstrap installers stamp `.hermes-bootstrap-complete` with the
//! commit/branch they pinned; the script reads the stamp back and
//! cross-checks it against the installed checkout. Tests build a real temp
//! git repo, write stamps by hand, and verify the honest and lying cases.
//!
//! Tier: mock/unit (live git binary in temporary repos; no mocks).
//! This port mirrors all 13 upstream parametrize rows through the library
//! entry point [`verify_stamp`](hermes_tools::bootstrap_stamp::verify_stamp):
//! honest stamps verify (including a null `baseVersion` checkout and the
//! `--no-source-stamp` lane), every lying stamp fails with the upstream
//! `FAIL:` substring.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use hermes_tools::bootstrap_stamp::verify_stamp;

fn git(repo: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(repo)
        .env("HOME", repo)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?} failed");
}

fn head_of(repo: &Path) -> String {
    let out = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(repo)
        .output()
        .expect("git rev-parse runs");
    assert!(out.status.success());
    String::from_utf8(out.stdout).expect("utf8").trim().to_string()
}

/// Mirror of the upstream `_install_repo` fixture: a minimal "installed
/// checkout" (git repo plus the source identity stamp).
fn install_repo(tmp: &tempfile::TempDir) -> PathBuf {
    let repo = tmp.path().join("install");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "ci@example.com"]);
    git(&repo, &["config", "user.name", "ci"]);
    let cli = repo.join("hermes_cli");
    fs::create_dir_all(&cli).unwrap();
    fs::write(cli.join("__init__.py"), "\"\"\"Hermes CLI.\"\"\"\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "seed"]);
    let head = head_of(&repo);
    fs::write(
        repo.join("install-stamp.json"),
        serde_json::json!({
            "schemaVersion": 2,
            "commit": head,
            "baseVersion": "0.1.2",
            "updateMechanism": "self",
        })
        .to_string(),
    )
    .unwrap();
    repo
}

fn stamp_path(repo: &Path) -> PathBuf {
    repo.join(".hermes-bootstrap-complete")
}

fn honest_stamp(head: &str) -> serde_json::Value {
    serde_json::json!({
        "schemaVersion": 1,
        "pinnedCommit": head,
        "pinnedBranch": "main",
        "completedAt": "2026-08-30T12:00:00.000Z",
    })
}

fn write_stamp(repo: &Path, stamp: &serde_json::Value) {
    fs::write(stamp_path(repo), serde_json::to_string(stamp).unwrap()).unwrap();
}

fn assert_fails_with(errors: &[String], needle: &str) {
    assert!(!errors.is_empty(), "expected failure, got success");
    assert!(
        errors.iter().any(|e| e.contains(needle)),
        "expected {needle:?} in {errors:?}"
    );
}

#[test]
fn honest_stamp_verifies() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = install_repo(&tmp);
    let head = head_of(&repo);
    write_stamp(&repo, &honest_stamp(&head));
    let errors = verify_stamp(
        &stamp_path(&repo),
        &repo,
        Some(head.as_str()),
        Some("main"),
        true,
    );
    assert!(errors.is_empty(), "honest stamp failed: {errors:?}");
}

#[test]
fn lying_commit_reports_installed_head() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = install_repo(&tmp);
    let head = head_of(&repo);
    let mut stamp = honest_stamp(&head);
    stamp["pinnedCommit"] = serde_json::Value::String("a".repeat(40));
    write_stamp(&repo, &stamp);
    let errors = verify_stamp(&stamp_path(&repo), &repo, None, None, true);
    assert_fails_with(&errors, "installed HEAD");
}

#[test]
fn expect_commit_mismatch_reports_expected() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = install_repo(&tmp);
    let head = head_of(&repo);
    write_stamp(&repo, &honest_stamp(&head));
    let expected = "b".repeat(40);
    let errors = verify_stamp(
        &stamp_path(&repo),
        &repo,
        Some(expected.as_str()),
        None,
        true,
    );
    assert_fails_with(&errors, "expected");
}

#[test]
fn expect_branch_mismatch_reports_pinned_branch() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = install_repo(&tmp);
    let head = head_of(&repo);
    write_stamp(&repo, &honest_stamp(&head));
    let errors = verify_stamp(&stamp_path(&repo), &repo, None, Some("release"), true);
    assert_fails_with(&errors, "pinnedBranch");
}

#[test]
fn schema_version_mismatch_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = install_repo(&tmp);
    let head = head_of(&repo);
    let mut stamp = honest_stamp(&head);
    stamp["schemaVersion"] = serde_json::json!(2);
    write_stamp(&repo, &stamp);
    let errors = verify_stamp(&stamp_path(&repo), &repo, None, None, true);
    assert_fails_with(&errors, "schemaVersion");
}

#[test]
fn short_commit_rejected_as_not_40_char() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = install_repo(&tmp);
    let head = head_of(&repo);
    let mut stamp = honest_stamp(&head);
    stamp["pinnedCommit"] = serde_json::Value::String("deadbeef".to_string());
    write_stamp(&repo, &stamp);
    let errors = verify_stamp(&stamp_path(&repo), &repo, None, None, true);
    assert_fails_with(&errors, "40-char");
}

#[test]
fn unparsable_completed_at_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = install_repo(&tmp);
    let head = head_of(&repo);
    let mut stamp = honest_stamp(&head);
    stamp["completedAt"] = serde_json::Value::String("not-a-time".to_string());
    write_stamp(&repo, &stamp);
    let errors = verify_stamp(&stamp_path(&repo), &repo, None, None, true);
    assert_fails_with(&errors, "ISO-8601");
}

#[test]
fn non_utc_completed_at_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = install_repo(&tmp);
    let head = head_of(&repo);
    let mut stamp = honest_stamp(&head);
    stamp["completedAt"] = serde_json::Value::String("2026-08-30T12:00:00+01:00".to_string());
    write_stamp(&repo, &stamp);
    let errors = verify_stamp(&stamp_path(&repo), &repo, None, None, true);
    assert_fails_with(&errors, "not UTC");
}

#[test]
fn missing_stamp_file_reports_cannot_read() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = install_repo(&tmp);
    // No stamp file written, mirroring upstream `{"missing": "stamp"}`.
    let errors = verify_stamp(&stamp_path(&repo), &repo, None, None, true);
    assert_fails_with(&errors, "cannot read stamp");
}

#[test]
fn missing_install_stamp_reports_no_source_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = install_repo(&tmp);
    let head = head_of(&repo);
    write_stamp(&repo, &honest_stamp(&head));
    fs::remove_file(repo.join("install-stamp.json")).unwrap();
    let errors = verify_stamp(&stamp_path(&repo), &repo, None, None, true);
    assert_fails_with(&errors, "no source identity stamp");
}

#[test]
fn canonical_commit_mismatch_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = install_repo(&tmp);
    let head = head_of(&repo);
    write_stamp(&repo, &honest_stamp(&head));
    let mut canonical: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.join("install-stamp.json")).unwrap(),
    )
    .unwrap();
    canonical["commit"] = serde_json::Value::String("c".repeat(40));
    fs::write(
        repo.join("install-stamp.json"),
        serde_json::to_string(&canonical).unwrap(),
    )
    .unwrap();
    let errors = verify_stamp(&stamp_path(&repo), &repo, None, None, true);
    assert_fails_with(&errors, "canonical");
}

#[test]
fn null_base_version_checkout_still_verifies() {
    // A checkout with no reachable release tag honestly stamps a null base.
    let tmp = tempfile::tempdir().unwrap();
    let repo = install_repo(&tmp);
    let head = head_of(&repo);
    write_stamp(&repo, &honest_stamp(&head));
    let mut canonical: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.join("install-stamp.json")).unwrap(),
    )
    .unwrap();
    canonical["baseVersion"] = serde_json::Value::Null;
    fs::write(
        repo.join("install-stamp.json"),
        serde_json::to_string(&canonical).unwrap(),
    )
    .unwrap();
    let errors = verify_stamp(
        &stamp_path(&repo),
        &repo,
        Some(head.as_str()),
        Some("main"),
        true,
    );
    assert!(errors.is_empty(), "null baseVersion failed: {errors:?}");
}

#[test]
fn no_source_stamp_flag_skips_products_check() {
    // The protocol lane never runs the products stage that writes the stamp.
    let tmp = tempfile::tempdir().unwrap();
    let repo = install_repo(&tmp);
    let head = head_of(&repo);
    write_stamp(&repo, &honest_stamp(&head));
    fs::remove_file(repo.join("install-stamp.json")).unwrap();
    let errors = verify_stamp(&stamp_path(&repo), &repo, None, None, false);
    assert!(errors.is_empty(), "no-source-stamp run failed: {errors:?}");
}
