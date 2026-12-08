//! Parity oracles for `scripts/ci/pr_diff_report.py` @ a6d60ed (87 LOC).
//! Upstream has no direct unit test; the observable contract is the module
//! docstring plus `.github/workflows/repo-guards.yml` (prompt-diff and
//! lockfile-diff steps run `pr_diff_report.py <kind>` with `BASE_REF`, and
//! `review_status.py emit` consumes the `changed` output) and the sibling
//! CLIs (`prompt_surface.py diff <base> <head> --output`,
//! `lockfile_diff.py --base <sha> --head HEAD --output`). These tests mirror
//! that contract branch by branch: kind choice, per-kind report file and
//! heading, merge-base argv, snapshot extract probe, per-kind report command,
//! the `changed` rule, the `$GITHUB_OUTPUT` line, the summary heading block,
//! and the empty-lockfile truncation.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_scripts_ci_pr_diff_report

use hermes_tools::scripts_ci_pr_diff_report::{
    all_kinds, append_github_output, append_step_summary, archive_argv,
    base_snapshot_path, cat_file_probe_argv, changed_line, is_changed,
    lockfile_argv, merge_base_argv, parse_kind, prompt_surface_argv,
    publish, report_path, summary_prefix, tar_extract_argv,
    truncate_report, ReportKind, PROMPT_SURFACE_SNAPSHOT,
};
use std::path::Path;

fn owned(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}

#[test]
fn kind_choices_are_sorted_reports_keys() {
    assert_eq!(all_kinds(), ["lockfile", "prompt-surface"]);
    assert_eq!(parse_kind("prompt-surface"), Ok(ReportKind::PromptSurface));
    assert_eq!(parse_kind("lockfile"), Ok(ReportKind::Lockfile));
    assert!(parse_kind("prompt_surface").is_err());
    assert!(parse_kind("").is_err());
    assert!(parse_kind("PROMPT-SURFACE").is_err());
}

#[test]
fn kind_maps_to_report_file_and_heading() {
    assert_eq!(
        ReportKind::PromptSurface.report_filename(),
        "prompt-surface.md"
    );
    assert_eq!(ReportKind::Lockfile.report_filename(), "lockfile-diff.md");
    assert_eq!(ReportKind::PromptSurface.heading(), "## Prompt surface");
    assert_eq!(
        ReportKind::Lockfile.heading(),
        "## JS lockfile semantic diff"
    );
    assert_eq!(ReportKind::PromptSurface.as_str(), "prompt-surface");
    assert_eq!(ReportKind::Lockfile.as_str(), "lockfile");
}

#[test]
fn report_lives_directly_under_runner_temp() {
    let dir = Path::new("/tmp/runner-1");
    assert_eq!(
        report_path(dir, ReportKind::PromptSurface),
        Path::new("/tmp/runner-1/prompt-surface.md")
    );
    assert_eq!(
        report_path(dir, ReportKind::Lockfile),
        Path::new("/tmp/runner-1/lockfile-diff.md")
    );
}

#[test]
fn merge_base_diffs_from_origin_base_ref_not_tip() {
    // Upstream: git merge-base origin/$BASE_REF HEAD.
    assert_eq!(merge_base_argv("main"), owned(&["merge-base", "origin/main", "HEAD"]));
    assert_eq!(
        merge_base_argv("release-2.x"),
        owned(&["merge-base", "origin/release-2.x", "HEAD"])
    );
}

#[test]
fn snapshot_probe_and_extract_match_upstream() {
    let sha = "abc1234";
    assert_eq!(
        cat_file_probe_argv(sha),
        owned(&["cat-file", "-e", &format!("{sha}:{PROMPT_SURFACE_SNAPSHOT}")])
    );
    assert_eq!(
        archive_argv(sha),
        owned(&["archive", sha, PROMPT_SURFACE_SNAPSHOT])
    );
    let dest = Path::new("/tmp/runner-1/base");
    assert_eq!(tar_extract_argv(dest), owned(&["-x", "-C", "/tmp/runner-1/base"]));
    assert_eq!(
        base_snapshot_path(Path::new("/tmp/runner-1")),
        Path::new("/tmp/runner-1/base").join(PROMPT_SURFACE_SNAPSHOT)
    );
}

#[test]
fn prompt_surface_command_threads_base_head_output() {
    let scripts = Path::new("scripts/ci");
    let argv = prompt_surface_argv(
        scripts,
        Path::new("/tmp/runner-1/base/tests/fixtures/prompt_surface"),
        Path::new(PROMPT_SURFACE_SNAPSHOT),
        Path::new("/tmp/runner-1/prompt-surface.md"),
    );
    assert_eq!(
        argv,
        owned(&[
            "python3",
            "scripts/ci/prompt_surface.py",
            "diff",
            "/tmp/runner-1/base/tests/fixtures/prompt_surface",
            PROMPT_SURFACE_SNAPSHOT,
            "--output",
            "/tmp/runner-1/prompt-surface.md",
        ])
    );
}

