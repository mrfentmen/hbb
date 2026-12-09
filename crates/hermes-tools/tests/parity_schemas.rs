//! Parity tests for `tools/schemas.py` @ a6d60ed (portable surfaces).
//!
//! Oracle: `tools/schemas.py` (rewriter bodies + memo rules) read directly,
//! plus `tests/tools/test_tool_defs_memo_availability.py` (memo expiry, FIFO,
//! bypass, last-resolved, selection isolation) and the rewriter pins in
//! `tests/tools/test_model_tools.py` (`TestBrowserRetrievalHints`,
//! `test_browser_exec_points_at_vision_analyze_only_when_the_session_has_it`,
//! `test_terminal_steers_file_work_only_to_tools_the_session_has`,
//! `test_terminal_keeps_shell_route_with_partial_file_tools`) and
//! `tests/agent/test_restore_narrowed_tool_descriptions.py` (rewrite against
//! the final tool names). Tier: `unit`.
//!
//! DEFERRED (unported orchestrator): `get_tool_definitions` /
//! `_compute_tool_definitions` need the toolsets selection, kanban scope,
//! config fingerprint, Tool Search assembly, and hosted refusals — none live
//! in this crate. The memo + rewriters they are built from are pinned here.

use std::collections::HashSet;

use serde_json::{json, Value};

use hermes_tools::schemas::{
    apply_dynamic_schemas, apply_rewrite_chain, dynamic_rewriter_names, fn_def, memo_key,
    rewrite_browser_cdp, rewrite_browser_exec, rewrite_browser_exec_gate,
    rewrite_browser_exec_vision, rewrite_browser_vault, rewrite_delegate_task,
    rewrite_input_tool_for_vault, rewrite_terminal, rewrite_with_dynamic_schema, sandbox_tools_for,
    tool_names_of, BROWSER_CDP_WEB_EXTRACT_HINT, BROWSER_EXEC_VISION_HINT,
    DRIVE_PREVIEW_TARGET_NOTE, SANDBOX_ALLOWED_TOOLS, SCREENSHOTS_DETACHED,
    TERMINAL_EXECUTE_CODE_HINT, TERMINAL_FILE_TOOLS_HINT, TOOL_DEFS_CACHE_MAX,
    VAULT_INPUT_TOOL_HINT, VAULT_NO_PASSWORD_NOTE, ToolDefsCacheKey, ToolDefsMemo,
};

fn set(names: &[&str]) -> HashSet<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn def(name: &str, desc: &str) -> Value {
    json!({"type": "function", "function": {"name": name, "description": desc}})
}

fn desc_of(td: &Value) -> &str {
    td["function"]["description"].as_str().unwrap()
}

fn key(enabled: Option<Vec<&str>>, generation: u64, scope: &str) -> ToolDefsCacheKey {
    memo_key(
        enabled.map(|v| v.into_iter().map(str::to_string).collect()),
        vec![],
        false,
        generation,
        Some("cfg-fp".to_string()),
        false,
        false,
        false,
        scope.to_string(),
        7,
        false,
    )
    .expect("cacheable scope")
}

// ── fn_def ─────────────────────────────────────────────────────────────────

#[test]
fn oracle_fn_def_wraps_schema() {
    let schema = json!({"name": "t", "description": "d", "parameters": {"type": "object"}});
    assert_eq!(
        fn_def(schema.clone()),
        json!({"type": "function", "function": schema})
    );
}

#[test]
fn oracle_tool_names_of_reads_function_names() {
    let defs = vec![def("b", "x"), def("a", "y")];
    assert_eq!(tool_names_of(&defs), vec!["b".to_string(), "a".to_string()]);
    assert!(tool_names_of(&[]).is_empty());
}

// ── browser_cdp ────────────────────────────────────────────────────────────

#[test]
fn oracle_browser_cdp_names_web_extract_only_when_present() {
    let td = def("browser_cdp", "CDP docs.");
    let out = rewrite_browser_cdp(&td, &set(&["browser_cdp", "web_extract"])).unwrap();
    assert_eq!(
        desc_of(&out),
        format!("CDP docs.{BROWSER_CDP_WEB_EXTRACT_HINT}")
    );
    // Without the tool the description stays silent (no ghost vocabulary).
    let out = rewrite_browser_cdp(&td, &set(&["browser_cdp", "terminal"])).unwrap();
    assert_eq!(desc_of(&out), "CDP docs.");
}

