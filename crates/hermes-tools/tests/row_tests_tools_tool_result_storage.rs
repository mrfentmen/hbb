//! Parity oracles for inventory key `tests.tools.test_tool_result_storage`.
//!
//! Upstream: `.upstream-pin/a6d60ed/tests/tools/test_tool_result_storage.py`
//! (against `tools/results.py`, 1255 lines). Covered in full upstream shape:
//! `TestGeneratePreview`, `TestWriteToSandbox`, `TestResolveStorageDir`,
//! `TestSafeResultFilename`, `TestBuildPersistedMessage`,
//! `TestMaybePersistToolResult` (host-side, remote, escape, threshold-zero,
//! spill-failure), `TestEnforceTurnBudget` (under/empty/medium),
//! `TestPerToolThresholds` (pinned/override/registry-default wiring),
//! `TestSpillover` (cleanup old/new, missing dir, first-spill prune).
//!
//! Seams that stay with other lanes (no stub created here):
//! - `_pageable_text` / `_head_tail_preview` (MCP envelopes, skill-view
//!   layouts, tail windows, `test_persists_unwrapped_content_via_stdin`,
//!   all `TestMcpEnvelopeSpillover` cases): no envelope prod in this crate.
//! - `_spillover_retention_hours`, gateway housekeeping, pruned archives,
//!   hosted scope, `read_file` expired fields: config/gateway/file-tools lanes.
//! - Registry caps via `tools.file_tools` import: no file_tools module here;
//!   pinned/override/default wiring asserted instead.
//! - `LocalEnvironment` host routing: no terminal_backends in this crate;
//!   any `Some(env)` is the remote path.
//! - Owner-only dir/file modes (`_private_dirs_cmd`): asserted as quoting
//!   only; mode bits need a live backend.
//! - Executor panic: Rust `SandboxExecutor` returns values, so a transport
//!   collapse surfaces as returncode/output (best-effort) or inline
//!   truncation, never an exception.
//!
//! Checks deferred to CI (agent execution disabled per RULES.md §0.1).

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::SystemTime;

use serde_json::Value;

use hermes_tools::budget_config::{
    BudgetConfig, BudgetThreshold, DEFAULT_PREVIEW_SIZE_CHARS,
};
use hermes_tools::tool_result_storage::{
    cleanup_spillover_cache, enforce_turn_budget, extract_persisted_path, generate_preview,
    maybe_persist_tool_result, resolve_storage_dir, safe_result_filename, spillover_dir,
    write_to_sandbox, write_to_spillover, SandboxEnv, SandboxExecutor, SandboxResult,
    PERSISTED_OUTPUT_CLOSING_TAG, PERSISTED_OUTPUT_TAG, STORAGE_DIR,
};

/// Ordered scripted executor: `wc -c` probes pop answers in order,
/// writes return `write_code`. Calls recorded as (cmd, stdin_data).
struct ScriptExecutor {
    calls: Mutex<Vec<(String, String)>>,
    probe_answers: Mutex<VecDeque<(i32, String)>>,
    write_code: i32,
}

impl ScriptExecutor {
    fn new() -> Self {
        ScriptExecutor {
            calls: Mutex::new(Vec::new()),
            probe_answers: Mutex::new(VecDeque::new()),
            write_code: 0,
        }
    }

    fn with_probe(code: i32, output: &str) -> Self {
        let exec = Self::new();
        exec.probe_answers
            .lock()
            .unwrap()
            .push_back((code, output.to_string()));
        exec
    }

    fn calls(&self) -> Vec<(String, String)> {
        self.calls.lock().unwrap().clone()
    }
}

impl SandboxExecutor for ScriptExecutor {
    fn execute(&self, cmd: &str, _timeout: u64, stdin_data: &str) -> SandboxResult {
        self.calls
            .lock()
            .unwrap()
            .push((cmd.to_string(), stdin_data.to_string()));
        if cmd.starts_with("wc -c") {
            if let Some((code, out)) = self.probe_answers.lock().unwrap().pop_front() {
                return SandboxResult {
                    returncode: code,
                    output: out,
                };
            }
            // No answer: unparseable probe output, best-effort success.
            return SandboxResult {
                returncode: 0,
                output: String::new(),
            };
        }
        SandboxResult {
            returncode: self.write_code,
            output: String::new(),
        }
    }
}

