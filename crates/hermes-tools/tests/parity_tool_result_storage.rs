//! Parity oracles for tool-result persistence, mirroring upstream
//! tests/tools/test_tool_result_storage.py + test_budget_config.py +
//! test_tool_result_classification.py @ a6d60ed.
//!
//! The sandbox seam splits upstream's `env.execute` object into
//! `SandboxExecutor` (command runner) + `SandboxEnv` (temp dir, sync,
//! probe, stdin mode, path translation). `FakeSandbox` implements both
//! with scripted probe answers. Host-spillover tests point HERMES_HOME
//! at a temp dir (mirroring the upstream `_isolated_home` fixture).

use std::sync::{Arc, Mutex};

use serde_json::Value;

use hermes_tools::budget_config::{
    budget_for_context_window, BudgetConfig, BudgetThreshold, DEFAULT_PREVIEW_SIZE_CHARS,
    DEFAULT_RESULT_SIZE_CHARS, DEFAULT_TURN_BUDGET_CHARS, PINNED_THRESHOLDS,
};
use hermes_tools::tool_result_storage::{
    content_text_size, enforce_turn_budget, expired_archive_fields, extract_persisted_path,
    file_mutation_result_landed, generate_preview, has_archive_pointer, has_failure_marker,
    head_tail_preview, is_guardrail_refusal, is_pruned_archive, is_rate_limited,
    maybe_persist_tool_result, pageable_text, safe_result_filename,
    safe_result_filename_with_ext, sanitize_tool_error, shape_failure_error, spillover_dir,
    strip_archive_list, tool_may_have_side_effect, write_to_sandbox, SandboxEnv, SandboxExecutor,
    SandboxResult, ARCHIVE_LIST_HEADING, NO_EFFECT_TOOL_NAMES, PERSISTED_OUTPUT_TAG,
    TOOL_METADATA_CLOSING_TAG, TOOL_METADATA_TAG,
};

#[derive(Default)]
struct FakeExecutor {
    calls: Arc<Mutex<Vec<(String, String)>>>, // (cmd, stdin_data)
    returncode: i32,
    /// Scripted answers for `wc -c` probes, in order.
    wc_answers: Mutex<Vec<String>>,
}

impl FakeExecutor {
    fn new(returncode: i32) -> Self {
        FakeExecutor {
            calls: Default::default(),
            returncode,
            wc_answers: Mutex::new(Vec::new()),
        }
    }

    fn with_wc(output: &str) -> Self {
        FakeExecutor {
            calls: Default::default(),
            returncode: 0,
            wc_answers: Mutex::new(vec![output.to_string()]),
        }
    }
}

impl SandboxExecutor for FakeExecutor {
    fn execute(&self, cmd: &str, _timeout: u64, stdin_data: &str) -> SandboxResult {
        self.calls
            .lock()
            .unwrap()
            .push((cmd.to_string(), stdin_data.to_string()));
        if cmd.starts_with("wc -c") {
            let output = self.wc_answers.lock().unwrap().pop().unwrap_or_default();
            return SandboxResult {
                returncode: self.returncode,
                output,
            };
        }
        SandboxResult {
            returncode: self.returncode,
            output: String::new(),
        }
    }
}

/// Scriptable remote backend: readability probe + temp dir + stdin mode.
struct FakeSandbox {
    executor: FakeExecutor,
    readable: bool,
    temp_dir: Option<String>,
    stdin_mode: String,
}

impl FakeSandbox {
    fn readable() -> Self {
        FakeSandbox {
            executor: FakeExecutor::new(0),
            readable: true,
            temp_dir: None,
            stdin_mode: "pipe".to_string(),
        }
    }
}

impl SandboxEnv for FakeSandbox {
    fn temp_dir(&self) -> Option<String> {
        self.temp_dir.clone()
    }
    fn probe_readable(&self, _translated_path: &str) -> bool {
        self.readable
    }
    fn stdin_mode(&self) -> &str {
        &self.stdin_mode
    }
    fn translate_host_path(&self, host_path: &str) -> Option<String> {
        Some(host_path.to_string())
    }
    fn execute(&self, cmd: &str, timeout_secs: u64, stdin_data: &str) -> (i32, String) {
        let result = self.executor.execute(cmd, timeout_secs, stdin_data);
        (result.returncode, result.output)
    }
}

struct HomeGuard {
    previous: Option<String>,
}

impl HomeGuard {
    fn point_at_temp() -> (tempfile::TempDir, HomeGuard) {
        let td = tempfile::TempDir::new().unwrap();
        let home = td.path().join(".hermes");
        let previous = std::env::var("HERMES_HOME").ok();
        unsafe { std::env::set_var("HERMES_HOME", &home) };
        (td, HomeGuard { previous })
    }
}

impl Drop for HomeGuard {
    fn drop(&mut self) {
        match &self.previous {
            Some(prev) => unsafe { std::env::set_var("HERMES_HOME", prev) },
            None => unsafe { std::env::remove_var("HERMES_HOME") },
        }
    }
}

// ── budget_config ────────────────────────────────────────────────────────

