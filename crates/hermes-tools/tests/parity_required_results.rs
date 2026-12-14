//! Parity oracles for `scripts/ci/required_results.py` @ a6d60ed.
//!
//! Derived from upstream `tests/ci/test_required_results.py` (328 LOC):
//! status policy, selected update-consumer lanes, release exclusion, empty
//! `needs`, CLI exit codes/output, and every `--allow-superseded` delegation
//! case (live twin, wrong SHA/workflow/event, branch/repository isolation,
//! fork-approval attempts, forward-only delegation, pagination bounds,
//! fail-closed API errors, and no-API on real failures).
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use hermes_tools::required_results::{
    DEFERRED_JOBS, EXCLUDED_JOBS, LIVE_STATUSES, MAX_RUN_PAGES, NEEDS_JSON_OUTPUT, RUNS_PER_PAGE,
    UPDATE_CONSUMER_LANES, FetchError, JobEntry, Verdict, append_github_output_line,
    compact_json, compact_results, duplicate_notice, entry_order, evaluate_gate,
    evaluate_value_needs, find_superseding_run, gate_exit_code, head_identity, lookup_failure_message,
    needs_json_line, only_cancellations, parse_gate_args, parse_needs, render_report,
    success_line, superseding_run_id_for, visible_report_lines,
};
use serde_json::{Value, json};

fn entry(result: Option<&str>) -> JobEntry {
    JobEntry {
        result: result.map(str::to_string),
        outputs: BTreeMap::new(),
    }
}

fn needs_map(pairs: &[(&str, JobEntry)]) -> BTreeMap<String, JobEntry> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), v.clone()))
        .collect()
}

fn own_value() -> Value {
    json!({
        "id": 1,
        "run_attempt": 1,
        "workflow_id": 7,
        "head_sha": "abc",
        "event": "pull_request",
        "status": "in_progress",
        "conclusion": null,
        "run_started_at": "2026-11-09T11:45:30Z",
        "head_branch": "fix/x",
        "head_repository": {"id": 99}
    })
}

fn cancelled_detect_needs_value() -> BTreeMap<String, JobEntry> {
    // `detect` with an empty outputs object, exactly like upstream.
    let mut map = BTreeMap::new();
    map.insert(
        "detect".to_string(),
        JobEntry {
            result: Some("cancelled".to_string()),
            outputs: BTreeMap::new(),
        },
    );
    map.insert(
        "tests".to_string(),
        JobEntry {
            result: Some("skipped".to_string()),
            outputs: BTreeMap::new(),
        },
    );
    map
}

fn dup_run(patch: &serde_json::Map<String, Value>) -> Value {
    let mut base = own_value();
    let obj = base.as_object_mut().expect("own object");
    for (k, v) in patch {
        obj.insert(k.clone(), v.clone());
    }
    base
}

fn patch(pairs: &[(&str, Value)]) -> serde_json::Map<String, Value> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), v.clone()))
        .collect()
}

