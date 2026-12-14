//! Parity tests for `gateway/session_ancillary.py` @ a6d60ed. Mirrors the
//! direct cases in upstream `tests/gateway/test_session_process_lineage.py`,
//! `test_mcp_reload_new_server.py`, `test_canonical_file_attach_staged_sources.py`
//! and the subagent transcript-scope tests. Live runners, event locks and
//! process spawning belong to other lanes; these pin the observable decisions.

use hermes_gateway::session_ancillary::{
    below_owned, compression_lineage, has_fallback_evicted_ancestor, mcp_reload_decision,
    owned_by_lineage, owned_process_ids, ownership, process_snapshot, reachable_upload_home,
    session_servers, subagent_row, subagent_tail, validate_approvals, validate_attach,
    validate_fields, validate_kill_process, validate_read, validate_reload_mcp,
    validate_simple_control, validate_subagent_control, AncestorAgent, McpChange, McpOutcome,
    McpContext, Params, ProcessEntry, ProjectionKind, Refusal, SessionLookup, SessionRow,
    SubagentRecord, TAIL_BYTES,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::Write;

fn params(values: &[(&str, Value)]) -> Params {
    values
        .iter()
        .map(|(key, value)| ((*key).to_string(), value.clone()))
        .collect()
}

fn record(id: &str) -> SubagentRecord {
    SubagentRecord {
        subagent_id: id.to_string(),
        parent_id: None,
        depth: Some(1),
        goal: Some("goal".into()),
        delegation_id: Some("delegation".into()),
        model: Some("model".into()),
        started_at: Some("epoch".into()),
        status: Some("working".into()),
        tool_count: Some(3),
        last_tool: Some("terminal".into()),
        accepting_steer: true,
        child_session_id: Some(format!("child-{id}")),
        store_key: Some("profile-store".into()),
        owner_agent_session_id: Some("owner".into()),
        transcript_path: None,
    }
}

struct Store(BTreeSet<String>);

impl SessionLookup for Store {
    fn session(&self, id: &str) -> Option<SessionRow> {
        if !self.0.contains(id) {
            return None;
        }
        let parent = match id {
            "tip" => Some("root".to_string()),
            _ => None,
        };
        Some(SessionRow {
            parent_session_id: parent,
            compression_child: id == "tip",
        })
    }
}

fn process(id: &str, key: &str, owner: &str) -> ProcessEntry {
    ProcessEntry {
        id: id.to_string(),
        command: "sleep 60".to_string(),
        exited: false,
        exit_code: None,
        started_at: 100,
        exited_at: None,
        completion_reason: None,
        output_tail: "tail".to_string(),
        session_key: key.to_string(),
        owner_task_id: Some(owner.to_string()),
        task_id: Some(owner.to_string()),
    }
}

#[test]
fn handler_table_is_the_dispatch_surface() {
    use hermes_gateway::session_ancillary::HANDLER_NAMES;
    assert_eq!(HANDLER_NAMES.len(), 14);
    for name in [
        "session.control.read",
        "process.list",
        "subagent.list",
        "subagent.tail",
        "approval.pending",
        "approval.received",
        "process.stop",
        "process.kill",
        "reload.mcp",
        "file.attach",
        "tools.show",
        "skills.reload",
        "subagent.steer",
        "subagent.interrupt",
    ] {
        assert!(HANDLER_NAMES.contains(&name), "missing handler {name}");
    }
}

#[test]
fn param_guards_fail_closed_on_unknown_and_missing_fields() {
    let base = params(&[
        ("session_id", json!("sess")),
        ("profile", json!("default")),
    ]);
    assert!(validate_read(ProjectionKind::Control, "sess", &base).is_ok());
    assert_eq!(
        validate_read(ProjectionKind::Tail, "sess", &base),
        Err(Refusal::InvalidParams)
    );
    let tail = params(&[
        ("session_id", json!("sess")),
        ("subagent_id", json!("sa")),
    ]);
    assert!(validate_read(ProjectionKind::Tail, "sess", &tail).is_ok());
    let empty_sub = params(&[
        ("session_id", json!("sess")),
        ("subagent_id", json!("")),
    ]);
    assert_eq!(
        validate_read(ProjectionKind::Tail, "sess", &empty_sub),
        Err(Refusal::InvalidParams)
    );
    let extra = params(&[
        ("session_id", json!("sess")),
        ("unexpected", json!(1)),
    ]);
    assert_eq!(
        validate_fields(&extra, &["session_id", "profile"], &[]),
        Err(Refusal::InvalidParams)
    );
    assert_eq!(
        validate_read(ProjectionKind::Control, "", &base),
        Err(Refusal::InvalidParams)
    );

    assert!(validate_approvals(false, "sess", &base).is_ok());
    assert_eq!(
        validate_approvals(true, "sess", &base),
        Err(Refusal::InvalidParams)
    );
    let ack = params(&[
        ("session_id", json!("sess")),
        ("request_id", json!("r1")),
    ]);
    assert!(validate_approvals(true, "sess", &ack).is_ok());

    assert_eq!(
        validate_kill_process("sess", &base),
        Err(Refusal::InvalidParams)
    );
    let kill = params(&[
        ("session_id", json!("sess")),
        ("process_id", json!("p1")),
    ]);
    assert!(validate_kill_process("sess", &kill).is_ok());
    assert!(validate_simple_control("sess", &base).is_ok());

    let interrupt = params(&[
        ("session_id", json!("sess")),
        ("subagent_id", json!("sa")),
    ]);
    assert!(validate_subagent_control(false, "sess", &interrupt).is_ok());
    assert_eq!(
        validate_subagent_control(true, "sess", &interrupt),
        Err(Refusal::InvalidParams)
    );
    let steer = params(&[
        ("session_id", json!("sess")),
        ("subagent_id", json!("sa")),
        ("text", json!("continue")),
    ]);
    assert!(validate_subagent_control(true, "sess", &steer).is_ok());
}

#[test]
fn attach_requires_string_values_and_an_object_receipt() {
    let base = params(&[
        ("session_id", json!("sess")),
        ("path", json!("/tmp/file")),
    ]);
    assert!(validate_attach("sess", &base).is_ok());
    let bad_path = params(&[("session_id", json!("sess")), ("path", json!(42))]);
    assert_eq!(validate_attach("sess", &bad_path), Err(Refusal::InvalidParams));
    let bad_receipt = params(&[
        ("session_id", json!("sess")),
        ("staged_upload", json!("not-an-object")),
    ]);
    assert_eq!(
        validate_attach("sess", &bad_receipt),
        Err(Refusal::InvalidParams)
    );
    let receipt = params(&[
        ("session_id", json!("sess")),
        ("staged_upload", json!({"profile_home": "/tmp/home"})),
    ]);
    assert!(validate_attach("sess", &receipt).is_ok());
}

#[test]
fn process_list_follows_compression_lineage_not_other_conversations() {
    // Mirrors test_session_process_lineage: root compressed into tip; the
    // process spawned under root stays visible for the continuation.
    let store = Store(BTreeSet::from([
        "root".to_string(),
        "tip".to_string(),
        "elsewhere".to_string(),
    ]));
    let lineage = compression_lineage(&store, "tip");
    assert_eq!(
        lineage,
        BTreeSet::from(["root".to_string(), "tip".to_string()])
    );
    let target = ownership("agent:main:local:dm:root", &lineage, None, []);
    let foreign_lineage = compression_lineage(&store, "elsewhere");
    let foreign = ownership(
        "agent:main:local:dm:elsewhere",
        &foreign_lineage,
        None,
        [],
    );
    let processes = vec![
        process("before", "agent:main:local:dm:root", "root"),
        process("after", "agent:main:local:dm:root", "tip"),
        process("foreign", "agent:main:local:dm:elsewhere", "elsewhere"),
    ];
    let mut listed: Vec<String> = process_snapshot(&processes, &target)
        .into_iter()
        .map(|row| row["session_id"].as_str().unwrap().to_string())
        .collect();
    listed.sort();
    assert_eq!(listed, vec!["after", "before"]);
    assert_eq!(
        owned_process_ids(&processes, &foreign),
        vec!["foreign".to_string()]
    );
    assert!(compression_lineage(&store, "").is_empty());
}

#[test]
fn ownership_matches_an_owner_or_task_id_and_discards_empty_ids() {
    let lineage = BTreeSet::from(["root".to_string()]);
    let target = ownership("route", &lineage, Some("agent-1"), ["sa-1", ""]);
    assert!(!target.owners.contains(""));
    assert!(target.keys.contains("route"));
    assert!(target.keys.contains("root"));
    assert!(target.owners.contains("agent-1"));
    assert!(target.owners.contains("sa-1"));

    let mut entry = process("p", "route", "agent-1");
    entry.owner_task_id = None;
    assert_eq!(owned_process_ids(&[entry], &target), vec!["p".to_string()]);
}

#[test]
fn process_projection_caps_command_and_tail() {
    let long = "x".repeat(300);
    let mut entry = process("p", "route", "owner");
    entry.command = long.clone();
    entry.exited = true;
    entry.exit_code = Some(3);
    entry.exited_at = Some(200);
    entry.completion_reason = Some("done".into());
    entry.output_tail = "z".repeat(40_000);
    let target = ownership("route", &BTreeSet::new(), None, ["owner"]);
    let rows = process_snapshot(&[entry], &target);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["command"].as_str().unwrap().len(), 200);
    assert_eq!(rows[0]["status"], "exited");
    assert_eq!(rows[0]["exit_code"], 3);
    assert_eq!(rows[0]["completion_reason"], "done");
    assert_eq!(rows[0]["output_tail"].as_str().unwrap().len(), 32_768);
}

