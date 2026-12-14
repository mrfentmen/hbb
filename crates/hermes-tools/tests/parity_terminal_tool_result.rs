//! Parity oracles for `tools/terminal_tool_result.py` @ `a6d60ed`.
//!
//! `test_terminal_exit_semantics.py` and `test_terminal_signal_exit.py` are
//! the direct oracles; `test_terminal_environment_recreated_notice.py`
//! covers the recreation flag through `finalize_foreground_result`.
//! Cases for `find`/`curl`/`git`, pipelines, full paths, and env prefixes
//! derive from the module code (those upstream sections are empty
//! placeholders); the JSON-assembly cases derive from the `finalize_*`
//! code as oracle. The `rc == 0` masked-success warning is deferred
//! (unported `annotate_masked_success`) and pinned as `None`.

use serde_json::{json, Value};

use hermes_tools::terminal_tool_result::{
    adjust_approval_note, base_command, build_foreground_result_json, changed_cwd,
    cwd_fallback_note, exit_code_semantics, failure_hint, interpret_exit_code,
    interpret_signal_exit, observed_cwd, spill_truncation_note, ForegroundExtra,
    SpillHandle, ENV_RECREATED_NOTE,
};

// ---- _interpret_exit_code: success ----

#[test]
fn success_returns_none() {
    assert_eq!(interpret_exit_code("grep foo bar", 0), None);
    assert_eq!(interpret_exit_code("diff a b", 0), None);
    assert_eq!(interpret_exit_code("test -f /etc/passwd", 0), None);
}

// ---- grep family ----

#[test]
fn grep_family_no_matches() {
    for cmd in [
        "grep 'pattern' file.txt",
        "egrep 'pattern' file.txt",
        "fgrep 'pattern' file.txt",
        "rg 'foo' .",
        "ag 'foo' .",
        "ack 'foo' .",
    ] {
        let result = interpret_exit_code(cmd, 1).unwrap_or_else(|| panic!("{cmd}"));
        assert!(result.to_lowercase().contains("no matches"), "{cmd}: {result}");
    }
}

// ---- diff / test ----

#[test]
fn diff_files_differ() {
    let result = interpret_exit_code("diff file1 file2", 1).unwrap();
    assert!(result.to_lowercase().contains("differ"));
}

#[test]
fn test_condition_false() {
    let result = interpret_exit_code("test -f /nonexistent", 1).unwrap();
    assert!(result.to_lowercase().contains("false"));
}

// ---- code-derived semantics: find / curl / git ----

#[test]
fn find_partial_success() {
    let note = interpret_exit_code("find /etc -name hosts", 1).unwrap();
    assert!(note.contains("inaccessible"));
}

#[test]
fn curl_codes() {
    assert!(interpret_exit_code("curl https://x", 6).unwrap().contains("resolve host"));
    assert!(interpret_exit_code("curl https://x", 7).unwrap().contains("Failed to connect"));
    assert!(interpret_exit_code("curl https://x", 22).unwrap().contains("404"));
    assert!(interpret_exit_code("curl https://x", 28).unwrap().contains("timed out"));
    assert_eq!(interpret_exit_code("curl https://x", 1), None);
}

#[test]
fn git_exit_1_contextual() {
    let note = interpret_exit_code("git diff --stat", 1).unwrap();
    assert!(note.contains("git diff"));
}

// ---- base command extraction ----

#[test]
fn full_path_basename() {
    let note = interpret_exit_code("/usr/bin/grep foo bar", 1).unwrap();
    assert!(note.to_lowercase().contains("no matches"));
}

#[test]
fn env_prefix_skipped() {
    assert_eq!(interpret_exit_code("FOO=bar", 1), None);
    let note = interpret_exit_code("FOO=bar grep foo f", 1).unwrap();
    assert!(note.to_lowercase().contains("no matches"));
}

#[test]
fn pipeline_uses_last_segment() {
    let note = interpret_exit_code("cat f | grep foo", 1).unwrap();
    assert!(note.to_lowercase().contains("no matches"));
    // Last segment `echo` has no semantics for exit 1.
    assert_eq!(interpret_exit_code("grep foo f || echo none", 1), None);
    let note = interpret_exit_code("cd /tmp && diff a b", 1).unwrap();
    assert!(note.to_lowercase().contains("differ"));
}

#[test]
fn unknown_command_returns_none() {
    assert_eq!(interpret_exit_code("ls /tmp", 1), None);
    assert_eq!(interpret_exit_code("cargo build", 2), None);
    assert_eq!(base_command("FOO=bar"), "");
}