#[test]
fn module_constants_have_expected_values() {
    assert_eq!(DEFAULT_RESULT_SIZE_CHARS, 100_000);
    assert_eq!(DEFAULT_PREVIEW_SIZE_CHARS, 1_500);
    assert_eq!(DEFAULT_TURN_BUDGET_CHARS, 200_000);
}

#[test]
fn pinned_thresholds_include_read_file_infinite() {
    assert!(PINNED_THRESHOLDS
        .iter()
        .any(|(n, t)| *n == "read_file" && t.is_infinite()));
    assert!(!PINNED_THRESHOLDS.is_empty());
}

#[test]
fn default_budget_matches_defaults() {
    let cfg = BudgetConfig::default();
    assert_eq!(cfg.default_result_size, DEFAULT_RESULT_SIZE_CHARS);
    assert_eq!(cfg.turn_budget, DEFAULT_TURN_BUDGET_CHARS);
    assert_eq!(cfg.preview_size, DEFAULT_PREVIEW_SIZE_CHARS);
}

#[test]
fn threshold_priority_pinned_overrides_registry_default() {
    // Pinned: read_file always infinite.
    let cfg = BudgetConfig::default();
    assert!(cfg.resolve_threshold("read_file").is_infinite());

    // Overrides beat the registry.
    let mut cfg = BudgetConfig::default();
    let mut overrides = std::collections::HashMap::new();
    overrides.insert("terminal".to_string(), 5_000usize);
    cfg.tool_overrides = overrides;
    assert_eq!(
        cfg.resolve_threshold("terminal"),
        BudgetThreshold::Chars(5_000)
    );
}

#[test]
fn budget_for_context_window_scales_and_floors() {
    // Large window clamps to the historical defaults.
    let large = budget_for_context_window(Some(200_000));
    assert_eq!(large.default_result_size, DEFAULT_RESULT_SIZE_CHARS);
    assert_eq!(large.turn_budget, DEFAULT_TURN_BUDGET_CHARS);
    // Small window floors.
    let small = budget_for_context_window(Some(10_000));
    assert!(small.default_result_size >= 8_000);
    assert!(small.turn_budget >= 16_000);
    assert!(small.default_result_size < DEFAULT_RESULT_SIZE_CHARS);
}

// ── generate_preview ─────────────────────────────────────────────────────

#[test]
fn short_content_unchanged() {
    let (preview, has_more) = generate_preview("short result", DEFAULT_PREVIEW_SIZE_CHARS);
    assert_eq!(preview, "short result");
    assert!(!has_more);
}

#[test]
fn exact_boundary_unchanged() {
    let text = "x".repeat(DEFAULT_PREVIEW_SIZE_CHARS);
    let (preview, has_more) = generate_preview(&text, DEFAULT_PREVIEW_SIZE_CHARS);
    assert_eq!(preview, text);
    assert!(!has_more);
}

#[test]
fn preview_truncates_at_last_newline() {
    let (preview, has_more) = generate_preview("aaaa\nbbbb\ncccc", 8);
    assert!(has_more);
    assert!(preview.len() <= 8);
    // No newline at all: plain truncation.
    let (p2, more2) = generate_preview("abcdefghij", 4);
    assert!(more2);
    assert_eq!(p2, "abcd");
}

// ── _write_to_sandbox ────────────────────────────────────────────────────

#[test]
fn sandbox_write_success_and_stdin_routing() {
    let executor = FakeExecutor::new(0);
    assert!(write_to_sandbox(
        "hello world",
        "/tmp/hermes-results/abc.txt",
        &executor,
        "pipe"
    ));
    // First call is the write; content travels through stdin, NOT the cmd.
    let calls = executor.calls.lock().unwrap();
    assert!(calls[0].0.contains("mkdir -p"));
    assert!(!calls[0].0.contains("hello world"));
    assert_eq!(calls[0].1, "hello world");
}

#[test]
fn sandbox_large_content_via_stdin() {
    // 200 KB exceeds MAX_ARG_STRLEN: cmd stays tiny, content via stdin.
    let executor = FakeExecutor::new(0);
    let big = "x".repeat(200_000);
    assert!(write_to_sandbox(
        &big,
        "/tmp/hermes-results/big.txt",
        &executor,
        "pipe"
    ));
    let calls = executor.calls.lock().unwrap();
    assert!(calls[0].0.len() < 1_000);
    assert_eq!(calls[0].1, big);
}

#[test]
fn sandbox_paths_are_quoted_against_injection() {
    let executor = FakeExecutor::new(0);
    write_to_sandbox(
        "content",
        "/tmp/hermes results/abc file.txt",
        &executor,
        "pipe",
    );
    // Call 0 = mkdir+cat write, call 1 = wc -c probe.
    let write_cmd = executor.calls.lock().unwrap()[0].0.clone();
    assert!(write_cmd.contains("'/tmp/hermes results'"));
    assert!(write_cmd.contains("'/tmp/hermes results/abc file.txt'"));
    write_to_sandbox(
        "content",
        "/tmp/hermes-results/$(whoami).txt",
        &executor,
        "pipe",
    );
    let calls = executor.calls.lock().unwrap();
    assert!(calls[2].0.contains("'/tmp/hermes-results/$(whoami).txt'"));
}

