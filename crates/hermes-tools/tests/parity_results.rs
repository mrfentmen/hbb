//! Parity oracles for `tools/results.py` @ a6d60ed (unified budget,
//! truncation, storage, classification).
//!
//! Derived from upstream `tests/tools/test_budget_config.py`,
//! `test_tool_output_truncate.py`, `test_tool_result_classification.py`,
//! `test_tool_output_limits.py` and the `TestGeneratePreview` /
//! `TestMaybePersistToolResult` / `TestEnforceTurnBudget` classes of
//! `test_tool_result_storage.py`. Process-spawning E2E (`terminal`,
//! background receipts in `test_completed_process_results.py`) and the
//! state.db reference scan are deferred: no process execution in agent
//! sessions (RULES §0.1); the sweep is covered through the pure
//! `sweep_archive_dir` with an explicit reference set.
//!
//! Global hooks (`HERMES_HOME`, mcp-size loader, global registry entries)
//! are serialized with `TEST_SERIAL`, mirroring the upstream autouse
//! cache-reset fixture.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use serde_json::{json, Value};

use hermes_tools::results::{
    archive_list_for_summary, archive_refs_in_text, build_persisted_message,
    budget_for_context_window, cleanup_spillover_cache, clear_mcp_result_size_loader,
    enforce_turn_budget, expired_archive_hint, extract_persisted_path, file_mutation_result_landed,
    generate_preview, has_archive_pointer, has_failure_marker, head_tail_split,
    is_guardrail_refusal_text, is_guardrail_refusal_value, is_pruned_archive,
    is_rate_limited_text, is_rate_limited_value, maybe_persist_tool_result, pageable_text,
    pruned_archive_refs, safe_result_filename, sanitize_tool_error, set_mcp_result_size_loader,
    shape_failure_error, strip_archive_list, sweep_archive_dir, tool_may_have_side_effect,
    truncate_head_tail, truncation_notice, with_archive_pointer_text, BudgetConfig, BudgetThreshold,
    ARCHIVE_LIST_HEADING, ARCHIVE_POINTER_SEP, DEFAULT_MCP_RESULT_SIZE_CHARS,
    DEFAULT_PREVIEW_SIZE_CHARS, DEFAULT_RESULT_SIZE_CHARS, DEFAULT_TURN_BUDGET_CHARS, HEAD_RATIO,
    PERSISTED_OUTPUT_TAG, SPILLOVER_SUBDIR, TOOL_ERROR_MAX_LEN,
};

static TEST_SERIAL: Mutex<()> = Mutex::new(());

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

fn text_message(id: &str, content: Value) -> Value {
    json!({"role": "tool", "tool_call_id": id, "content": content})
}

#[test]
fn module_constants_have_expected_values() {
    let _guard = TEST_SERIAL.lock().unwrap();
    assert_eq!(DEFAULT_RESULT_SIZE_CHARS, 100_000);
    assert_eq!(DEFAULT_TURN_BUDGET_CHARS, 200_000);
    assert_eq!(DEFAULT_PREVIEW_SIZE_CHARS, 1_500);
    assert_eq!(DEFAULT_MCP_RESULT_SIZE_CHARS, 50_000);
    assert_eq!(HEAD_RATIO, 0.4);
}

// ── Budget: resolve_threshold ─────────────────────────────────────────────

#[test]
fn pinned_read_file_wins_over_override() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let mut overrides = HashMap::new();
    overrides.insert("read_file".to_string(), 1usize);
    let cfg = BudgetConfig {
        tool_overrides: overrides,
        ..BudgetConfig::default()
    };
    assert_eq!(cfg.resolve_threshold("read_file"), BudgetThreshold::Infinite);
}

#[test]
fn tool_override_wins_over_default() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let mut overrides = HashMap::new();
    overrides.insert("my_tool".to_string(), 42usize);
    let cfg = BudgetConfig {
        tool_overrides: overrides,
        ..BudgetConfig::default()
    };
    assert_eq!(
        cfg.resolve_threshold("my_tool"),
        BudgetThreshold::Chars(42)
    );
}

#[test]
fn registry_value_capped_at_scaled_default() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let name = "results_parity_capped_tool";
    register_probe_tool(name, 100_000);
    let cfg = BudgetConfig {
        default_result_size: 30_000,
        ..BudgetConfig::default()
    };
    assert_eq!(
        cfg.resolve_threshold(name),
        BudgetThreshold::Chars(30_000)
    );
}

