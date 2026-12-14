//! Parity oracles for `tools/skills_tool_dedup.py` @ a6d60ed.
//! Mirrors upstream `tests/tools/test_skill_view_dedup.py` (repeat-view stub,
//! per-file independence, per-task isolation, setup bypass, content-not-mtime
//! identity) and `tests/agent/test_skill_view_dedup_after_spill.py` (release
//! on spill preview, keep on appended notice, stub rows never release).

use hermes_tools::skills_tool_dedup::{
    SKILL_VIEW_DEDUP_CAP, SKILL_VIEW_DEDUP_MESSAGE, SkillViewBatchRow, current_tool_call_id,
    dedup_skill_view, digest_hex, reset_current_tool_call_id, reset_skill_view_dedup,
    set_current_tool_call_id,
};
use serde_json::{Value, json};

fn payload(name: &str) -> Value {
    json!({"success": true, "name": name})
}

fn view(task: &str, name: &str, file: Option<&str>, payload: &Value, result: &str) -> Option<String> {
    dedup_skill_view(task, name, file, payload, result)
}

fn stub_value(stub: &str) -> Value {
    serde_json::from_str(stub).expect("stub is JSON")
}

#[test]
fn digest_matches_sha256_hex() {
    assert_eq!(
        digest_hex(""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        digest_hex("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn first_view_serves_full_repeat_returns_stub() {
    let task = "svd-first-repeat";
    reset_skill_view_dedup(Some(task));
    let result = r#"{"success": true, "name": "demo", "content": "Step one"}"#;
    assert!(view(task, "demo", None, &payload("demo"), result).is_none());
    let stub = view(task, "demo", None, &payload("demo"), result).expect("repeat dedups");
    let value = stub_value(&stub);
    assert_eq!(value["success"], true);
    assert_eq!(value["status"], "unchanged");
    assert_eq!(value["name"], "demo");
    assert_eq!(value["file"], "SKILL.md");
    assert_eq!(value["dedup"], true);
    assert_eq!(value["content_returned"], false);
    assert_eq!(value["message"], Value::String(SKILL_VIEW_DEDUP_MESSAGE.to_string()));
    assert!(value.get("content").is_none());
    reset_skill_view_dedup(Some(task));
}

#[test]
fn modified_skill_returns_full_content() {
    let task = "svd-modified";
    reset_skill_view_dedup(Some(task));
    let v1 = r#"{"success": true, "content": "Step one"}"#;
    let v2 = r#"{"success": true, "content": "Step two: new instruction."}"#;
    assert!(view(task, "demo", None, &payload("demo"), v1).is_none());
    assert!(view(task, "demo", None, &payload("demo"), v2).is_none());
    assert!(view(task, "demo", None, &payload("demo"), v2).is_some());
    reset_skill_view_dedup(Some(task));
}

#[test]
fn linked_file_dedup_is_independent() {
    let task = "svd-linked-file";
    reset_skill_view_dedup(Some(task));
    let main = r#"{"success": true, "content": "Step one"}"#;
    let guide = r#"{"success": true, "content": "Detailed reference content"}"#;
    assert!(view(task, "demo", None, &payload("demo"), main).is_none());
    // First view of a different file: full content even though the skill matches.
    assert!(
        view(task, "demo", Some("references/guide.md"), &payload("demo"), guide).is_none()
    );
    assert!(
        view(task, "demo", Some("references/guide.md"), &payload("demo"), guide).is_some()
    );
    // The main file entry is untouched.
    assert!(view(task, "demo", None, &payload("demo"), main).is_some());
    reset_skill_view_dedup(Some(task));
}

#[test]
fn different_tasks_do_not_share_cache() {
    reset_skill_view_dedup(Some("svd-task-a"));
    reset_skill_view_dedup(Some("svd-task-b"));
    let result = r#"{"success": true, "content": "Step one"}"#;
    assert!(view("svd-task-a", "demo", None, &payload("demo"), result).is_none());
    assert!(view("svd-task-b", "demo", None, &payload("demo"), result).is_none());
    reset_skill_view_dedup(Some("svd-task-a"));
    reset_skill_view_dedup(Some("svd-task-b"));
}

#[test]
fn reset_returns_full_content() {
    let task = "svd-reset";
    reset_skill_view_dedup(Some(task));
    let result = r#"{"success": true, "content": "Step one"}"#;
    assert!(view(task, "demo", None, &payload("demo"), result).is_none());
    reset_skill_view_dedup(Some(task));
    assert!(view(task, "demo", None, &payload("demo"), result).is_none());
    reset_skill_view_dedup(Some(task));
}

#[test]
fn reset_all_clears_every_task() {
    reset_skill_view_dedup(Some("svd-reset-all-a"));
    reset_skill_view_dedup(Some("svd-reset-all-b"));
    let result = r#"{"success": true, "content": "Step one"}"#;
    assert!(view("svd-reset-all-a", "demo", None, &payload("demo"), result).is_none());
    assert!(view("svd-reset-all-b", "demo", None, &payload("demo"), result).is_none());
    reset_skill_view_dedup(None);
    assert!(view("svd-reset-all-a", "demo", None, &payload("demo"), result).is_none());
    assert!(view("svd-reset-all-b", "demo", None, &payload("demo"), result).is_none());
    reset_skill_view_dedup(Some("svd-reset-all-a"));
    reset_skill_view_dedup(Some("svd-reset-all-b"));
}

#[test]
fn empty_task_id_never_dedups() {
    let result = r#"{"success": true, "content": "Step one"}"#;
    assert!(view("", "demo", None, &payload("demo"), result).is_none());
    assert!(view("", "demo", None, &payload("demo"), result).is_none());
}

#[test]
fn setup_needed_views_never_dedup() {
    let task = "svd-setup";
    reset_skill_view_dedup(Some(task));
    let result = r#"{"success": true, "content": "Step one"}"#;
    let setup = json!({"success": true, "name": "demo", "setup_needed": true});
    let readiness = json!({"success": true, "name": "demo", "readiness_status": "setup_needed"});
    assert!(view(task, "demo", None, &setup, result).is_none());
    assert!(view(task, "demo", None, &setup, result).is_none());
    assert!(view(task, "demo", None, &readiness, result).is_none());
    assert!(view(task, "demo", None, &readiness, result).is_none());
    reset_skill_view_dedup(Some(task));
}

#[test]
fn payload_name_resolves_the_cache_key() {
    let task = "svd-resolved-name";
    reset_skill_view_dedup(Some(task));
    let result = r#"{"success": true, "content": "Step one"}"#;
    // Qualified forms return the canonical name: the payload name wins.
    assert!(view(task, "alias", None, &payload("canonical"), result).is_none());
    let stub = view(task, "other-alias", None, &payload("canonical"), result).expect("same key");
    assert_eq!(stub_value(&stub)["name"], "canonical");
    reset_skill_view_dedup(Some(task));
}

#[test]
fn same_size_rewrite_with_different_bytes_is_not_deduped() {
    // Content, not timestamps, decides: "Step one" -> "Step 111" keeps length
    // but must serve full content (upstream pins mtime to prove this).
    let task = "svd-same-size";
    reset_skill_view_dedup(Some(task));
    assert!(view(task, "demo", None, &payload("demo"), "Step one").is_none());
    assert!(view(task, "demo", None, &payload("demo"), "Step 111").is_none());
    reset_skill_view_dedup(Some(task));
}

#[test]
fn spill_preview_releases_the_entry() {
    // test_skill_view_dedup_after_spill: a per-result spill replaces the whole
    // result with a preview, so the next view must lead back to the content.
    let task = "svd-spill";
    reset_skill_view_dedup(Some(task));
    let token = set_current_tool_call_id("call-spill-1");
    let result = "Step for big-skill: follow the procedure exactly.";
    assert!(view(task, "big-skill", None, &payload("big-skill"), result).is_none());
    reset_current_tool_call_id(token);
    assert_eq!(current_tool_call_id(), "");

    hermes_tools::skills_tool_dedup::release_replaced_skill_view(
        task,
        "call-spill-1",
        "<persisted-output>preview…</persisted-output>",
    );
    // Entry released: full content again, then the stub returns.
    assert!(view(task, "big-skill", None, &payload("big-skill"), result).is_none());
    assert!(view(task, "big-skill", None, &payload("big-skill"), result).is_some());
    reset_skill_view_dedup(Some(task));
}

#[test]
fn appended_notice_keeps_the_entry() {
    // A guardrail notice appended after the whole result does not release.
    let task = "svd-notice";
    reset_skill_view_dedup(Some(task));
    let token = set_current_tool_call_id("call-notice-1");
    let result = "Step for skill-a: follow the procedure exactly.";
    assert!(view(task, "skill-a", None, &payload("skill-a"), result).is_none());
    reset_current_tool_call_id(token);

    let delivered = format!("{result}\n[Tool loop warning: repeated skill_view]");
    hermes_tools::skills_tool_dedup::release_replaced_skill_view(task, "call-notice-1", &delivered);
    assert!(view(task, "skill-a", None, &payload("skill-a"), result).is_some());
    reset_skill_view_dedup(Some(task));
}

#[test]
fn batch_release_only_touches_replaced_rows() {
    let task = "svd-batch";
    reset_skill_view_dedup(Some(task));
    let t1 = set_current_tool_call_id("call-batch-a");
    let ra = "content A fully served";
    assert!(view(task, "skill-a", None, &payload("skill-a"), ra).is_none());
    reset_current_tool_call_id(t1);
    let t2 = set_current_tool_call_id("call-batch-b");
    let rb = "content B fully served";
    assert!(view(task, "skill-b", None, &payload("skill-b"), rb).is_none());
    reset_current_tool_call_id(t2);

    // Turn budget spills skill-b only; skill-a reaches the model whole.
    let batch = vec![
        SkillViewBatchRow::new("call-batch-a", ra),
        SkillViewBatchRow::new("call-batch-b", "<persisted-output>preview</persisted-output>"),
    ];
    let before = vec![ra.to_string(), rb.to_string()];
    hermes_tools::skills_tool_dedup::release_replaced_skill_views(task, &batch, &before);

    assert!(view(task, "skill-a", None, &payload("skill-a"), ra).is_some());
    assert!(view(task, "skill-b", None, &payload("skill-b"), rb).is_none());
    reset_skill_view_dedup(Some(task));
}

#[test]
fn fifo_cap_evicts_the_oldest_entry() {
    let task = "svd-fifo";
    reset_skill_view_dedup(Some(task));
    let first = r#"{"success": true, "content": "entry zero"}"#;
    assert!(view(task, "skill-0", None, &payload("skill-0"), first).is_none());
    for i in 1..=SKILL_VIEW_DEDUP_CAP {
        let name = format!("skill-{i}");
        let result = format!(r#"{{"success": true, "content": "entry {i}"}}"#);
        assert!(view(task, &name, None, &payload(&name), &result).is_none());
    }
    // skill-0 was evicted: serving it again records rather than stubs.
    assert!(view(task, "skill-0", None, &payload("skill-0"), first).is_none());
    assert!(view(task, "skill-0", None, &payload("skill-0"), first).is_some());
    reset_skill_view_dedup(Some(task));
}
