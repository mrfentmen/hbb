//! Parity oracles for `scripts/code_health/replay.py` @ `a6d60ed`.
//!
//! Upstream ships no dedicated replay test; every oracle below is derived
//! from the module source itself: the docstring command shapes, the GraphQL
//! page filter, the first-parent prefix loop, the `manifest.json` /
//! `replay.jsonl` writers, the exact print formats, and the `argparse`
//! surface (`--merged` / `--manifest`, `--limit`, `--out`).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use hermes_tools::code_health_replay::{Change, ChangeStatus, GhPrNode, ManifestRow};
use hermes_tools::code_health_replay::{ReplayArgs, ReplayBackend, ReplayFinding, SampleMode};
use hermes_tools::code_health_replay::{format_blocked_line, format_rule_line};
use hermes_tools::code_health_replay::{format_unmeasured_line, gh_search_argv, head_rev_arg};
use hermes_tools::code_health_replay::{in_scope, jsonl_error_row, jsonl_success_row};
use hermes_tools::code_health_replay::{keep_unallowed, manifest_json, manifest_row_from_range};
use hermes_tools::code_health_replay::{missing_base_error, parse_args, parse_manifest};
use hermes_tools::code_health_replay::{parse_search_page, rebase_prefix_len, replay_one};
use hermes_tools::code_health_replay::{search_query, sort_and_truncate, split_head_base_paths};
use hermes_tools::code_health_replay::{GRAPHQL_SEARCH_QUERY, summarize_run, tally};
use hermes_tools::code_health_replay::write_run_outputs;

// ── search query / gh argv ──────────────────────────────────────────────

#[test]
fn search_query_pins_window_and_qualifiers() {
    assert_eq!(
        search_query("2026-09-01..2026-09-30"),
        "repo:NousResearch/hermes-agent is:pr is:merged base:main \
         merged:2026-09-01..2026-09-30 sort:created-asc"
    );
}

#[test]
fn gh_argv_without_after_has_no_cursor_flag() {
    let argv = gh_search_argv("q", None);
    assert_eq!(argv.len(), 7);
    assert_eq!(&argv[..4], &["gh", "api", "graphql", "-f"]);
    assert_eq!(argv[4], format!("query={GRAPHQL_SEARCH_QUERY}"));
    assert_eq!(&argv[5..], &["-f", "q=q"]);
}

#[test]
fn gh_argv_with_after_appends_cursor_flag() {
    let argv = gh_search_argv("q", Some("c1"));
    assert_eq!(argv[argv.len() - 2..], ["-f".to_string(), "after=c1".to_string()]);
}

// ── search page parsing ─────────────────────────────────────────────────

const SEARCH_BODY: &str = r#"{"data": {"search": {
  "pageInfo": {"hasNextPage": true, "endCursor": "c1"},
  "nodes": [
    {"number": 30, "title": "B", "mergeCommit": {"oid": "h30"},
     "commits": {"totalCount": 2, "nodes": [{"commit": {"messageHeadline": "B"}}]}},
    {"number": 20, "title": "no merge", "mergeCommit": null,
     "commits": {"totalCount": 1, "nodes": []}},
    {"number": 50, "title": "A", "mergeCommit": {"oid": "h50"},
     "commits": {"totalCount": 1, "nodes": [{"commit": {"messageHeadline": "A"}}]}}
  ]}}}"#;

#[test]
fn parse_page_drops_prs_without_merge_commit() {
    let page = parse_search_page(SEARCH_BODY).expect("parse");
    assert_eq!(
        page.prs,
        vec![
            GhPrNode {
                number: 30,
                title: "B".to_string(),
                merge_oid: "h30".to_string(),
                total_commits: 2,
                headlines: vec!["B".to_string()],
            },
            GhPrNode {
                number: 50,
                title: "A".to_string(),
                merge_oid: "h50".to_string(),
                total_commits: 1,
                headlines: vec!["A".to_string()],
            },
        ]
    );
    assert!(page.has_next);
    assert_eq!(page.end_cursor.as_deref(), Some("c1"));
}