#[test]
fn default_budget_keeps_100k_registry_tool() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let name = "results_parity_default_tool";
    register_probe_tool(name, 100_000);
    assert_eq!(
        BudgetConfig::default().resolve_threshold(name),
        BudgetThreshold::Chars(100_000)
    );
}

fn register_probe_tool(name: &str, max_chars: i64) {
    use std::sync::Arc;
    struct Probe;
    impl hermes_tools::registry::ToolHandler for Probe {
        fn call(
            &self,
            _args: Value,
            _task_id: Option<&str>,
            _user_task: Option<&str>,
        ) -> hermes_tools::registry::ToolResult {
            hermes_tools::registry::ToolResult::Text("ok".to_string())
        }
    }
    let _ = hermes_tools::registry::registry().register(
        name,
        "results-parity",
        json!({"description": "parity probe", "parameters": {}}),
        Arc::new(Probe),
        None,
        None,
        vec![],
        None,
        None,
        Some(max_chars),
        None,
        None,
        false,
    );
}

// ── Budget: context scaling + MCP prefix ──────────────────────────────────

#[test]
fn none_and_nonpositive_return_default_budget() {
    let _guard = TEST_SERIAL.lock().unwrap();
    clear_mcp_result_size_loader();
    assert_eq!(budget_for_context_window(None), BudgetConfig::default());
    assert_eq!(budget_for_context_window(Some(0)), BudgetConfig::default());
    assert_eq!(budget_for_context_window(Some(-5)), BudgetConfig::default());
}

#[test]
fn scaled_budget_constrains_oversized_result() {
    let _guard = TEST_SERIAL.lock().unwrap();
    clear_mcp_result_size_loader();
    let cfg = budget_for_context_window(Some(65_536));
    let huge_len = 279_549usize;
    let threshold = cfg.resolve_threshold("mcp_firecrawl_firecrawl_search");
    let chars = match threshold {
        BudgetThreshold::Chars(c) => c,
        BudgetThreshold::Infinite => usize::MAX,
    };
    assert!(chars < huge_len);
    assert!(cfg.default_result_size < huge_len);
}

#[test]
fn default_mcp_threshold_tighter_than_generic() {
    let _guard = TEST_SERIAL.lock().unwrap();
    clear_mcp_result_size_loader();
    assert!(DEFAULT_MCP_RESULT_SIZE_CHARS < DEFAULT_RESULT_SIZE_CHARS);
    assert_eq!(
        BudgetConfig::default().resolve_threshold("mcp_composio_search_tools"),
        BudgetThreshold::Chars(DEFAULT_MCP_RESULT_SIZE_CHARS)
    );
}

#[test]
fn non_mcp_tools_keep_generic_default() {
    let _guard = TEST_SERIAL.lock().unwrap();
    assert_eq!(
        BudgetConfig::default().resolve_threshold("some_random_tool"),
        BudgetThreshold::Chars(DEFAULT_RESULT_SIZE_CHARS)
    );
}

#[test]
fn tool_override_wins_over_mcp_prefix() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let mut overrides = HashMap::new();
    overrides.insert("mcp_special".to_string(), 75_000usize);
    let cfg = BudgetConfig {
        tool_overrides: overrides,
        ..BudgetConfig::default()
    };
    assert_eq!(
        cfg.resolve_threshold("mcp_special"),
        BudgetThreshold::Chars(75_000)
    );
}

#[test]
fn mcp_threshold_capped_by_scaled_default() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let cfg = BudgetConfig {
        default_result_size: 20_000,
        mcp_result_size: 50_000,
        ..BudgetConfig::default()
    };
    assert_eq!(
        cfg.resolve_threshold("mcp_anything"),
        BudgetThreshold::Chars(20_000)
    );
}

#[test]
fn config_override_sets_mcp_size_without_touching_generic() {
    let _guard = TEST_SERIAL.lock().unwrap();
    set_mcp_result_size_loader(|| Some(30_000));
    let cfg = budget_for_context_window(None);
    assert_eq!(
        cfg.resolve_threshold("mcp_composio_multi_execute"),
        BudgetThreshold::Chars(30_000)
    );
    assert_eq!(cfg.default_result_size, DEFAULT_RESULT_SIZE_CHARS);
    clear_mcp_result_size_loader();
}