#[test]
fn sandbox_size_probe_decides_lossless() {
    // Short write (512 probed vs real length): bytes lost → false.
    let short = FakeExecutor::with_wc("512");
    assert!(!write_to_sandbox(
        &"x".repeat(171),
        "/tmp/hermes-results/a.txt",
        &short,
        "pipe"
    ));
    // All modes are byte-exact now: a +1 is a loss, even for heredoc.
    let heredoc = FakeExecutor::with_wc("171");
    assert!(!write_to_sandbox(
        &"x".repeat(170),
        "/tmp/hermes-results/a.txt",
        &heredoc,
        "heredoc"
    ));
    // Unparseable probe → best-effort success.
    let nop = FakeExecutor::with_wc("nope");
    assert!(write_to_sandbox(
        "hello",
        "/tmp/hermes-results/a.txt",
        &nop,
        "pipe"
    ));
    // Multibyte content pins the comparison to UTF-8 bytes (170 here, 130 chars).
    let content = "héllo wörld ✓".repeat(10);
    assert_eq!(content.as_bytes().len(), 170);
    assert_ne!(content.chars().count(), 170);
    let exact = FakeExecutor::with_wc("170");
    assert!(write_to_sandbox(
        &content,
        "/tmp/hermes-results/a.txt",
        &exact,
        "pipe"
    ));
}

#[test]
fn sandbox_write_uses_owner_only_modes() {
    // Archived results can hold secrets: dir and file are owner-only.
    let executor = FakeExecutor::new(0);
    assert!(write_to_sandbox(
        "content",
        "/tmp/hermes-results/a.txt",
        &executor,
        "pipe"
    ));
    let write_cmd = executor.calls.lock().unwrap()[0].0.clone();
    assert!(write_cmd.contains("umask 077"));
    assert!(write_cmd.contains("chmod 700"));
}

#[test]
fn sandbox_storage_dir_defaults_and_temp_override() {
    use hermes_tools::tool_result_storage::resolve_storage_dir;
    assert_eq!(resolve_storage_dir(None), "/tmp/hermes-results");
    struct Tmp;
    impl SandboxEnv for Tmp {
        fn temp_dir(&self) -> Option<String> {
            Some("/tmp".to_string())
        }
        fn execute(&self, _cmd: &str, _t: u64, _s: &str) -> (i32, String) {
            (0, String::new())
        }
    }
    assert_eq!(resolve_storage_dir(Some(&Tmp)), "/tmp/hermes-results");
}

#[test]
fn safe_filename_sanitizes() {
    assert_eq!(safe_result_filename("tc_123"), "tc_123.txt");
    let f = safe_result_filename("../outside/$(whoami);x");
    assert!(!f.contains('/'));
    assert!(!f.contains(".."));
    assert!(!f.contains("$("));
    assert!(!f.contains(';'));
}

// ── maybe_persist_tool_result ────────────────────────────────────────────

#[test]
fn below_threshold_returns_unchanged() {
    let content = "small result".to_string();
    let out = maybe_persist_tool_result(
        &content,
        "terminal",
        "tc_123",
        None,
        None,
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(50_000)),
    );
    assert_eq!(out, content);
}

#[test]
fn above_threshold_host_side_persists_first() {
    // No sandbox env (MCP-only/cron session): host spillover is
    // canonical — the guglielmo bundle bug.
    let (_td, _home) = HomeGuard::point_at_temp();
    let content = "x".repeat(60_000);
    let out = maybe_persist_tool_result(
        &content,
        "tool_call",
        "tc_mcp_1",
        None,
        None,
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(30_000)),
    );
    assert!(out.contains(PERSISTED_OUTPUT_TAG));
    assert!(!out.contains("could not be saved"));
    let spill = spillover_dir().join("tc_mcp_1.txt");
    assert!(spill.exists());
    assert_eq!(std::fs::read_to_string(&spill).unwrap(), content);
    assert!(out.contains(&spill.to_string_lossy().into_owned()));
}

#[test]
fn remote_probe_success_references_mounted_path() {
    // Host write is canonical; when the sandbox reads the mounted path,
    // only the probe runs — no in-sandbox copy.
    let (_td, _home) = HomeGuard::point_at_temp();
    let sandbox = FakeSandbox::readable();
    let content = "z".repeat(60_000);
    let out = maybe_persist_tool_result(
        &content,
        "terminal",
        "tc_remote_1",
        None,
        Some(&sandbox),
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(30_000)),
    );
    assert!(out.contains(PERSISTED_OUTPUT_TAG));
    assert!(spillover_dir().join("tc_remote_1.txt").exists());
    assert_eq!(sandbox.executor.calls.lock().unwrap().len(), 0);
}

