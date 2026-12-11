//! Parity oracles for
//! `optional-skills/creative/kanban-video-orchestrator/scripts/monitor.py` @
//! a6d60ed (195 LOC, whole module).
//!
//! Evidence tier: unit. Command:
//! `cargo test -p hermes-tools --test parity_kanban_monitor`
//! (deferred — agent execution disabled; checks run in CI).
//!
//! Upstream ships no dedicated test for this script at the pin, so every
//! case below derives from the script body itself (function and behavior
//! noted per test). Subprocess wrappers (`kanban_list`, `kanban_show`,
//! `snapshot`) are not exercised here — they need a live `hermes` CLI —
//! only the pure parse/detect/render/args rules.

use std::ffi::OsStr;

use chrono::NaiveDate;
use hermes_tools::kanban_monitor::{
    detect_issues, find_on_path, monitoring_banner, once_exit_code, parse_kanban_json,
    parse_kanban_show, parse_kanban_text, parse_monitor_args, render_issues, render_snapshot,
    KanbanTask, MISSING_HERMES_ERROR,
};
use serde_json::json;

fn noon() -> chrono::NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 6, 1)
        .unwrap()
        .and_hms_opt(12, 0, 0)
        .unwrap()
}

fn isa(day: u32, h: u32, m: u32, s: u32) -> String {
    NaiveDate::from_ymd_opt(2026, 6, day)
        .unwrap()
        .and_hms_opt(h, m, s)
        .unwrap()
        .format("%Y-%m-%dT%H:%M:%S")
        .to_string()
}

fn running(id: &str, assignee: &str) -> KanbanTask {
    KanbanTask {
        id: id.to_string(),
        status: "running".to_string(),
        assignee: assignee.to_string(),
        title: format!("work {id}"),
        started_at: None,
        heartbeat_at: None,
        max_runtime_s: None,
        retries: 0,
    }
}

// ---------------------------------------------------------------------------
// kanban_list: --json gate (script lines ~37-47)
// ---------------------------------------------------------------------------

#[test]
fn json_list_parses_rows_with_get_defaults() {
    let stdout = json!([
        {"id": "t_1", "status": "running", "assignee": "alice",
         "title": "Cut trailer", "heartbeat_at": isa(1, 11, 59, 0),
         "started_at": isa(1, 11, 0, 0), "max_runtime_s": 300,
         "retries": 3},
        {"id": "t_2"},
    ])
    .to_string();
    let tasks = parse_kanban_json(&stdout).expect("json array parses");
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].id, "t_1");
    assert_eq!(tasks[0].assignee, "alice");
    assert_eq!(tasks[0].max_runtime_s, Some(300.0));
    assert_eq!(tasks[0].retries, 3);
    // `dict.get` defaults: status/assignee "?", title "", timestamps None.
    assert_eq!(tasks[1].status, "?");
    assert_eq!(tasks[1].assignee, "?");
    assert_eq!(tasks[1].title, "");
    assert_eq!(tasks[1].started_at, None);
    assert_eq!(tasks[1].heartbeat_at, None);
    assert_eq!(tasks[1].max_runtime_s, None);
    assert_eq!(tasks[1].retries, 0);
}

#[test]
fn json_gate_rejects_non_array_and_bad_json() {
    assert_eq!(parse_kanban_json("  \n{\"id\": \"t_1\"}"), None);
    assert_eq!(parse_kanban_json("total: 3"), None);
    assert_eq!(parse_kanban_json("[{bad json"), None);
    assert_eq!(parse_kanban_json(""), None);
}

#[test]
fn json_string_cap_is_treated_as_absent() {
    let tasks = parse_kanban_json(r#"[{"id": "t_1", "max_runtime_s": "300"}]"#).unwrap();
    assert_eq!(tasks[0].max_runtime_s, None);
}

// ---------------------------------------------------------------------------
// kanban_list: text fallback (script lines ~48-62)
// ---------------------------------------------------------------------------

#[test]
fn text_fallback_skips_headers_comments_and_short_rows() {
    let stdout = "# kanban board\nSTATUS ID ASSIGNEE TITLE\n\n\
                  t_1 running alice Cut the trailer\n\
                  xx_9 running mallory Ignored row\n\
                  t_2 ready\n\
                  t_3 done bob Grade finals\n";
    let tasks = parse_kanban_text(stdout);
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].id, "t_1");
    assert_eq!(tasks[0].status, "running");
    assert_eq!(tasks[0].assignee, "alice");
    assert_eq!(tasks[0].title, "Cut the trailer");
    // Fallback rows carry no timing fields and zero retries.
    assert_eq!(tasks[0].started_at, None);
    assert_eq!(tasks[0].heartbeat_at, None);
    assert_eq!(tasks[0].max_runtime_s, None);
    assert_eq!(tasks[0].retries, 0);
    assert_eq!(tasks[1].id, "t_3");
}

// ---------------------------------------------------------------------------
// kanban_show (script lines ~65-76)
// ---------------------------------------------------------------------------