#[test]
fn parse_page_rejects_bad_json_and_bad_shape() {
    assert!(parse_search_page("not json").is_err());
    assert!(parse_search_page(r#"{"data": {}}"#).is_err());
    assert!(parse_search_page(r#"{"data": {"search": {}}}"#).is_err());
}

#[test]
fn sort_and_truncate_orders_by_number_then_caps() {
    let page = parse_search_page(SEARCH_BODY).expect("parse");
    // Input order is 30, 50; replay always replays in PR-number order.
    let one = sort_and_truncate(page.prs.clone(), 1);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].number, 30);
    let all = sort_and_truncate(page.prs, 300);
    assert_eq!(all.iter().map(|pr| pr.number).collect::<Vec<_>>(), vec![30, 50]);
}

// ── pr_range pure parts ─────────────────────────────────────────────────

#[test]
fn rebase_prefix_counts_leading_own_subjects() {
    let subjects: HashSet<String> = ["a".to_string(), "b".to_string()].into_iter().collect();
    let log = ["o1\0a", "o2\0b", "o3\0c"]
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>();
    assert_eq!(rebase_prefix_len(&subjects, &log), 2);
    // An unrelated head commit stops the scan immediately.
    let log = ["o0\0c", "o1\0a"]
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>();
    assert_eq!(rebase_prefix_len(&subjects, &log), 0);
    // Every first-parent row is ours: the whole window is the PR.
    let log = ["o1\0a", "o2\0b"]
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>();
    assert_eq!(rebase_prefix_len(&subjects, &log), 2);
    // A row without the %x00 separator ends the scan.
    let log = ["oops".to_string(), "o1\0a".to_string()];
    assert_eq!(rebase_prefix_len(&subjects, &log), 0);
}

#[test]
fn head_rev_arg_never_addresses_head_itself() {
    assert_eq!(head_rev_arg("abc", 3), "abc~3");
    // Upstream `head~max(k, 1)`: k = 0 still steps to the parent.
    assert_eq!(head_rev_arg("abc", 0), "abc~1");
}

#[test]
fn manifest_row_error_shape_matches_except_branch() {
    let row = manifest_row_from_range(7, "T", Err("boom".to_string()));
    assert_eq!(row.base, "");
    assert_eq!(row.head, "error: boom");
    let row = manifest_row_from_range(
        7,
        "T",
        Ok(("base-sha".to_string(), "head-sha".to_string())),
    );
    assert_eq!(
        row,
        ManifestRow {
            number: 7,
            title: "T".to_string(),
            base: "base-sha".to_string(),
            head: "head-sha".to_string(),
        }
    );
}

// ── manifest.json bytes ─────────────────────────────────────────────────

#[test]
fn manifest_json_matches_python_indent_one() {
    let rows = vec![
        ManifestRow {
            number: 7,
            title: "caf\u{e9} \"q\"".to_string(),
            base: "b".to_string(),
            head: "h".to_string(),
        },
        ManifestRow {
            number: 9,
            title: "plain".to_string(),
            base: "".to_string(),
            head: "error: no base revision".to_string(),
        },
    ];
    let mut expected = [
        "[",
        " {",
        "  \"number\": 7,",
        "  \"title\": \"caf\\u00e9 \\\"q\\\"\",",
        "  \"base\": \"b\",",
        "  \"head\": \"h\"",
        " },",
        " {",
        "  \"number\": 9,",
        "  \"title\": \"plain\",",
        "  \"base\": \"\",",
        "  \"head\": \"error: no base revision\"",
        " }",
        "]",
    .join("\n");
    expected.push('\n');
    assert_eq!(manifest_json(&rows), expected);
}

#[test]
fn manifest_json_empty_is_brackets_plus_newline() {
    assert_eq!(manifest_json(&[]), "[]\n");
}

#[test]
fn parse_manifest_round_trips_and_strips_bom() {
    let rows = vec![ManifestRow {
        number: 7,
        title: "T".to_string(),
        base: "b".to_string(),
        head: "h".to_string(),
    }];
    let parsed = parse_manifest(&manifest_json(&rows)).expect("parse");
    assert_eq!(parsed, rows);
    let parsed = parse_manifest(&format!("\u{FEFF}{}", manifest_json(&rows))).expect("bom");
    assert_eq!(parsed, rows);
    assert!(parse_manifest("[]\n").expect("empty").is_empty());
    assert!(parse_manifest("{}").is_err());
}

// ── in_scope ────────────────────────────────────────────────────────────

#[test]
fn in_scope_matches_config_language_split() {
    assert_eq!(in_scope("agent/foo.py"), Some("py"));
    assert_eq!(in_scope("tools/bar.ts"), Some("ts"));
    assert_eq!(in_scope("tools/bar.tsx"), Some("ts"));
    assert_eq!(in_scope("tools/bar.mts"), Some("ts"));
    assert_eq!(in_scope("tools/bar.cts"), Some("ts"));
    assert_eq!(in_scope("notes.md"), None);
    assert_eq!(in_scope("Makefile"), None);
    // Excluded trees are never measured.
    assert_eq!(in_scope("website/x.py"), None);
    assert_eq!(in_scope("pkg/node_modules/x.py"), None);
    assert_eq!(in_scope("node_modules/x.py"), None);
    assert_eq!(in_scope("tools/x.d.ts"), None);
    assert_eq!(in_scope("tools/dist/x.ts"), None);
    assert_eq!(in_scope("tools/build/x.ts"), None);
    assert_eq!(in_scope("tools/generated/x.ts"), None);
    assert_eq!(in_scope("tools/x.generated.ts"), None);
}

#[test]
fn split_head_base_paths_filters_sorts_and_dedupes() {
    let changes = vec![
        Change {
            status: ChangeStatus::Modified,
            old: Some("b.py".to_string()),
            new: Some("a.py".to_string()),
        },
        Change {
            status: ChangeStatus::Modified,
            old: Some("a.py".to_string()),
            new: Some("a.py".to_string()),
        },
        Change {
            status: ChangeStatus::Deleted,
            old: Some("gone.py".to_string()),
            new: None,
        },
        Change {
            status: ChangeStatus::Added,
            old: None,
            new: Some("website/skip.py".to_string()),
        },
    ];
    let (head, base) = split_head_base_paths(&changes);
    assert_eq!(head, vec!["a.py".to_string()]);
    assert_eq!(base, vec!["a.py".to_string(), "b.py".to_string(), "gone.py".to_string()]);
}

#[test]
fn change_status_round_trips_single_letters() {
    for (code, status) in [
        ('A', ChangeStatus::Added),
        ('M', ChangeStatus::Modified),
        ('D', ChangeStatus::Deleted),
        ('R', ChangeStatus::Renamed),
    ] {
        assert_eq!(ChangeStatus::from_char(code), Some(status));
        assert_eq!(status.as_char(), code);
    }
    assert_eq!(ChangeStatus::from_char('X'), None);
}

// ── findings filter / jsonl rows ────────────────────────────────────────

fn finding(rule: &str, blocking: bool, allowed: Option<&str>) -> ReplayFinding {
    ReplayFinding {
        path: "a.py".to_string(),
        rule: rule.to_string(),
        scope: "f".to_string(),
        line: 3,
        detail: "d".to_string(),
        blocking,
        allowed_reason: allowed.map(str::to_string),
    }
}

#[test]
fn keep_unallowed_drops_waived_findings_only() {
    let kept = keep_unallowed(vec![
        finding("S110", true, None),
        finding("BLE001", true, Some("ok -- why")),
    ]);
    assert_eq!(kept, vec![finding("S110", true, None)]);
}

#[test]
fn jsonl_rows_match_python_default_separators() {
    let row = ManifestRow {
        number: 7,
        title: "T".to_string(),
        base: "b".to_string(),
        head: "h".to_string(),
    };
    assert_eq!(
        jsonl_success_row(&row, &[finding("S110", true, None)]),
        r#"{"number": 7, "title": "T", "base": "b", "head": "h", "findings": [{"path": "a.py", "rule": "S110", "scope": "f", "line": 3, "detail": "d", "blocking": true, "allowed_reason": null}]}"#
    );
    assert_eq!(
        jsonl_error_row(&row, "boom"),
        r#"{"number": 7, "title": "T", "base": "b", "head": "h", "error": "boom"}"#
    );
}

#[test]
fn missing_base_error_prefers_head_text() {
    let row = ManifestRow {
        number: 7,
        title: "T".to_string(),
        base: String::new(),
        head: "error: x".to_string(),
    };
    assert_eq!(missing_base_error(&row), "error: x");
    let row = ManifestRow {
        head: String::new(),
        ..row
    };
    assert_eq!(missing_base_error(&row), "no base revision");
}

// ── tally / summary prints ──────────────────────────────────────────────

#[test]
fn tally_counts_findings_prs_and_blocked() {
    let totals = tally(&[
        vec![finding("S110", true, None), finding("BLE001", false, None)],
        vec![finding("S110", true, None)],
        vec![],
    ]);
    assert_eq!(totals.blocked_prs, 2);
    assert_eq!(
        totals.rule_counts,
        vec![
            ("S110".to_string(), 2, 2),
            ("BLE001".to_string(), 1, 1),
        ]
    );
}

#[test]
fn tally_breaks_count_ties_by_first_seen() {
    let totals = tally(&[vec![finding("AAA", false, None), finding("BBB", false, None)]]);
    assert_eq!(
        totals.rule_counts,
        vec![("AAA".to_string(), 1, 1), ("BBB".to_string(), 1, 1)]
    );
}

#[test]
fn summary_prints_match_upstream_format_exactly() {
    assert_eq!(format_rule_line("S110", 3, 2), "S110        findings    3  PRs    2");
    assert_eq!(
        format_blocked_line(2, 5),
        "2 of 5 measured PRs had at least one blocking finding"
    );
    assert_eq!(
        format_unmeasured_line(&[9], 3, &PathBuf::from("out/replay.jsonl")),
        "1 of 3 PRs could not be measured: #9 (errors in out/replay.jsonl)"
    );
}

#[test]
fn summarize_run_sets_exit_code_on_unmeasured() {
    let ok = summarize_run(
        &[vec![finding("S110", true, None)]],
        &[],
        1,
        &PathBuf::from("out/replay.jsonl"),
    );
    assert_eq!(ok.exit_code, 0);
    assert_eq!(ok.unmeasured_line, None);
    assert_eq!(ok.rule_lines, vec!["S110        findings    1  PRs    1".to_string()]);
    assert_eq!(ok.blocked_line, "1 of 1 measured PRs had at least one blocking finding");

    let failed = summarize_run(&[vec![]], &[9], 2, &PathBuf::from("out/replay.jsonl"));
    assert_eq!(failed.exit_code, 1);
    assert_eq!(failed.blocked_line, "0 of 1 measured PRs had at least one blocking finding");
    assert_eq!(
        failed.unmeasured_line.as_deref(),
        Some("1 of 2 PRs could not be measured: #9 (errors in out/replay.jsonl)")
    );
}

// ── argparse surface ────────────────────────────────────────────────────

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|s| s.to_string()).collect()
}

#[test]
fn parse_args_merged_defaults_limit() {
    let args = parse_args(&argv(&["replay", "--merged", "2026-09-01..2026-09-30", "--out", "d"]))
        .expect("parse");
    assert_eq!(
        args,
        ReplayArgs {
            mode: SampleMode::Merged("2026-09-01..2026-09-30".to_string()),
            limit: 300,
            out: PathBuf::from("d"),
        }
    );
}

#[test]
fn parse_args_manifest_and_equals_forms() {
    let args = parse_args(&argv(&[
        "replay",
        "--manifest=m.json",
        "--limit=10",
        "--out=d",
    ]))
    .expect("parse");
    assert_eq!(
        args,
        ReplayArgs {
            mode: SampleMode::Manifest(PathBuf::from("m.json")),
            limit: 10,
            out: PathBuf::from("d"),
        }
    );
}

#[test]
fn parse_args_rejects_bad_combinations() {
    assert!(parse_args(&argv(&["replay", "--out", "d"])).is_err());
    assert!(parse_args(&argv(&["replay", "--merged", "w", "--manifest", "m", "--out", "d"]))
        .is_err());
    assert!(parse_args(&argv(&["replay", "--merged", "w"])).is_err());
    assert!(parse_args(&argv(&["replay", "--merged", "w", "--out", "d", "--limit", "x"]))
        .is_err());
    assert!(parse_args(&argv(&["replay", "--merged", "w", "--out", "d", "--nope"])).is_err());
}

// ── replay_one orchestration ────────────────────────────────────────────

/// Test double for the sibling lanes (measure/compare/gitio): records the
/// context it was given and returns scripted values. Lives in `tests/`, so
/// it is unreachable from production code.
struct FakeBackend {
    changes: Vec<Change>,
    known_env: HashSet<String>,
    first_party_base: HashSet<String>,
    first_party_head: HashSet<String>,
    moves: HashMap<String, String>,
    seen_context: Option<(HashSet<String>, HashSet<String>)>,
    compare_findings: Vec<ReplayFinding>,
}

impl FakeBackend {
    fn new(changes: Vec<Change>, compare_findings: Vec<ReplayFinding>) -> Self {
        Self {
            changes,
            known_env: HashSet::from(["HERMES_HOME".to_string()]),
            first_party_base: HashSet::from(["agent".to_string()]),
            first_party_head: HashSet::from(["tools".to_string()]),
            moves: HashMap::new(),
            seen_context: None,
            compare_findings,
        }
    }
}

impl ReplayBackend for FakeBackend {
    type BaseMap = ();
    type HeadMap = ();

    fn changed_files(&self, _base: &str, _head: &str) -> Result<Vec<Change>, String> {
        Ok(self.changes.clone())
    }

    fn known_env_names(&self, _rev: &str) -> Result<HashSet<String>, String> {
        Ok(self.known_env.clone())
    }

    fn first_party_names(&self, rev: &str) -> Result<HashSet<String>, String> {
        Ok(if rev == "base" {
            self.first_party_base.clone()
        } else {
            self.first_party_head.clone()
        })
    }

    fn module_moves(
        &self,
        _head: &str,
        _changes: &[Change],
    ) -> Result<HashMap<String, String>, String> {
        Ok(self.moves.clone())
    }

    fn set_measure_context(&mut self, known_env: HashSet<String>, first_party: HashSet<String>) {
        self.seen_context = Some((known_env, first_party));
    }

    fn measure_base(&self, _rev: &str, _paths: &[String]) -> Result<Self::BaseMap, String> {
        Ok(())
    }

    fn measure_head(&self, _rev: &str, _paths: &[String]) -> Result<Self::HeadMap, String> {
        Ok(())
    }

    fn compare(
        &self,
        _base: &Self::BaseMap,
        _head: &Self::HeadMap,
        _changes: &[Change],
        _moves: &HashMap<String, String>,
    ) -> Vec<ReplayFinding> {
        self.compare_findings.clone()
    }

    fn apply_allows(&self, _findings: &mut [ReplayFinding], _head: &Self::HeadMap) {}
}

fn touched_change() -> Change {
    Change {
        status: ChangeStatus::Modified,
        old: Some("a.py".to_string()),
        new: Some("a.py".to_string()),
    }
}

#[test]
fn replay_one_returns_only_unallowed_findings() {
    let mut backend = FakeBackend::new(
        vec![touched_change()],
        vec![finding("S110", true, None), finding("BLE001", true, Some("ok -- why"))],
    );
    let findings = replay_one(&mut backend, "base", "head").expect("replay");
    assert_eq!(findings, vec![finding("S110", true, None)]);
    // The measurer context is the base env plus the union of both parties.
    let (known, first_party) = backend.seen_context.expect("context was set");
    assert_eq!(known, HashSet::from(["HERMES_HOME".to_string()]));
    assert_eq!(first_party, HashSet::from(["agent".to_string(), "tools".to_string()]));
}

#[test]
fn replay_one_short_circuits_when_no_head_path_is_in_scope() {
    let mut backend = FakeBackend::new(
        vec![Change {
            status: ChangeStatus::Deleted,
            old: Some("gone.py".to_string()),
            new: None,
        }],
        vec![finding("S110", true, None)],
    );
    let findings = replay_one(&mut backend, "base", "head").expect("replay");
    assert!(findings.is_empty());
    assert_eq!(backend.seen_context, None);
}

#[test]
fn write_run_outputs_creates_manifest_and_jsonl() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("run");
    let rows = vec![ManifestRow {
        number: 7,
        title: "T".to_string(),
        base: "b".to_string(),
        head: "h".to_string(),
    }];
    let lines = vec![
        jsonl_success_row(&rows[0], &[finding("S110", true, None)]),
        jsonl_error_row(&rows[0], "boom"),
    ];
    write_run_outputs(&out, &manifest_json(&rows), &lines).expect("write");
    let manifest = std::fs::read_to_string(out.join("manifest.json")).expect("read manifest");
    assert_eq!(manifest, manifest_json(&rows));
    let jsonl = std::fs::read_to_string(out.join("replay.jsonl")).expect("read jsonl");
    assert_eq!(jsonl, lines.join("\n") + "\n");
}