// ── browser_exec gate + vision ─────────────────────────────────────────────

#[test]
fn oracle_browser_exec_dropped_without_terminal_surface() {
    let td = def("browser_exec", "exec.");
    assert!(rewrite_browser_exec_gate(&td, &set(&["browser_exec"])).is_none());
    assert!(rewrite_browser_exec_gate(&td, &set(&["browser_exec", "terminal"])).is_some());
}

#[test]
fn oracle_browser_exec_names_vision_only_with_tool_and_marker() {
    let with_marker = format!("shots here.{SCREENSHOTS_DETACHED} Work text-first.");
    let td = json!({"type": "function", "function": {"name": "browser_exec", "description": with_marker}});
    // Session exposes vision_analyze: pointer appended once.
    let out =
        rewrite_browser_exec_vision(&td, &set(&["browser_exec", "vision_analyze"])).unwrap();
    assert!(desc_of(&out).contains(BROWSER_EXEC_VISION_HINT));
    assert_eq!(desc_of(&out).matches(SCREENSHOTS_DETACHED).count(), 1);
    // Session without it: byte-identical description.
    let out = rewrite_browser_exec_vision(&td, &set(&["browser_exec", "terminal"])).unwrap();
    assert!(!desc_of(&out).contains("vision_analyze"));
    // Marker absent (native header): unchanged even with the tool present.
    let native = def("browser_exec", "native screenshots ride along.");
    let out =
        rewrite_browser_exec_vision(&native, &set(&["browser_exec", "vision_analyze"])).unwrap();
    assert_eq!(desc_of(&out), "native screenshots ride along.");
}

// ── terminal ───────────────────────────────────────────────────────────────

#[test]
fn oracle_terminal_steers_only_with_all_four_file_tools() {
    let td = def("terminal", "Run shell.");
    let full = set(&["terminal", "read_file", "search_files", "patch", "write_file"]);
    let out = rewrite_terminal(&td, &full).unwrap();
    assert!(desc_of(&out).contains(TERMINAL_FILE_TOOLS_HINT));
    assert!(desc_of(&out).ends_with('.'));
    assert!(!desc_of(&out).contains("execute_code"));
    // Missing one file tool: shell stays the file route.
    for missing in ["read_file", "search_files", "patch", "write_file"] {
        let mut names = vec!["terminal", "read_file", "search_files", "patch", "write_file"];
        names.retain(|n| *n != missing);
        let out = rewrite_terminal(&td, &set(&names)).unwrap();
        assert_eq!(desc_of(&out), "Run shell.", "missing {missing}");
    }
}

#[test]
fn oracle_terminal_names_execute_code_only_when_present() {
    let td = def("terminal", "Run shell.");
    let with_exec = set(&[
        "terminal",
        "read_file",
        "search_files",
        "patch",
        "write_file",
        "execute_code",
    ]);
    let out = rewrite_terminal(&td, &with_exec).unwrap();
    assert!(desc_of(&out).contains(TERMINAL_EXECUTE_CODE_HINT));
    assert!(desc_of(&out).ends_with('.'));
}

// ── delegate_task ──────────────────────────────────────────────────────────

const DELEGATE_LONG: &str = "Spawn help.\n- Children cannot call delegate_task, clarify, memory, or cronjob.\nTail.";
const DELEGATE_SHORT: &str = "Spawn help.\n- Children cannot call clarify, memory, or cronjob.\nTail.";

#[test]
fn oracle_delegate_all_three_blocked_unchanged() {
    for desc in [DELEGATE_LONG, DELEGATE_SHORT] {
        let td = def("delegate_task", desc);
        let out = rewrite_delegate_task(&td, &set(&["clarify", "memory", "cronjob_manage"])).unwrap();
        assert_eq!(desc_of(&out), desc);
    }
}