// ---- signal exits (test_terminal_signal_exit.py oracle) ----

#[test]
fn negative_known_signals() {
    for (code, expect) in [(-9, "SIGKILL"), (-11, "SIGSEGV"), (-15, "SIGTERM")] {
        let note = interpret_signal_exit(code).unwrap();
        assert!(note.contains(expect), "{code}: {note}");
    }
}

#[test]
fn negative_unknown_signal_still_reports() {
    let note = interpret_signal_exit(-31).unwrap();
    assert!(note.contains("31"));
}

#[test]
fn shell_band_known_signals() {
    for (code, expect) in [(137, "SIGKILL"), (139, "SIGSEGV"), (143, "SIGTERM")] {
        let note = interpret_signal_exit(code).unwrap();
        assert!(note.contains(expect), "{code}: {note}");
        assert!(note.contains("usually"), "{code}: {note}");
    }
}

#[test]
fn shell_band_uncurated_returns_none() {
    assert_eq!(interpret_signal_exit(128 + 40), None);
}

#[test]
fn sigint_excluded() {
    assert_eq!(interpret_signal_exit(130), None);
    assert_eq!(interpret_signal_exit(-2), None);
}

#[test]
fn normal_codes_return_none() {
    for code in [0, 1, 2, 42, 100, 127, 128] {
        assert_eq!(interpret_signal_exit(code), None, "{code}");
    }
}

#[test]
fn signal_wiring_through_interpret_exit_code() {
    let note = interpret_exit_code("python3 crash.py", -11).unwrap();
    assert!(note.contains("SIGSEGV"));
    // Signal wins over grep semantics.
    let note = interpret_exit_code("grep foo huge.log", 137).unwrap();
    assert!(note.contains("SIGKILL"));
    let note = interpret_exit_code("grep foo bar.txt", 1).unwrap();
    assert!(note.to_lowercase().contains("no matches"));
    assert_eq!(interpret_exit_code("ls", 0), None);
}

// ---- exit_code_semantics direct ----

#[test]
fn semantics_table_exact_strings() {
    assert_eq!(
        exit_code_semantics("colordiff", 1),
        Some("Files differ (expected, not an error)")
    );
    assert_eq!(
        exit_code_semantics("[", 1),
        Some("Condition evaluated to false (expected, not an error)")
    );
    assert_eq!(exit_code_semantics("grep", 2), None);
}

// ---- cwd fallback + env recreated ----

#[test]
fn cwd_fallback_note_shapes() {
    assert_eq!(cwd_fallback_note(None), None);
    assert_eq!(cwd_fallback_note(Some(&json!({"used": ""}))), None);
    assert_eq!(cwd_fallback_note(Some(&json!([1, 2]))), None);
    let note = cwd_fallback_note(Some(&json!({"requested": "/gone", "used": "/tmp"}))).unwrap();
    assert!(note.contains("/gone"));
    assert!(note.contains("/tmp"));
    assert!(note.contains("`cd`"));
    // Missing requested renders as None like the upstream f-string.
    let note = cwd_fallback_note(Some(&json!({"used": "/tmp"}))).unwrap();
    assert!(note.contains("None"));
}

#[test]
fn env_recreated_note_text() {
    assert!(ENV_RECREATED_NOTE.contains("recreated"));
    assert!(ENV_RECREATED_NOTE.contains("Persistent files were restored"));
}

// ---- observed / changed cwd + approval ----

#[test]
fn observed_cwd_selection() {
    assert_eq!(observed_cwd(false, Some("/a"), Some("/b")), None);
    assert_eq!(
        observed_cwd(true, Some("/a"), Some("/b")),
        Some("/a".to_string())
    );
    assert_eq!(
        observed_cwd(true, None, Some("/b")),
        Some("/b".to_string())
    );
    assert_eq!(observed_cwd(true, None, None), None);
}

#[test]
fn changed_cwd_gating() {
    assert_eq!(changed_cwd(Some("/a"), Some("/a")), None);
    assert_eq!(changed_cwd(None, Some("/a")), None);
    assert_eq!(changed_cwd(Some("/a"), None), None);
    assert_eq!(
        changed_cwd(Some("/a"), Some("/b")),
        Some("/a".to_string())
    );
}

#[test]
fn changed_cwd_tmp_dirs() {
    let a = tempfile::tempdir().unwrap();
    let root = a.path().to_str().unwrap().to_string();
    assert_eq!(changed_cwd(Some(&root), Some(&root)), None);
}

