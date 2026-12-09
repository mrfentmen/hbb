//! Parity tests for `tools/skill_linter.py` @ `a6d60ed`, mirroring
//! upstream `tests/tools/test_skill_linter.py`.
//!
//! Checks deferred to CI (agent execution disabled).

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use hermes_tools::skill_linter::{
    lint_content, lint_skill, BODY_SOFT_BUDGET_CHARS, ERROR, MAX_REFERENCE_FILES, WARNING,
};

// A clean, peer-shaped SKILL.md that should produce zero findings.
const CLEAN: &str = r#"---
name: my-skill
description: Search arXiv papers by keyword, author, or ID.
version: 1.0.0
author: Hermes Agent
license: MIT
metadata:
  hermes:
    tags: [arxiv, research]
    related_skills: []
---

# My Skill

## Overview
Does a thing.

## When to Use
- When the user wants X.

## Procedure
1. Use `read_file` to load it.
"#;

fn rules(findings: &[hermes_tools::skill_linter::LintFinding]) -> HashSet<String> {
    findings.iter().map(|f| f.rule.clone()).collect()
}

fn write_skill_dir(parent: &Path, name: &str) -> std::path::PathBuf {
    let dir = parent.join(name);
    fs::create_dir_all(&dir).expect("create skill dir");
    dir
}

#[test]
fn clean_skill_has_no_findings() {
    assert_eq!(lint_content(CLEAN, None), vec![]);
}

#[test]
fn description_too_long_is_warning() {
    let long_desc = "x".repeat(80);
    let content = CLEAN.replace(
        "Search arXiv papers by keyword, author, or ID.",
        &long_desc,
    );
    let findings = lint_content(&content, None);
    assert!(rules(&findings).contains("description-length"));
    assert!(findings.iter().all(|f| f.severity == WARNING));
}

#[test]
fn marketing_words_flagged() {
    let content = CLEAN.replace(
        "Search arXiv papers by keyword, author, or ID.",
        "A powerful comprehensive tool.",
    );
    let findings = lint_content(&content, None);
    assert!(rules(&findings).contains("description-marketing"));
}

#[test]
fn shell_utility_reference_in_prose_flagged() {
    let content = CLEAN.replace("Use `read_file` to load it.", "Use `grep` to find it.");
    let findings = lint_content(&content, None);
    assert!(rules(&findings).contains("shell-utility-reference"));
}

#[test]
fn shell_utility_inside_code_block_not_flagged() {
    // A fenced code block legitimately shows grep; prose check must skip it.
    let content = format!("{CLEAN}\n```bash\ngrep -r foo .\n```\n");
    let findings = lint_content(&content, None);
    assert!(!rules(&findings).contains("shell-utility-reference"));
}

#[test]
fn missing_metadata_block_warns() {
    let content = "---\nname: bare-skill\ndescription: Does a thing briefly.\n---\n\n# Bare Skill\n\n## When to Use\n- now\n";
    let findings = lint_content(content, None);
    assert!(rules(&findings).contains("missing-metadata"));
}

#[test]
fn missing_when_to_use_section_warns() {
    let content = CLEAN.replace("## When to Use\n- When the user wants X.\n", "");
    let findings = lint_content(&content, None);
    assert!(rules(&findings).contains("missing-section"));
}

#[test]
fn bad_name_format_is_error() {
    let content = CLEAN.replace("name: my-skill", "name: My_Skill!");
    let findings = lint_content(&content, None);
    assert!(rules(&findings).contains("name-format"));
    assert!(findings.iter().any(|f| f.severity == ERROR));
}

#[test]
fn name_dir_mismatch_is_error() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let skill_dir = write_skill_dir(tmp.path(), "actual-dir");
    let findings = lint_content(CLEAN, Some(&skill_dir)); // name is my-skill
    assert!(rules(&findings).contains("name-dir-mismatch"));
    assert!(findings.iter().any(|f| f.severity == ERROR));
}

#[test]
fn dangling_reference_link_flagged() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let skill_dir = write_skill_dir(tmp.path(), "my-skill");
    let content = format!("{CLEAN}\nSee references/missing.md for detail.\n");
    let findings = lint_content(&content, Some(&skill_dir));
    assert!(rules(&findings).contains("dangling-reference"));
}

#[test]
fn present_reference_link_not_flagged() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let skill_dir = write_skill_dir(tmp.path(), "my-skill");
    fs::create_dir_all(skill_dir.join("references")).expect("references dir");
    fs::write(skill_dir.join("references").join("detail.md"), "x").expect("write ref");
    let content = format!("{CLEAN}\nSee references/detail.md for detail.\n");
    let findings = lint_content(&content, Some(&skill_dir));
    assert!(!rules(&findings).contains("dangling-reference"));
}

