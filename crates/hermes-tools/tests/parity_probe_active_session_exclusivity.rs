//! Parity oracles for `scripts/probe_active_session_exclusivity.py` @ a6d60ed
//! (193 LOC). Upstream ships no unit test; the contract is the script body:
//! the `.probe-home` layout, the `venv` python resolution, the stdio
//! JSON-RPC framing, the `gateway.ready` predicate, the
//! `runtime/active_sessions.json` registry read, the stored-key lease check,
//! the second-writer refusal predicate, the resume/submit predicates, and the
//! exact `PASS`/`FAIL` plus final-summary lines.

use hermes_tools::probe_active_session_exclusivity::{
    encode_jsonrpc_request, entries_preview, final_report, format_check, gateway_argv,
    gateway_env_overrides, is_ready_event, is_second_writer_refused, lease_is_stored_key,
    next_request_id, parse_gateway_line, probe_home_for_repo, python_candidate_for_repo,
    read_registry_entries, registry_path_for_home, response_matches_id, resume_accepted,
    stderr_tail, stored_session_key, strip_bom, submit_accepted, ProbeError, CALL_TIMEOUT_SECS,
    CREATE_COLS, ENTRY_MODULE, LABEL_CREATE_CLAIMS_NOTHING, LABEL_FIRST_TURN_CLAIMS,
    LABEL_LEASE_ON_STORED, LABEL_SECOND_WRITER_REFUSED, LABEL_SUBMIT_ACCEPTED,
    LABEL_RESUME_AFTER_DEATH, PROBE_TEXT_A, PROBE_TEXT_B, READY_TIMEOUT_SECS, SUCCESS_MESSAGE,
};
use serde_json::json;
use std::path::Path;

fn write_registry(home: &Path, text: &str) {
    let dir = home.join("runtime");
    std::fs::create_dir_all(&dir).expect("fixture dir");
    std::fs::write(dir.join("active_sessions.json"), text).expect("fixture");
}

#[test]
fn probe_home_and_registry_paths_match_upstream() {
    let repo = Path::new("/repo");
    assert_eq!(
        probe_home_for_repo(repo),
        Path::new("/repo/.probe-home"),
        "home is REPO / .probe-home"
    );
    let home = Path::new("/home");
    assert_eq!(
        registry_path_for_home(home),
        Path::new("/home/runtime/active_sessions.json")
    );
    assert_eq!(READY_TIMEOUT_SECS, 180.0);
    assert_eq!(CALL_TIMEOUT_SECS, 180.0);
    assert_eq!(CREATE_COLS, 80);
    assert_eq!(ENTRY_MODULE, "tui_gateway.entry");
}

#[test]
fn python_candidate_prefers_windows_layout_then_posix() {
    let dir = tempfile::tempdir().expect("tempdir");
    let repo = dir.path();
    assert_eq!(
        python_candidate_for_repo(repo),
        repo.join("venv").join("bin").join("python"),
        "no windows launcher means posix layout"
    );
    let win = repo.join("venv").join("Scripts");
    std::fs::create_dir_all(&win).expect("fixture");
    std::fs::write(win.join("python.exe"), b"x").expect("fixture");
    assert_eq!(
        python_candidate_for_repo(repo),
        win.join("python.exe"),
        "existing Scripts/python.exe wins"
    );
}

#[test]
fn gateway_argv_and_env_match_popen_contract() {
    let python = Path::new("/repo/venv/bin/python");
    assert_eq!(
        gateway_argv(python),
        vec![
            "/repo/venv/bin/python".to_string(),
            "-u".to_string(),
            "-m".to_string(),
            "tui_gateway.entry".to_string(),
        ]
    );
    let home = Path::new("/tmp/.probe-home");
    let env = gateway_env_overrides(home);
    assert_eq!(env.len(), 2);
    assert_eq!(env[0].0, "HERMES_HOME");
    assert_eq!(env[0].1, "/tmp/.probe-home");
    assert_eq!(env[1], ("PYTHONUNBUFFERED".to_string(), "1".to_string()));
}

