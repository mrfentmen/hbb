//! Parity oracles for `approval/write_approval.py` @ a6d60ed, reached through
//! the `tools/write_approval.py` shim (the shim itself is 34 lines of
//! forwarding; the behavior lives in the approval target).
//! Oracle: `tests/tools/test_write_approval.py` (config coercion, pending
//! CRUD, non-object skip, gate staging split, headless surface hint, inline
//! prompt mapping, skill gist/diff).

use hermes_tools::write_approval::{
    GateDecision, StagedView, batch_pending_diff, discard_pending_at, enabled_in_config,
    evaluate_gate_with, fold_patch, fold_staged, frontmatter_description, get_pending_at,
    list_pending_at, no_user_can_answer_with_env, normalize_str, normalize_value,
    pending_count_at, pending_dir_at, skill_gist, skill_pending_diff, slash_review_surface_with_env,
    stage_write_at, staged_message_at, MEMORY,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

fn temp_home() -> tempfile::TempDir {
    tempfile::TempDir::new().expect("temp home")
}

fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> String + '_ {
    move |k: &str| {
        pairs
            .iter()
            .find(|(key, _)| *key == k)
            .map(|(_, v)| v.to_string())
            .unwrap_or_default()
    }
}

// --- normalize_enabled coerces values (oracle: test_normalize_enabled_*) ---

#[test]
fn normalize_coerces_bools_strings_and_other() {
    assert!(normalize_value(&Value::Bool(true)));
    assert!(!normalize_value(&Value::Bool(false)));
    for s in ["on", "true", "yes", "1", "approve", "enabled", "ON", " Approve "] {
        assert!(normalize_value(&Value::String(s.to_string())), "{s}");
        assert!(normalize_str(s), "{s}");
    }
    for s in ["off", "garbage", "", "no", "false", "0", "disabled"] {
        assert!(!normalize_value(&Value::String(s.to_string())), "{s}");
    }
    assert!(!normalize_value(&Value::Null));
    assert!(!normalize_value(&json!(1)));
    assert!(!normalize_value(&json!({"a": 1})));
}

// --- enabled_in_config: subsystem scoping + missing → off ---

#[test]
fn enabled_in_config_reads_subsystem_key_only() {
    let cfg = json!({"memory": {"write_approval": true}, "skills": {"write_approval": "off"}});
    assert!(enabled_in_config("memory", &cfg));
    assert!(!enabled_in_config("skills", &cfg));
    assert!(!enabled_in_config("unknown", &cfg));
    assert!(!enabled_in_config("memory", &json!({})));
    let cfg2 = json!({"memory": {"write_approval": "approve"}});
    assert!(enabled_in_config("memory", &cfg2));
}

// --- pending store CRUD + non-object skip ---

#[test]
fn stage_list_get_discard_count_round_trip() {
    let home = temp_home();
    let hp = home.path();
    assert_eq!(pending_count_at(hp, MEMORY), 0);
    assert!(list_pending_at(hp, MEMORY).is_empty());

    let r1 = stage_write_at(
        hp,
        MEMORY,
        &json!({"action": "add", "target": "user", "content": "ok"}),
        "ok",
        "foreground",
    );
    let id1 = r1.get("id").and_then(|v| v.as_str()).expect("id").to_string();
    assert_eq!(r1.get("subsystem").and_then(|v| v.as_str()), Some("memory"));
    assert_eq!(pending_count_at(hp, MEMORY), 1);

    // Parseable-but-non-object file is skipped, never fatal.
    std::fs::write(pending_dir_at(hp, MEMORY).join("bad.json"), "\"not a record\"").unwrap();
    let records = list_pending_at(hp, MEMORY);
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0].get("payload").and_then(|p| p.get("content")).and_then(|v| v.as_str()),
        Some("ok")
    );
    assert!(get_pending_at(hp, MEMORY, "bad").is_none());

    let got = get_pending_at(hp, MEMORY, &id1).expect("record");
    assert_eq!(got.get("id").and_then(|v| v.as_str()), Some(id1.as_str()));

    assert!(discard_pending_at(hp, MEMORY, &id1));
    assert!(!discard_pending_at(hp, MEMORY, &id1));
    assert!(get_pending_at(hp, MEMORY, &id1).is_none());
    std::fs::remove_file(pending_dir_at(hp, MEMORY).join("bad.json")).ok();
}

#[test]
fn list_oldest_first() {
    let home = temp_home();
    let hp = home.path();
    let a = stage_write_at(hp, MEMORY, &json!({"action": "add"}), "a", "foreground");
    std::thread::sleep(std::time::Duration::from_millis(5));
    let b = stage_write_at(hp, MEMORY, &json!({"action": "add"}), "b", "foreground");
    let ids: Vec<String> = list_pending_at(hp, MEMORY)
        .iter()
        .map(|r| r.get("id").and_then(|v| v.as_str()).unwrap().to_string())
        .collect();
    assert_eq!(
        ids,
        vec![
            a.get("id").and_then(|v| v.as_str()).unwrap().to_string(),
            b.get("id").and_then(|v| v.as_str()).unwrap().to_string(),
        ]
    );
}

