//! Parity oracles for `scripts/micro_compaction_report.py` @ a6d60ed (172 LOC).
//!
//! Upstream has no dedicated test file for the script; expectations below are
//! derived from the script source: marker scanning, committed-only batch
//! filtering, upper-median `pct`, comma/`+` formatting, `(unknown)` session
//! grouping, and the exact `report()` section layout.

use std::fs;
use std::path::PathBuf;

use hermes_tools::micro_compaction_report::{
    default_log, fmt, load, parse_log_text, pct, report, BATCH_MARKER, MICRO_MARKER,
};
use serde_json::json;

fn micro(
    session: Option<&str>,
    outcome: &str,
    occupancy: Option<f64>,
    delta: Option<i64>,
    duration: Option<i64>,
    exchange: Option<i64>,
) -> serde_json::Value {
    let mut obj = serde_json::Map::new();
    if let Some(s) = session {
        obj.insert("session_id".to_string(), json!(s));
    }
    obj.insert("outcome".to_string(), json!(outcome));
    if let Some(o) = occupancy {
        obj.insert("occupancy_pct".to_string(), json!(o));
    }
    if let Some(d) = delta {
        obj.insert("tokens_delta".to_string(), json!(d));
    }
    if let Some(d) = duration {
        obj.insert("duration_ms".to_string(), json!(d));
    }
    if let Some(x) = exchange {
        obj.insert("exchange_tokens".to_string(), json!(x));
    }
    serde_json::Value::Object(obj)
}

#[test]
fn markers_match_upstream() {
    assert_eq!(MICRO_MARKER, "micro compaction telemetry: ");
    assert_eq!(BATCH_MARKER, "context compression attempt telemetry: ");
}

#[test]
fn default_log_prefers_hermes_home_then_home() {
    let old = std::env::var_os("HERMES_HOME");
    let old_home = std::env::var_os("HOME");
    std::env::set_var("HERMES_HOME", "/tmp/hermes-test-home");
    let got = default_log();
    assert_eq!(got, PathBuf::from("/tmp/hermes-test-home/logs/agent.log"));
    std::env::remove_var("HERMES_HOME");
    std::env::set_var("HOME", "/tmp/fake-home");
    assert_eq!(
        default_log(),
        PathBuf::from("/tmp/fake-home/.hermes/logs/agent.log")
    );
    match old {
        Some(v) => std::env::set_var("HERMES_HOME", v),
        None => std::env::remove_var("HERMES_HOME"),
    }
    match old_home {
        Some(v) => std::env::set_var("HOME", v),
        None => std::env::remove_var("HOME"),
    }
}

#[test]
fn parse_keeps_micro_and_only_committed_batch() {
    let text = format!(
        "xxx {MICRO_MARKER}{{}}\n\
         yyy {BATCH_MARKER}{{\"commit_status\": \"committed\", \"session_id\": \"s1\"}}\n\
         zzz {BATCH_MARKER}{{\"commit_status\": \"blocked\", \"session_id\": \"s1\"}}\n\
         bad {MICRO_MARKER}not-json\n\
         plain line\n"
    );
    let (micro_evs, batch) = parse_log_text(&text);
    assert_eq!(micro_evs.len(), 1);
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].get("session_id").and_then(|v| v.as_str()), Some("s1"));
}

#[test]
fn parse_prefers_micro_when_line_has_both_markers() {
    // Upstream breaks after the first matching marker (micro first).
    let text = format!(
        "{MICRO_MARKER}{{\"session_id\": \"s1\"}} {BATCH_MARKER}{{\"commit_status\": \"committed\"}}\n"
    );
    let (micro_evs, batch) = parse_log_text(&text);
    assert_eq!(micro_evs.len(), 1);
    assert!(batch.is_empty());
}

#[test]
fn parse_strips_bom_like_utf8_sig() {
    let text = format!("\u{FEFF}pre {MICRO_MARKER}{{\"session_id\": \"s1\"}}\n");
    let (micro_evs, _) = parse_log_text(&text);
    assert_eq!(micro_evs.len(), 1);
}

#[test]
fn pct_returns_min_median_max_with_upper_median() {
    assert_eq!(pct(&[]), None);
    assert_eq!(pct(&[42.0]), Some((42.0, 42.0, 42.0)));
    assert_eq!(pct(&[30.0, 10.0, 20.0]), Some((10.0, 20.0, 30.0)));
    // Even length: upstream picks ordered[len / 2] (upper median).
    assert_eq!(pct(&[4.0, 1.0, 2.0, 3.0]), Some((1.0, 3.0, 4.0)));
}

#[test]
fn fmt_matches_upstream_dash_and_commas() {
    assert_eq!(fmt(None), "-");
    assert_eq!(fmt(Some(0)), "0");
    assert_eq!(fmt(Some(1234567)), "1,234,567");
    assert_eq!(fmt(Some(-987654)), "-987,654");
}