#[test]
fn request_ids_start_at_one_and_framing_round_trips() {
    let mut next = 1u64;
    assert_eq!(next_request_id(&mut next), "1");
    assert_eq!(next_request_id(&mut next), "2");
    let params = json!({"cols": 80});
    let line = encode_jsonrpc_request("1", "session.create", &params);
    assert!(line.ends_with('\n'), "frame is newline terminated");
    let back: serde_json::Value =
        serde_json::from_str(line.trim()).expect("frame is JSON");
    assert_eq!(back["jsonrpc"], "2.0");
    assert_eq!(back["id"], "1");
    assert_eq!(back["method"], "session.create");
    assert_eq!(back["params"], params);
}

#[test]
fn parse_gateway_line_skips_blank_and_bad_json() {
    assert_eq!(parse_gateway_line(""), None);
    assert_eq!(parse_gateway_line("   \n"), None);
    assert_eq!(parse_gateway_line("not json\n"), None);
    let msg = parse_gateway_line("{\"id\": \"1\"}\n").expect("valid JSON");
    assert_eq!(msg["id"], "1");
    assert_eq!(
        parse_gateway_line("  {\"method\": \"event\"}  "),
        Some(json!({"method": "event"}))
    );
}

#[test]
fn ready_event_needs_event_method_and_ready_type() {
    assert!(is_ready_event(
        &json!({"method": "event", "params": {"type": "gateway.ready"}})
    ));
    assert!(!is_ready_event(
        &json!({"method": "event", "params": {"type": "other"}})
    ));
    assert!(!is_ready_event(
        &json!({"method": "result", "params": {"type": "gateway.ready"}})
    ));
    assert!(!is_ready_event(&json!({"method": "event"})));
    assert!(!is_ready_event(&json!({})));
}

#[test]
fn response_id_match_is_string_strict() {
    assert!(response_matches_id(&json!({"id": "3"}), "3"));
    assert!(!response_matches_id(&json!({"id": "3"}), "4"));
    assert!(!response_matches_id(&json!({"id": 3}), "3"));
    assert!(!response_matches_id(&json!({}), "1"));
}

#[test]
fn registry_missing_bad_or_shapeless_yields_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(read_registry_entries(dir.path()), Vec::new());
    write_registry(dir.path(), "not json");
    assert_eq!(read_registry_entries(dir.path()), Vec::new());
    write_registry(dir.path(), "{\"entries\": {\"a\": 1}}");
    assert_eq!(read_registry_entries(dir.path()), Vec::new());
    write_registry(dir.path(), "{\"other\": []}");
    assert_eq!(read_registry_entries(dir.path()), Vec::new());
}

#[test]
fn registry_reads_entries_and_strips_bom() {
    let dir = tempfile::tempdir().expect("tempdir");
    write_registry(
        dir.path(),
        "\u{FEFF}{\"entries\": [{\"session_id\": \"stored-1\"}]}",
    );
    let entries = read_registry_entries(dir.path());
    assert_eq!(entries.len(), 1);
    assert_eq!(stored_session_key(&entries[0]), Some("stored-1".to_string()));
    assert_eq!(strip_bom("\u{FEFF}abc"), "abc");
    assert_eq!(strip_bom("abc"), "abc");
}

#[test]
fn lease_must_be_stored_key_not_runtime_handle() {
    assert!(lease_is_stored_key(Some("stored-1"), "runtime-9"));
    assert!(!lease_is_stored_key(Some("runtime-9"), "runtime-9"));
    assert!(!lease_is_stored_key(Some(""), "runtime-9"));
    assert!(!lease_is_stored_key(None, "runtime-9"));
}

#[test]
fn second_writer_refused_only_on_exit_one_without_ready() {
    assert!(is_second_writer_refused(1, "boom\n"));
    assert!(!is_second_writer_refused(1, "gateway.ready\n"));
    assert!(!is_second_writer_refused(0, "boom\n"));
    assert!(!is_second_writer_refused(2, "boom\n"));
}

#[test]
fn resume_needs_result_submit_needs_no_error() {
    assert!(resume_accepted(&json!({"result": {"session_id": "s"}})));
    assert!(!resume_accepted(&json!({"error": "nope"})));
    assert!(submit_accepted(&json!({"result": {}})));
    assert!(submit_accepted(&json!({"result": {}, "error": null})));
    assert!(!submit_accepted(&json!({"error": "denied"})));
}