#[test]
fn remote_probe_failure_falls_back_to_sandbox_write() {
    let (_td, _home) = HomeGuard::point_at_temp();
    let mut sandbox = FakeSandbox::readable();
    sandbox.readable = false;
    sandbox.temp_dir = Some("/tmp".to_string());
    let content = "z".repeat(60_000);
    let out = maybe_persist_tool_result(
        &content,
        "terminal",
        "tc_remote_2",
        Some(&sandbox.executor),
        Some(&sandbox),
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(30_000)),
    );
    assert!(out.contains(PERSISTED_OUTPUT_TAG));
    assert!(out.contains("/tmp/hermes-results/tc_remote_2.txt"));
}

#[test]
fn persists_pageable_text_with_metadata() {
    // JSON blobs are unwrapped: scalars lead in a metadata block, the
    // longest multiline string pages as the spill text.
    let (_td, _home) = HomeGuard::point_at_temp();
    let raw = "line1\nline2\n".repeat(5_000);
    let content = serde_json::to_string(&serde_json::json!({
        "output": raw, "exit_code": 0, "error": Value::Null,
    }))
    .unwrap();
    let out = maybe_persist_tool_result(
        &content,
        "terminal",
        "tc_json",
        None,
        None,
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(30_000)),
    );
    assert!(out.contains(PERSISTED_OUTPUT_TAG));
    let spill = std::fs::read_to_string(spillover_dir().join("tc_json.txt")).unwrap();
    assert_eq!(spill, pageable_text(&content).content());
    let head = spill.split(&format!("\n{TOOL_METADATA_CLOSING_TAG}\n\n")).next().unwrap();
    let meta: Value = serde_json::from_str(
        head.trim_start_matches(&format!("{TOOL_METADATA_TAG}\n")),
    )
    .unwrap();
    assert_eq!(meta["text_field"], "output");
    assert_eq!(meta["exit_code"], 0);
    assert!(spill.ends_with(&raw));
    assert!(out.contains("\"exit_code\": 0"));
}

#[test]
fn tool_use_id_cannot_escape_storage_dir() {
    // Host-side canonical home: the spillover filename sanitizes the
    // hostile id (no traversal, no metacharacters).
    let (_td, _home) = HomeGuard::point_at_temp();
    let content = "x".repeat(60_000);
    let out = maybe_persist_tool_result(
        &content,
        "terminal",
        "../outside/$(whoami);x",
        None,
        None,
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(30_000)),
    );
    assert!(
        out.contains("outside___whoami__x_"),
        "got: {}",
        &out[..out.len().min(400)]
    );
    assert!(!out.contains("../"));
    assert!(!out.contains("$(whoami)"));
    let filename = out
        .lines()
        .find(|l| l.starts_with("Full output saved to: "))
        .unwrap()
        .trim_start_matches("Full output saved to: ");
    // (The static Recovery paragraph contains a semicolon by design —
    // upstream verbatim. The property is about the filename.)
    assert!(
        !filename.contains(';'),
        "filename leaks metachars: {filename}"
    );
}

#[test]
fn build_persisted_message_shows_mb_for_large() {
    // 2MB result -> "2.0 MB" + the Recovery paragraph.
    let (_td, _home) = HomeGuard::point_at_temp();
    let out = maybe_persist_tool_result(
        &"z".repeat(2_000_000),
        "terminal",
        "big",
        None,
        None,
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(1_000)),
    );
    assert!(out.contains("MB"));
    assert!(out.contains("Recovery:"));
    assert!(extract_persisted_path(&out).is_some());
}

#[test]
fn extract_persisted_path_round_trips() {
    let (_td, _home) = HomeGuard::point_at_temp();
    let out = maybe_persist_tool_result(
        &"q".repeat(60_000),
        "terminal",
        "tc_extract",
        None,
        None,
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(1_000)),
    );
    let path = extract_persisted_path(&out).expect("path");
    assert!(path.ends_with("tc_extract.txt"));
    assert!(extract_persisted_path("no block here").is_none());
    assert!(extract_persisted_path("").is_none());
}

#[test]
fn spillover_cleanup_removes_only_stale_files() {
    use hermes_tools::tool_result_storage::{cleanup_spillover_cache, write_to_spillover};
    let (_td, _home) = HomeGuard::point_at_temp();
    write_to_spillover("fresh", "fresh.txt").expect("write");
    assert_eq!(cleanup_spillover_cache(-1), 1, "negative age clears all");
    assert_eq!(cleanup_spillover_cache(24), 0);
}

// ── enforce_turn_budget ──────────────────────────────────────────────────

#[test]
fn under_budget_no_changes() {
    let messages = vec![
        serde_json::json!({"content": "small"}),
        serde_json::json!({"content": "also small"}),
    ];
    let mut messages = messages;
    enforce_turn_budget(&mut messages, None, None, None, &BudgetConfig::default());
    // Default budget is large; small messages pass through.
    assert_eq!(messages[0]["content"], "small");
}

