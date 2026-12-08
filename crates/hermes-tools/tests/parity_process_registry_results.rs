//! Parity oracles for `terminal_backends/process_registry_results.py` @
//! a6d60ed (mirrors tests/tools/test_completed_process_results.py).
//!
//! Bounded per-producer receipts, forced redaction, BOM reads, mtime pruning,
//! lineage ownership, and prefix filtering. File I/O runs against a temp dir
//! through the explicit-directory entry points (no global env mutation).

use std::collections::HashMap;
use std::fs;
use std::time::{Duration, SystemTime};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use serde_json::{json, Value};

use hermes_tools::process_registry_results::{
    load_completed_results_in, output_tail, result_paths_at, save_completed_result_in,
    LineageTip, NoLineage, ReceiptSession, MAX_OUTPUT_CHARS,
};

fn session(id: &str, parent: Option<&str>, command: &str, output: &str) -> ReceiptSession {
    ReceiptSession {
        id: id.to_string(),
        command: command.to_string(),
        cwd: json!("/work"),
        task_id: json!("owner-1"),
        owner_task_id: json!("owner-1"),
        session_key: json!("chat"),
        parent_session_id: parent.map(str::to_owned),
        started_at: json!(1_700_000_000.0),
        exit_code: json!(7),
        completion_reason: json!("exited"),
        termination_source: json!(""),
        notify_on_complete: json!(true),
        output: output.to_string(),
        sandbox_key: String::new(),
        exited: true,
        completed: false,
    }
}

struct MapLineage(HashMap<String, String>);

impl LineageTip for MapLineage {
    fn tip(&self, session_id: &str) -> Option<String> {
        self.0.get(session_id).cloned()
    }
}

#[test]
fn save_load_roundtrip_redacts_bom_and_unicode() {
    let td = tempfile::tempdir().unwrap();
    let dir = td.path().join("logs/process-results");
    let secret = "sk-aB2cD3eF4gH5iJ6kL7mN8pQ9rS0tU1vW2xY3zA4bC5dE6fG7";
    let output = format!("\x1b[31mline\x1b[0m\nréponse 世界\n{secret}");
    let saved = session(
        "proc_000000000001",
        Some("owner-session"),
        &format!("echo {secret}"),
        &output,
    );
    save_completed_result_in(&saved, &dir).unwrap();

    let file = dir.join("proc_000000000001.json");
    assert!(file.exists());
    let text = fs::read_to_string(&file).unwrap();
    assert!(!text.contains(secret), "secret persisted in durable receipt");
    assert!(text.contains("réponse 世界"), "unicode lost in receipt");

    #[cfg(unix)]
    {
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600,
            "receipt must not be group/world readable"
        );
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700,
            "receipt dir must be profile-private"
        );
    }

    // Receipts written before processes carried a sandbox use utf-8-sig.
    let mut with_bom = vec![0xEF, 0xBB, 0xBF];
    with_bom.extend_from_slice(&fs::read(&file).unwrap());
    fs::write(&file, with_bom).unwrap();

    let loaded = load_completed_results_in("", &dir, "owner-session", false, &NoLineage);
    assert_eq!(loaded.len(), 1);
    let got = &loaded["proc_000000000001"];
    assert!(got.exited && got.completed, "completion event must be set");
    assert_eq!(got.exit_code, json!(7));
    assert_eq!(got.owner_task_id, json!("owner-1"));
    assert_eq!(
        got.output,
        "\x1b[31mline\x1b[0m\nréponse 世界\n[REDACTED]"
    );
    assert_eq!(got.command, "echo [REDACTED]");

    assert!(load_completed_results_in(
        "proc_000000000002",
        &dir,
        "owner-session",
        false,
        &NoLineage
    )
    .is_empty());
}

#[test]
fn output_tail_strips_ansi_and_cuts_last_n_chars() {
    let text = "\x1b[31mred\x1b[0mABCDE";
    assert_eq!(output_tail(text, 5), "ABCDE");
    assert_eq!(output_tail(text, 100), "redABCDE");
    // Python s[-0:] is the whole string; keep the quirk.
    assert_eq!(output_tail(text, 0), "redABCDE");
}