#[test]
fn approval_note_130_fixup() {
    let out = "x\n[Command interrupted]\n";
    assert_eq!(
        adjust_approval_note(Some("Approved."), 130, out),
        Some("Approved, then interrupted.".to_string())
    );
    assert_eq!(
        adjust_approval_note(Some("Approved"), 0, out),
        Some("Approved".to_string())
    );
    assert_eq!(
        adjust_approval_note(Some("Approved."), 130, "done"),
        Some("Approved.".to_string())
    );
    assert_eq!(adjust_approval_note(None, 130, out), None);
}

// ---- failure_hint wiring ----

#[test]
fn failure_hint_shapes() {
    // rc == 0 never annotates (masked-success deferred, pinned None).
    assert_eq!(
        failure_hint("x", 0, "pipe fail?", None),
        None
    );
    // A present exit note suppresses the pattern tier.
    assert_eq!(
        failure_hint("grep f", 1, "python: command not found", Some("no matches")),
        None
    );
    // Real pattern tier still fires through terminal_hints.
    let hint = failure_hint("python x.py", 127, "bash: python: command not found", None).unwrap();
    assert!(hint.contains("python3"));
    assert_eq!(failure_hint("./x", 1, "some unrecognized error", None), None);
}

// ---- spill note ----

#[test]
fn spill_note_grouping() {
    let note = spill_truncation_note(1234567, "/tmp/spill.txt");
    assert!(note.contains("1,234,567 chars"));
    assert!(note.contains("/tmp/spill.txt"));
    assert!(note.contains("search_files"));
    let handle = SpillHandle::new(10, "/tmp/s");
    assert_eq!(handle.note, spill_truncation_note(10, "/tmp/s"));
}

// ---- JSON assembly (finalize tail) ----

#[test]
fn minimal_json_has_base_keys_only() {
    let parsed: Value = serde_json::from_str(&build_foreground_result_json(
        "hi",
        0,
        &ForegroundExtra::default(),
    ))
    .unwrap();
    assert_eq!(parsed["output"], json!("hi"));
    assert_eq!(parsed["exit_code"], json!(0));
    assert!(parsed.get("error").is_some());
    assert!(parsed.get("cwd").is_none());
    assert!(parsed.get("environment_recreated").is_none());
    assert!(parsed.get("exit_code_meaning").is_none());
    // Insertion order: output, exit_code, error.
    let raw = build_foreground_result_json("hi", 0, &ForegroundExtra::default());
    let (o, e, er) = (raw.find("\"output\"").unwrap(), raw.find("\"exit_code\"").unwrap(), raw.find("\"error\"").unwrap());
    assert!(o < e && e < er);
}

#[test]
fn full_json_key_order_and_values() {
    let extra = ForegroundExtra {
        changed_cwd: Some("/new".to_string()),
        environment_recreated: true,
        cwd_fallback: Some("fb".to_string()),
        spill: Some(SpillHandle::new(2000, "/tmp/full.txt")),
        verification_evidence: Some(json!({"status": "ok"})),
        approval_note: Some("Approved".to_string()),
        exit_note: Some("No matches found (not an error)".to_string()),
        hint: Some("try python3".to_string()),
        sudo_auth_failed: true,
        sudo_cache_cleared: true,
    };
    let raw = build_foreground_result_json("out", 1, &extra);
    let parsed: Value = serde_json::from_str(&raw).unwrap();
    assert!(parsed["environment_recreated"].as_str().unwrap().contains("recreated"));
    assert_eq!(parsed["cwd"], json!("/new"));
    assert_eq!(parsed["output_total_chars"], json!(2000));
    assert_eq!(parsed["sudo_auth_failed"], json!(true));
    let order = [
        "\"output\"",
        "\"exit_code\"",
        "\"error\"",
        "\"cwd\"",
        "\"environment_recreated\"",
        "\"cwd_fallback\"",
        "\"output_total_chars\"",
        "\"full_output_path\"",
        "\"truncation_note\"",
        "\"verification_evidence\"",
        "\"approval\"",
        "\"exit_code_meaning\"",
        "\"hint\"",
        "\"sudo_auth_failed\"",
        "\"sudo_cache_cleared\"",
    ];
    let mut last = 0;
    for key in order {
        let pos = raw.find(key).unwrap_or_else(|| panic!("{key} missing"));
        assert!(pos >= last, "{key} out of order");
        last = pos;
    }
}