fn fake_fetch(
    own: Value,
    extra: Vec<Value>,
    attempt1: &str,
) -> (
    Rc<RefCell<Vec<String>>>,
    impl Fn(&str) -> Result<Value, FetchError>,
) {
    let calls: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let calls_inner = Rc::clone(&calls);
    let own_id = own.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
    let own_wf = own
        .get("workflow_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(7);
    let listing: Vec<Value> = std::iter::once(own.clone()).chain(extra).collect();
    let attempt1 = attempt1.to_string();
    let own_clone = own.clone();
    let fetch = move |path: &str| -> Result<Value, FetchError> {
        calls_inner.borrow_mut().push(path.to_string());
        if path == format!("repos/o/r/actions/runs/{own_id}") {
            return Ok(own_clone.clone());
        }
        if path == format!("repos/o/r/actions/runs/{own_id}/attempts/1") {
            return Ok(json!({"conclusion": attempt1}));
        }
        let (route, query) = match path.split_once('?') {
            Some((r, q)) => (r, q),
            None => (path, ""),
        };
        assert_eq!(
            route,
            format!("repos/o/r/actions/workflows/{own_wf}/runs"),
            "unexpected route {path}"
        );
        let mut params: BTreeMap<String, String> = BTreeMap::new();
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                params.insert(k.to_string(), v.to_string());
            }
        }
        let head_sha = params.get("head_sha").cloned().unwrap_or_default();
        let event = params.get("event").cloned().unwrap_or_default();
        let per_page: usize = params
            .get("per_page")
            .and_then(|v| v.parse().ok())
            .unwrap_or(100);
        let page: usize = params.get("page").and_then(|v| v.parse().ok()).unwrap_or(1);
        let matching: Vec<Value> = listing
            .iter()
            .filter(|run| {
                run.get("workflow_id").and_then(|v| v.as_i64()) == Some(own_wf)
                    && run.get("head_sha").and_then(|v| v.as_str()).unwrap_or("") == head_sha
                    && run.get("event").and_then(|v| v.as_str()).unwrap_or("") == event
            })
            .cloned()
            .collect();
        let start = (page - 1) * per_page;
        let slice = if start >= matching.len() {
            Vec::new()
        } else {
            matching[start..std::cmp::min(start + per_page, matching.len())].to_vec()
        };
        Ok(json!({"total_count": matching.len(), "workflow_runs": slice}))
    };
    (calls, fetch)
}

fn run_with_flag(
    needs: &BTreeMap<String, JobEntry>,
    allow: bool,
    run_id: i64,
    fetch: &dyn Fn(&str) -> Result<Value, FetchError>,
) -> (i32, String) {
    let verdict = evaluate_gate(needs, false);
    let compact = compact_results(needs);
    let mut out = String::new();
    out.push_str(&needs_json_line(&compact));
    out.push('\n');
    let mut duplicate: Option<i64> = None;
    if allow && only_cancellations(needs, &verdict) {
        match superseding_run_id_for("o/r", run_id, fetch) {
            Ok(found) => duplicate = found,
            Err(e) => {
                out.push_str(&lookup_failure_message(&e));
                out.push('\n');
            }
        }
    }
    for line in visible_report_lines(&render_report(needs, &verdict), duplicate) {
        out.push_str(&line);
        out.push('\n');
    }
    let code = gate_exit_code(&verdict, duplicate);
    if duplicate.is_some() {
        out.push_str(&duplicate_notice(duplicate.unwrap_or(0)));
        out.push('\n');
    } else if verdict.ok {
        out.push_str(success_line(false));
        out.push('\n');
    }
    (code, out)
}

fn cancelled_twins(count: usize, first_id: i64) -> Vec<Value> {
    (0..count)
        .map(|i| {
            dup_run(&patch(&[
                ("id", json!(first_id + i as i64)),
                ("status", json!("completed")),
                ("conclusion", json!("cancelled")),
            ]))
        })
        .collect()
}

#[test]
fn status_policy_matches_upstream_matrix() {
    let jobs = ["tests", "osv-scanner", "repo-guards", "e2e-desktop"];
    let cases: &[(Option<&str>, bool, bool)] = &[
        (Some("success"), true, true),
        (Some("skipped"), false, true),
        (Some("failure"), false, false),
        (Some("cancelled"), false, false),
        (Some("with-status"), false, false),
        (Some("action_required"), false, false),
        (Some("unknown"), false, false),
        (None, false, false),
    ];
    for release in [false, true] {
        for job in jobs {
            for (result, ordinary, excluded) in cases {
                let expected = if job == "e2e-desktop" {
                    *excluded
                } else {
                    *ordinary
                };
                let expected = if *result == Some("skipped") && !release {
                    true
                } else {
                    expected
                };
                let needs = needs_map(&[(job, entry(*result))]);
                let verdict = evaluate_gate(&needs, release);
                let expected_verdict = Verdict {
                    ok: expected,
                    failed: if expected {
                        Vec::new()
                    } else {
                        vec![job.to_string()]
                    },
                    allowed_skips: if expected && *result == Some("skipped") {
                        vec![job.to_string()]
                    } else {
                        Vec::new()
                    },
                };
                assert_eq!(verdict, expected_verdict, "job={job} result={result:?} release={release}");
            }
        }
    }
}