#[test]
fn lockfile_command_pins_base_and_head() {
    let scripts = Path::new("scripts/ci");
    let argv = lockfile_argv(scripts, "abc1234", Path::new("/tmp/runner-1/lockfile-diff.md"));
    assert_eq!(
        argv,
        owned(&[
            "python3",
            "scripts/ci/lockfile_diff.py",
            "--base",
            "abc1234",
            "--head",
            "HEAD",
            "--output",
            "/tmp/runner-1/lockfile-diff.md",
        ])
    );
}

#[test]
fn github_output_lines_match_upstream() {
    assert_eq!(changed_line(true), "changed=true\n");
    assert_eq!(changed_line(false), "changed=false\n");
    assert_eq!(
        summary_prefix(ReportKind::PromptSurface),
        "## Prompt surface\n\n"
    );
    assert_eq!(
        summary_prefix(ReportKind::Lockfile),
        "## JS lockfile semantic diff\n\n"
    );
}

#[test]
fn changed_needs_a_nonempty_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("prompt-surface.md");
    assert!(!is_changed(&missing));
    let empty = dir.path().join("lockfile-diff.md");
    std::fs::write(&empty, b"").expect("write empty");
    assert!(!is_changed(&empty));
    std::fs::write(&empty, b"## diff\n").expect("write body");
    assert!(is_changed(&empty));
    let sub = dir.path().join("sub");
    std::fs::create_dir(&sub).expect("mkdir");
    assert!(!is_changed(&sub));
}

#[test]
fn github_output_appends_changed_lines() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output = dir.path().join("github-output");
    append_github_output(&output, true).expect("append true");
    append_github_output(&output, false).expect("append false");
    assert_eq!(
        std::fs::read_to_string(&output).expect("read output"),
        "changed=true\nchanged=false\n"
    );
}

#[test]
fn summary_appends_heading_plus_raw_report_bytes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let report = dir.path().join("prompt-surface.md");
    std::fs::write(&report, b"body bytes\n").expect("write report");
    let summary = dir.path().join("step-summary.md");
    append_step_summary(&summary, ReportKind::PromptSurface, &report)
        .expect("append summary");
    assert_eq!(
        std::fs::read(&summary).expect("read summary"),
        b"## Prompt surface\n\nbody bytes\n"
    );
}

#[test]
fn truncate_report_empties_a_lockfile_report() {
    let dir = tempfile::tempdir().expect("tempdir");
    let report = dir.path().join("lockfile-diff.md");
    std::fs::write(&report, b"stale\n").expect("write stale");
    truncate_report(&report).expect("truncate");
    assert_eq!(std::fs::read(&report).expect("read"), b"");
    // Upstream creates the file when the report step wrote nothing.
    let fresh = dir.path().join("fresh.md");
    truncate_report(&fresh).expect("truncate fresh");
    assert_eq!(std::fs::read(&fresh).expect("read fresh"), b"");
}

#[test]
fn publish_changed_report_records_true_and_summarises() {
    let dir = tempfile::tempdir().expect("tempdir");
    let report = dir.path().join("prompt-surface.md");
    std::fs::write(&report, b"## diff\n").expect("write report");
    let output = dir.path().join("github-output");
    let summary = dir.path().join("step-summary.md");
    let changed = publish(ReportKind::PromptSurface, &report, &output, &summary).expect("publish");
    assert!(changed);
    assert_eq!(
        std::fs::read_to_string(&output).expect("read output"),
        "changed=true\n"
    );
    assert_eq!(
        std::fs::read(&summary).expect("read summary"),
        b"## Prompt surface\n\n## diff\n"
    );
}

#[test]
fn publish_empty_prompt_surface_records_false_without_summary() {
    let dir = tempfile::tempdir().expect("tempdir");
    let report = dir.path().join("prompt-surface.md");
    std::fs::write(&report, b"").expect("write empty");
    let output = dir.path().join("github-output");
    let summary = dir.path().join("step-summary.md");
    let changed = publish(ReportKind::PromptSurface, &report, &output, &summary).expect("publish");
    assert!(!changed);
    assert_eq!(
        std::fs::read_to_string(&output).expect("read output"),
        "changed=false\n"
    );
    assert!(!summary.exists());
    // Upstream leaves an empty prompt-surface report alone (no truncation).
    assert_eq!(std::fs::read(&report).expect("read report"), b"");
}

#[test]
fn publish_empty_lockfile_truncates_the_report() {
    let dir = tempfile::tempdir().expect("tempdir");
    let report = dir.path().join("lockfile-diff.md");
    assert!(!report.exists());
    let output = dir.path().join("github-output");
    let summary = dir.path().join("step-summary.md");
    let changed = publish(ReportKind::Lockfile, &report, &output, &summary).expect("publish");
    assert!(!changed);
    assert_eq!(
        std::fs::read_to_string(&output).expect("read output"),
        "changed=false\n"
    );
    assert!(!summary.exists());
    assert_eq!(std::fs::read(&report).expect("read report"), b"");
}