#[test]
fn subagent_row_pins_the_projected_fields() {
    let row = subagent_row(&record("sa-1"));
    for key in [
        "subagent_id",
        "parent_id",
        "depth",
        "goal",
        "delegation_id",
        "model",
        "started_at",
        "status",
        "tool_count",
        "last_tool",
        "accepting_steer",
        "child_session_id",
    ] {
        assert!(row.contains_key(key), "missing column {key}");
    }
    assert_eq!(row["subagent_id"], "sa-1");
    assert_eq!(row["child_session_id"], "child-sa-1");
    assert_eq!(row["tool_count"], 3);
    assert_eq!(row["accepting_steer"].as_bool(), Some(true));

    let mut blank = record("sa-2");
    blank.child_session_id = Some(String::new());
    assert_eq!(subagent_row(&blank)["child_session_id"], Value::Null);
}

#[test]
fn subagent_tail_reads_the_last_window_and_reports_truncation() {
    assert!(!subagent_tail(&[], "missing").available);
    assert!(!subagent_tail(&[record("sa")], "sa").available);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("transcript.jsonl");
    std::fs::write(&path, vec![b'a'; TAIL_BYTES as usize + 5]).unwrap();
    let mut small = record("sa");
    small.transcript_path = Some(path.clone());
    let tail = subagent_tail(&[small], "sa");
    assert!(tail.available);
    assert!(tail.truncated);
    assert_eq!(tail.text.len(), TAIL_BYTES as usize);
    assert_eq!(tail.subagent_id, "sa");

    let mut file = std::fs::File::create(&path).unwrap();
    file.write_all(b"short transcript").unwrap();
    let mut small = record("sa");
    small.transcript_path = Some(path);
    let tail = subagent_tail(&[small], "sa");
    assert_eq!(tail.text, "short transcript");
    assert!(!tail.truncated);
}

