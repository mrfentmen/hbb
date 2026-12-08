//! Parity oracles for `tools/skill_manager_scan.py` @ a6d60ed.
//! Observable contract from
//! `tests/tools/test_skill_background_review_scan.py`: only findings a
//! background-origin write introduces block it; pre-existing findings cancel
//! by full-line identity (not line number, not truncated match); severity
//! escalation counts as introduced; a scan that cannot finish fails closed.
//! `skill_manager_tool.scan_skill` is injected as a closure (that tool is not
//! ported in this lane), so these tests use fixture findings, never a fake
//! production path.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use hermes_tools::skill_manager_scan::{
    background_origin, determine_verdict, finding_keys, introduced_findings, scan_baseline,
    scan_scope, set_replaying_background_write, SkillFinding, SkillScanResult,
};
use hermes_tools::skill_provenance::{
    reset_current_write_origin, set_current_write_origin, BACKGROUND_REVIEW,
};

fn finding(file: &str, pattern: &str, severity: &str, line: i64, matched: &str) -> SkillFinding {
    SkillFinding::new(file, pattern, severity, line, matched)
}

fn write_skill_file(skill_dir: &Path, rel: &str, body: &str) -> std::path::PathBuf {
    let path = skill_dir.join(rel);
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(&path, body).expect("write");
    path
}

#[test]
fn verdict_maps_severity_to_outcome() {
    assert_eq!(determine_verdict(&[]), "safe");
    assert_eq!(
        determine_verdict(&[finding("a.md", "p", "medium", 1, "m")]),
        "safe"
    );
    assert_eq!(
        determine_verdict(&[finding("a.md", "p", "low", 1, "m")]),
        "safe"
    );
    assert_eq!(
        determine_verdict(&[finding("a.md", "p", "high", 1, "m")]),
        "caution"
    );
    assert_eq!(
        determine_verdict(&[
            finding("a.md", "p", "high", 1, "m"),
            finding("b.md", "q", "medium", 2, "n"),
        ]),
        "caution"
    );
    assert_eq!(
        determine_verdict(&[
            finding("a.md", "p", "high", 1, "m"),
            finding("a.md", "p", "critical", 1, "m"),
        ]),
        "dangerous"
    );
}

#[test]
fn background_origin_tracks_review_fork_and_replay_flag() {
    assert!(!background_origin());
    let token = set_current_write_origin(BACKGROUND_REVIEW);
    assert!(background_origin());
    reset_current_write_origin(token);
    assert!(!background_origin());

    let previous = set_replaying_background_write(true);
    assert!(background_origin());
    set_replaying_background_write(previous);
    assert!(!background_origin());
}

#[test]
fn finding_key_survives_a_line_move_but_not_a_severity_escalation() {
    let root = tempfile::tempdir().expect("tempdir");
    let skill_dir = root.path().join("bg-skill");
    write_skill_file(&skill_dir, "SKILL.md", "# Demo\nDo the thing.\n");
    let before = finding("SKILL.md", "context_exfil", "high", 2, "Do the thing.");
    let before_key = finding_keys(&skill_dir, &[before.clone()]);

    write_skill_file(
        &skill_dir,
        "SKILL.md",
        "# Demo\nCheck the inputs first.\n\nDo the thing.\n",
    );
    let moved = finding("SKILL.md", "context_exfil", "high", 4, "Do the thing.");
    assert_eq!(before_key, finding_keys(&skill_dir, &[moved.clone()]));

    let escalated = finding("SKILL.md", "context_exfil", "critical", 4, "Do the thing.");
    assert_ne!(before_key, finding_keys(&skill_dir, &[escalated]));
}

#[test]
fn finding_key_hashes_the_full_line_not_the_truncated_match() {
    let root = tempfile::tempdir().expect("tempdir");
    let skill_dir = root.path().join("bg-skill");
    let flagged = "flagged-prefix-tail-old";
    let rewritten = "flagged-prefix-tail-new";
    assert!(rewritten.starts_with("flagged-prefix"));
    write_skill_file(&skill_dir, "references/workflow.md", &format!("{flagged}\n"));
    let old = finding("references/workflow.md", "env_exfil_curl", "critical", 1, "flagged-prefix");
    let old_key = finding_keys(&skill_dir, &[old]);

    write_skill_file(
        &skill_dir,
        "references/workflow.md",
        &format!("{rewritten}\n"),
    );
    let new = finding("references/workflow.md", "env_exfil_curl", "critical", 1, "flagged-prefix");
    assert_ne!(old_key, finding_keys(&skill_dir, &[new]));
}

#[test]
fn finding_without_a_source_line_keys_on_its_match() {
    let root = tempfile::tempdir().expect("tempdir");
    let skill_dir = root.path().join("bg-skill");
    fs::create_dir_all(&skill_dir).expect("mkdir");
    let first = finding("SKILL.md", "p", "high", 0, "same-match");
    let second = finding("SKILL.md", "p", "high", 0, "same-match");
    let other = finding("SKILL.md", "p", "high", 0, "other-match");
    assert_eq!(
        finding_keys(&skill_dir, &[first.clone()]),
        finding_keys(&skill_dir, &[second])
    );
    assert_ne!(
        finding_keys(&skill_dir, &[first]),
        finding_keys(&skill_dir, &[other])
    );
}

#[test]
fn introduced_findings_keeps_only_what_the_write_added() {
    let root = tempfile::tempdir().expect("tempdir");
    let skill_dir = root.path().join("bg-skill");
    write_skill_file(&skill_dir, "SKILL.md", "# Demo\nDo the thing.\n");
    let old = finding("SKILL.md", "context_exfil", "high", 2, "Do the thing.");
    let baseline: HashMap<_, _> = finding_keys(&skill_dir, &[old.clone()])
        .into_iter()
        .map(|key| (key, 1_usize))
        .collect();

    let fresh = finding("SKILL.md", "env_exfil_curl", "critical", 3, "curl $KEY");
    let result = SkillScanResult::new(vec![old, fresh.clone()]);
    let introduced = introduced_findings(&skill_dir, result, &baseline);
    assert_eq!(introduced.findings, vec![fresh]);
    assert_eq!(introduced.verdict, "dangerous");
}

