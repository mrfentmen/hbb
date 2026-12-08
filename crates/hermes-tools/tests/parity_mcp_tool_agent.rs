//! Parity oracles for `tools/mcp_tool_agent.py` (shim) whose real behavior is
//! `agent/tool_snapshot.py` @ a6d60ed, mirroring upstream
//! `tests/agent/test_refresh_agent_mcp_tools.py`: name-based diff, prefix
//! preservation, byte-identical carried schemas, bridge-tool slots, the
//! eviction-restore pin, and the same-code/other-code pin rules.

use std::collections::{HashMap, HashSet};

use hermes_tools::mcp_tool_agent::{
    agent_tool_names, def_name, drop_gated_carried_tools, frozen_tool_names,
    merge_preserving_prefix, pin_restore_held, pinned_tool_defs, refresh_name_dependent_defs,
    tool_defs_content_changed, PinnedSnapshots, SelectionKey, PINNED_SNAPSHOTS_MAX,
};
use serde_json::{json, Value};

fn tool(name: &str) -> Value {
    json!({"type": "function", "function": {"name": name, "description": "", "parameters": {}}})
}

fn described(name: &str, description: &str) -> Value {
    json!({"type": "function", "function": {"name": name, "description": description, "parameters": {}}})
}

fn set(names: &[&str]) -> HashSet<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn fresh_map(defs: &[Value]) -> HashMap<String, Value> {
    defs.iter()
        .map(|d| (def_name(d).to_string(), d.clone()))
        .collect()
}

#[test]
fn names_skip_unnamed_entries() {
    let defs = vec![tool("read_file"), json!({"type": "function"}), tool("terminal")];
    assert_eq!(agent_tool_names(&defs), vec!["read_file", "terminal"]);
}

#[test]
fn content_change_detects_schema_bytes_not_just_names() {
    let before = vec![described("read_file", "Read a file. schema v1")];
    let same = vec![described("read_file", "Read a file. schema v1")];
    let mut moved = described("read_file", "Read a file. schema v1");
    moved["function"]["description"] = json!("Read a file. schema v2");
    assert!(!tool_defs_content_changed(&before, &same));
    assert!(tool_defs_content_changed(&before, &[moved]));
}

#[test]
fn content_compare_is_key_order_insensitive() {
    let a = vec![json!({"type": "function", "function": {"parameters": {}, "name": "x"}})];
    let b = vec![json!({"type": "function", "function": {"name": "x", "parameters": {}}})];
    assert!(!tool_defs_content_changed(&a, &b));
}

#[test]
fn merge_carries_a_flapping_tool_forward_byte_identical() {
    let current = vec![tool("read_file"), tool("browser_navigate"), tool("terminal")];
    let before = serde_json::to_string(&current).unwrap();
    let fresh = vec![tool("read_file"), tool("terminal")];
    let (merged, names) = merge_preserving_prefix(
        &current,
        &fresh,
        &set(&["read_file", "browser_navigate", "terminal"]),
        &HashSet::new(),
        &HashSet::new(),
    );
    assert_eq!(names, set(&["read_file", "browser_navigate", "terminal"]));
    assert_eq!(serde_json::to_string(&merged).unwrap(), before);
}

#[test]
fn merge_drops_a_deregistered_tool_and_appends_late_arrivals_at_tail() {
    let current = vec![tool("read_file"), tool("terminal")];
    let fresh = vec![tool("aaa_mcp_late"), tool("read_file"), tool("terminal")];
    let (merged, names) = merge_preserving_prefix(
        &current,
        &fresh,
        &set(&["aaa_mcp_late", "read_file", "terminal"]),
        &HashSet::new(),
        &HashSet::new(),
    );
    assert_eq!(names, set(&["read_file", "terminal", "aaa_mcp_late"]));
    assert_eq!(
        agent_tool_names(&merged),
        vec!["read_file", "terminal", "aaa_mcp_late"]
    );
}

#[test]
fn merge_keeps_sent_schemas_byte_identical_and_held_blocks_check_fn_flips() {
    let mut sent = tool("read_file");
    sent["function"]["description"] = json!("Read a file. schema v1");
    let current = vec![sent.clone()];
    let sent_bytes = serde_json::to_string(&current).unwrap();
    let mut fresh_read = tool("read_file");
    fresh_read["function"]["description"] = json!("Read a file. schema v2");
    let (merged, _) = merge_preserving_prefix(
        &current,
        &[fresh_read, tool("mcp_late")],
        &set(&["read_file", "mcp_late"]),
        &HashSet::new(),
        &HashSet::new(),
    );
    assert_eq!(serde_json::to_string(&merged[..1]).unwrap(), sent_bytes);
    assert_eq!(agent_tool_names(&merged), vec!["read_file", "mcp_late"]);

    // Same setup, but the newcomer is held (check_fn flip with no
    // registration/selection move): tools[] stays frozen for it.
    let (frozen, names) = merge_preserving_prefix(
        &current,
        &[tool("mcp_late")],
        &set(&["read_file"]),
        &set(&["mcp_late"]),
        &HashSet::new(),
    );
    assert_eq!(names, set(&["read_file"]));
    assert_eq!(serde_json::to_string(&frozen).unwrap(), sent_bytes);
}