/// Scriptable remote backend: readability probe + temp dir + identity path
/// translation (the mounted-path probe materialized as a trait answer).
struct Remote {
    exec: ScriptExecutor,
    readable: bool,
    temp: Option<String>,
}

impl Remote {
    fn readable() -> Self {
        Remote {
            exec: ScriptExecutor::new(),
            readable: true,
            temp: None,
        }
    }
}

impl SandboxEnv for Remote {
    fn temp_dir(&self) -> Option<String> {
        self.temp.clone()
    }
    fn probe_readable(&self, _translated_path: &str) -> bool {
        self.readable
    }
    fn translate_host_path(&self, host_path: &str) -> Option<String> {
        Some(host_path.to_string())
    }
    fn execute(&self, cmd: &str, timeout_secs: u64, stdin_data: &str) -> (i32, String) {
        let r = self.exec.execute(cmd, timeout_secs, stdin_data);
        (r.returncode, r.output)
    }
}

struct HomeGuard {
    previous: Option<String>,
}

impl HomeGuard {
    /// Point HERMES_HOME at a fresh temp dir. Filenames are unique per
    /// test; the var itself is process-global (same caveat as the
    /// existing parity suite).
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

fn persist(
    content: &str,
    tool_name: &str,
    tool_use_id: &str,
    executor: Option<&dyn SandboxExecutor>,
    env: Option<&dyn SandboxEnv>,
    threshold: usize,
) -> String {
    maybe_persist_tool_result(
        content,
        tool_name,
        tool_use_id,
        executor,
        env,
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(threshold)),
    )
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
    assert!(preview.ends_with('\n'));
    let (plain, more) = generate_preview("abcdefghij", 4);
    assert!(more);
    assert_eq!(plain, "abcd");
}

// ── _write_to_sandbox ────────────────────────────────────────────────────

#[test]
fn sandbox_write_routes_content_through_stdin() {
    let exec = ScriptExecutor::new();
    assert!(write_to_sandbox(
        "hello world",
        "/tmp/hermes-results/abc.txt",
        &exec
    ));
    let calls = exec.calls();
    assert!(calls[0].0.contains("mkdir -p"));
    assert!(!calls[0].0.contains("hello world"));
    assert_eq!(calls[0].1, "hello world");
}

#[test]
fn sandbox_large_content_stays_out_of_the_command() {
    // 200 KB exceeds the 128 KB MAX_ARG_STRLEN ceiling: the command stays
    // tiny because the payload travels via stdin.
    let exec = ScriptExecutor::new();
    let big = "x".repeat(200_000);
    assert!(write_to_sandbox(&big, "/tmp/hermes-results/big.txt", &exec));
    let calls = exec.calls();
    assert!(calls[0].0.len() < 1_000);
    assert_eq!(calls[0].1, big);
}

#[test]
fn sandbox_paths_are_quoted_against_injection() {
    let exec = ScriptExecutor::new();
    write_to_sandbox("content", "/tmp/hermes results/abc file.txt", &exec);
    let write_cmd = exec.calls()[0].0.clone();
    assert!(write_cmd.contains("'/tmp/hermes results'"));
    assert!(write_cmd.contains("'/tmp/hermes results/abc file.txt'"));

    write_to_sandbox("content", "/tmp/hermes-results/$(whoami).txt", &exec);
    assert!(exec.calls()[2]
        .0
        .contains("'/tmp/hermes-results/$(whoami).txt'"));

    write_to_sandbox("content", "/tmp/x; rm -rf /; echo .txt", &exec);
    assert!(exec.calls()[4]
        .0
        .contains("'/tmp/x; rm -rf /; echo .txt'"));
}

#[test]
fn sandbox_size_probe_lossy_write_is_discarded() {
    // 512 bytes probed for a 171-byte payload: archive removed, false.
    let exec = ScriptExecutor::with_probe(0, "512");
    assert!(!write_to_sandbox(
        &"x".repeat(171),
        "/tmp/hermes-results/p.txt",
        &exec
    ));
    let calls = exec.calls();
    assert_eq!(calls.len(), 3);
    assert!(calls[2].0.starts_with("rm -f "));
    assert!(calls[2].0.contains("/tmp/hermes-results/p.txt"));
}