#[test]
fn medium_result_regression() {
    // 6 results of 42K chars each (252K total) — each under the 100K
    // default threshold but aggregate exceeds the 200K budget.
    let (_td, _home) = HomeGuard::point_at_temp();
    let mut messages: Vec<Value> = (0..6)
        .map(
            |i| serde_json::json!({"content": "x".repeat(42_000), "tool_call_id": format!("t{i}")}),
        )
        .collect();
    let config = BudgetConfig {
        turn_budget: 200_000,
        ..Default::default()
    };
    enforce_turn_budget(&mut messages, None, None, None, &config);
    let persisted = messages
        .iter()
        .filter(|m| {
            m.get("content")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .contains(PERSISTED_OUTPUT_TAG)
        })
        .count();
    assert!(persisted >= 2, "need to shed at least ~52K");
}

#[test]
fn turn_budget_persists_largest_results() {
    let (_td, _home) = HomeGuard::point_at_temp();
    let executor = FakeExecutor::new(0);
    let mut messages = vec![
        serde_json::json!({"content": "a".repeat(90_000), "tool_call_id": "t1"}),
        serde_json::json!({"content": "b".repeat(90_000), "tool_call_id": "t2"}),
        serde_json::json!({"content": "c".repeat(30_000), "tool_call_id": "t3"}),
    ];
    let config = BudgetConfig {
        turn_budget: 150_000,
        ..Default::default()
    };
    let sandbox = FakeSandbox::readable();
    let _ = &executor;
    enforce_turn_budget(&mut messages, None, Some(&sandbox), None, &config);
    // Under budget after spilling the largest (host-side canonical).
    let total: usize = messages
        .iter()
        .map(|m| {
            m.get("content")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .chars()
                .count()
        })
        .sum();
    assert!(total <= 150_000);
}

// ── pageable text (MCP envelope + tool JSON unwrapping) ───────────────

#[test]
fn single_result_envelope_is_unwrapped() {
    let page =
        pageable_text(&serde_json::json!({"result": "line one\nline two"}).to_string());
    assert_eq!(page.content(), "line one\nline two");
    assert!(!page.command_output);
}

#[test]
fn envelope_metadata_is_kept_after_the_text() {
    let out = pageable_text(
        &serde_json::json!({"result": "text\n", "structuredContent": {"answer": 42}}).to_string(),
    )
    .content();
    let (text, marker, tail) = {
        let mut parts = out.splitn(2, "\n\n<mcp-result-metadata>\n");
        let text = parts.next().unwrap();
        let rest = parts.next().unwrap();
        (text, "<mcp-result-metadata>", rest)
    };
    assert_eq!(text, "text\n");
    assert!(!marker.is_empty());
    let meta: Value =
        serde_json::from_str(tail.split("\n</mcp-result-metadata>").next().unwrap()).unwrap();
    assert_eq!(meta, serde_json::json!({"structuredContent": {"answer": 42}}));
}

#[test]
fn unrecognized_content_is_verbatim() {
    let cases = vec![
        serde_json::json!({"output": "line\n", "exit_code": 0}).to_string(),
        serde_json::json!({"result": "line\n", "exit_code": 0}).to_string(),
        serde_json::json!([{"result": "line\n"}]).to_string(),
        serde_json::json!({"result": {"blob": "line\n"}}).to_string(),
        serde_json::json!({"structuredContent": {"a": 1}}).to_string(),
        serde_json::json!({"result": ""}).to_string(),
        "not json at all".to_string(),
        "plain text result".to_string(),
        // NUL makes read_file treat the file as binary: keep verbatim.
        serde_json::json!({"output": "abcdefghijklmnop\x00\n".repeat(2_000), "exit_code": 0})
            .to_string(),
        // Small string next to a big payload: keep verbatim.
        serde_json::json!({"output": "line\n".repeat(100), "rows": (0..2_000).collect::<Vec<_>>()})
            .to_string(),
        // Structured-content-only: no model-facing text at all.
        serde_json::json!({"result": {"blob": "z".repeat(40_000)}}).to_string(),
    ];
    for content in cases {
        assert_eq!(
            pageable_text(&content).content(),
            content.as_str(),
            "case: {content:.60}"
        );
    }
}

#[test]
fn builtin_tool_json_splits_metadata_and_text() {
    let output = "terminal output line\n".repeat(2_000);
    let content = serde_json::json!({"output": output, "exit_code": 0, "error": None}).to_string();
    let page = pageable_text(&content);
    assert!(page.command_output);
    let (head, text) = {
        let mut parts = page
            .content()
            .splitn(2, &format!("\n{TOOL_METADATA_CLOSING_TAG}\n\n"))
            .map(|s| s.to_string())
            .collect::<Vec<_>>();
        assert_eq!(parts.len(), 2);
        let head = parts.remove(0);
        (head, parts.remove(0))
    };
    assert_eq!(text, output);
    let meta: Value = serde_json::from_str(
        head.trim_start_matches(&format!("{TOOL_METADATA_TAG}\n")),
    )
    .unwrap();
    assert_eq!(meta["text_field"], "output");
    assert_eq!(meta["exit_code"], 0);
    assert!(meta.get("error").map_or(false, |v| v.is_null()));
}