#[test]
fn selected_update_consumers_must_succeed() {
    let lanes: &[(&str, &[&str])] = &[
        ("python", &["tests", "tests-os"]),
        ("e2e", &["tests", "tests-os"]),
        ("e2e_upgrade", &["tests", "tests-os"]),
        ("desktop_updater", &["tests-os"]),
        ("e2e_desktop_update", &["e2e-desktop-update"]),
        ("remote_backends", &["remote-backends"]),
        ("catalog", &["catalog-tests"]),
    ];
    for (lane, jobs) in lanes {
        for result in ["skipped", "absent", "success"] {
            let mut needs = BTreeMap::new();
            needs.insert(
                "detect".to_string(),
                JobEntry {
                    result: Some("success".to_string()),
                    outputs: [(lane.to_string(), Value::String("true".to_string()))]
                        .into_iter()
                        .collect(),
                },
            );
            if result != "absent" {
                for job in *jobs {
                    needs.insert((*job).to_string(), entry(Some(result)));
                }
            }
            let verdict = evaluate_gate(&needs, false);
            assert_eq!(verdict.ok, result == "success", "lane={lane} result={result}");
            assert_eq!(
                verdict.failed,
                if result == "success" {
                    Vec::<String>::new()
                } else {
                    jobs.iter().map(|s| (*s).to_string()).collect()
                },
                "lane={lane} result={result}"
            );
            assert!(verdict.allowed_skips.is_empty());
            // False string outputs must not arm a job merely because they are truthy.
            let mut off = needs.clone();
            if let Some(detect) = off.get_mut("detect") {
                detect
                    .outputs
                    .insert(lane.to_string(), Value::String("false".to_string()));
            }
            assert!(evaluate_gate(&off, false).ok, "lane={lane} false must not arm");
        }
    }
}

#[test]
fn boolean_true_lane_output_selects_consumer() {
    let mut needs = BTreeMap::new();
    needs.insert(
        "detect".to_string(),
        JobEntry {
            result: Some("success".to_string()),
            outputs: [("python".to_string(), Value::Bool(true))]
                .into_iter()
                .collect(),
        },
    );
    let verdict = evaluate_gate(&needs, false);
    assert!(!verdict.ok);
    assert!(verdict.failed.contains(&"tests".to_string()));
    assert!(verdict.failed.contains(&"tests-os".to_string()));
}

#[test]
fn release_exclusion_policy_is_deferred_desktop_only() {
    assert_eq!(EXCLUDED_JOBS, &["e2e-desktop"]);
    assert_eq!(DEFERRED_JOBS, &["e2e-desktop"]);
}

#[test]
fn update_consumer_lanes_match_upstream() {
    let expected: BTreeMap<&str, Vec<&str>> = [
        ("tests", vec!["python", "e2e", "e2e_upgrade"]),
        (
            "tests-os",
            vec!["python", "desktop_updater", "e2e", "e2e_upgrade"],
        ),
        ("e2e-desktop-update", vec!["e2e_desktop_update"]),
        ("remote-backends", vec!["remote_backends"]),
        ("catalog-tests", vec!["catalog"]),
    ]
    .into_iter()
    .collect();
    let actual: BTreeMap<&str, Vec<&str>> = UPDATE_CONSUMER_LANES
        .iter()
        .map(|(job, keys)| (*job, keys.to_vec()))
        .collect();
    assert_eq!(actual, expected);
    assert!(LIVE_STATUSES.contains(&"queued"));
    assert!(LIVE_STATUSES.contains(&"in_progress"));
    assert!(LIVE_STATUSES.contains(&"waiting"));
    assert!(LIVE_STATUSES.contains(&"pending"));
    assert!(LIVE_STATUSES.contains(&"requested"));
    assert_eq!(RUNS_PER_PAGE, 100);
    assert_eq!(MAX_RUN_PAGES, 10);
    assert_eq!(NEEDS_JSON_OUTPUT, "needs-json");
}