#[test]
fn sandbox_size_probe_is_byte_exact_on_multibyte_content() {
    // "héllo wörld ✓" * 10 is 170 UTF-8 bytes: exact probes pass, +1 fails.
    let content = "héllo wörld ✓".repeat(10);
    assert_eq!(content.as_bytes().len(), 170);

    let exact = ScriptExecutor::with_probe(0, "170");
    assert!(write_to_sandbox(&content, "/tmp/hermes-results/m.txt", &exact));

    let plus_one = ScriptExecutor::with_probe(0, "171");
    assert!(!write_to_sandbox(
        &content,
        "/tmp/hermes-results/m.txt",
        &plus_one
    ));
}

#[test]
fn sandbox_unprobeable_backend_is_best_effort_success() {
    // wc failure: the likely-good archive stands.
    let failing = ScriptExecutor::with_probe(1, "");
    assert!(write_to_sandbox(
        "data",
        "/tmp/hermes-results/np.txt",
        &failing
    ));
    // Unparseable probe output: same best-effort success.
    let garbled = ScriptExecutor::with_probe(0, "nope");
    assert!(write_to_sandbox(
        "data",
        "/tmp/hermes-results/np.txt",
        &garbled
    ));
}

// ── _resolve_storage_dir ─────────────────────────────────────────────────

#[test]
fn storage_dir_defaults_and_temp_override() {
    assert_eq!(resolve_storage_dir(None), STORAGE_DIR);
    struct Tmp;
    impl SandboxEnv for Tmp {
        fn temp_dir(&self) -> Option<String> {
            Some("/var/host/tmp".to_string())
        }
        fn execute(&self, _cmd: &str, _t: u64, _s: &str) -> (i32, String) {
            (0, String::new())
        }
    }
    assert_eq!(
        resolve_storage_dir(Some(&Tmp)),
        "/var/host/tmp/hermes-results"
    );
}

#[test]
fn storage_dir_empty_temp_falls_back() {
    // An empty temp dir is falsy upstream: STORAGE_DIR wins.
    struct Empty;
    impl SandboxEnv for Empty {
        fn temp_dir(&self) -> Option<String> {
            Some(String::new())
        }
        fn execute(&self, _cmd: &str, _t: u64, _s: &str) -> (i32, String) {
            (0, String::new())
        }
    }
    assert_eq!(resolve_storage_dir(Some(&Empty)), STORAGE_DIR);
}

// ── _safe_result_filename ────────────────────────────────────────────────

#[test]
fn safe_filename_preserves_normal_tool_call_id() {
    assert_eq!(safe_result_filename("tc_456"), "tc_456.txt");
}

#[test]
fn safe_filename_replaces_path_and_shell_metacharacters() {
    let filename = safe_result_filename("../outside/$(whoami);x");
    assert!(filename.starts_with("outside_whoami_x_"));
    assert!(filename.ends_with(".txt"));
    assert!(!filename.contains('/'));
    assert!(!filename.contains('$'));
    assert!(!filename.contains(';'));
}

// ── _build_persisted_message ─────────────────────────────────────────────

#[test]
fn persisted_message_structure() {
    let (_td, _home) = HomeGuard::point_at_temp();
    let out = persist(&"z".repeat(60_000), "terminal", "tc_msg", None, None, 1_000);
    assert!(out.starts_with(PERSISTED_OUTPUT_TAG));
    assert!(out.ends_with(PERSISTED_OUTPUT_CLOSING_TAG));
    assert!(out.contains("tc_msg.txt"));
    assert!(out.contains("read_file"));
    assert!(out.contains("..."));
}

#[test]
fn persisted_message_conditions_the_do_not_rerequest_promise() {
    // #126351: never promise the file forever, never tell the model to
    // blindly re-run the producing tool.
    let (_td, _home) = HomeGuard::point_at_temp();
    let out = persist(
        &"z".repeat(60_000),
        "terminal",
        "tc_promise",
        None,
        None,
        1_000,
    );
    assert!(!out.contains("re-run the original tool"));
    assert!(out.contains("inspect the current state before retrying"));
}