#[test]
fn lists_and_dicts_follow_the_text() {
    let body = "# Big skill\n\n".to_string()
        + &(0..500).map(|i| format!("Step {i}: do the thing carefully.\n")).collect::<String>();
    let payload = serde_json::json!({
        "success": true,
        "name": "big-skill",
        "content": body,
        "linked_files": {"references": ["references/topic.md"]},
    });
    let page = pageable_text(&payload.to_string());
    assert!(page.lead.contains("\"name\": \"big-skill\""));
    assert_eq!(page.text, body);
    assert!(page.trail.contains("\"linked_files\""));
    assert!(!page.trail.contains(&body));
    assert!(page.content().contains(&body));
}

#[test]
fn envelope_spills_real_newlines() {
    let (_td, _home) = HomeGuard::point_at_temp();
    let markdown = "# Research guide\n\n".to_string() + &"pageable content\n".repeat(4_000);
    let envelope = serde_json::json!({"result": markdown}).to_string();
    assert!(envelope.len() > 30_000);
    let out = maybe_persist_tool_result(
        &envelope,
        "mcp__archive__read_guide",
        "tc_mcp_text",
        None,
        None,
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(30_000)),
    );
    assert!(out.contains(PERSISTED_OUTPUT_TAG));
    let spill = std::fs::read_to_string(spillover_dir().join("tc_mcp_text.txt")).unwrap();
    assert_eq!(spill, markdown);
    let preview = out.split("Preview (first").nth(1).unwrap();
    assert!(preview.contains("# Research guide"));
    assert!(!preview.contains("\\n"));
}

#[test]
fn turn_budget_spill_unwraps_envelope() {
    // The aggregate layer persists under __budget_enforcement__; the
    // shape gate still applies.
    let (_td, _home) = HomeGuard::point_at_temp();
    let markdown = "budgeted line\n".repeat(3_000);
    let mut msgs = vec![serde_json::json!({
        "role": "tool", "name": "mcp__archive__read",
        "tool_call_id": "tc_budget_mcp",
        "content": serde_json::json!({"result": markdown}).to_string(),
    })];
    enforce_turn_budget(&mut msgs, None, None, None, &BudgetConfig { turn_budget: 10_000, ..Default::default() });
    let content = msgs[0]["content"].as_str().unwrap();
    assert!(content.contains(PERSISTED_OUTPUT_TAG));
    assert_eq!(
        std::fs::read_to_string(spillover_dir().join("tc_budget_mcp.txt")).unwrap(),
        markdown
    );
}

#[test]
fn failing_build_tail_rides_the_preview() {
    // A failing build's error line sits at the END of a huge output: the
    // preview carries a head window AND a tail window; the spill file
    // keeps every line with no elision marker.
    let (_td, _home) = HomeGuard::point_at_temp();
    let output = "HEAD_MARKER\n".to_string()
        + &"filler line\n".repeat(4_000)
        + "Traceback: TAIL_ERROR_MARKER build failed\n";
    let envelope = serde_json::json!({"output": output, "exit_code": 2}).to_string();
    let out = maybe_persist_tool_result(
        &envelope,
        "terminal",
        "tc_term_tail",
        None,
        None,
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(30_000)),
    );
    assert!(out.contains(PERSISTED_OUTPUT_TAG));
    assert!(out.contains("HEAD_MARKER"));
    assert!(out.contains("TAIL_ERROR_MARKER"));
    assert!(out.contains("chars elided"));
    let persisted = std::fs::read_to_string(spillover_dir().join("tc_term_tail.txt")).unwrap();
    assert!(!persisted.contains("chars elided"));
    assert_eq!(persisted.matches("filler line").count(), 4_000);
}

#[test]
fn preview_tail_is_the_output_not_the_metadata_after_it() {
    let (_td, _home) = HomeGuard::point_at_temp();
    let output = (0..3_000).map(|i| format!("cell line {i}\n")).collect::<String>()
        + "ZeroDivisionError: LAST_LINE\n";
    let content = serde_json::json!({
        "status": "error", "output": output, "exit_code": 1,
        "kernel": {"mode": "session", "execution_count": 3},
    })
    .to_string();
    let out = maybe_persist_tool_result(
        &content,
        "execute_code",
        "tc_exec_tail",
        None,
        None,
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(30_000)),
    );
    let preview = out.split("Preview (first").nth(1).unwrap();
    assert!(preview.contains("ZeroDivisionError: LAST_LINE"));
    assert!(!preview.contains("\"kernel\""));
    let spill = std::fs::read_to_string(spillover_dir().join("tc_exec_tail.txt")).unwrap();
    assert!(spill.find("LAST_LINE").unwrap() < spill.find("\"kernel\"").unwrap());
}

#[test]
fn failed_save_preview_points_to_no_file() {
    // The inline fallback reuses the head/tail preview, whose elision
    // marker must not claim a saved file.
    let (_td, _home) = HomeGuard::point_at_temp();
    std::fs::create_dir_all(spillover_dir().parent().unwrap()).unwrap();
    std::fs::write(spillover_dir(), b"not a dir").unwrap();
    let output = "HEAD\n".to_string() + &"filler line\n".repeat(4_000) + "error: LAST_LINE\n";
    let out = maybe_persist_tool_result(
        &serde_json::json!({"output": output, "exit_code": 2}).to_string(),
        "terminal",
        "tc_term_unsaved",
        None,
        None,
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(30_000)),
    );
    assert!(out.contains("could not be saved"));
    assert!(out.contains("chars elided"));
    assert!(out.contains("error: LAST_LINE"));
    assert!(!out.contains("spillover"));
}