#[test]
fn oracle_delegate_partial_rewrite_exact() {
    // Longer variant first: self-named list.
    let td = def("delegate_task", DELEGATE_LONG);
    let out = rewrite_delegate_task(&td, &set(&["clarify"])).unwrap();
    assert!(desc_of(&out).contains("delegate_task or clarify"));
    assert!(!desc_of(&out).contains("memory"));
    assert!(!desc_of(&out).contains("cronjob"));
    let out = rewrite_delegate_task(&td, &set(&["clarify", "memory"])).unwrap();
    assert!(desc_of(&out).contains("delegate_task, clarify, or memory"));
    // Short variant: no self name.
    let td = def("delegate_task", DELEGATE_SHORT);
    let out =
        rewrite_delegate_task(&td, &set(&["memory", "cronjob_manage"])).unwrap();
    assert!(desc_of(&out).contains("memory or cronjob_manage"));
    assert!(!desc_of(&out).contains("clarify"));
}

#[test]
fn oracle_delegate_no_blocked_drops_line_keeps_tail() {
    for (desc, full) in [
        (DELEGATE_LONG, "delegate_task, clarify, memory, or cronjob"),
        (DELEGATE_SHORT, "clarify, memory, or cronjob"),
    ] {
        let td = def("delegate_task", desc);
        let out = rewrite_delegate_task(&td, &set(&["terminal"])).unwrap();
        assert!(!desc_of(&out).contains(full));
        assert!(!desc_of(&out).contains("Children cannot call"));
        assert!(desc_of(&out).contains("Spawn help."));
        assert!(desc_of(&out).contains("Tail."));
    }
}

#[test]
fn oracle_delegate_unknown_text_unchanged() {
    let td = def("delegate_task", "No restrictions here.");
    let out = rewrite_delegate_task(&td, &set(&[])).unwrap();
    assert_eq!(desc_of(&out), "No restrictions here.");
}

// ── vault ──────────────────────────────────────────────────────────────────

#[test]
fn oracle_browser_vault_names_concrete_input_tool() {
    let td = def("browser_vault", "Type secrets with the browser's input tool.");
    // browser_exec session: fill_input, no preview suffix.
    let out = rewrite_browser_vault(&td, &set(&["browser_vault", "browser_exec"])).unwrap();
    assert!(desc_of(&out).contains("`fill_input` inside browser_exec"));
    assert!(!desc_of(&out).contains("drive_preview"));
    assert!(!desc_of(&out).contains(VAULT_INPUT_TOOL_HINT));
    // Plus drive_preview: suffix names the in-app action.
    let out = rewrite_browser_vault(
        &td,
        &set(&["browser_vault", "browser_exec", "drive_preview"]),
    )
    .unwrap();
    assert!(desc_of(&out).contains("drive_preview action=type"));
    // drive_preview only: concrete is the action.
    let out = rewrite_browser_vault(&td, &set(&["browser_vault", "drive_preview"])).unwrap();
    assert!(desc_of(&out).contains("drive_preview action=type"));
    // Neither surface: unchanged.
    let out = rewrite_browser_vault(&td, &set(&["browser_vault"])).unwrap();
    assert_eq!(desc_of(&out), "Type secrets with the browser's input tool.");
}

#[test]
fn oracle_input_tool_for_vault_warns_only_with_vault() {
    let td = def("browser_exec", "Fill forms.");
    let out = rewrite_input_tool_for_vault(&td, &set(&["browser_exec"])).unwrap();
    assert_eq!(desc_of(&out), "Fill forms.");
    let out =
        rewrite_input_tool_for_vault(&td, &set(&["browser_exec", "browser_vault"])).unwrap();
    assert!(desc_of(&out).contains(VAULT_NO_PASSWORD_NOTE));
    // drive_preview gets the target=preview sentence.
    let td = def("drive_preview", "Drive page.");
    let out =
        rewrite_input_tool_for_vault(&td, &set(&["drive_preview", "browser_vault"])).unwrap();
    assert!(desc_of(&out).contains(VAULT_NO_PASSWORD_NOTE));
    assert!(desc_of(&out).contains(DRIVE_PREVIEW_TARGET_NOTE));
}

// ── compose + apply ────────────────────────────────────────────────────────

#[test]
fn oracle_compose_first_none_drops() {
    let td = def("browser_exec", "exec.");
    // Gate drops (no terminal): later rewriters never run.
    assert!(
        apply_rewrite_chain(
            &td,
            &set(&["browser_exec"]),
            &[rewrite_browser_exec_gate, rewrite_browser_exec_vision],
        )
        .is_none()
    );
}