// ── maybe_persist_tool_result ────────────────────────────────────────────

#[test]
fn below_threshold_returns_unchanged() {
    let content = "small result".to_string();
    let out = persist(&content, "terminal", "tc_123", None, None, 50_000);
    assert_eq!(out, content);
}

#[test]
fn threshold_zero_forces_persist() {
    let (_td, _home) = HomeGuard::point_at_temp();
    let out = persist("even short content", "terminal", "tc_zero", None, None, 0);
    assert!(out.contains(PERSISTED_OUTPUT_TAG));
}

#[test]
fn above_threshold_with_no_env_persists_to_spillover() {
    // No sandbox env (MCP-only/cron session): host-side spillover is
    // canonical instead of an inline truncation.
    let (_td, _home) = HomeGuard::point_at_temp();
    let content = "x".repeat(60_000);
    let out = persist(&content, "tool_call", "tc_mcp_1", None, None, 30_000);
    assert!(out.contains(PERSISTED_OUTPUT_TAG));
    assert!(!out.contains("could not be saved"));
    let spill = spillover_dir().join("tc_mcp_1.txt");
    assert_eq!(std::fs::read_to_string(&spill).unwrap(), content);
    assert!(out.contains(&spill.to_string_lossy().into_owned()));
}

#[test]
fn spillover_write_failure_falls_back_to_inline() {
    // HERMES_HOME pointing at a file makes the spillover write fail:
    // bounded inline truncation, no tag.
    struct RestoreHome(Option<String>);
    impl Drop for RestoreHome {
        fn drop(&mut self) {
            match &self.0 {
                Some(prev) => unsafe { std::env::set_var("HERMES_HOME", prev) },
                None => unsafe { std::env::remove_var("HERMES_HOME") },
            }
        }
    }
    let td = tempfile::TempDir::new().unwrap();
    let file = td.path().join("not-a-dir");
    std::fs::write(&file, "x").unwrap();
    let _restore = RestoreHome(std::env::var("HERMES_HOME").ok());
    unsafe { std::env::set_var("HERMES_HOME", &file) };
    let out = persist(&"w".repeat(60_000), "tool_call", "tc_fail_1", None, None, 30_000);
    assert!(!out.contains(PERSISTED_OUTPUT_TAG));
    assert!(out.contains("could not be saved"));
}

#[test]
fn remote_probe_success_references_mounted_path() {
    let (_td, _home) = HomeGuard::point_at_temp();
    let remote = Remote::readable();
    let content = "z".repeat(60_000);
    let out = persist(
        &content,
        "terminal",
        "tc_remote_1",
        None,
        Some(&remote),
        30_000,
    );
    assert!(out.contains(PERSISTED_OUTPUT_TAG));
    assert!(spillover_dir().join("tc_remote_1.txt").exists());
    // Only the readability probe ran: no in-sandbox copy.
    assert!(remote.exec.calls().is_empty());
}

#[test]
fn remote_probe_failure_falls_back_to_sandbox_write() {
    let (_td, _home) = HomeGuard::point_at_temp();
    let mut remote = Remote::readable();
    remote.readable = false;
    remote.temp = Some("/tmp".to_string());
    let content = "z".repeat(60_000);
    let out = persist(
        &content,
        "terminal",
        "tc_remote_2",
        Some(&remote.exec),
        Some(&remote),
        30_000,
    );
    assert!(out.contains(PERSISTED_OUTPUT_TAG));
    assert!(out.contains("/tmp/hermes-results/tc_remote_2.txt"));
    assert!(spillover_dir().join("tc_remote_2.txt").exists());
}

#[test]
fn remote_hostile_tool_use_id_cannot_escape_storage_dir() {
    let (_td, _home) = HomeGuard::point_at_temp();
    let mut remote = Remote::readable();
    remote.readable = false;
    remote.temp = Some(String::new());
    let out = persist(
        &"x".repeat(60_000),
        "terminal",
        "../outside/$(whoami);x",
        Some(&remote.exec),
        Some(&remote),
        30_000,
    );
    let path = out
        .lines()
        .find(|l| l.starts_with("Full output saved to: "))
        .expect("saved path")
        .trim_start_matches("Full output saved to: ");
    assert!(path.starts_with(&format!("{STORAGE_DIR}/outside_whoami_x_")));
    assert!(!path.contains("/../"));
    assert!(!path.contains("$(whoami)"));
    assert!(!path.contains(';'));
}