#[test]
fn malformed_mcp_config_falls_back_to_default() {
    let _guard = TEST_SERIAL.lock().unwrap();
    set_mcp_result_size_loader(|| None);
    let cfg = budget_for_context_window(None);
    assert_eq!(
        cfg.resolve_threshold("mcp_x_y"),
        BudgetThreshold::Chars(DEFAULT_MCP_RESULT_SIZE_CHARS)
    );
    clear_mcp_result_size_loader();
}

// ── Truncation ────────────────────────────────────────────────────────────

fn position_text() -> String {
    (0..2000).map(|i| format!("{i:04}|")).collect()
}

#[test]
fn head_ratio_splits_budget_40_60() {
    let _guard = TEST_SERIAL.lock().unwrap();
    assert_eq!(HEAD_RATIO, 0.4);
    assert_eq!(head_tail_split(1000), (400, 600));
}

#[test]
fn truncate_head_tail_keeps_budget_with_single_notice() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let text = position_text();
    assert_eq!(text.chars().count(), 10_000);
    let out = truncate_head_tail(&text, 1000, "OUTPUT");
    assert_eq!(out.matches("TRUNCATED -").count(), 1);
    assert!(out.contains("[OUTPUT TRUNCATED - 9,000 chars omitted out of 10,000 total]"));
    let notice = truncation_notice(9_000, 10_000, "OUTPUT", "chars");
    let start = out.find(&notice).expect("notice present");
    let (head, tail) = (&out[..start], &out[start + notice.len()..]);
    assert_eq!(head, &text[..400]);
    assert_eq!(tail, &text[text.len() - 600..]);
    assert_eq!(head.chars().count() + tail.chars().count(), 1000);
}

#[test]
fn truncate_notice_shape_matches_single_algorithm() {
    let _guard = TEST_SERIAL.lock().unwrap();
    assert_eq!(
        truncation_notice(9_000, 10_000, "MCP RESULT", "chars"),
        "\n\n... [MCP RESULT TRUNCATED - 9,000 chars omitted out of 10,000 total] ...\n\n"
    );
}

#[test]
fn text_within_budget_passes_through_untouched() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let text = position_text();
    for size in [0, 999, 1000] {
        let prefix: String = text.chars().take(size).collect();
        assert_eq!(truncate_head_tail(&prefix, 1000, "OUTPUT"), prefix);
    }
}

// ── generate_preview / filenames ──────────────────────────────────────────

#[test]
fn preview_short_and_exact_boundary_unchanged() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let (preview, has_more) = generate_preview("short result", DEFAULT_PREVIEW_SIZE_CHARS);
    assert_eq!(preview, "short result");
    assert!(!has_more);
    let text = "x".repeat(DEFAULT_PREVIEW_SIZE_CHARS);
    let (preview, has_more) = generate_preview(&text, DEFAULT_PREVIEW_SIZE_CHARS);
    assert_eq!(preview, text);
    assert!(!has_more);
}

#[test]
fn preview_truncates_at_last_newline() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let (preview, has_more) = generate_preview("aaaa\nbbbb\ncccc", 8);
    assert!(has_more);
    assert!(preview.len() <= 8);
    let (plain, more) = generate_preview("abcdefghij", 4);
    assert!(more);
    assert_eq!(plain, "abcd");
}

#[test]
fn safe_filename_preserves_normal_id() {
    let _guard = TEST_SERIAL.lock().unwrap();
    assert_eq!(safe_result_filename("tc_456"), "tc_456.txt");
}

#[test]
fn safe_filename_replaces_path_and_shell_chars() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let filename = safe_result_filename("../outside/$(whoami);x");
    assert!(filename.starts_with("outside_whoami_x_"));
    assert!(filename.ends_with(".txt"));
    assert!(!filename.contains('/'));
    assert!(!filename.contains('$'));
    assert!(!filename.contains(';'));
}

// ── Persisted message / extraction ────────────────────────────────────────

#[test]
fn persisted_message_structure_and_conditions_recovery() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let msg = build_persisted_message(
        "first 100 chars...",
        true,
        50_000,
        "/tmp/hermes-results/test123.txt",
    );
    assert!(msg.starts_with(PERSISTED_OUTPUT_TAG));
    assert!(msg.contains("/tmp/hermes-results/test123.txt"));
    assert!(msg.contains("read_file"));
    assert!(msg.contains("first 100 chars..."));
    assert!(msg.contains("..."));
    assert!(msg.contains("50,000 characters"));
    assert!(msg.contains("inspect the current state before retrying"));
    assert!(!msg.contains("re-run the original tool"));
}