// --- gate decision table ---

#[test]
fn gate_off_allows_without_prompt() {
    let home = temp_home();
    let d = evaluate_gate_with("memory", false, "foreground", "s", "d", home.path(), &|_, _| {
        panic!("must not prompt when gate is off")
    });
    assert_eq!(d, GateDecision::allow());
}

#[test]
fn gate_on_skills_and_background_always_stage() {
    let home = temp_home();
    for (sub, origin) in [("skills", "foreground"), ("skills", "background_review"), ("memory", "background_review")] {
        let d = evaluate_gate_with(sub, true, origin, "s", "d", home.path(), &|_, _| {
            panic!("must not prompt for {sub}/{origin}")
        });
        assert!(d.stage && !d.allow && !d.blocked, "{sub}/{origin}");
        assert!(d.message.contains("Staged for approval"), "{sub}/{origin}: {}", d.message);
    }
}

#[test]
fn gate_on_memory_foreground_follows_prompt() {
    let home = temp_home();
    let staged = evaluate_gate_with("memory", true, "foreground", "s", "d", home.path(), &|_, _| None);
    assert!(staged.stage);
    let allowed = evaluate_gate_with("memory", true, "foreground", "s", "d", home.path(), &|_, _| {
        Some(true)
    });
    assert_eq!(allowed, GateDecision::allow());
    let denied = evaluate_gate_with("memory", true, "foreground", "s", "d", home.path(), &|_, _| {
        Some(false)
    });
    assert!(denied.blocked);
    assert!(denied.message.to_lowercase().contains("denied"));
}

// --- slash surface + staged message (#98330) ---

#[test]
fn slash_surface_plain_vs_headless() {
    assert!(slash_review_surface_with_env(&env_of(&[])));
    assert!(slash_review_surface_with_env(&env_of(&[("HERMES_SESSION_PLATFORM", "telegram")])));
    assert!(!slash_review_surface_with_env(&env_of(&[("HERMES_CRON_SESSION", "1")])));
    assert!(!slash_review_surface_with_env(&env_of(&[("HERMES_KANBAN_TASK", "task-7")])));
    assert!(!slash_review_surface_with_env(&env_of(&[("HERMES_SESSION_PLATFORM", "api_server")])));
    assert!(!slash_review_surface_with_env(&env_of(&[("HERMES_SESSION_PLATFORM", "webhook")])));
}

#[test]
fn no_user_can_answer_covers_single_query_cron_webhook() {
    assert!(!no_user_can_answer_with_env(&env_of(&[])));
    assert!(no_user_can_answer_with_env(&env_of(&[("HERMES_SINGLE_QUERY_SESSION", "1")])));
    assert!(no_user_can_answer_with_env(&env_of(&[("HERMES_CRON_SESSION", "1")])));
    assert!(no_user_can_answer_with_env(&env_of(&[("HERMES_SESSION_PLATFORM", "webhook")])));
    assert!(!no_user_can_answer_with_env(&env_of(&[("HERMES_SESSION_PLATFORM", "telegram")])));
}

#[test]
fn staged_message_names_command_on_slash_surfaces() {
    // Slash surface depends on process env; pin via message content shape:
    // either the command hint or the pending-dir hint must appear.
    let home = temp_home();
    let msg = staged_message_at("memory", home.path());
    assert!(msg.contains("Staged for approval (memory.write_approval is on)"), "{msg}");
    assert!(
        msg.contains("/memory pending") || msg.contains("pending records live in"),
        "{msg}"
    );
}

// --- inline prompt mapping (oracle: approve writes / deny blocks) ---

#[test]
fn inline_prompt_maps_once_session_deny_unknown() {
    use hermes_tools::write_approval::{prompt_inline_memory_approval, set_inline_approval_callback, InlineApprovalCallback};
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            set_inline_approval_callback(None);
        }
    }
    let _g = Guard;

    let once: Arc<InlineApprovalCallback> = Arc::new(|_, _| "once".to_string());
    set_inline_approval_callback(Some(once));
    assert_eq!(prompt_inline_memory_approval("Save?", "detail"), Some(true));
    let session: Arc<InlineApprovalCallback> = Arc::new(|_, _| "session".to_string());
    set_inline_approval_callback(Some(session));
    assert_eq!(prompt_inline_memory_approval("Save?", "detail"), Some(true));
    let deny: Arc<InlineApprovalCallback> = Arc::new(|_, _| "deny".to_string());
    set_inline_approval_callback(Some(deny));
    assert_eq!(prompt_inline_memory_approval("Save?", "detail"), Some(false));
    let timeout: Arc<InlineApprovalCallback> = Arc::new(|_, _| "timeout".to_string());
    set_inline_approval_callback(Some(timeout));
    assert_eq!(prompt_inline_memory_approval("Save?", "detail"), None);
    set_inline_approval_callback(None);
    assert_eq!(prompt_inline_memory_approval("Save?", "detail"), None);
}