#[test]
fn sandbox_write_carries_pageable_text() {
    // A remote fallback write carries the unwrapped text, not the JSON.
    let (_td, _home) = HomeGuard::point_at_temp();
    let mut sandbox = FakeSandbox::readable();
    sandbox.readable = false;
    sandbox.temp_dir = Some("/tmp".to_string());
    let markdown = "remote line\n".repeat(5_000);
    let envelope = serde_json::json!({"result": markdown}).to_string();
    let out = maybe_persist_tool_result(
        &envelope,
        "mcp__archive__remote",
        "tc_mcp_remote",
        Some(&sandbox.executor),
        Some(&sandbox),
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(30_000)),
    );
    assert!(out.contains(PERSISTED_OUTPUT_TAG));
    let calls = sandbox.executor.calls.lock().unwrap();
    // Call 0 is the write; content travels via stdin, unwrapped.
    assert_eq!(calls[0].1, markdown);
}

#[test]
fn head_tail_preview_needs_command_output() {
    let plain = pageable_text(&"x".repeat(60_000));
    assert!(head_tail_preview(&plain, 1_500).is_none());
    let short = pageable_text(
        &serde_json::json!({"output": "short\n", "exit_code": 0}).to_string(),
    );
    assert!(head_tail_preview(&short, 1_500).is_none());
}

// ── multimodal turn budget ───────────────────────────────────────────

#[test]
fn multimodal_results_count_their_text_and_spill_it() {
    // Image-bearing results are part lists: the aggregate counts text
    // characters (not parts) and spills the big text part, keeping
    // images and short notes inline.
    let (_td, _home) = HomeGuard::point_at_temp();
    let img = serde_json::json!({"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,AAAA"}});
    let mut msgs: Vec<Value> = (0..6)
        .map(|i| {
            serde_json::json!({
                "role": "tool", "tool_call_id": format!("mm{i}"),
                "content": [
                    {"type": "text", "text": "x".repeat(60_000)},
                    {"type": "text", "text": "scale note"},
                    img,
                ],
            })
        })
        .collect();
    enforce_turn_budget(&mut msgs, None, None, None, &BudgetConfig { turn_budget: 200_000, ..Default::default() });
    assert!(
        msgs.iter()
            .filter(|m| m["content"][0]["text"].as_str().unwrap_or("").contains(PERSISTED_OUTPUT_TAG))
            .count()
            >= 2
    );
    assert!(msgs.iter().all(|m| m["content"][1]["text"] == "scale note" && m["content"][2] == img));
    assert_eq!(content_text_size(&msgs[0]["content"]), msgs[0]["content"].as_array().unwrap().iter()
        .filter_map(|p| if p["type"] == "text" { p["text"].as_str() } else { None })
        .map(|t| t.chars().count()).sum::<usize>());
}

// ── classification ───────────────────────────────────────────────────

#[test]
fn side_effect_classification_keeps_session_mutations() {
    assert!(tool_may_have_side_effect("todo"));
    assert!(tool_may_have_side_effect("memory"));
    assert!(tool_may_have_side_effect("write_file"));
    assert!(tool_may_have_side_effect("mcp_unknown"));
    assert!(!tool_may_have_side_effect("read_file"));
    assert!(!tool_may_have_side_effect("web_search"));
    assert!(NO_EFFECT_TOOL_NAMES.contains(&"read_file"));
}