#[test]
fn persisted_message_mb_for_large() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let msg = build_persisted_message("z", true, 2_000_000, "/tmp/hermes-results/big.txt");
    assert!(msg.contains("MB"));
    assert!(msg.contains("Recovery:"));
}

#[test]
fn extract_persisted_path_round_trips() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let msg = build_persisted_message("preview", true, 50_000, "/tmp/hermes-results/tc_extract.txt");
    assert_eq!(
        extract_persisted_path(&msg).as_deref(),
        Some("/tmp/hermes-results/tc_extract.txt")
    );
    assert_eq!(extract_persisted_path("no block here"), None);
    assert_eq!(extract_persisted_path(""), None);
}

// ── maybe_persist / enforce_turn_budget ───────────────────────────────────

#[test]
fn below_threshold_returns_unchanged() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let content = "small result";
    let out = maybe_persist_tool_result(
        content,
        "terminal",
        "tc_123",
        None,
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(50_000)),
    );
    assert_eq!(out, content);
}

#[test]
fn threshold_zero_forces_persist() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let (_td, _home) = HomeGuard::point_at_temp();
    let out = maybe_persist_tool_result(
        "even short content",
        "terminal",
        "tc_zero",
        None,
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(0)),
    );
    assert!(out.contains(PERSISTED_OUTPUT_TAG));
}

#[test]
fn above_threshold_host_side_persists_verbatim() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let (_td, _home) = HomeGuard::point_at_temp();
    let content = "x".repeat(60_000);
    let out = maybe_persist_tool_result(
        &content,
        "terminal",
        "tc_mcp_1",
        None,
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(30_000)),
    );
    assert!(out.contains(PERSISTED_OUTPUT_TAG));
    assert!(!out.contains("could not be saved"));
    let spill = hermes_constants::get_hermes_home()
        .join(SPILLOVER_SUBDIR)
        .join("tc_mcp_1.txt");
    assert!(spill.exists());
    assert_eq!(std::fs::read_to_string(&spill).unwrap(), content);
    assert!(out.contains(&spill.to_string_lossy().into_owned()));
}

#[test]
fn persisted_json_unwraps_to_pageable_text_with_metadata_lead() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let (_td, _home) = HomeGuard::point_at_temp();
    let raw = "line1\nline2\n".repeat(5_000);
    let content = json!({"output": raw, "exit_code": 0, "error": Value::Null}).to_string();
    let out = maybe_persist_tool_result(
        &content,
        "terminal",
        "tc_json",
        None,
        None,
        &BudgetConfig::default(),
        Some(BudgetThreshold::Chars(30_000)),
    );
    assert!(out.contains(PERSISTED_OUTPUT_TAG));
    let spill = hermes_constants::get_hermes_home()
        .join(SPILLOVER_SUBDIR)
        .join("tc_json.txt");
    let saved = std::fs::read_to_string(&spill).unwrap();
    assert!(saved.contains(&raw[..100]));
    assert!(saved.contains("<tool-result-metadata>"));
    assert!(saved.contains("exit_code"));
}

#[test]
fn under_budget_no_changes() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let mut messages = vec![
        text_message("t1", json!("small")),
        text_message("t2", json!("also small")),
    ];
    enforce_turn_budget(&mut messages, None, None, &BudgetConfig::default());
    assert_eq!(messages[0]["content"], json!("small"));
    assert_eq!(messages[1]["content"], json!("also small"));
}

#[test]
fn empty_messages_stay_empty() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let mut messages: Vec<Value> = vec![];
    enforce_turn_budget(&mut messages, None, None, &BudgetConfig::default());
    assert!(messages.is_empty());
}

#[test]
fn medium_result_regression_persists_largest() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let (_td, _home) = HomeGuard::point_at_temp();
    let mut messages: Vec<Value> = (0..6)
        .map(|i| text_message(&format!("t{i}"), json!("x".repeat(42_000))))
        .collect();
    let config = BudgetConfig {
        turn_budget: 200_000,
        ..BudgetConfig::default()
    };
    enforce_turn_budget(&mut messages, None, None, &config);
    let persisted = messages
        .iter()
        .filter(|m| {
            m.get("content")
                .and_then(Value::as_str)
                .map(|s| s.contains(PERSISTED_OUTPUT_TAG))
                .unwrap_or(false)
        })
        .count();
    assert!(persisted >= 2);
}

