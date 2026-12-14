//! Parity oracles for `scripts/ci/check_contributor_emails.py` @ a6d60ed.
//! Mirrors upstream `tests/ci/test_repo_guard_checks.py` contributor cases
//! (only unmapped humans fail; case variants pass; a folder named like the
//! email is not a mapping) plus `tests/scripts/test_contributor_map.py`
//! casefold behavior for the directory lookup.

use std::path::Path;

use hermes_tools::check_contributor_emails::{
    ALL_MAPPED_MESSAGE, ARTIFACT, GIT_TIMEOUT_SECS, HOW_TO_FIX, NO_NEW_COMMITS_MESSAGE,
    ACTION_SOURCE, ACTION_SUMMARY, ACTION_TITLE, SKIPPED, casefold, find_unmapped, fnmatch_case,
    format_detail, format_report, is_github_noreply, is_mapped, is_skipped, parse_author_emails,
};

fn temp_emails_dir(files: &[(&str, &str)], dirs: &[&str]) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().expect("tempdir");
    for (name, contents) in files {
        std::fs::write(tmp.path().join(name), contents).expect("write mapping file");
    }
    for name in dirs {
        std::fs::create_dir_all(tmp.path().join(name)).expect("create mapping dir");
    }
    tmp
}

#[test]
fn artifact_and_constants_match_upstream() {
    assert_eq!(ARTIFACT, "contributor-check");
    assert_eq!(GIT_TIMEOUT_SECS, 120);
    assert_eq!(ACTION_SOURCE, "contributor attribution");
    assert_eq!(ACTION_TITLE, "Unmapped contributor email(s)");
    assert_eq!(ACTION_SUMMARY, "New contributor email(s) are not in AUTHOR_MAP.");
    assert_eq!(NO_NEW_COMMITS_MESSAGE, "No new commits to check.");
    assert_eq!(ALL_MAPPED_MESSAGE, "✅ All contributor emails are mapped.");
    assert!(HOW_TO_FIX.contains("python3 scripts/audit_pr_attribution.py --fix"));
    assert!(HOW_TO_FIX.contains("python3 scripts/add_contributor.py <email> <github-username>"));
    assert!(HOW_TO_FIX.contains("gh api 'search/users?q=EMAIL+in:email'"));
    assert_eq!(SKIPPED.len(), 6);
    assert_eq!(SKIPPED[0], "*teknium*");
    assert_eq!(SKIPPED[1], "*noreply@github.com*");
    assert_eq!(SKIPPED[2], "*dependabot*");
    assert_eq!(SKIPPED[3], "*github-actions*");
    assert_eq!(SKIPPED[4], "*anthropic.com*");
    assert_eq!(SKIPPED[5], "*cursor.com*");
}

#[test]
fn skipped_maintainer_and_bot_emails_are_mapped() {
    // Oracle: test_only_unmapped_human_emails_fail_the_contributor_check commits
    // mapped, legacy, id+login noreply and anthropic addresses, then passes.
    let dir = temp_emails_dir(&[], &[]);
    for email in [
        "teknium@example.com",
        "bot+teknium-fork@example.com",
        "user@noreply@github.com",
        "dependabot[bot]@users.noreply.github.com",
        "github-actions[bot]@users.noreply.github.com",
        "noreply@anthropic.com",
        "agent@cursor.com",
    ] {
        assert!(is_skipped(email), "{email} should be skipped");
        assert!(
            is_mapped(email, "", dir.path()),
            "{email} should count as mapped"
        );
    }
    assert!(!is_skipped("zoe@example.net"));
    assert!(!is_mapped("zoe@example.net", "", dir.path()));
}

#[test]
fn fnmatch_is_case_sensitive_and_star_only() {
    assert!(!fnmatch_case("abc", "*teknium*"));
    assert!(fnmatch_case("a-teknium-b", "*teknium*"));
    assert!(!fnmatch_case("A-TEKNIUM-B", "*teknium*"));
    assert!(fnmatch_case("anything", "*"));
    assert!(fnmatch_case("a", "?"));
    assert!(!fnmatch_case("", "?"));
    assert!(fnmatch_case("abc", "a?c"));
}

#[test]
fn github_id_login_noreply_resolves_without_a_mapping_file() {
    // Oracle: "12+c@users.noreply.github.com" passes with no mapping file.
    let dir = temp_emails_dir(&[], &[]);
    assert!(is_github_noreply("12+c@users.noreply.github.com"));
    assert!(is_github_noreply(
        "122438640+ragingbulld@users.noreply.github.com"
    ));
    assert!(is_mapped(
        "12+c@users.noreply.github.com",
        "",
        dir.path()
    ));
    assert!(!is_github_noreply("plain@users.noreply.github.com"));
    assert!(!is_github_noreply("user@noreply@github.com"));
    assert!(!is_mapped("plain@users.noreply.github.com", "", dir.path()));
}

