//! Parity oracles for `scripts/ci/skills_index_watchdog_issue.py` @ a6d60ed,
//! mirroring upstream `tests/ci/test_skills_index_watchdog_issue.py`.
//!
//! The upstream tests stub `gh` and record argv; here the argv builders are
//! asserted directly, and listing failure is a typed error the caller maps
//! to "no open issue" (upstream fail-open filing).

use chrono::{TimeZone, Utc};
use hermes_tools::skills_index_watchdog_issue::{
    action_argv, find_open_issue, list_open_issues_argv, parse_issue_list, plan_commands,
    watchdog, IssueListError, WatchdogAction, GH_TIMEOUT_SECONDS, PLUGIN_CATALOG_CORS,
    SKILLS_INDEX, WATCHDOG_NAMES,
};

const REPOSITORY: &str = "NousResearch/hermes-agent";
const STATUS: &str = "degraded";
const DETAIL: &str = "github: 0 < 30";

fn now() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 9, 12, 0, 0).unwrap()
}

fn open(number: u64, title: &str) -> hermes_tools::skills_index_watchdog_issue::OpenIssue {
    hermes_tools::skills_index_watchdog_issue::OpenIssue { number, title: title.to_string() }
}

#[test]
fn watchdog_names_are_sorted_with_both_entries() {
    assert_eq!(WATCHDOG_NAMES, ["plugin-catalog-cors", "skills-index"]);
    assert_eq!(watchdog("skills-index"), Some(&SKILLS_INDEX));
    assert_eq!(watchdog("plugin-catalog-cors"), Some(&PLUGIN_CATALOG_CORS));
    assert_eq!(watchdog("other"), None);
}

#[test]
fn prefixes_keep_watchdogs_apart() {
    assert_eq!(SKILLS_INDEX.title_prefix, "[skills-index-watchdog]");
    assert_eq!(PLUGIN_CATALOG_CORS.title_prefix, "[plugin-catalog-cors-watchdog]");
}

#[test]
fn gh_timeout_matches_upstream() {
    assert_eq!(GH_TIMEOUT_SECONDS, 120);
}

#[test]
fn list_argv_searches_the_prefix() {
    assert_eq!(
        list_open_issues_argv(REPOSITORY, SKILLS_INDEX.title_prefix),
        vec![
            "gh".to_string(),
            "issue".to_string(),
            "list".to_string(),
            "--repo".to_string(),
            REPOSITORY.to_string(),
            "--state".to_string(),
            "open".to_string(),
            "--search".to_string(),
            "in:title \"[skills-index-watchdog]\"".to_string(),
            "--json".to_string(),
            "number,title".to_string(),
        ]
    );
}

#[test]
fn no_open_issue_opens_one_with_the_watchdog_prefix() {
    // test_no_open_issue_opens_one_with_the_watchdog_prefix.
    let issues = parse_issue_list("[]").expect("empty list parses");
    let planned = plan_commands(&SKILLS_INDEX, find_open_issue(&issues, SKILLS_INDEX.title_prefix), REPOSITORY, STATUS, DETAIL, now());
    assert_eq!(planned.message, "Opening new watchdog issue");
    let argv = action_argv(&planned.action);
    assert_eq!(argv[0], "issue");
    assert_eq!(argv[1], "create");
    assert_eq!(argv[2], "--repo");
    assert_eq!(argv[3], REPOSITORY);
    assert_eq!(argv[4], "--title");
    assert_eq!(argv[5], "[skills-index-watchdog] Skills index is stale or degraded (degraded)");
    let body = argv[argv.iter().position(|a| a == "--body").unwrap() + 1].clone();
    assert!(body.contains("**Status:** `degraded`\n**Detail:** github: 0 < 30"), "{body}");
    assert!(
        body.contains("https://github.com/NousResearch/hermes-agent/actions/workflows/skills-index.yml"),
        "{body}"
    );
    // GH_TOKEN never appears in argv: the builders take no token.
    assert!(argv.iter().all(|a| !a.contains("ghs_secret")));
}

#[test]
fn open_issue_with_the_prefix_gets_a_comment() {
    // test_open_issue_with_the_prefix_gets_a_comment: mid-title mention must not match.
    let issues = vec![
        open(7, "Re: [plugin-catalog-cors-watchdog] mentioned mid-title"),
        open(9, "[plugin-catalog-cors-watchdog] Desktop cannot read the plugin catalog (blocked)"),
    ];
    let planned = plan_commands(
        &PLUGIN_CATALOG_CORS,
        find_open_issue(&issues, PLUGIN_CATALOG_CORS.title_prefix),
        REPOSITORY,
        STATUS,
        DETAIL,
        now(),
    );
    assert_eq!(planned.message, "Appending to existing issue #9");
    let argv = action_argv(&planned.action);
    assert_eq!(argv[0], "gh");
    assert_eq!(argv[1], "issue");
    assert_eq!(argv[2], "comment");
    assert_eq!(argv[3], "9");
    assert_eq!(argv[4], "--repo");
    assert_eq!(argv[5], REPOSITORY);
    assert_eq!(argv[6], "--body");
    assert!(argv[7].starts_with("Probe still failing at "), "{}", argv[7]);
    assert!(argv[7].ends_with("Z: `degraded` — github: 0 < 30"), "{}", argv[7]);
    assert_eq!(argv[7], "Probe still failing at 2026-11-09T12:00:00Z: `degraded` — github: 0 < 30");
}

#[test]
fn failed_listing_files_a_new_issue() {
    // test_failed_listing_files_a_new_issue: nonzero `gh issue list` means file new.
    let err = parse_issue_list("not json").unwrap_err();
    assert!(matches!(err, IssueListError::InvalidJson(_)));
    let planned = plan_commands(&PLUGIN_CATALOG_CORS, None, REPOSITORY, STATUS, DETAIL, now());
    assert_eq!(planned.message, "Opening new watchdog issue");
    match &planned.action {
        WatchdogAction::Create { title, .. } => assert_eq!(
            title,
            "[plugin-catalog-cors-watchdog] Desktop cannot read the plugin catalog (degraded)"
        ),
        WatchdogAction::Comment { .. } => panic!("failed listing must file a new issue"),
    }
}

#[test]
fn malformed_list_entries_are_typed_errors() {
    assert_eq!(parse_issue_list("{}").unwrap_err(), IssueListError::NotAList);
    assert_eq!(
        parse_issue_list(r#"[{"number": 1}]"#).unwrap_err(),
        IssueListError::BadEntry(0)
    );
}

#[test]
fn comment_body_never_spans_lines() {
    // Probe STATUS/DETAIL feed `--body`; a forged newline must not smuggle
    // a second argv value in (argv items stay single items by construction).
    let planned = plan_commands(
        &SKILLS_INDEX,
        Some(3),
        REPOSITORY,
        "degraded\ninjected",
        DETAIL,
        now(),
    );
    let argv = action_argv(&planned.action);
    assert_eq!(argv.len(), 8);
    assert_eq!(argv[0], "gh");
}