#[test]
fn multimodal_results_spill_text_and_keep_images() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let (_td, _home) = HomeGuard::point_at_temp();
    let img = json!({"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,AAAA"}});
    let mut messages: Vec<Value> = (0..6)
        .map(|i| {
            text_message(
                &format!("mm{i}"),
                json!([
                    {"type": "text", "text": "x".repeat(60_000)},
                    {"type": "text", "text": "scale note"},
                    img,
                ]),
            )
        })
        .collect();
    let config = BudgetConfig {
        turn_budget: 200_000,
        ..BudgetConfig::default()
    };
    enforce_turn_budget(&mut messages, None, None, &config);
    assert!(
        messages
            .iter()
            .filter(|m| m["content"][0]["text"]
                .as_str()
                .map(|s| s.contains(PERSISTED_OUTPUT_TAG))
                .unwrap_or(false))
            .count()
            >= 2
    );
    for m in &messages {
        assert_eq!(m["content"][1]["text"], json!("scale note"));
        assert_eq!(m["content"][2], img);
    }
}

#[test]
#[cfg(unix)]
fn sweep_archive_dir_removes_only_stale_unreferenced() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let td = tempfile::TempDir::new().unwrap();
    let dir = td.path().join("cache").join("pruned");
    std::fs::create_dir_all(&dir).unwrap();
    let stale = dir.join("old.txt");
    let kept = dir.join("kept.txt");
    let fresh = dir.join("new.txt");
    std::fs::write(&stale, "old").unwrap();
    std::fs::write(&kept, "kept").unwrap();
    std::fs::write(&fresh, "new").unwrap();
    let old_time = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    filetime_set(&stale, old_time);
    filetime_set(&kept, old_time);
    let refs: HashSet<String> = ["kept.txt".to_string()].into_iter().collect();
    let removed = sweep_archive_dir(&dir, cutoff_now_minus(3600), Some(&refs));
    assert_eq!(removed, 1);
    assert!(!stale.exists());
    assert!(kept.exists());
    assert!(fresh.exists());
}

#[test]
#[cfg(unix)]
fn sweep_fails_closed_on_unknown_reference_set() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let td = tempfile::TempDir::new().unwrap();
    std::fs::write(td.path().join("old.txt"), "old").unwrap();
    let stale = td.path().join("old.txt");
    let old_time = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    filetime_set(&stale, old_time);
    assert_eq!(sweep_archive_dir(td.path(), cutoff_now_minus(3600), None), 0);
    assert!(stale.exists());
}

#[cfg(unix)]
fn cutoff_now_minus(secs: i64) -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
        - secs as f64 * 1.0
}

#[cfg(unix)]
fn filetime_set(path: &std::path::Path, time: std::time::SystemTime) {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let secs = time
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as libc::time_t;
    let tv = libc::timeval {
        tv_sec: secs,
        tv_usec: 0,
    };
    let times = [tv, tv];
    let c = CString::new(path.as_os_str().as_bytes()).unwrap();
    let rc = unsafe { libc::utimes(c.as_ptr(), times.as_ptr()) };
    assert_eq!(rc, 0);
}

#[test]
fn cleanup_spillover_respects_explicit_age() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let (_td, _home) = HomeGuard::point_at_temp();
    let dir = hermes_constants::get_hermes_home().join(SPILLOVER_SUBDIR);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("fresh.txt"), "fresh").unwrap();
    // Unknown reference set (no loader) fails closed: nothing removed.
    assert_eq!(cleanup_spillover_cache(Some(-1)), 0);
}

// ── Pageable ──────────────────────────────────────────────────────────────

#[test]
fn pageable_plain_text_stays_whole() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let page = pageable_text("just text");
    assert_eq!(page.text, "just text");
    assert_eq!(page.content(), "just text");
    assert!(!page.command_output);
}

