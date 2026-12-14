//! Parity oracles for `releases_pick_tags`.
//!
//! Mirrors upstream `tests/scripts/test_release_tag_sampling.py` @ `a6d60ed`
//! plus the filter/sampler contract in `scripts/releases/pick_tags.py`.
//!
//! The git-backed cases build real temp repos with the real `git` binary —
//! the same fixture shape upstream uses — never a stubbed git layer.

use hermes_tools::releases_pick_tags::{
    is_release_tag, parse_ls_remote_tags, pick_tags, sample_ordered, PickTagsError,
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

fn git_env(repo: &Path, args: &[&str], date: &str) {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_DATE", date)
        .output()
        .expect("git must run");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Upstream fixture: origin carrying three release tags created in
/// CalVer-then-SemVer order, so the names sort the other way round.
/// `v0.27.0` is annotated to cover both tag object kinds.
fn seed_origin(root: &Path) -> std::path::PathBuf {
    let origin = root.join("origin.git");
    let seed = root.join("seed");
    git(root, &["init", "--bare", "-b", "main", origin.to_str().unwrap()]);
    git(root, &["init", "-b", "main", seed.to_str().unwrap()]);
    git(&seed, &["config", "user.name", "fixture"]);
    git(
        &seed,
        &["config", "user.email", "fixture@example.invalid"],
    );
    for (index, tag) in ["v2026.7.20", "v0.27.0", "v0.28.0"]
        .into_iter()
        .enumerate()
    {
        let date = format!("2026-08-{:02}T00:00:00Z", index + 1);
        git_env(&seed, &["commit", "--allow-empty", "-m", tag], &date);
        if index == 1 {
            git_env(&seed, &["tag", "-a", "-m", "annotated", tag], &date);
        } else {
            git_env(&seed, &["tag", tag], &date);
        }
    }
    let origin_str = origin.to_str().unwrap();
    git(&seed, &["push", origin_str, "main", "refs/tags/*:refs/tags/*"]);
    origin
}

// ── is_release_tag ───────────────────────────────────────────────────

#[test]
fn accepts_three_and_four_part_release_tags() {
    assert!(is_release_tag("v2026.7.20"));
    assert!(is_release_tag("v0.27.0"));
    assert!(is_release_tag("v1.2.3.4"));
}

#[test]
fn rejects_claims_namespaces_and_bad_shapes() {
    assert!(!is_release_tag("v1.4.0-rc"));
    assert!(!is_release_tag("canary.20260101T000000Z-v1.4.0"));
    assert!(!is_release_tag("v0.27.0^{}"));
    assert!(!is_release_tag("v1.4"));
    assert!(!is_release_tag("v1.4.0.1.2"));
    assert!(!is_release_tag("1.4.0"));
    assert!(!is_release_tag(""));
}

// ── parse_ls_remote_tags ─────────────────────────────────────────────

#[test]
fn parse_keeps_release_shape_and_drops_excluded() {
    let raw = "abc\trefs/tags/v2026.7.20\n\
               def\trefs/tags/v0.27.0^{}\n\
               ghi\trefs/tags/canary.1\n\
               jkl\trefs/tags/v0.28.0\n";
    assert_eq!(
        parse_ls_remote_tags(raw, "v0.28.0"),
        vec!["v2026.7.20".to_string()]
    );
}

#[test]
fn parse_empty_stays_empty() {
    assert!(parse_ls_remote_tags("", "").is_empty());
}

// ── sample_ordered ───────────────────────────────────────────────────

#[test]
fn sample_returns_all_when_fewer_than_count() {
    let ordered: Vec<String> = ["a", "b"].iter().map(|s| s.to_string()).collect();
    assert_eq!(sample_ordered(&ordered, 3), ordered);
}

#[test]
fn sample_single_returns_newest() {
    let ordered: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
    assert_eq!(sample_ordered(&ordered, 1), vec!["c".to_string()]);
}

#[test]
fn sample_spreads_evenly_with_endpoints() {
    let ordered: Vec<String> = (0..5).map(|i| format!("t{i}")).collect();
    assert_eq!(
        sample_ordered(&ordered, 3),
        vec!["t0".to_string(), "t2".to_string(), "t4".to_string()]
    );
}

// ── count validation ─────────────────────────────────────────────────

#[test]
fn rejects_count_outside_one_to_ten() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(
        pick_tags(dir.path(), 0, ""),
        Err(PickTagsError::InvalidCount)
    );
    assert_eq!(
        pick_tags(dir.path(), 11, ""),
        Err(PickTagsError::InvalidCount)
    );
}

// ── git-backed sampling (upstream mirror) ────────────────────────────

#[test]
fn sampling_reads_origin_not_local_tags() {
    let root = tempfile::tempdir().expect("tempdir");
    let origin = seed_origin(root.path());
    let origin_str = origin.to_str().unwrap();
    let with_tags = root.path().join("with-tags");
    let tagless = root.path().join("tagless");
    git(
        root.path(),
        &[
            "clone",
            "--no-local",
            origin_str,
            with_tags.to_str().unwrap(),
        ],
    );
    git(
        root.path(),
        &[
            "clone",
            "--no-local",
            "--no-tags",
            origin_str,
            tagless.to_str().unwrap(),
        ],
    );
    let expected = vec!["v2026.7.20".to_string(), "v0.27.0".to_string()];
    assert_eq!(pick_tags(&with_tags, 3, "v0.28.0"), Ok(expected.clone()));
    assert_eq!(pick_tags(&tagless, 3, "v0.28.0"), Ok(expected));
    assert_eq!(
        pick_tags(&tagless, 1, "v0.28.0"),
        Ok(vec!["v0.27.0".to_string()])
    );
}