#[test]
fn empty_needs_fails_closed() {
    for release in [false, true] {
        let empty: BTreeMap<String, JobEntry> = BTreeMap::new();
        assert_eq!(
            evaluate_gate(&empty, release),
            Verdict {
                ok: false,
                failed: vec!["<no-needs>".to_string()],
                allowed_skips: Vec::new(),
            }
        );
        assert_eq!(compact_results(&empty), BTreeMap::new());
        assert_eq!(evaluate_value_needs(&Value::Null, release).ok, false);
        assert_eq!(
            parse_needs(&Value::Null),
            BTreeMap::new(),
            "null needs parses to empty"
        );
    }
}

#[test]
fn stdin_shapes_exit_codes_and_report_output() {
    let cases: &[(bool, Vec<(&str, &str)>, i32, &str)] = &[
        (
            true,
            vec![("detect", "success"), ("e2e-desktop", "skipped")],
            0,
            "All checks passed",
        ),
        (
            true,
            vec![
                ("detect", "success"),
                ("e2e-desktop", "success"),
                ("lint", "failure"),
                ("repo-guards", "skipped"),
                ("tests", "skipped"),
            ],
            1,
            "::error::3 job(s) failed: lint, repo-guards, tests",
        ),
        (
            false,
            vec![("tests", "failure")],
            1,
            "::error::1 job(s) failed: tests",
        ),
    ];
    for (release, results, code, report) in cases {
        let needs: BTreeMap<String, JobEntry> = results
            .iter()
            .map(|(name, result)| ((*name).to_string(), entry(Some(*result))))
            .collect();
        let verdict = evaluate_gate(&needs, *release);
        assert_eq!(gate_exit_code(&verdict, None), *code);
        let report_lines = render_report(&needs, &verdict);
        assert!(
            report_lines.iter().any(|line| line == *report),
            "missing {report} in {report_lines:?}"
        );
        let compact = compact_results(&needs);
        let expected_compact: BTreeMap<String, String> = results
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        assert_eq!(compact, expected_compact);
        let line = needs_json_line(&compact);
        assert!(line.starts_with(&format!("{NEEDS_JSON_OUTPUT}=")));
        let payload = line.split_once('=').unwrap().1;
        let parsed: BTreeMap<String, String> = serde_json::from_str(payload).expect("json");
        assert_eq!(parsed, expected_compact);
        for (name, result) in *results {
            assert!(report_lines.iter().any(|l| l == &format!(
                "{} {name}: {result}",
                if *result == "success" {
                    "✅"
                } else if *result == "skipped" {
                    "⏭️"
                } else {
                    "❌"
                }
            )));
        }
        if verdict.ok {
            assert_eq!(success_line(*release), *report);
        }
    }
}