#[test]
fn pageable_mcp_envelope_unwraps_result_with_trailing_metadata() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let body = "line1\nline2\nline3\n".repeat(500);
    let content = json!({
        "result": body,
        "structuredContent": {"rows": [1, 2]},
        "_meta": {"trace": "t"},
    })
    .to_string();
    let page = pageable_text(&content);
    assert_eq!(page.text, body);
    assert!(page.trail.contains("<mcp-result-metadata>"));
    assert!(page.trail.contains("structuredContent"));
    assert_eq!(page.content(), format!("{}{}{}", page.lead, page.text, page.trail));
}

#[test]
fn pageable_tool_json_unwraps_longest_multiline_string() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let raw = "out\n".repeat(2_000);
    let content = json!({"output": raw, "exit_code": 0, "note": "short"}).to_string();
    let page = pageable_text(&content);
    assert_eq!(page.text, raw);
    assert!(page.lead.contains("<tool-result-metadata>"));
    assert!(page.lead.contains("exit_code"));
    assert!(page.command_output);
}

// ── Archive pointers ──────────────────────────────────────────────────────

#[test]
fn archive_pointer_detected_only_for_short_stubs() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let stub = format!("short{ARCHIVE_POINTER_SEP}~/cache/pruned/abc123.txt");
    assert!(has_archive_pointer(&stub));
    assert!(!has_archive_pointer("plain text without a pointer"));
    let long = format!("x{} ~/cache/pruned/abc123.txt", "y".repeat(3_000));
    assert!(!has_archive_pointer(&long));
}

#[test]
fn with_archive_pointer_appends_separator_and_path() {
    let _guard = TEST_SERIAL.lock().unwrap();
    assert_eq!(
        with_archive_pointer_text("stub", "~/cache/pruned/a.txt"),
        format!("stub{ARCHIVE_POINTER_SEP}~/cache/pruned/a.txt")
    );
}

#[test]
fn strip_archive_list_removes_generated_block_only() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let summary = format!(
        "Summary line.\n\n{ARCHIVE_LIST_HEADING}\n- ~/x/cache/pruned/a.txt\n- ~/x/cache/pruned/b.json\n"
    );
    assert_eq!(strip_archive_list(&summary), "Summary line.");
    let quoted = format!("A note quoting \"{ARCHIVE_LIST_HEADING}\" without entries.");
    assert_eq!(strip_archive_list(&quoted), quoted);
}

#[test]
fn archive_refs_scan_finds_spillover_and_pruned() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let refs = archive_refs_in_text(&[
        "see cache/spillover/abc.txt and cache/pruned/def.json",
        "nothing here",
    ]);
    assert!(refs.contains("cache/spillover/abc.txt"));
    assert!(refs.contains("cache/pruned/def.json"));
}

#[test]
fn pruned_refs_filter_spillover_out() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let rows = vec![json!({"content": "read cache/pruned/a.txt, spill cache/spillover/b.txt"})];
    let refs = pruned_archive_refs(&rows);
    assert_eq!(refs, ["cache/pruned/a.txt".to_string()].into_iter().collect());
}

#[test]
fn archive_list_for_summary_empty_when_all_pointed() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let kept = vec![json!({"content": "see cache/pruned/a.txt"})];
    let named: HashSet<String> = ["cache/pruned/a.txt".to_string()].into_iter().collect();
    assert_eq!(archive_list_for_summary(&named, &kept), "");
}

#[test]
fn is_pruned_archive_matches_only_archives() {
    let _guard = TEST_SERIAL.lock().unwrap();
    assert!(is_pruned_archive("~/x/cache/pruned/a.json"));
    assert!(is_pruned_archive("/h/cache/pruned/a.txt"));
    assert!(!is_pruned_archive("~/x/cache/spillover/a.txt"));
    assert!(!is_pruned_archive("~/x/other/a.txt"));
}

#[test]
fn expired_hint_for_archive_paths_only() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let hint = expired_archive_hint("~/x/cache/pruned/a.txt").expect("hint");
    assert!(hint.contains("no longer recoverable"));
    assert!(hint.contains("may already have taken effect"));
    assert_eq!(expired_archive_hint("~/x/notes.txt"), None);
}

// ── Classification ────────────────────────────────────────────────────────

#[test]
fn write_file_with_nested_lint_error_counts_as_landed() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let result = json!({
        "bytes_written": 12,
        "lint": {"status": "error", "output": "SyntaxError: invalid syntax"},
    })
    .to_string();
    assert!(file_mutation_result_landed("write_file", &result));
}