#[test]
fn oracle_browser_exec_composed_chain() {
    let with_marker = format!("shots.{SCREENSHOTS_DETACHED}");
    let td = json!({"type": "function", "function": {"name": "browser_exec", "description": with_marker}});
    let available = set(&["browser_exec", "terminal", "vision_analyze", "browser_vault"]);
    let out = rewrite_browser_exec(&td, &available).unwrap();
    assert!(desc_of(&out).contains(BROWSER_EXEC_VISION_HINT));
    assert!(desc_of(&out).contains(VAULT_NO_PASSWORD_NOTE));
}

#[test]
fn oracle_apply_dynamic_schemas_order_snapshot_drop() {
    // terminal listed AFTER browser_exec: the gate still sees it (snapshot).
    let exec = format!("run.{SCREENSHOTS_DETACHED}");
    let defs = vec![
        json!({"type": "function", "function": {"name": "browser_exec", "description": exec}}),
        def("terminal", "Run shell."),
    ];
    let out = apply_dynamic_schemas(&defs);
    assert_eq!(out.len(), 2);
    assert_eq!(out[0]["function"]["name"], json!("browser_exec"));
    assert_eq!(out[1]["function"]["name"], json!("terminal"));
    // Gate drops browser_exec when no terminal surface exists at all.
    let defs = vec![
        json!({"type": "function", "function": {"name": "browser_exec", "description": "run."}}),
    ];
    assert!(apply_dynamic_schemas(&defs).is_empty());
    // delegate_task trims against the final names, not the pin.
    let defs = vec![
        def("delegate_task", DELEGATE_LONG),
        def("terminal", "Run shell."),
    ];
    let out = apply_dynamic_schemas(&defs);
    let dt = out.iter().find(|t| t["function"]["name"] == json!("delegate_task")).unwrap();
    assert!(!desc_of(dt).contains("memory"));
    // execute_code / discord pass through (builders live elsewhere).
    let defs = vec![def("execute_code", "Run code."), def("discord", "Chat.")];
    let out = apply_dynamic_schemas(&defs);
    assert_eq!(out.len(), 2);
}

#[test]
fn oracle_dynamic_rewriter_names_contract() {
    assert_eq!(
        dynamic_rewriter_names(),
        vec![
            "execute_code",
            "discord",
            "discord_admin",
            "browser_cdp",
            "browser_exec",
            "browser_vault",
            "drive_preview",
            "delegate_task",
            "terminal",
        ]
    );
}

// ── execute_code / discord seams ───────────────────────────────────────────

#[test]
fn oracle_sandbox_tools_for_intersects_available() {
    assert_eq!(
        SANDBOX_ALLOWED_TOOLS.len(),
        7,
        "web_search, web_extract, read_file, write_file, search_files, patch, terminal"
    );
    let out = sandbox_tools_for(&set(&["web_search", "terminal", "clarify"]));
    assert_eq!(out, vec!["terminal".to_string(), "web_search".to_string()]);
    assert!(sandbox_tools_for(&set(&["clarify"])).is_empty());
}

#[test]
fn oracle_rewrite_with_dynamic_schema_drop_or_wrap() {
    assert!(rewrite_with_dynamic_schema(None).is_none());
    let schema = json!({"name": "discord", "description": "dyn"});
    assert_eq!(
        rewrite_with_dynamic_schema(Some(&schema)).unwrap(),
        json!({"type": "function", "function": schema})
    );
}

// ── memo ───────────────────────────────────────────────────────────────────

fn key_with(enabled: Option<Vec<&str>>, skip: bool, generation: u64) -> ToolDefsCacheKey {
    memo_key(
        enabled.map(|v| v.into_iter().map(str::to_string).collect()),
        vec![],
        skip,
        generation,
        Some("cfg".to_string()),
        false,
        false,
        false,
        "home-a".to_string(),
        3,
        false,
    )
    .expect("cacheable")
}