#[test]
fn compact_json_uses_python_separators() {
    let compact: BTreeMap<String, String> = [("a".to_string(), "b".to_string())]
        .into_iter()
        .collect();
    assert_eq!(compact_json(&compact), r#"{"a": "b"}"#);
    assert_eq!(compact_json(&BTreeMap::new()), "{}");
}

#[test]
fn github_output_append_writes_needs_json_line() {
    let dir = tempfile::TempDir::new().expect("tmp dir");
    let path = dir.path().join("github-output.txt");
    std::env::set_var("GITHUB_OUTPUT", path.as_os_str());
    let compact: BTreeMap<String, String> =
        [("tests".to_string(), "failure".to_string())]
            .into_iter()
            .collect();
    let line = needs_json_line(&compact);
    append_github_output_line(&line).expect("append");
    let body = std::fs::read_to_string(&path).expect("read output");
    assert_eq!(body, format!("{line}\n"));
    std::env::remove_var("GITHUB_OUTPUT");
}

#[test]
fn cancelled_duplicate_passes_when_twin_is_live() {
    for (status, conclusion) in [
        ("pending", Value::Null),
        ("queued", Value::Null),
        ("in_progress", Value::Null),
        ("completed", json!("success")),
    ] {
        let other = dup_run(&patch(&[
            ("status", json!(status)),
            ("conclusion", conclusion),
        ]));
        let (_calls, fetch) = fake_fetch(own_value(), vec![other], "cancelled");
        let needs = cancelled_detect_needs_value();
        let verdict = evaluate_gate(&needs, false);
        assert!(!verdict.ok);
        assert!(only_cancellations(&needs, &verdict));
        let (code, out) = run_with_flag(&needs, true, 1, &fetch);
        assert_eq!(code, 0, "status={status}");
        assert!(out.contains("run 2 on the same head SHA"), "out={out}");
        assert!(!out.contains("::error::"), "out={out}");
        assert!(out.contains("detect: cancelled"), "out={out}");
        assert_eq!(_calls.borrow().len(), 2);
    }
}

#[test]
fn cancelled_run_without_live_twin_still_fails() {
    let completed_cancelled = dup_run(&patch(&[
        ("status", json!("completed")),
        ("conclusion", json!("cancelled")),
    ]));
    let completed_failure = dup_run(&patch(&[
        ("status", json!("completed")),
        ("conclusion", json!("failure")),
    ]));
    let cases: Vec<Option<Value>> = vec![
        None,
        Some(completed_cancelled),
        Some(completed_failure),
        Some(dup_run(&patch(&[("head_sha", json!("def"))]))),
        Some(dup_run(&patch(&[("workflow_id", json!(8))]))),
        Some(dup_run(&patch(&[("event", json!("push"))]))),
    ];
    for other in cases {
        let extra = other.into_iter().collect::<Vec<_>>();
        let (_calls, fetch) = fake_fetch(own_value(), extra, "cancelled");
        let needs = cancelled_detect_needs_value();
        let (code, out) = run_with_flag(&needs, true, 1, &fetch);
        assert_eq!(code, 1, "out={out}");
        assert!(out.contains("::error::1 job(s) failed: detect"), "out={out}");
    }
}

#[test]
fn find_superseding_run_ignores_twin_of_another_sha_workflow_or_event() {
    let own = own_value();
    for other in [
        dup_run(&patch(&[("head_sha", json!("def"))])),
        dup_run(&patch(&[("workflow_id", json!(8))])),
        dup_run(&patch(&[("event", json!("push"))])),
    ] {
        assert_eq!(find_superseding_run(&own, &[other]), None);
    }
}

#[test]
fn twin_from_another_branch_or_repository_cannot_carry_verdict() {
    let cases: Vec<(Value, Value)> = vec![
        (own_value(), dup_run(&patch(&[("head_branch", json!("other"))]))),
        (
            own_value(),
            dup_run(&patch(&[("head_repository", json!({"id": 100}))])),
        ),
        (
            own_value(),
            dup_run(&patch(&[("head_repository", Value::Null)])),
        ),
        (
            {
                let mut own = own_value();
                own.as_object_mut().unwrap().insert(
                    "head_repository".to_string(),
                    Value::Null,
                );
                own
            },
            dup_run(&patch(&[("head_repository", Value::Null)])),
        ),
        (
            {
                let mut own = own_value();
                own.as_object_mut()
                    .unwrap()
                    .insert("head_branch".to_string(), Value::Null);
                own
            },
            dup_run(&patch(&[("head_branch", Value::Null)])),
        ),
    ];
    for (own, other) in cases {
        let (_calls, fetch) = fake_fetch(own.clone(), vec![other], "cancelled");
        let gate_needs = cancelled_detect_needs_value();
        let verdict = evaluate_gate(&gate_needs, false);
        assert!(only_cancellations(&gate_needs, &verdict));
        let own_id = own.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
        let found =
            superseding_run_id_for("o/r", own_id, &fetch).expect("lookup runs");
        assert_eq!(found, None);
        let (code, out) = run_with_flag(&gate_needs, true, own_id, &fetch);
        assert_eq!(code, 1, "out={out}");
        assert!(out.contains("::error::1 job(s) failed: detect"));
    }
}

#[test]
fn approved_fork_duplicate_delegates_to_later_starter() {
    let approved = {
        let mut own = own_value();
        let obj = own.as_object_mut().unwrap();
        obj.insert("id".to_string(), json!(2));
        obj.insert("run_attempt".to_string(), json!(2));
        own
    };
    let cases = [
        ("action_required", json!("2026-11-09T11:45:33Z"), 0),
        ("cancelled", json!("2026-11-09T11:45:33Z"), 1),
        ("action_required", json!("2026-11-09T11:45:29Z"), 1),
    ];
    for (attempt1, started, code) in cases {
        let other = dup_run(&patch(&[
            ("id", json!(1)),
            ("run_attempt", json!(2)),
            ("run_started_at", started),
        ]));
        let (_calls, fetch) = fake_fetch(approved.clone(), vec![other], attempt1);
        let needs = cancelled_detect_needs_value();
        let (got, _) = run_with_flag(&needs, true, 2, &fetch);
        assert_eq!(got, code, "attempt1={attempt1}");
    }
}

#[test]
fn higher_id_twin_started_earlier_cannot_carry_verdict() {
    let mut own = own_value();
    own.as_object_mut().unwrap().insert(
        "run_started_at".to_string(),
        json!("2026-11-09T11:45:33Z"),
    );
    assert_eq!(find_superseding_run(&own, &[dup_run(&patch(&[]))]), None);
}

#[test]
fn delegation_only_points_forward_from_first_attempt() {
    let cases: Vec<(Value, Value)> = vec![
        (
            dup_run(&patch(&[("id", json!(2))])),
            dup_run(&patch(&[("id", json!(1))])),
        ),
        (
            dup_run(&patch(&[("id", json!(2))])),
            dup_run(&patch(&[
                ("id", json!(1)),
                ("status", json!("completed")),
                ("conclusion", json!("success")),
            ])),
        ),
        (
            dup_run(&patch(&[("run_attempt", json!(2))])),
            dup_run(&patch(&[])),
        ),
        (
            dup_run(&patch(&[("run_attempt", json!(3))])),
            dup_run(&patch(&[])),
        ),
        (
            dup_run(&patch(&[("run_attempt", Value::Null)])),
            dup_run(&patch(&[])),
        ),
    ];
    for (own, other) in cases {
        let own_id = own.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
        let (_calls, fetch) =
            fake_fetch(own.clone(), vec![other], "cancelled");
        let needs = cancelled_detect_needs_value();
        let (code, out) = run_with_flag(&needs, true, own_id, &fetch);
        assert_eq!(code, 1, "out={out}");
        assert!(out.contains("::error::1 job(s) failed: detect"), "out={out}");
    }
}

#[test]
fn successor_on_later_page_is_found() {
    let mut extra = cancelled_twins(150, 10);
    extra.push(dup_run(&patch(&[("id", json!(500))])));
    let (calls, fetch) = fake_fetch(own_value(), extra, "cancelled");
    let needs = cancelled_detect_needs_value();
    let (code, out) = run_with_flag(&needs, true, 1, &fetch);
    assert_eq!(code, 0);
    assert!(out.contains("run 500 on the same head SHA"), "out={out}");
    let pages: Vec<String> = calls.borrow()[1..]
        .iter()
        .map(|call| {
            let query = call.split_once('?').unwrap().1;
            query
                .split('&')
                .find(|part| part.starts_with("page="))
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(pages, vec!["page=1".to_string(), "page=2".to_string()]);
    for call in calls.borrow()[1..].iter() {
        assert!(call.contains("event=pull_request"), "call={call}");
        assert!(call.contains("head_sha=abc"), "call={call}");
    }
}

#[test]
fn exhausted_pages_without_successor_fail() {
    for (twins, pages) in [(150_usize, 2_usize), (98, 1), (2000, 10)] {
        let extra = if twins == 2000 {
            let mut list = cancelled_twins(twins, 10);
            list.push(dup_run(&patch(&[("id", json!(5000))])));
            list
        } else {
            cancelled_twins(twins, 10)
        };
        let (calls, fetch) = fake_fetch(own_value(), extra, "cancelled");
        let needs = cancelled_detect_needs_value();
        let (code, out) = run_with_flag(&needs, true, 1, &fetch);
        assert_eq!(code, 1, "twins={twins}");
        assert!(out.contains("::error::1 job(s) failed: detect"), "out={out}");
        assert_eq!(calls.borrow().len(), 1 + pages, "twins={twins}");
    }
}

#[test]
fn api_error_on_later_page_fails_closed() {
    let (calls, base) = fake_fetch(
        own_value(),
        {
            let mut extra = cancelled_twins(150, 10);
            extra.push(dup_run(&patch(&[("id", json!(500))])));
            extra
        },
        "cancelled",
    );
    let fetch = |path: &str| -> Result<Value, FetchError> {
        if path.contains("page=2") {
            return Err(FetchError::Transport("api down".to_string()));
        }
        base(path)
    };
    let needs = cancelled_detect_needs_value();
    let (code, out) = run_with_flag(&needs, true, 1, &fetch);
    assert_eq!(code, 1);
    assert!(out.contains("keeping the failure"), "out={out}");
    let _ = calls;
}

#[test]
fn two_cancelled_duplicates_cannot_vouch_for_each_other() {
    let run_a = {
        let mut run = own_value();
        run.as_object_mut().unwrap().insert("id".to_string(), json!(1));
        run
    };
    let run_b = {
        let mut run = own_value();
        run.as_object_mut().unwrap().insert("id".to_string(), json!(2));
        run
    };
    let mut codes = BTreeMap::new();
    for (own, other) in [ (run_a.clone(), run_b.clone()), (run_b.clone(), run_a.clone())] {
        let own_id = own.get("id").and_then(|v| v.as_i64()).unwrap();
        let (_calls, fetch) = fake_fetch(own.clone(), vec![other], "cancelled");
        let needs = cancelled_detect_needs_value();
        let (code, _) = run_with_flag(&needs, true, own_id, &fetch);
        codes.insert(own_id, code);
    }
    assert_eq!(codes.get(&1), Some(&0));
    assert_eq!(codes.get(&2), Some(&1));
}

#[test]
fn real_failures_never_consult_api() {
    let failing: Vec<BTreeMap<String, JobEntry>> = vec![
        needs_map(&[
            ("detect", entry(Some("cancelled"))),
            ("tests", entry(Some("failure"))),
        ]),
        {
            let mut map = BTreeMap::new();
            map.insert(
                "detect".to_string(),
                JobEntry {
                    result: Some("success".to_string()),
                    outputs: [("python".to_string(), Value::String("true".to_string()))]
                        .into_iter()
                        .collect(),
                },
            );
            map.insert("tests-os".to_string(), entry(Some("cancelled")));
            map
        },
        BTreeMap::new(),
    ];
    for needs in failing {
        let verdict = evaluate_gate(&needs, false);
        assert_eq!(verdict.ok, false);
        assert!(!only_cancellations(&needs, &verdict));
        let fetch = |_: &str| -> Result<Value, FetchError> {
            panic!("unexpected API call");
        };
        // The gate must not consult the API: `only_cancellations` is false.
        let (code, out) = run_with_flag(&needs, true, 1, &fetch);
        assert_eq!(code, 1);
        assert!(out.contains("::error::"), "out={out}");
    }
}

#[test]
fn lookup_error_fails_closed() {
    let api_down = |_: &str| -> Result<Value, FetchError> {
        Err(FetchError::Transport("api down".to_string()))
    };
    let empty_object = |_: &str| -> Result<Value, FetchError> { Ok(json!({})) };
    let null_value = |_: &str| -> Result<Value, FetchError> { Ok(Value::Null) };
    let own = own_value();
    let non_object_page = move |path: &str| -> Result<Value, FetchError> {
        if path.ends_with("runs/1") {
            Ok(own.clone())
        } else {
            Ok(json!([]))
        }
    };
    // Box the closures to share one test body.
    let cases: Vec<Box<dyn Fn(&str) -> Result<Value, FetchError>>> = vec![
        Box::new(api_down),
        Box::new(empty_object),
        Box::new(null_value),
        Box::new(non_object_page),
    ];
    for fetch in cases {
        let needs = cancelled_detect_needs_value();
        let (code, out) = run_with_flag(&needs, true, 1, &*fetch);
        assert_eq!(code, 1, "out={out}");
        assert!(out.contains("keeping the failure"), "out={out}");
        assert!(
            out.contains("::error::1 job(s) failed: detect"),
            "out={out}"
        );
    }
}

#[test]
fn without_flag_cancelled_duplicate_still_fails() {
    let (_calls, fetch) = fake_fetch(
        own_value(),
        vec![dup_run(&patch(&[]))],
        "cancelled",
    );
    let needs = cancelled_detect_needs_value();
    let (code, _) = run_with_flag(&needs, false, 1, &fetch);
    assert_eq!(code, 1);
    // The fetch must not be consulted without the flag.
    assert_eq!(_calls.borrow().len(), 0);
}

#[test]
fn release_rejects_allow_superseded() {
    assert_eq!(
        parse_gate_args(
            &["--release".to_string(), "--allow-superseded".to_string()]
        ),
        Err("--allow-superseded never applies to release runs".to_string())
    );
    assert!(parse_gate_args(&["--release".to_string()]).unwrap().release);
    assert!(
        parse_gate_args(&["--allow-superseded".to_string()])
            .unwrap()
            .allow_superseded
    );
}

#[test]
fn entry_order_and_head_identity_reject_malformed_runs() {
    assert_eq!(
        entry_order(&own_value()),
        Some(("2026-11-09T11:45:30Z".to_string(), 1))
    );
    assert_eq!(
        head_identity(&own_value()),
        Some(("fix/x".to_string(), 99))
    );
    assert_eq!(entry_order(&json!({})), None);
    assert_eq!(
        entry_order(&json!({"run_started_at": "t", "id": "x"})),
        None
    );
    assert_eq!(head_identity(&json!({})), None);
    assert_eq!(
        head_identity(&json!({"head_branch": "b", "head_repository": null})),
        None
    );
    assert_eq!(
        head_identity(&json!({"head_branch": null, "head_repository": {"id": 1}})),
        None
    );
}

#[test]
fn report_icons_and_error_line_match_upstream() {
    let needs = needs_map(&[
        ("a", entry(Some("success"))),
        ("b", entry(Some("skipped"))),
        ("c", entry(Some("failure"))),
        ("d", entry(None)),
    ]);
    let verdict = evaluate_gate(&needs, false);
    assert!(!verdict.ok);
    let lines = render_report(&needs, &verdict);
    assert!(lines.contains(&"✅ a: success".to_string()));
    assert!(lines.contains(&"⏭️ b: skipped".to_string()));
    assert!(lines.contains(&"❌ c: failure".to_string()));
    assert!(lines.contains(&"❌ d: unknown".to_string()));
    assert!(lines.last().unwrap().starts_with("::error::"));
    assert_eq!(
        visible_report_lines(&lines, Some(2)),
        lines
            .iter()
            .filter(|l| !l.starts_with("::error::"))
            .cloned()
            .collect::<Vec<_>>()
    );
}
