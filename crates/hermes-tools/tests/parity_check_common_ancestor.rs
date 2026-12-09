//! Parity tests for scripts/ci/check_common_ancestor.py @ a6d60ed.
//!
//! The upstream module has no dedicated test file; these tests derive from
//! the module itself (docstring contract, constants, and git behavior):
//! fail a PR with no common ancestor with `origin/main` or a foreign root,
//! fail closed when the head cannot be resolved, publish `history-check`.
//!
//! Tier: mock/unit for the pure decision + JSON shape; live git binary in
//! temporary repos for merge-base / root listing (no mocks).
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use hermes_tools::check_common_ancestor::{
    ARTIFACT, EXPLANATION, FETCH_ATTEMPTS, GIT_TIMEOUT_SECS, HistoryOutcome, REBASE_STEPS,
    action_required, decide, foreign_roots_in, has_commit_in, how_to_fix_block,
    is_unresolvable_request, merge_base_in, publish, requested_sha, status_for, status_line,
};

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

fn git_out(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(repo)
        .env("HOME", repo)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?} failed");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Fresh repo with one commit; `origin/main` faked via update-ref so no
/// network is needed.
fn repo_with_origin_main(tmp: &tempfile::TempDir) -> PathBuf {
    let d = tmp.path().join("repo");
    fs::create_dir_all(&d).unwrap();
    git(&d, &["init", "-q", "-b", "main"]);
    fs::write(d.join("tracked.txt"), "one\n").unwrap();
    git(&d, &["add", "-A"]);
    git(&d, &["commit", "-q", "-m", "init"]);
    let head = git_out(&d, &["rev-parse", "HEAD"]);
    git(&d, &["update-ref", "refs/remotes/origin/main", &head]);
    d
}

#[test]
fn artifact_timeouts_and_attempts_match_upstream() {
    assert_eq!(ARTIFACT, "history-check");
    assert_eq!(GIT_TIMEOUT_SECS, 120);
    assert_eq!(FETCH_ATTEMPTS, 3);
}

#[test]
fn rebase_steps_are_the_upstream_four_lines() {
    assert_eq!(
        REBASE_STEPS.split('\n').collect::<Vec<_>>(),
        vec![
            "git fetch origin main",
            "git checkout -b fix-branch origin/main",
            "# re-apply your changes (cherry-pick, copy files, etc.)",
            "git push -f origin fix-branch",
        ]
    );
}

#[test]
fn explanation_names_causes_pr_25045_and_rebase_fix() {
    assert!(EXPLANATION.starts_with(
        "Your branch's history is disconnected from main.  Common causes:"
    ));
    assert!(EXPLANATION.contains("git checkout --orphan"));
    assert!(EXPLANATION.contains("'.git/' was re-initialized"));
    assert!(EXPLANATION.contains("unrelated repository"));
    assert!(EXPLANATION.contains("parent-less root commit"));
    assert!(EXPLANATION.contains("PR #25045"));
    assert!(EXPLANATION.contains("~1500"));
    for line in REBASE_STEPS.split('\n') {
        assert!(
            EXPLANATION.contains(&format!("  {line}")),
            "missing indented step: {line}"
        );
    }
    assert!(EXPLANATION.ends_with("  git push -f origin fix-branch"));
}

#[test]
fn how_to_fix_block_wraps_rebase_steps_in_fences() {
    assert_eq!(
        how_to_fix_block(),
        format!("Rebase your changes onto current main:\n```\n{REBASE_STEPS}\n```\n")
    );
}