// ── per-tool thresholds ──────────────────────────────────────────────────

#[test]
fn pinned_read_file_threshold_is_infinite() {
    let cfg = BudgetConfig::default();
    assert!(cfg.resolve_threshold("read_file").is_infinite());
}

#[test]
fn threshold_priority_overrides_beat_registry_default() {
    let cfg = BudgetConfig::default();
    // Unknown tools fall back to the default result size.
    assert_eq!(
        cfg.resolve_threshold("terminal"),
        BudgetThreshold::Chars(100_000)
    );
    let mut cfg = BudgetConfig::default();
    cfg.tool_overrides.insert("terminal".to_string(), 5_000);
    assert_eq!(
        cfg.resolve_threshold("terminal"),
        BudgetThreshold::Chars(5_000)
    );
}

// ── spillover cache ──────────────────────────────────────────────────────

#[test]
fn cleanup_removes_old_and_keeps_new() {
    let (_td, _home) = HomeGuard::point_at_temp();
    let dir = spillover_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let old = dir.join("tc_old.txt");
    let new = dir.join("tc_new.txt");
    std::fs::write(&old, "old").unwrap();
    std::fs::write(&new, "new").unwrap();
    let stale = SystemTime::now() - std::time::Duration::from_secs(48 * 3600);
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(stale)
        .unwrap();
    assert_eq!(cleanup_spillover_cache(24), 1);
    assert!(!old.exists());
    assert!(new.exists());
}

#[test]
fn cleanup_missing_dir_returns_zero() {
    let (_td, _home) = HomeGuard::point_at_temp();
    assert_eq!(cleanup_spillover_cache(24), 0);
}

#[test]
fn first_spill_prunes_expired_files() {
    // The once-per-process prune fires on the first host-side spill.
    let (_td, _home) = HomeGuard::point_at_temp();
    let dir = spillover_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let old = dir.join("tc_ancient.txt");
    std::fs::write(&old, "ancient").unwrap();
    let stale = SystemTime::now() - std::time::Duration::from_secs(48 * 3600);
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(stale)
        .unwrap();
    persist(&"v".repeat(60_000), "tool_call", "tc_prune_1", None, None, 30_000);
    assert!(!old.exists());
    assert!(dir.join("tc_prune_1.txt").exists());
}

#[test]
fn write_to_spillover_round_trips_bytes() {
    let (_td, _home) = HomeGuard::point_at_temp();
    let path = write_to_spillover("fresh bytes ✓", "tc_rt.txt").expect("write");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "fresh bytes ✓"
    );
    assert!(extract_persisted_path("no block here").is_none());
}

// ── enforce_turn_budget ──────────────────────────────────────────────────

#[test]
fn turn_budget_under_budget_no_changes() {
    let mut messages = vec![
        serde_json::json!({"content": "small"}),
        serde_json::json!({"content": "also small"}),
    ];
    enforce_turn_budget(&mut messages, None, None, None, &BudgetConfig::default());
    assert_eq!(messages[0]["content"], "small");
    assert_eq!(messages[1]["content"], "also small");
}

#[test]
fn turn_budget_empty_messages() {
    let mut messages: Vec<Value> = Vec::new();
    enforce_turn_budget(&mut messages, None, None, None, &BudgetConfig::default());
    assert!(messages.is_empty());
}

#[test]
fn turn_budget_medium_results_persist_to_fit() {
    // 6 results of 42K chars each (252K total): each under the 100K
    // default threshold but the aggregate exceeds the 200K turn budget.
    let (_td, _home) = HomeGuard::point_at_temp();
    let mut messages: Vec<Value> = (0..6)
        .map(|i| serde_json::json!({"content": "x".repeat(42_000), "tool_call_id": format!("t{i}")}))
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
                .and_then(Value::as_str)
                .unwrap_or("")
                .contains(PERSISTED_OUTPUT_TAG)
        })
        .count();
    assert!(persisted >= 2, "need to shed at least ~52K");
}