#[test]
fn show_body_parses_or_is_none() {
    let v = parse_kanban_show(r#"{"id": "t_1", "status": "done"}"#).expect("parses");
    assert_eq!(v["status"], json!("done"));
    assert_eq!(parse_kanban_show("not json"), None);
}

// ---------------------------------------------------------------------------
// detect_issues: stuck heartbeats (script lines ~82-94)
// ---------------------------------------------------------------------------

#[test]
fn stuck_flags_only_stale_running_heartbeats() {
    let mut stale = running("t_1", "alice");
    stale.heartbeat_at = Some(isa(1, 11, 54, 59)); // 301 s ago
    let mut fresh = running("t_2", "bob");
    fresh.heartbeat_at = Some(isa(1, 11, 59, 0)); // 60 s ago
    let mut missing = running("t_3", "carol");
    missing.title = "no heartbeat field".to_string();
    let mut broken = running("t_4", "dave");
    broken.heartbeat_at = Some("not-a-time".to_string());
    let mut queued = running("t_5", "erin");
    queued.status = "ready".to_string();
    queued.heartbeat_at = Some(isa(1, 10, 0, 0));
    let mut upper = running("t_6", "fred");
    upper.status = "RUNNING".to_string();
    upper.heartbeat_at = Some(isa(1, 11, 54, 0)); // 360 s ago
    let issues = detect_issues(&[stale, fresh, missing, broken, queued, upper], noon());
    assert_eq!(
        issues,
        vec![
            "STUCK: t_1 (alice) — no heartbeat in 301s".to_string(),
            "STUCK: t_6 (fred) — no heartbeat in 360s".to_string(),
        ]
    );
}

#[test]
fn stuck_boundary_is_strictly_greater_than_two_minutes() {
    let mut edge = running("t_1", "alice");
    edge.heartbeat_at = Some(isa(1, 11, 58, 0)); // exactly 120 s ago
    assert_eq!(detect_issues(std::slice::from_ref(&edge), noon()), Vec::<String>::new());
    edge.heartbeat_at = Some(isa(1, 11, 57, 59)); // 121 s ago
    assert_eq!(
        detect_issues(std::slice::from_ref(&edge), noon()),
        vec!["STUCK: t_1 (alice) — no heartbeat in 121s".to_string()]
    );
}

// ---------------------------------------------------------------------------
// detect_issues: overtime (script lines ~96-107)
// ---------------------------------------------------------------------------

#[test]
fn overtime_flags_only_runs_past_their_cap() {
    let mut over = running("t_1", "alice");
    over.started_at = Some(isa(1, 11, 0, 0)); // 3600 s ago
    over.max_runtime_s = Some(300.0);
    let mut under = running("t_2", "bob");
    under.started_at = Some(isa(1, 11, 59, 0));
    under.max_runtime_s = Some(300.0);
    let mut nocap = running("t_3", "carol");
    nocap.started_at = Some(isa(1, 9, 0, 0));
    let mut nostart = running("t_4", "dave");
    nostart.max_runtime_s = Some(1.0);
    let issues = detect_issues(&[over, under, nocap, nostart], noon());
    // Python `f"{300}s"`: integral caps print without a decimal point.
    assert_eq!(
        issues,
        vec!["OVERTIME: t_1 (alice) — running 3600s, cap was 300s".to_string()]
    );
}

#[test]
fn overtime_keeps_fractional_caps() {
    let mut over = running("t_1", "alice");
    over.started_at = Some(isa(1, 11, 0, 0)); // 3600 s ago
    over.max_runtime_s = Some(3599.5);
    assert_eq!(
        detect_issues(std::slice::from_ref(&over), noon()),
        vec!["OVERTIME: t_1 (alice) — running 3600s, cap was 3599.5s".to_string()]
    );
}

// ---------------------------------------------------------------------------
// detect_issues: flapping (script lines ~109-115) and ordering
// ---------------------------------------------------------------------------

#[test]
fn flapping_flags_two_or_more_retries() {
    let mut once = running("t_1", "alice");
    once.retries = 1;
    let mut twice = running("t_2", "bob");
    twice.retries = 2;
    let issues = detect_issues(&[once, twice], noon());
    assert_eq!(
        issues,
        vec!["FLAPPING: t_2 (bob) — retried 2× — fix root cause before next run".to_string()]
    );
}

#[test]
fn issue_order_is_stuck_then_overtime_then_flapping() {
    let mut t = running("t_1", "alice");
    t.heartbeat_at = Some(isa(1, 11, 0, 0));
    t.started_at = Some(isa(1, 10, 0, 0));
    t.max_runtime_s = Some(60.0);
    t.retries = 5;
    let issues = detect_issues(std::slice::from_ref(&t), noon());
    assert_eq!(issues.len(), 3);
    assert!(issues[0].starts_with("STUCK: "));
    assert!(issues[1].starts_with("OVERTIME: "));
    assert!(issues[2].starts_with("FLAPPING: "));
}

// ---------------------------------------------------------------------------
// render_snapshot / render_issues (script lines ~118-143)
// ---------------------------------------------------------------------------

#[test]
fn snapshot_header_counts_statuses_sorted_lowercased() {
    let tasks = vec![
        running("t_1", "alice"),
        KanbanTask {
            status: "done".to_string(),
            ..running("t_2", "bob")
        },
    ];
    assert_eq!(
        render_snapshot(&tasks, "09:00:01"),
        "\n[09:00:01] Total: 2 | done: 1 | running: 1\n".to_string()
            + &format!("  ▶ {:14} {:20}  {}\n", "t_1", "alice", "work t_1")
            + &format!("  ✓ {:14} {:20}  {}\n", "t_2", "bob", "work t_2"),
    );
}

#[test]
fn snapshot_bars_truncation_and_unknown_glyph() {
    let mut tasks = vec![
        KanbanTask {
            status: "ready".to_string(),
            ..running("t_1", "a")
        },
        KanbanTask {
            status: "failed".to_string(),
            ..running("t_2", "b")
        },
        KanbanTask {
            status: "weird".to_string(),
            title: "y".repeat(70),
            ..running("t_3", "c")
        },
    ];
    // RUNNING uppercases into the same bucket and bar as running.
    tasks.push(KanbanTask {
        status: "RUNNING".to_string(),
        ..running("t_4", "d")
    });
    let out = render_snapshot(&tasks, "00:00:00");
    let header = "\n[00:00:00] Total: 4 | failed: 1 | ready: 1 | running: 1 | weird: 1\n";
    assert!(out.contains(header));
    assert!(out.contains("·"));
    assert!(out.contains("✗"));
    assert!(out.contains("▶"));
    // Unknown statuses render "?" and titles cut at 60 chars.
    let unknown_line = out.lines().find(|l| l.contains("t_3")).unwrap();
    let sixty = "y".repeat(60);
    let sixty_one = "y".repeat(61);
    assert!(unknown_line.contains("?"));
    assert!(unknown_line.ends_with(sixty.as_str()));
    assert!(!unknown_line.ends_with(sixty_one.as_str()));
}

#[test]
fn issues_render_to_stderr_shape_or_empty() {
    assert_eq!(render_issues(&[]), "");
    assert_eq!(
        render_issues(&["STUCK: t_1 (alice) — no heartbeat in 301s".to_string()]),
        "\n  ⚠  ISSUES:\n     STUCK: t_1 (alice) — no heartbeat in 301s\n",
    );
}

// ---------------------------------------------------------------------------
// args / exit codes / banners (script lines ~146-177)
// ---------------------------------------------------------------------------

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_string()).collect()
}