#[test]
fn check_lines_and_final_report_match_upstream() {
    assert_eq!(
        format_check(LABEL_CREATE_CLAIMS_NOTHING, true, ""),
        format!("  PASS  {LABEL_CREATE_CLAIMS_NOTHING}")
    );
    assert_eq!(
        format_check(LABEL_FIRST_TURN_CLAIMS, false, "1 entries"),
        format!("  FAIL  {LABEL_FIRST_TURN_CLAIMS} -- 1 entries")
    );
    let (msg, code) = final_report(&[]);
    assert_eq!(msg, SUCCESS_MESSAGE);
    assert_eq!(msg, "All cross-process checks passed.");
    assert_eq!(code, 0);
    let failures = vec![
        LABEL_LEASE_ON_STORED.to_string(),
        LABEL_SECOND_WRITER_REFUSED.to_string(),
    ];
    let (msg, code) = final_report(&failures);
    assert_eq!(code, 1);
    assert_eq!(
        msg,
        format!(
            "FAILED: 2 check(s): {LABEL_LEASE_ON_STORED}, {LABEL_SECOND_WRITER_REFUSED}"
        )
    );
    assert_eq!(LABEL_RESUME_AFTER_DEATH, "after A dies, B may resume");
    assert_eq!(LABEL_SUBMIT_ACCEPTED, "and B's submit is accepted");
    assert_eq!(PROBE_TEXT_A, "probe: A takes the session");
    assert_eq!(PROBE_TEXT_B, "probe: B may write now");
}

#[test]
fn tails_and_previews_clip_at_two_hundred_chars() {
    let long_err = "e".repeat(300);
    assert_eq!(stderr_tail(&long_err).len(), 200);
    assert_eq!(stderr_tail("short"), "short");
    let entries = vec![json!({"session_id": "x".repeat(300)})];
    let preview = entries_preview(&entries);
    assert_eq!(preview.chars().count(), 200);
    assert!(entries_preview(&[]).starts_with('['));
}

#[test]
fn probe_error_texts_match_upstream_runtime_errors() {
    assert_eq!(
        ProbeError::ClosedPipe("A".to_string()).to_string(),
        "[A] gateway closed its pipe"
    );
    assert_eq!(
        ProbeError::CallTimeout {
            name: "A".to_string(),
            method: "prompt.submit".to_string(),
        }
        .to_string(),
        "[A] timed out calling prompt.submit"
    );
    assert_eq!(
        ProbeError::NeverReady("B".to_string()).to_string(),
        "[B] never announced gateway.ready"
    );
}

#[test]
fn full_fence_sequence_mirrors_main_checks() {
    // session.create claims nothing.
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join(".probe-home");
    std::fs::create_dir_all(home.join("runtime")).expect("fixture");
    assert_eq!(read_registry_entries(&home), Vec::new());
    assert_eq!(
        format_check(LABEL_CREATE_CLAIMS_NOTHING, true, ""),
        format!("  PASS  {LABEL_CREATE_CLAIMS_NOTHING}")
    );
    // A's first turn claims exactly one session.
    write_registry(
        &home,
        "{\"entries\": [{\"session_id\": \"stored-1\"}]}",
    );
    let held = read_registry_entries(&home);
    assert_eq!(held.len(), 1);
    // Lease is on the stored key, not the runtime handle.
    let runtime = "runtime-9";
    let key = stored_session_key(&held[0]);
    assert!(lease_is_stored_key(key.as_deref(), runtime));
    // Second writer refused at startup.
    assert!(is_second_writer_refused(1, "exit before ready\n"));
    // After A dies, resume carries result and submit carries no error.
    let resumed = json!({"result": {"session_id": "sid-b"}});
    assert!(resume_accepted(&resumed));
    assert!(submit_accepted(&json!({"result": {}})));
    let (msg, code) = final_report(&[]);
    assert_eq!(code, 0);
    assert_eq!(msg, SUCCESS_MESSAGE);
}