#[test]
fn posix_primitive_without_platforms_warns() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let skill_dir = write_skill_dir(tmp.path(), "my-skill");
    fs::create_dir_all(skill_dir.join("scripts")).expect("scripts dir");
    fs::write(
        skill_dir.join("scripts").join("run.py"),
        "import fcntl\nfcntl.flock(1, 2)\n",
    )
    .expect("write script");
    let findings = lint_content(CLEAN, Some(&skill_dir));
    assert!(rules(&findings).contains("platforms-gating"));
}

#[test]
fn posix_primitive_with_platforms_ok() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let skill_dir = write_skill_dir(tmp.path(), "my-skill");
    fs::create_dir_all(skill_dir.join("scripts")).expect("scripts dir");
    fs::write(skill_dir.join("scripts").join("run.py"), "import fcntl\n").expect("write script");
    let content = CLEAN.replace(
        "version: 1.0.0",
        "version: 1.0.0\nplatforms: [linux, macos]",
    );
    let findings = lint_content(&content, Some(&skill_dir));
    assert!(!rules(&findings).contains("platforms-gating"));
}

#[test]
fn forbidden_file_flagged() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let skill_dir = write_skill_dir(tmp.path(), "my-skill");
    fs::write(skill_dir.join("README.md"), "# readme").expect("write readme");
    let findings = lint_content(CLEAN, Some(&skill_dir));
    assert!(rules(&findings).contains("forbidden-file"));
}

#[test]
fn invalid_platforms_value_warns() {
    let content = CLEAN.replace(
        "version: 1.0.0",
        "version: 1.0.0\nplatforms: [linux, solaris]",
    );
    let findings = lint_content(&content, None);
    assert!(rules(&findings).contains("platforms-value"));
}

#[test]
fn lint_skill_reads_from_disk() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let skill_dir = write_skill_dir(tmp.path(), "my-skill");
    let skill_md = skill_dir.join("SKILL.md");
    fs::write(&skill_md, CLEAN).expect("write SKILL.md");
    let findings = lint_skill(&skill_md).expect("lint skill");
    assert_eq!(findings, vec![]);
}

#[test]
fn author_caps_warned() {
    let content = CLEAN.replace("author: Hermes Agent", "author: hermes agent");
    let findings = lint_content(&content, None);
    assert!(rules(&findings).contains("author-caps"));
}

#[test]
fn incident_log_shape_flagged_and_rule_shape_not() {
    // A body narrating incidents by PR number is a log, not a lesson; the same lesson stated as a
    // rule + why with no numbers passes. Density-gated so one citation in a long body is fine.
    let log = CLEAN.replace(
        "1. Use `read_file` to load it.",
        "In #12345 the watcher died; #23456 was the same; see PR #34567 and issue #45678 for the fix.",
    );
    let rule = CLEAN.replace(
        "1. Use `read_file` to load it.",
        "Launch the watcher from a directory that outlives the watch; a deleted cwd reads as a stall.",
    );
    assert!(rules(&lint_content(&log, None)).contains("incident-log-shape"));
    assert!(!rules(&lint_content(&rule, None)).contains("incident-log-shape"));
}

#[test]
fn references_sprawl_flagged_above_cap() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let skill_dir = write_skill_dir(tmp.path(), "my-skill");
    let refs = skill_dir.join("references");
    fs::create_dir_all(&refs).expect("references dir");
    for i in 0..=MAX_REFERENCE_FILES {
        fs::write(refs.join(format!("note-{i}.md")), "x").expect("write ref");
    }
    fs::write(skill_dir.join("SKILL.md"), CLEAN).expect("write SKILL.md");
    assert!(
        rules(
            &lint_skill(&skill_dir.join("SKILL.md"))
                .expect("lint skill")
        )
        .contains("references-sprawl")
    );
    fs::remove_file(refs.join(format!("note-{MAX_REFERENCE_FILES}.md"))).expect("remove ref");
    assert!(
        !rules(
            &lint_skill(&skill_dir.join("SKILL.md"))
                .expect("lint skill")
        )
        .contains("references-sprawl")
    );
}

#[test]
fn oversized_body_flagged_above_budget_and_not_below() {
    // skill_view loads SKILL.md whole and it rides in context for the rest of the session, so the
    // body has a soft budget. Threshold-relative on purpose: the number is a calibration, not a
    // contract. The finding names the size so the author sees how far over they are.
    let filler = "- Prefer the native tool; the shell path loses the structured result.\n";
    let over = format!("{CLEAN}{}", filler.repeat(BODY_SOFT_BUDGET_CHARS / filler.len() + 1));
    let under =
        format!("{CLEAN}{}", filler.repeat(BODY_SOFT_BUDGET_CHARS / filler.len() / 2));
    let found: Vec<_> = lint_content(&over, None)
        .into_iter()
        .filter(|f| f.rule == "oversized-body")
        .collect();
    assert!(!found.is_empty());
    assert_eq!(found[0].severity, WARNING);
    assert!(!rules(&lint_content(&under, None)).contains("oversized-body"));
}