#[test]
fn directory_mapping_matches_whatever_case_the_commit_uses() {
    // Oracle: test_contributor_check_matches_a_mapping_whatever_case_the_commit_uses.
    let dir = temp_emails_dir(&[("mapped@x.org", "alice\n")], &[]);
    assert!(is_mapped("mapped@x.org", "", dir.path()));
    assert!(is_mapped("Mapped@X.org", "", dir.path()));
    assert!(is_mapped("MAPPED@X.ORG", "", dir.path()));
    assert!(!is_mapped("other@x.org", "", dir.path()));
}

#[test]
fn directory_lookup_folds_sharp_s_like_python_casefold() {
    // Upstream test_case_collision_uses_casefold pins casefold (not lower):
    // straße and STRASSE are the same key.
    assert_eq!(casefold("straße@example.com"), "strasse@example.com");
    let dir = temp_emails_dir(&[("strasse@example.com", "someone\n")], &[]);
    assert!(is_mapped("STRASSE@example.com", "", dir.path()));
    assert!(is_mapped("straße@example.com", "", dir.path()));
}

#[test]
fn folder_named_like_the_email_is_not_a_mapping() {
    // Oracle: contributors/emails/jane@example.com/login.txt does not map Jane.
    let dir = temp_emails_dir(&[], &["jane@example.com"]);
    std::fs::write(
        dir.path().join("jane@example.com").join("login.txt"),
        "jane\n",
    )
    .expect("write nested login");
    assert!(!is_mapped("Jane@example.com", "", dir.path()));
    assert!(!is_mapped("jane@example.com", "", dir.path()));
}

#[test]
fn legacy_map_needs_a_quoted_folded_email() {
    let legacy = "LEGACY_AUTHOR_MAP = {\"legacy@y.org\": \"bob\"}\n";
    let missing = Path::new("/nonexistent-contributor-emails-dir");
    assert!(is_mapped("legacy@y.org", legacy, missing));
    assert!(is_mapped("LEGACY@y.org", legacy, missing));
    assert!(!is_mapped("zoe@example.net", legacy, missing));
    assert!(!is_mapped("legacy@y.org", "legacy@y.org without quotes", missing));
    assert!(!is_mapped("legacy@y.org", "", missing));
}

#[test]
fn git_log_output_parses_sorted_unique() {
    assert_eq!(
        parse_author_emails("c@x.org\na@x.org\nc@x.org\n"),
        vec!["a@x.org".to_string(), "c@x.org".to_string()]
    );
    assert!(parse_author_emails("").is_empty());
    assert!(parse_author_emails("\n").is_empty());
    assert_eq!(
        parse_author_emails("b@x\nb@x\n"),
        vec!["b@x".to_string()]
    );
}

#[test]
fn only_unmapped_human_emails_fail() {
    // Oracle: mapped + legacy + noreply + skipped pass; zoe@example.net fails.
    let dir = temp_emails_dir(&[("mapped@x.org", "alice\n")], &[]);
    let legacy = "AUTHOR_MAP = {\"legacy@y.org\": \"bob\"}\n";
    let emails = vec![
        "12+c@users.noreply.github.com".to_string(),
        "legacy@y.org".to_string(),
        "mapped@x.org".to_string(),
        "noreply@anthropic.com".to_string(),
        "zoe@example.net".to_string(),
    ];
    assert_eq!(
        find_unmapped(&emails, legacy, dir.path()),
        vec!["zoe@example.net".to_string()]
    );
}

#[test]
fn report_and_detail_match_upstream_shapes() {
    let missing = vec![("zoe@example.net".to_string(), "Zoë New".to_string())];
    let report = format_report(&missing);
    assert!(report.contains("⚠️  New contributor email(s) without a mapping:"));
    assert!(report.contains("  zoe@example.net (Zoë New)"));
    assert!(report.contains(
        "    python3 scripts/add_contributor.py zoe@example.net <github-username>"
    ));
    assert!(report.contains("gh api 'search/users?q=EMAIL+in:email'"));
    assert!(report.contains("do NOT edit AUTHOR_MAP"));
    assert_eq!(format_detail(&missing), "zoe@example.net (Zoë New)");
    let two = vec![
        ("a@x.org".to_string(), "A".to_string()),
        ("b@y.org".to_string(), "B".to_string()),
    ];
    assert_eq!(format_detail(&two), "a@x.org (A)\nb@y.org (B)");
}