#[test]
fn session_servers_are_the_committed_selection_that_is_ready() {
    let policy = vec!["fixt".to_string(), "broken".to_string(), "local".to_string()];
    let enabled = vec!["fixt".to_string(), "broken".to_string()];
    let ready = vec!["fixt".to_string()];
    assert_eq!(
        session_servers(&policy, &enabled, &ready),
        vec!["fixt".to_string()]
    );
    assert!(session_servers(&policy, &[], &ready).is_empty());
}

#[test]
fn mcp_reload_counts_only_changes_that_took_effect() {
    let base = params(&[
        ("session_id", json!("sess")),
        ("confirm", json!(true)),
    ]);
    assert!(validate_reload_mcp(&base, false).is_err());
    assert_eq!(
        validate_reload_mcp(&base, true),
        Ok(())
    );
    let broken = vec!["broken".to_string()];
    let empty: Vec<String> = Vec::new();
    let no_change = [
        McpChange {
            key: "removed",
            names: &empty,
        },
        McpChange {
            key: "added",
            names: &empty,
        },
        McpChange {
            key: "pending",
            names: &empty,
        },
    ];

    let plain = McpContext {
        confirm: true,
        has_control: true,
        rev: None,
        held_rev: "",
        session: None,
    };
    assert_eq!(
        mcp_reload_decision(
            &McpContext {
                confirm: false,
                ..plain.clone()
            },
            &no_change,
            &broken,
            vec![]
        ),
        McpOutcome::ConfirmRequired
    );
    assert_eq!(
        mcp_reload_decision(
            &McpContext {
                has_control: false,
                ..plain.clone()
            },
            &no_change,
            &broken,
            vec![]
        ),
        McpOutcome::PermissionDenied
    );
    assert_eq!(
        mcp_reload_decision(&plain, &no_change, &broken, vec![]),
        McpOutcome::Unavailable {
            detail: "did not connect: broken".to_string()
        }
    );
    let only_failed = [McpChange {
        key: "added",
        names: &broken,
    }];
    assert!(matches!(
        mcp_reload_decision(&plain, &only_failed, &broken, vec![]),
        McpOutcome::Unavailable { .. }
    ));

    let added = vec!["broken".to_string(), "fixt".to_string()];
    let mixed = [
        McpChange {
            key: "removed",
            names: &empty,
        },
        McpChange {
            key: "added",
            names: &added,
        },
    ];
    let McpOutcome::Reloaded(result) =
        mcp_reload_decision(&plain, &mixed, &broken, vec!["fixt".to_string()])
    else {
        panic!("a registered server is an applied change");
    };
    assert_eq!(result.unavailable, broken);
    assert!(result.message.contains("added: fixt"));
    assert!(result.message.contains("did not connect: broken"));
    assert!(!result.message.contains("added: broken"));
    assert_eq!(result.session_servers, vec!["fixt".to_string()]);

    let removed = ["gone".to_string()];
    let removal = [
        McpChange {
            key: "removed",
            names: &removed,
        },
        McpChange {
            key: "added",
            names: &broken,
        },
    ];
    let McpOutcome::Reloaded(result) =
        mcp_reload_decision(&plain, &removal, &broken, vec![])
    else {
        panic!("a completed removal turns a failed add into partial success");
    };
    assert!(result.message.contains("removed: gone"));
    assert!(!result.message.contains("added"));

    // A call naming the revision the session already holds has nothing left
    // to load; refusing it would leave the client retrying forever.
    let held = McpContext {
        rev: Some("rev-1"),
        held_rev: "rev-1",
        ..plain.clone()
    };
    let McpOutcome::Reloaded(result) =
        mcp_reload_decision(&held, &no_change, &broken, vec![])
    else {
        panic!("an unchanged revision is success");
    };
    assert_eq!(result.loaded_rev.as_deref(), Some("rev-1"));
    assert!(result.unavailable == broken);

    let applied = McpContext {
        session: Some("applied"),
        ..plain.clone()
    };
    let McpOutcome::Reloaded(result) =
        mcp_reload_decision(&applied, &no_change, &broken, vec![])
    else {
        panic!("a committed session generation is an applied change");
    };
    assert!(result
        .message
        .contains("this chat's tools changed for its next turn"));
    let McpOutcome::Reloaded(result) =
        mcp_reload_decision(&plain, &no_change, &empty, vec![])
    else {
        panic!("no failed server means success");
    };
    assert!(result.unavailable.is_empty());
    assert_eq!(result.message, "MCP servers reconciled (no server changes)");
}