#[test]
fn requested_sha_defaults_trims_and_rejects() {
    assert_eq!(requested_sha(None), "HEAD");
    assert_eq!(requested_sha(Some("  abc123  ")), "abc123");
    assert_eq!(requested_sha(Some("HEAD")), "HEAD");
    assert!(is_unresolvable_request(""));
    assert!(is_unresolvable_request("   "));
    assert!(is_unresolvable_request("-bad"));
    assert!(is_unresolvable_request("  -bad"));
    assert!(!is_unresolvable_request("HEAD"));
    assert!(!is_unresolvable_request("abc123"));
    // Whitespace-only trims to empty, so it fails closed like upstream.
    assert!(is_unresolvable_request(&requested_sha(Some("   "))));
    assert!(is_unresolvable_request(&requested_sha(Some(""))));
    assert!(is_unresolvable_request(&requested_sha(Some("-oops"))));
}

#[test]
fn action_required_shape_matches_review_status() {
    let status = action_required("unrelated histories", "T", "S", "how", Some("D"));
    let entry = &status[0];
    assert_eq!(entry["source"], "unrelated histories");
    let result = &entry["results"][0];
    assert_eq!(result["kind"], "action_required");
    assert_eq!(result["title"], "T");
    assert_eq!(result["summary"], "S");
    assert_eq!(result["detail"], "D");
    assert_eq!(result["how_to_fix"], "how");

    let without = action_required("s", "t", "u", "h", None);
    assert!(without[0]["results"][0].get("detail").is_none());

    // Upstream `_fail` passes "" (not None), so detail stays present.
    let empty = action_required("unrelated histories", "T", "S", "how", Some(""));
    assert_eq!(empty[0]["results"][0]["detail"], "");
}

#[test]
fn status_line_is_compact_review_status_json() {
    let status = action_required("s", "t", "u", "h", Some("d"));
    let line = status_line(&status);
    assert!(line.starts_with("review_status="));
    assert!(line.ends_with('\n'));
    let raw = line["review_status=".len()..].trim();
    // Compact separators: no ", " like the non-compact merge path.
    assert!(!raw.contains(", "));
    let parsed: serde_json::Value = serde_json::from_str(raw).unwrap();
    assert_eq!(parsed, status);
}

#[test]
fn publish_writes_github_output_and_artifact_file() {
    let tmp = tempfile::tempdir().unwrap();
    let output = tmp.path().join("github_output");
    let runner = tmp.path().join("runner");
    // SAFETY: only this test touches these vars; restored below.
    let old_output = std::env::var("GITHUB_OUTPUT").ok();
    let old_runner = std::env::var("RUNNER_TEMP").ok();
    std::env::set_var("GITHUB_OUTPUT", &output);
    std::env::set_var("RUNNER_TEMP", &runner);
    let status = action_required("s", "t", "u", "h", Some("d"));
    publish(&status, Some(ARTIFACT)).unwrap();
    let line = status_line(&status);
    assert_eq!(fs::read_to_string(&output).unwrap(), line);
    let artifact_file = runner
        .join("review-status")
        .join(ARTIFACT)
        .join("review-status.json");
    assert_eq!(fs::read_to_string(artifact_file).unwrap(), line);
    match old_output {
        Some(v) => std::env::set_var("GITHUB_OUTPUT", v),
        None => std::env::remove_var("GITHUB_OUTPUT"),
    }
    match old_runner {
        Some(v) => std::env::set_var("RUNNER_TEMP", v),
        None => std::env::remove_var("RUNNER_TEMP"),
    }
}