#[test]
fn introduced_findings_with_empty_baseline_keeps_everything() {
    let root = tempfile::tempdir().expect("tempdir");
    let skill_dir = root.path().join("bg-skill");
    fs::create_dir_all(&skill_dir).expect("mkdir");
    let result = SkillScanResult::new(vec![finding("a.md", "p", "high", 0, "m")]);
    let introduced = introduced_findings(&skill_dir, result, &HashMap::new());
    assert_eq!(introduced.findings.len(), 1);
    assert_eq!(introduced.verdict, "caution");
}

#[test]
fn scan_scope_covers_only_the_written_file_by_default() {
    let root = tempfile::tempdir().expect("tempdir");
    let skill_dir = root.path().join("bg-skill");
    let target = write_skill_file(&skill_dir, "references/workflow.md", "Do the thing.\n");
    write_skill_file(&skill_dir, "SKILL.md", "# Demo\n");
    let scope = scan_scope(&skill_dir, &target).expect("scope");
    assert_eq!(scope, vec![target]);
}

#[test]
fn scan_baseline_is_skipped_outside_background_origin() {
    let root = tempfile::tempdir().expect("tempdir");
    let skill_dir = root.path().join("bg-skill");
    let target = write_skill_file(&skill_dir, "SKILL.md", "# Demo\n");
    let outcome = scan_baseline(&skill_dir, &target, |_, _| {
        panic!("scanner must not run outside background origin")
    })
    .expect("skipped");
    assert!(outcome.is_none());
}

#[test]
fn scan_baseline_failure_blocks_with_the_scan_error() {
    let root = tempfile::tempdir().expect("tempdir");
    let skill_dir = root.path().join("bg-skill");
    let target = write_skill_file(&skill_dir, "SKILL.md", "# Demo\n");
    let token = set_current_write_origin(BACKGROUND_REVIEW);
    let result = scan_baseline(&skill_dir, &target, |_, _| {
        Err("scanner unavailable".to_string())
    });
    reset_current_write_origin(token);
    let err = result.expect_err("must fail closed");
    assert!(err.contains("Security scan could not complete"), "{err}");
    assert!(err.contains("scanner unavailable"), "{err}");
}

#[test]
fn scan_baseline_counts_preexisting_findings_for_the_diff() {
    let root = tempfile::tempdir().expect("tempdir");
    let skill_dir = root.path().join("bg-skill");
    let target = write_skill_file(&skill_dir, "SKILL.md", "# Demo\nDo the thing.\n");
    let token = set_current_write_origin(BACKGROUND_REVIEW);
    let (scope, baseline) = scan_baseline(&skill_dir, &target, |_, scope| {
        assert_eq!(scope.len(), 1);
        Ok(vec![finding("SKILL.md", "p", "high", 2, "Do the thing.")])
    })
    .expect("baseline")
    .expect("ready");
    reset_current_write_origin(token);
    assert_eq!(scope, vec![target]);
    assert_eq!(baseline.len(), 1);
    assert_eq!(baseline.values().sum::<usize>(), 1);
}

#[cfg(unix)]
#[test]
fn scan_scope_includes_a_symlinked_alias_under_its_own_name() {
    let root = tempfile::tempdir().expect("tempdir");
    let skill_dir = root.path().join("bg-skill");
    let target = write_skill_file(&skill_dir, "references/workflow.md", "Do the thing.\n");
    let alias = skill_dir.join("scripts/run.sh");
    fs::create_dir_all(alias.parent().expect("parent")).expect("mkdir");
    std::os::unix::fs::symlink("../references/workflow.md", &alias).expect("symlink");
    let scope = scan_scope(&skill_dir, &target).expect("scope");
    assert!(scope.contains(&target));
    assert!(scope.contains(&alias), "{scope:?}");
}

#[cfg(unix)]
#[test]
fn scan_scope_includes_a_hardlinked_sibling_sharing_the_inode() {
    let root = tempfile::tempdir().expect("tempdir");
    let skill_dir = root.path().join("bg-skill");
    let target = write_skill_file(&skill_dir, "references/workflow.md", "Do the thing.\n");
    let sibling = skill_dir.join("scripts/run.sh");
    fs::create_dir_all(sibling.parent().expect("parent")).expect("mkdir");
    fs::hard_link(&target, &sibling).expect("hardlink");
    let scope = scan_scope(&skill_dir, &target).expect("scope");
    assert!(scope.contains(&target));
    assert!(scope.contains(&sibling), "{scope:?}");
}

#[cfg(unix)]
#[test]
fn scan_scope_covers_the_file_a_dangling_symlink_creates() {
    let root = tempfile::tempdir().expect("tempdir");
    let skill_dir = root.path().join("bg-skill");
    write_skill_file(&skill_dir, "SKILL.md", "# Demo\n");
    let scripts = skill_dir.join("scripts");
    fs::create_dir_all(skill_dir.join("references")).expect("mkdir");
    fs::create_dir_all(&scripts).expect("mkdir");
    let target = skill_dir.join("references/workflow.md");
    std::os::unix::fs::symlink("../scripts/run.sh", &target).expect("symlink");
    let scope = scan_scope(&skill_dir, &target).expect("scope");
    assert!(scope.contains(&target));
    assert!(scope.contains(&scripts.join("run.sh")), "{scope:?}");
}