#[test]
fn staged_upload_reaches_only_the_own_or_a_served_sibling_home() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("default");
    let sibling = dir.path().join("beta");
    let foreign = dir.path().join("elsewhere");
    for home in [&own, &sibling, &foreign] {
        std::fs::create_dir_all(home).unwrap();
    }
    let own = own.to_string_lossy().to_string();
    let sibling = sibling.to_string_lossy().to_string();
    let foreign = foreign.to_string_lossy().to_string();

    assert!(reachable_upload_home(Some(&own), &own, &[sibling.clone()], false));
    assert!(!reachable_upload_home(
        Some(&sibling),
        &own,
        &[sibling.clone()],
        false
    ));
    assert!(reachable_upload_home(
        Some(&sibling),
        &own,
        &[sibling.clone()],
        true
    ));
    assert!(!reachable_upload_home(
        Some(&foreign),
        &own,
        &[sibling],
        true
    ));
    assert!(!reachable_upload_home(None, &own, &[], true));
    assert!(!reachable_upload_home(Some(""), &own, &[], true));
}

#[test]
fn fallback_eviction_and_lineage_ownership_stay_in_the_profile_store() {
    let agents = vec![
        AncestorAgent {
            parent: Some(1),
            evicted_marker: None,
            session_id: Some("old".into()),
            store_key: Some("profile-store".into()),
            gateway_session_key: None,
        },
        AncestorAgent {
            parent: None,
            evicted_marker: Some("route".into()),
            session_id: Some("root".into()),
            store_key: Some("profile-store".into()),
            gateway_session_key: Some("route".into()),
        },
    ];
    let targets = BTreeSet::from(["root".to_string()]);
    assert!(has_fallback_evicted_ancestor(
        &agents,
        Some(0),
        &targets,
        Some("profile-store"),
        Some("route"),
    ));
    assert!(!has_fallback_evicted_ancestor(
        &agents,
        Some(0),
        &targets,
        Some("other-store"),
        Some("route"),
    ));
    assert!(!has_fallback_evicted_ancestor(
        &agents,
        Some(0),
        &BTreeSet::new(),
        Some("profile-store"),
        Some("route"),
    ));

    assert!(owned_by_lineage(
        Some("root"),
        Some("profile-store"),
        &targets,
        Some("profile-store"),
    ));
    assert!(!owned_by_lineage(
        Some("root"),
        Some("other-store"),
        &targets,
        Some("profile-store"),
    ));
    assert!(below_owned(
        Some("profile-store"),
        Some("profile-store"),
        &agents,
        Some(0),
        &BTreeSet::from([1usize]),
    ));
    assert!(!below_owned(
        Some("other-store"),
        Some("profile-store"),
        &agents,
        Some(0),
        &BTreeSet::from([1usize]),
    ));
}