#[test]
fn merge_keeps_unregistered_bridge_tools_in_place() {
    let mut bridge = tool("tool_search");
    bridge["function"]["description"] = json!("Search 21 additional tools.");
    let current = vec![tool("read_file"), bridge, tool("terminal")];
    let before = serde_json::to_string(&current).unwrap();
    // Fresh snapshot drops the bridge (deferred set shrank) but the
    // registry still lists only real tools: the sent slot holds.
    let (merged, _) = merge_preserving_prefix(
        &current,
        &[tool("read_file"), tool("terminal")],
        &set(&["read_file", "terminal"]),
        &HashSet::new(),
        &set(&["tool_search"]),
    );
    assert_eq!(serde_json::to_string(&merged).unwrap(), before);
}

#[test]
fn frozen_names_union_registered_and_bridge() {
    assert_eq!(
        frozen_tool_names(&set(&["read_file"]), &set(&["tool_search"])),
        set(&["read_file", "tool_search"])
    );
}

#[test]
fn pin_journal_holds_same_conversation_and_evicts_oldest() {
    let mut journal = PinnedSnapshots::new();
    let sel = SelectionKey::new(None, vec![]);
    journal.record("home", "s1", 7, sel.clone());
    let (here, held) = pin_restore_held(
        &journal,
        "home",
        "s1",
        7,
        &sel,
        &set(&["read_file"]),
        &set(&["tool_search"]),
    );
    assert!(here);
    assert_eq!(held, set(&["read_file", "tool_search"]));

    // Registry moved: same conversation, but nothing held back.
    let (here, held) = pin_restore_held(
        &journal,
        "home",
        "s1",
        8,
        &sel,
        &set(&["read_file"]),
        &set(&["tool_search"]),
    );
    assert!(here);
    assert!(held.is_empty());

    // Unknown session: not pinned here, nothing held.
    let (here, held) = pin_restore_held(
        &journal,
        "home",
        "s2",
        7,
        &sel,
        &set(&["read_file"]),
        &set(&["tool_search"]),
    );
    assert!(!here);
    assert!(held.is_empty());

    for i in 0..(PINNED_SNAPSHOTS_MAX + 5) {
        journal.record("home", &format!("s{i}"), i as u64, sel.clone());
    }
    assert_eq!(journal.len(), PINNED_SNAPSHOTS_MAX);
    assert!(journal.get("home", "s1").is_none());
}

#[test]
fn pinned_defs_same_code_keeps_bytes_other_code_takes_fresh() {
    let mut sent = tool("delegate_task");
    sent["function"]["description"] = json!("delegate");
    let fresh_def = tool("delegate_task");
    let fresh = fresh_map(std::slice::from_ref(&fresh_def));
    let no_registry = |_: &str| None;

    let kept = pinned_tool_defs(&[sent.clone()], true, false, &fresh, &no_registry);
    assert_eq!(kept, vec![sent]);

    let taken = pinned_tool_defs(&[sent], false, false, &fresh, &no_registry);
    assert_eq!(taken, vec![fresh_def]);
}

#[test]
fn pinned_defs_legacy_names_resolve_via_registry_and_unknown_drop() {
    let schema = json!({"description": "", "parameters": {}});
    let fresh: HashMap<String, Value> = HashMap::new();
    let lookup = |name: &str| {
        if name == "browser_exec" {
            Some(schema.clone())
        } else {
            None
        }
    };
    let saved = vec![json!("browser_exec"), json!("gone_tool")];
    let resolved = pinned_tool_defs(&saved, false, false, &fresh, &lookup);
    assert_eq!(
        resolved,
        vec![json!({"type": "function", "function": {"description": "", "parameters": {}, "name": "browser_exec"}})]
    );
}

#[test]
fn gated_carried_tools_drop_only_when_gate_fails() {
    let merged = vec![tool("read_file"), tool("browser_exec")];
    let carried = set(&["browser_exec"]);
    let available = set(&["read_file", "browser_exec"]);
    let kept = drop_gated_carried_tools(&merged, &carried, &available, &|_, _| true);
    assert_eq!(agent_tool_names(&kept), vec!["read_file", "browser_exec"]);
    let dropped = drop_gated_carried_tools(&merged, &carried, &available, &|_, _| false);
    assert_eq!(agent_tool_names(&dropped), vec!["read_file"]);
}

#[test]
fn name_dependent_refresh_noop_when_nothing_dropped() {
    let merged = vec![tool("read_file"), tool("delegate_task")];
    let rebuilt = refresh_name_dependent_defs(
        &merged,
        &HashSet::new(),
        &set(&["delegate_task"]),
        &|_| tool("delegate_task"),
    );
    assert_eq!(rebuilt, merged);
}