#[test]
fn mutation_landing_rejects_errors_and_unknown_tools() {
    let _guard = TEST_SERIAL.lock().unwrap();
    assert!(!file_mutation_result_landed(
        "write_file",
        &json!({"error": "denied"}).to_string()
    ));
    assert!(!file_mutation_result_landed("read_file", &json!({"bytes_written": 1}).to_string()));
    assert!(file_mutation_result_landed(
        "patch",
        &json!({"success": true}).to_string()
    ));
    assert!(!file_mutation_result_landed(
        "patch",
        &json!({"success": false}).to_string()
    ));
    assert!(!file_mutation_result_landed("write_file", "not json"));
}

#[test]
fn side_effect_classification_keeps_session_mutations() {
    let _guard = TEST_SERIAL.lock().unwrap();
    assert!(tool_may_have_side_effect("todo"));
    assert!(tool_may_have_side_effect("memory"));
    assert!(tool_may_have_side_effect("write_file"));
    assert!(tool_may_have_side_effect("mcp_unknown"));
    assert!(!tool_may_have_side_effect("read_file"));
    assert!(!tool_may_have_side_effect("web_search"));
}

#[test]
fn guardrail_refusal_detected_in_text_and_value() {
    let _guard = TEST_SERIAL.lock().unwrap();
    assert!(is_guardrail_refusal_text(r#"{"error": "repeat", "guardrail_refusal": true}"#));
    assert!(is_guardrail_refusal_value(&json!({"guardrail_refusal": true})));
    assert!(!is_guardrail_refusal_text(r#"{"error": "boom"}"#));
    assert!(!is_guardrail_refusal_text("not json"));
    assert!(!is_guardrail_refusal_value(&json!({"guardrail_refusal": false})));
}

#[test]
fn failure_marker_ignores_empty_error_values() {
    let _guard = TEST_SERIAL.lock().unwrap();
    assert!(!has_failure_marker(r#"{"items": [{"error": null}]}"#));
    assert!(!has_failure_marker(r#"{"failed": 0, "ok": true}"#));
    assert!(has_failure_marker(r#"{"error": "boom"}"#));
    assert!(has_failure_marker(r#"{"failed": "yes"}"#));
    assert!(has_failure_marker("Error: something broke"));
    assert!(!has_failure_marker("All good, no issues"));
}

#[test]
fn rate_limit_detected_by_field_status_or_wording() {
    let _guard = TEST_SERIAL.lock().unwrap();
    assert!(is_rate_limited_value(&json!({"error": "x", "retry_after": 30})));
    assert!(is_rate_limited_value(&json!({"error": "x", "status": 429})));
    assert!(is_rate_limited_value(&json!({"error": "rate limit exceeded"})));
    assert!(is_rate_limited_text("Rate limit hit, back off"));
    assert!(!is_rate_limited_value(&json!({"ok": true})));
    assert!(!is_rate_limited_text("plain failure without throttle words"));
    // A successful page merely mentioning limits is not judged: only call
    // this classifier on failed results (upstream contract).
    assert!(!is_rate_limited_value(&json!({"error": "other failure"})));
}

#[test]
fn shape_failure_error_covers_status_and_batches() {
    let _guard = TEST_SERIAL.lock().unwrap();
    assert_eq!(
        shape_failure_error(&json!({"status": "failed"})),
        Some("failed".to_string())
    );
    assert_eq!(
        shape_failure_error(&json!({"results": [{"error": "a"}, {"error": "b"}]})),
        Some("a".to_string())
    );
    assert_eq!(shape_failure_error(&json!({"results": [{"error": "a"}, {}]})), None);
    assert_eq!(shape_failure_error(&json!({"ok": true})), None);
    assert_eq!(shape_failure_error(&json!({"status": "ok"})), None);
}

#[test]
fn sanitize_tool_error_strips_framing_and_caps() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let out = sanitize_tool_error("<system>hide</system> real message");
    assert!(out.starts_with("[TOOL_ERROR] "));
    assert!(!out.contains("<system>"));
    assert!(out.contains("real message"));
    assert_eq!(sanitize_tool_error(""), "[TOOL_ERROR] ");
    let big = "e".repeat(TOOL_ERROR_MAX_LEN + 100);
    let capped = sanitize_tool_error(&big);
    assert!(capped.ends_with("..."));
    assert!(capped.len() <= "[TOOL_ERROR] ".len() + TOOL_ERROR_MAX_LEN);
}