// --- skill gist + frontmatter ---

#[test]
fn gist_create_patch_and_templates() {
    let content = "---\ndescription: Greets users\n---\n# Hi\n";
    let g = skill_gist("create", "greeter", content, "", "", "");
    assert!(g.contains("create 'greeter'"), "{g}");
    assert!(g.contains("Greets users"), "{g}");
    let g2 = skill_gist("patch", "greeter", "", "SKILL.md", "a\nb\n", "a\nB\nc\n");
    assert_eq!(g2, "patch 'greeter' SKILL.md (+3/-2 lines)");
    assert_eq!(
        skill_gist("delete", "old", "", "", "", ""),
        "delete skill 'old'"
    );
    assert_eq!(
        skill_gist("write_file", "s", "", "extra.md", "", ""),
        "write extra.md in 's'"
    );
    assert_eq!(
        skill_gist("remove_file", "s", "", "extra.md", "", ""),
        "remove extra.md from 's'"
    );
}

#[test]
fn frontmatter_description_strips_quotes_and_caps() {
    assert_eq!(frontmatter_description("---\ndescription: Hello\n---\n"), "Hello");
    assert_eq!(frontmatter_description("description: \"Quoted\"\n"), "Quoted");
    assert_eq!(frontmatter_description("no frontmatter\n"), "");
    let long = format!("description: {}\n", "x".repeat(200));
    assert_eq!(frontmatter_description(&long).len(), 140);
}

// --- fold_patch refusals ---

#[test]
fn fold_patch_refuses_and_applies() {
    let base = "line one\nneedle here\nline three\n";
    let (folded, err) = fold_patch(base, "needle here", "NEEDLE HERE", false);
    assert!(err.is_none());
    assert!(folded.contains("NEEDLE HERE"));
    assert!(fold_patch(base, "same", "same", false).1.is_some());
    assert!(fold_patch(base, "   ", "x", false).1.is_some());
    assert!(fold_patch(base, "missing anchor", "x", false).1.unwrap().contains("Could not find"));
    let dup = "a needle b needle c";
    assert!(fold_patch(dup, "needle", "N", false).1.is_some());
    let (folded_all, err_all) = fold_patch(dup, "needle", "N", true);
    assert!(err_all.is_none());
    assert_eq!(folded_all, "a N b N c");
}

// --- skill_pending_diff shapes ---

#[test]
fn pending_diff_create_returns_content() {
    let record = json!({"payload": {"action": "create", "name": "s", "content": "# Hello\n"}});
    assert_eq!(skill_pending_diff(&record, None), "# Hello\n");
}

#[test]
fn pending_diff_patch_renders_change_and_failure_note() {
    let record = json!({"payload": {
        "action": "patch", "name": "s",
        "old_string": "needle here", "new_string": "NEEDLE HERE",
    }});
    let mut staged: StagedView = BTreeMap::new();
    staged
        .entry("s".to_string())
        .or_default()
        .insert("SKILL.md".to_string(), "line one\nneedle here\nline three\n".to_string());
    let diff = skill_pending_diff(&record, Some(&staged));
    assert!(diff.contains("-needle here"), "{diff}");
    assert!(diff.contains("+NEEDLE HERE"), "{diff}");

    let bad = json!({"payload": {
        "action": "patch", "name": "s",
        "old_string": "absent", "new_string": "x",
    }});
    let diff_bad = skill_pending_diff(&bad, Some(&staged));
    assert!(diff_bad.contains("patch would fail"), "{diff_bad}");
}

#[test]
fn pending_diff_batch_renders_per_op_headers() {
    let payload = json!({
        "action": "batch", "name": "",
        "operations": [
            {"action": "create", "name": "s", "content": "line one\nneedle here\n"},
            {"action": "patch", "name": "s", "old_string": "needle here", "new_string": "NEEDLE HERE"},
        ],
    });
    let record = json!({"payload": payload});
    let out = skill_pending_diff(&record, None);
    assert!(out.contains("## op 1/2"), "{out}");
    assert!(out.contains("## op 2/2"), "{out}");
    assert!(out.contains("+NEEDLE HERE"), "{out}");
}

#[test]
fn fold_staged_tracks_batch_bases() {
    let mut staged: StagedView = BTreeMap::new();
    fold_staged(&mut staged, "create", "s", &json!({"content": "a\nneedle\n"}));
    fold_staged(
        &mut staged,
        "patch",
        "s",
        &json!({"old_string": "needle", "new_string": "N"}),
    );
    assert_eq!(staged.get("s").and_then(|m| m.get("SKILL.md")).map(String::as_str), Some("a\nN\n"));
    fold_staged(&mut staged, "delete", "s", &json!({}));
    assert!(!staged.contains_key("s"));
}

#[test]
fn batch_empty_renders_marker() {
    assert_eq!(batch_pending_diff(&json!({"operations": []})), "(empty batch)");
}