#[test]
fn write_file_with_nested_lint_error_counts_as_landed() {
    let result = serde_json::json!({
        "bytes_written": 12,
        "lint": {"status": "error", "output": "SyntaxError: invalid syntax"},
    })
    .to_string();
    assert!(file_mutation_result_landed("write_file", &result));
    assert!(!file_mutation_result_landed("write_file", r#"{"bytes_written": 12, "error": "x"}"#));
    assert!(!file_mutation_result_landed("read_file", &result));
    assert!(file_mutation_result_landed("patch", r#"{"success": true}"#));
    assert!(!file_mutation_result_landed("patch", r#"{"success": false}"#));
}

#[test]
fn guardrail_refusal_detects_harness_stops() {
    assert!(is_guardrail_refusal(r#"{"error": "dup", "guardrail_refusal": true}"#));
    assert!(!is_guardrail_refusal(r#"{"error": "dup"}"#));
    assert!(!is_guardrail_refusal("not json"));
}

#[test]
fn failure_marker_ignores_empty_valued_keys() {
    assert!(!has_failure_marker(r#"{"error": null}"#));
    assert!(!has_failure_marker(r#"{"failed": 0}"#));
    assert!(has_failure_marker(r#"{"error": "boom"}"#));
    assert!(has_failure_marker("Error: something failed"));
    assert!(!has_failure_marker("no problems here"));
    // A marker starting at/after char 500 does not count.
    assert!(!has_failure_marker(&("x".repeat(500) + r#"{"error": "boom"}"#)));
    // An `"error": null` straddling the 500-char cut is still empty-valued.
    assert!(!has_failure_marker(&("x".repeat(494) + r#"{"error": null}"#)));
}

#[test]
fn rate_limit_detects_throttle_signals() {
    assert!(is_rate_limited(r#"{"status": 429}"#));
    assert!(is_rate_limited(r#"{"status_code": 429}"#));
    assert!(is_rate_limited(r#"{"retry_after": 30}"#));
    assert!(is_rate_limited(r#"{"error": "rate limit exceeded"}"#));
    assert!(is_rate_limited(
        r#"{"error": {"message": "Too many requests, slow down"}}"#
    ));
    assert!(!is_rate_limited(r#"{"output": "ok"}"#));
    assert!(is_rate_limited("plain rate_limit hit"));
}

#[test]
fn shape_failure_error_covers_status_and_batches() {
    let status: serde_json::Map<String, Value> =
        serde_json::from_str(r#"{"status": "failed"}"#).unwrap();
    assert_eq!(shape_failure_error(&status).as_deref(), Some("failed"));
    let batch: serde_json::Map<String, Value> = serde_json::from_str(
        r#"{"results": [{"error": "a"}, {"error": {"message": "b"}}]}"#,
    )
    .unwrap();
    assert_eq!(shape_failure_error(&batch).as_deref(), Some("a"));
    let partial: serde_json::Map<String, Value> =
        serde_json::from_str(r#"{"results": [{"error": "a"}, {"output": "ok"}]}"#).unwrap();
    assert_eq!(shape_failure_error(&partial), None);
    let clean: serde_json::Map<String, Value> =
        serde_json::from_str(r#"{"output": "ok"}"#).unwrap();
    assert_eq!(shape_failure_error(&clean), None);
}

#[test]
fn sanitize_tool_error_strips_framing_and_caps() {
    assert_eq!(sanitize_tool_error(""), "[TOOL_ERROR] ");
    let stripped = sanitize_tool_error("<result>boom</result>\n```json\nx\n```\n<![CDATA[y]]>");
    assert!(!stripped.contains("<result>"));
    assert!(!stripped.contains("```"));
    assert!(!stripped.contains("CDATA"));
    assert!(stripped.starts_with("[TOOL_ERROR] "));
    let long = "e".repeat(3_000);
    let capped = sanitize_tool_error(&long);
    assert!(capped.ends_with("..."));
    assert!(capped.chars().count() <= 2048 + "[TOOL_ERROR] ".len());
}

// ── archive pointers ─────────────────────────────────────────────────

#[test]
fn expired_fields_mark_only_archive_paths() {
    let hint = expired_archive_fields("/home/u/.hermes/cache/spillover/a.txt").unwrap();
    assert!(hint.contains("expired"));
    assert!(expired_archive_fields("/tmp/nope.txt").is_none());
    assert!(expired_archive_fields("").is_none());
}

#[test]
fn pruned_archive_detection() {
    assert!(is_pruned_archive("cache/pruned/a.json"));
    assert!(is_pruned_archive("/h/cache/pruned/a.txt"));
    assert!(!is_pruned_archive("cache/spillover/a.json"));
    assert!(!is_pruned_archive("cache/pruned/a.md"));
    assert!(!is_pruned_archive(""));
}

#[test]
fn archive_pointer_needs_short_stub_with_reference() {
    let stub = "Short.\n — full result: ~/cache/pruned/abc123.txt".to_string();
    assert!(has_archive_pointer(&stub));
    assert!(!has_archive_pointer("plain output"));
    assert!(!has_archive_pointer(&("x".repeat(2_500) + &stub)));
}

#[test]
fn strip_archive_list_removes_only_generated_blocks() {
    let summary = "Did the thing.".to_string();
    let with_list = format!(
        "{summary}\n\n{ARCHIVE_LIST_HEADING}\n- /h/cache/pruned/a.txt\n- /h/cache/pruned/b.json"
    );
    assert_eq!(strip_archive_list(&with_list), summary);
    // A quoted heading with no list lines survives.
    let quoted = format!("{summary} See {ARCHIVE_LIST_HEADING} above.");
    assert_eq!(strip_archive_list(&quoted), quoted);
    assert_eq!(strip_archive_list(&summary), summary);
}

// ── misc ─────────────────────────────────────────────────────────────

#[test]
fn safe_filename_supports_archive_extensions() {
    assert_eq!(safe_result_filename_with_ext("tc_1", "json"), "tc_1.json");
    assert_eq!(safe_result_filename("tc_123"), "tc_123.txt");
}

#[test]
fn spillover_write_is_byte_exact_for_multibyte() {
    let (_td, _home) = HomeGuard::point_at_temp();
    let content = "héllo wörld ✓\n".repeat(5_000);
    let path = hermes_tools::tool_result_storage::write_to_spillover(&content, "tc_multi.txt")
        .expect("write");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
}