#[test]
fn report_empty_returns_hint_and_code_1() {
    let (code, text) = report(&[], &[], false);
    assert_eq!(code, 1);
    assert_eq!(
        text,
        "No micro-compaction telemetry found.\n\
         It may be disabled (compression.micro_compact), or no session\n\
         has run long enough to trigger a pass yet.\n"
    );
}

#[test]
fn report_headroom_activity_and_tokens() {
    let micro_evs = vec![
        micro(Some("s1"), "absorbed", Some(80.0), Some(-100), Some(50), Some(200)),
        micro(Some("s1"), "kept", Some(60.0), Some(10), Some(150), None),
        micro(None, "kept", None, None, None, None),
    ];
    let batch = vec![json!({"session_id": "s1", "commit_status": "committed"})];
    let (code, text) = report(&micro_evs, &batch, false);
    assert_eq!(code, 0);
    // No per-session table without the flag.
    assert!(!text.contains("occupancy%"));
    assert!(text.contains("-- headroom ----------------------------------\n"));
    assert!(text.contains("context occupancy       min 60%  median 80%  max 80%\n"));
    assert!(text.contains("batch compactions       1\n"));
    assert!(text.contains("  micro passes each     3.0\n"));
    assert!(text.contains("sessions                2\n"));
    assert!(text.contains("passes                  3\n"));
    assert!(text.contains("  kept                  2\n"));
    assert!(text.contains("pass duration           median 50 ms  max 150 ms\n"));
    // saved = 100 - 10 + 0 = 90.
    assert!(text.contains("net tokens saved        +90\n"));
    assert!(text.contains("exchanges absorbed      1  (mean 200 tokens each)\n"));
    assert!(text.contains("note: the first pass in a session costs ~400 tokens of marker\n"));
}

#[test]
fn report_missing_occupancy_and_no_batch() {
    let micro_evs = vec![micro(Some("s1"), "kept", None, Some(0), Some(0), None)];
    let (code, text) = report(&micro_evs, &[], false);
    assert_eq!(code, 0);
    assert!(text.contains("context occupancy       unavailable (window not resolved when logged)\n"));
    assert!(text.contains("batch compactions       0\n"));
    assert!(text.contains("  none fired -- the long pause never happened in this log\n"));
}

#[test]
fn report_per_session_breakdown() {
    let micro_evs = vec![
        micro(Some("s-long"), "kept", Some(90.0), Some(-500), Some(10), None),
        micro(Some("s-long"), "kept", Some(70.0), Some(-1500), Some(20), None),
        micro(Some("s-short"), "kept", Some(50.0), Some(0), Some(5), None),
    ];
    let batch = vec![
        json!({"session_id": "s-long", "commit_status": "committed"}),
        json!({"session_id": "other", "commit_status": "committed"}),
    ];
    let (code, text) = report(&micro_evs, &batch, true);
    assert_eq!(code, 0);
    let header = format!("{:<26} {:>6} {:>18} {:>6} {:>10}\n", "session", "passes", "occupancy%", "batch", "saved");
    assert!(text.contains(&header));
    assert!(text.contains(&format!("{}\n", "-".repeat(72))));
    // Sessions sort by pass count descending; saved uses + sign + commas.
    let long_row = format!(
        "{:<26} {:>6} {:>18} {:>6} {:>10}\n",
        "s-long",
        2,
        "70-90 (med 90)",
        1,
        "+2,000"
    );
    let short_row = format!(
        "{:<26} {:>6} {:>18} {:>6} {:>10}\n",
        "s-short",
        1,
        "50-50 (med 50)",
        0,
        "+0"
    );
    let long_pos = text.find(&long_row).expect("long row");
    let short_pos = text.find(&short_row).expect("short row");
    assert!(long_pos < short_pos);
}

#[test]
fn report_truncates_long_session_ids_to_26_chars() {
    let long_sid = "s".repeat(30);
    let micro_evs = vec![micro(Some(&long_sid), "kept", Some(10.0), Some(0), Some(1), None)];
    let (_, text) = report(&micro_evs, &[], true);
    assert!(text.contains(&"s".repeat(26)));
    assert!(!text.contains(&"s".repeat(30)));
}

#[test]
fn load_reads_files_and_skips_missing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("agent.log");
    let line = format!("{} {}\n", MICRO_MARKER, json!({"session_id": "s1"}));
    fs::write(&path, line).expect("write log");
    let missing = dir.path().join("does-not-exist.log");
    let (micro_evs, batch) = load(&[path.clone(), missing]);
    assert_eq!(micro_evs.len(), 1);
    assert!(batch.is_empty());
    // PathBuf slice also works via AsRef<Path>.
    let paths: Vec<PathBuf> = vec![path];
    let (again, _) = load(&paths);
    assert_eq!(again.len(), 1);
}