#[test]
fn result_paths_prune_by_completion_time_and_cap() {
    let td = tempfile::tempdir().unwrap();
    let dir = td.path();
    let now = SystemTime::now();
    for index in 0..3 {
        let path = dir.join(format!("proc_{index:012x}.json"));
        fs::write(&path, "{}").unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(
                now - Duration::from_secs(index * 10),
            ))
            .unwrap();
    }
    let unrelated = dir.join("other.json");
    fs::write(&unrelated, "{}").unwrap();

    let kept = result_paths_at(dir, now, 3600, 2);
    assert_eq!(kept.len(), 2);
    assert!(kept[0].ends_with("proc_000000000000.json"));
    assert!(kept[1].ends_with("proc_000000000001.json"));
    assert!(!dir.join("proc_000000000002.json").exists());
    assert!(unrelated.exists(), "non-receipt files are not pruned");

    // A zero retention with a later clock expires every remaining receipt.
    let kept = result_paths_at(dir, now + Duration::from_secs(1), 0, 64);
    assert!(kept.is_empty());
    assert!(!dir.join("proc_000000000000.json").exists());
}

#[test]
fn ownership_direct_lineage_hosted_and_empty_owner() {
    let td = tempfile::tempdir().unwrap();
    let dir = td.path();
    let saved = session("proc_abc123", Some("owner-session"), "echo hi", "output");
    save_completed_result_in(&saved, dir).unwrap();

    let none = &NoLineage;
    assert_eq!(
        load_completed_results_in("", dir, "owner-session", false, none).len(),
        1
    );
    assert!(load_completed_results_in("", dir, "other-session", false, none).is_empty());
    assert!(load_completed_results_in("", dir, "owner-session", true, none).is_empty());
    assert!(load_completed_results_in("", dir, "", false, none).is_empty());

    // Compression continuation inherits the departed producer's receipt; a
    // delegated child (not the lineage tip) does not.
    let lineage = MapLineage(HashMap::from([(
        "owner-session".to_string(),
        "owner-tip".to_string(),
    )]));
    assert_eq!(
        load_completed_results_in("", dir, "owner-tip", false, &lineage).len(),
        1
    );
    assert!(load_completed_results_in("", dir, "delegated-child", false, &lineage).is_empty());
}

#[test]
fn invalid_receipts_skipped_and_hosted_receipts_not_written() {
    let td = tempfile::tempdir().unwrap();
    let dir = td.path();
    let saved = session("proc_aaa", Some("owner"), "echo", "out");
    save_completed_result_in(&saved, dir).unwrap();

    // record["id"] != path.stem → skip, like upstream.
    let path = dir.join("proc_aaa.json");
    let mut record: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    record["id"] = json!("proc_bbb");
    fs::write(&path, record.to_string()).unwrap();
    assert!(load_completed_results_in("", dir, "owner", false, &NoLineage).is_empty());

    // A hosted process leaves no receipt on this host.
    let mut hosted = session("proc_sandbox", Some("owner"), "echo", "out");
    hosted.sandbox_key = "tenant".to_string();
    save_completed_result_in(&hosted, dir).unwrap();
    assert!(!dir.join("proc_sandbox.json").exists());
}

#[test]
fn stored_output_is_capped_before_redaction() {
    let td = tempfile::tempdir().unwrap();
    let dir = td.path();
    let huge = "x".repeat(MAX_OUTPUT_CHARS + 500);
    let saved = session("proc_capped", Some("owner"), "echo huge", &huge);
    save_completed_result_in(&saved, dir).unwrap();

    let loaded = load_completed_results_in("", dir, "owner", false, &NoLineage);
    let got = &loaded["proc_capped"];
    assert!(got.output.chars().count() <= MAX_OUTPUT_CHARS);
    assert_eq!(got.output, "x".repeat(MAX_OUTPUT_CHARS));
}