#[test]
fn decide_covers_all_upstream_branches() {
    // Empty head: unresolvable, keeps the raw request for the message.
    assert_eq!(
        decide("", "HEAD", "base", Some(&[] as &[String])),
        HistoryOutcome::HeadUnavailable {
            requested: "HEAD".to_string()
        }
    );
    // No merge base.
    assert_eq!(
        decide("head", "HEAD", "", Some(&[] as &[String])),
        HistoryOutcome::Failed(hermes_tools::check_common_ancestor::Failure {
            title: "Unrelated histories",
            summary: "This PR has no common ancestor with main.",
            detail: String::new(),
        })
    );
    // Root list failed.
    assert_eq!(
        decide("head", "HEAD", "base", None),
        HistoryOutcome::Failed(hermes_tools::check_common_ancestor::Failure {
            title: "Unrelated histories",
            summary: "Could not list the root commits of this PR.",
            detail: String::new(),
        })
    );
    // Foreign roots joined with newlines like upstream "\n".join(roots).
    let roots = vec!["r1".to_string(), "r2".to_string()];
    assert_eq!(
        decide("head", "HEAD", "base", Some(&roots)),
        HistoryOutcome::Failed(hermes_tools::check_common_ancestor::Failure {
            title: "Unrelated history merged into this PR",
            summary:
                "This PR brings in a root commit that is not part of main's history.",
            detail: "r1\nr2".to_string(),
        })
    );
    // Success keeps the base.
    let empty: &[String] = &[];
    assert_eq!(
        decide("head", "HEAD", "abc", Some(empty)),
        HistoryOutcome::Ok {
            base: "abc".to_string()
        }
    );
    assert_eq!(decide("h", "r", "b", Some(empty)).exit_code(), 0);
    assert_eq!(decide("", "r", "b", Some(empty)).exit_code(), 1);
    assert_eq!(decide("h", "r", "", Some(empty)).exit_code(), 1);
}

#[test]
fn status_for_matches_upstream_messages() {
    let unavailable = status_for(&HistoryOutcome::HeadUnavailable {
        requested: "HEAD".to_string(),
    });
    assert_eq!(unavailable[0]["results"][0]["title"], "PR head unavailable");
    assert_eq!(
        unavailable[0]["results"][0]["summary"],
        "The history check could not resolve the PR head 'HEAD'."
    );
    assert_eq!(
        unavailable[0]["results"][0]["how_to_fix"],
        "Re-run the job; the check cannot pass without the PR head."
    );

    let empty: &[String] = &[];
    let failed = status_for(&decide("h", "r", "", Some(empty)));
    assert_eq!(failed[0]["source"], "unrelated histories");
    assert_eq!(failed[0]["results"][0]["title"], "Unrelated histories");

    let ok = status_for(&HistoryOutcome::Ok {
        base: "abc".to_string(),
    });
    assert_eq!(ok, serde_json::Value::Array(Vec::new()));
}

#[test]
fn git_merge_base_finds_common_ancestor() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = repo_with_origin_main(&tmp);
    fs::write(repo.join("tracked.txt"), "two\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "second"]);
    let head = git_out(&repo, &["rev-parse", "HEAD"]);
    let base = merge_base_in(&repo, &head);
    assert!(!base.is_empty());
    assert!(has_commit_in(&repo, &head));
}

#[test]
fn git_merge_base_empty_when_histories_are_unrelated() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = repo_with_origin_main(&tmp);
    // Orphan root shares no ancestor with origin/main.
    git(&repo, &["checkout", "-q", "--orphan", "foreign"]);
    fs::write(repo.join("foreign.txt"), "x\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "foreign root"]);
    let foreign_head = git_out(&repo, &["rev-parse", "HEAD"]);
    assert_eq!(merge_base_in(&repo, &foreign_head), "");
}

#[test]
fn git_foreign_roots_empty_for_normal_history() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = repo_with_origin_main(&tmp);
    let head = git_out(&repo, &["rev-parse", "HEAD"]);
    assert_eq!(foreign_roots_in(&repo, &head), Some(Vec::<String>::new()));
}

#[test]
fn git_foreign_roots_detects_root_missing_from_main() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = repo_with_origin_main(&tmp);
    git(&repo, &["checkout", "-q", "--orphan", "foreign"]);
    fs::write(repo.join("foreign.txt"), "x\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "foreign root"]);
    let foreign_head = git_out(&repo, &["rev-parse", "HEAD"]);
    let roots = foreign_roots_in(&repo, &foreign_head).unwrap();
    assert_eq!(roots, vec![foreign_head]);
}

#[test]
fn git_foreign_roots_none_for_bad_head() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = repo_with_origin_main(&tmp);
    assert_eq!(foreign_roots_in(&repo, "does-not-exist-12345"), None);
}