#[test]
fn oracle_memo_hit_reuses_without_recompute_and_copies() {
    let mut memo = ToolDefsMemo::new();
    let k = key_with(Some(vec!["terminal"]), false, 1);
    let defs = vec![def("terminal", "Run shell.")];
    memo.insert(k.clone(), defs, 100.0);
    // Hit before expiry: same content, owned copy.
    let hit = memo.get_live(&k, 99.0).expect("live");
    assert_eq!(hit[0]["function"]["name"], json!("terminal"));
    assert_eq!(memo.last_resolved_tool_names, vec!["terminal".to_string()]);
    // Mutating the served copy cannot poison the cache.
    let mut poisoned = hit;
    poisoned.push(def("evil", "x"));
    let again = memo.get_live(&k, 99.0).expect("live");
    assert_eq!(again.len(), 1);
}

#[test]
fn oracle_memo_miss_past_verdict_expiry() {
    let mut memo = ToolDefsMemo::new();
    let k = key_with(Some(vec!["terminal"]), false, 1);
    memo.insert(k.clone(), vec![def("terminal", "t")], 50.0);
    assert!(memo.get_live(&k, 49.9).is_some());
    assert!(memo.get_live(&k, 50.0).is_none(), "now >= expiry is a miss");
}

#[test]
fn oracle_memo_fifo_cap_evicts_oldest() {
    assert_eq!(TOOL_DEFS_CACHE_MAX, 8);
    let mut memo = ToolDefsMemo::new();
    for i in 0..TOOL_DEFS_CACHE_MAX {
        memo.insert(key_with(Some(vec!["t"]), false, i as u64), vec![], 999.0);
    }
    assert_eq!(memo.len(), TOOL_DEFS_CACHE_MAX);
    // One more evicts the oldest-inserted key.
    let evicted = key_with(Some(vec!["t"]), false, 0);
    memo.insert(key_with(Some(vec!["t"]), false, 99), vec![], 999.0);
    assert_eq!(memo.len(), TOOL_DEFS_CACHE_MAX);
    assert!(memo.get_live(&evicted, 1.0).is_none());
    assert!(memo.get_live(&key_with(Some(vec!["t"]), false, 99), 1.0).is_some());
}

#[test]
fn oracle_memo_overwrite_keeps_fifo_position() {
    let mut memo = ToolDefsMemo::new();
    for i in 0..TOOL_DEFS_CACHE_MAX {
        memo.insert(key_with(Some(vec!["t"]), false, i as u64), vec![], 999.0);
    }
    // Overwriting generation 0 keeps its oldest FIFO position, so the next
    // insert evicts it (upstream dict overwrite preserves insertion order
    // and eviction pops next(iter(...))).
    let k0 = key_with(Some(vec!["t"]), false, 0);
    memo.insert(k0.clone(), vec![def("a", "b")], 999.0);
    memo.insert(key_with(Some(vec!["t"]), false, 100), vec![], 999.0);
    assert!(memo.get_live(&k0, 1.0).is_none());
    assert!(memo.get_live(&key_with(Some(vec!["t"]), false, 1), 1.0).is_some());
}

#[test]
fn oracle_memo_clear_and_bypass() {
    let mut memo = ToolDefsMemo::new();
    let k = key(Some(vec!["terminal"]), 1, "home-a");
    memo.insert(k.clone(), vec![def("terminal", "t")], 999.0);
    memo.clear();
    assert!(memo.is_empty());
    assert!(memo.get_live(&k, 1.0).is_none());
    // Unresolved profile identity bypasses the memo entirely.
    assert!(
        memo_key(None, vec![], false, 1, None, false, false, false, "".to_string(), 0, false)
            .is_none()
    );
    assert!(memo_key(None, vec![], false, 1, None, false, false, false, "h".to_string(), 0, false).is_some());
}

#[test]
fn oracle_memo_key_sees_selection_skip_generation_scope() {
    // Restricted selection never gains the recovered tool's key.
    let full = key_with(Some(vec!["a", "b"]), false, 1);
    let restricted = key_with(Some(vec!["a"]), false, 1);
    assert_ne!(full, restricted);
    // frozenset semantics: order does not matter.
    assert_eq!(
        key_with(Some(vec!["a", "b"]), false, 1),
        key_with(Some(vec!["b", "a"]), false, 1)
    );
    // skip flag, generation, scope, config, kanban, delegation, epoch, hosted each move the key.
    assert_ne!(full, key_with(Some(vec!["a", "b"]), true, 1));
    assert_ne!(full, key_with(Some(vec!["a", "b"]), false, 2));
    assert_ne!(full, key(Some(vec!["a", "b"]), 1, "home-b"));
}