#[test]
fn args_require_tenant_and_default_the_rest() {
    let args = parse_monitor_args(&argv(&["monitor", "--tenant", "demo"])).unwrap();
    assert_eq!(args.tenant, "demo");
    assert_eq!(args.interval_secs, 30);
    assert!(!args.once);
    let err = parse_monitor_args(&argv(&["monitor"])).unwrap_err();
    assert!(err.contains("--tenant"), "missing tenant names the flag: {err}");
}

#[test]
fn args_accept_equals_forms_once_and_intervals() {
    let args = parse_monitor_args(&argv(&[
        "monitor",
        "--tenant=demo",
        "--interval=10",
        "--once",
    ]))
    .unwrap();
    assert_eq!(args.tenant, "demo");
    assert_eq!(args.interval_secs, 10);
    assert!(args.once);
    assert!(parse_monitor_args(&argv(&["monitor", "--tenant", "d", "--interval", "abc"])).is_err());
    assert!(parse_monitor_args(&argv(&["monitor", "--tenant", "d", "--interval", "-3"])).is_err());
    assert!(parse_monitor_args(&argv(&["monitor", "--tenant", "d", "--bogus"])).is_err());
}

#[test]
fn once_exit_code_is_zero_clean_and_two_on_issues() {
    assert_eq!(once_exit_code(&[]), 0);
    assert_eq!(once_exit_code(&["x".to_string()]), 2);
}

#[test]
fn banner_and_missing_hermes_text_match_upstream() {
    assert_eq!(
        monitoring_banner("demo", 30),
        "Monitoring tenant 'demo' every 30s. Ctrl-C to exit."
    );
    assert_eq!(
        MISSING_HERMES_ERROR,
        "ERROR: 'hermes' CLI not found in PATH"
    );
}

// ---------------------------------------------------------------------------
// hermes_available core (script line ~31): which over explicit PATH
// ---------------------------------------------------------------------------

#[test]
fn find_on_path_locates_executables() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("hermes");
    std::fs::write(&bin, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path: &OsStr = dir.path().as_os_str();
    assert_eq!(find_on_path("hermes", path), Some(bin));
    assert_eq!(find_on_path("no-such-binary", path), None);
}
