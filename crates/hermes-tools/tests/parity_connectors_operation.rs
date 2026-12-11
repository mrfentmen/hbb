//! Parity oracles for `tools/connectors/operation.py` @ a6d60ed.
//!
//! Upstream oracle: `tests/tools/test_connectors_operation.py` (7 tests).
//! The first seven tests below are those seven, same names and same
//! assertions; the rest pin the contract table, refresh, snapshots, the
//! frozen post-settle frame, and the model-facing `result` stripping the
//! module promises.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_tools::connectors_operation::{
    allowed, detached_operation, resolves, Actor, ConnectionOperation, IllegalTransition,
    SettleReason, Target, TargetState, TransitionOptions, OPERATION_DEADLINE_SECONDS,
};
use serde_json::{json, Map, Value};

fn two(kind: &str) -> Vec<Target> {
    vec![
        Target::new("gmail", kind, "connect"),
        Target::new("notion", kind, "connect"),
    ]
}

fn detail_opts(detail: &str) -> TransitionOptions {
    TransitionOptions {
        detail: Some(detail.to_string()),
        ..Default::default()
    }
}

fn by_name<'a>(result: &'a Value, name: &str) -> &'a Map<String, Value> {
    result
        .get("targets")
        .and_then(|v| v.as_array())
        .unwrap()
        .iter()
        .find(|t| t.get("name").and_then(|v| v.as_str()) == Some(name))
        .and_then(|v| v.as_object())
        .unwrap()
}

#[test]
fn transition_enforces_the_contract_and_names_the_actor() {
    let operation = ConnectionOperation::new(two("connector"));
    operation
        .transition(
            "gmail",
            TargetState::Initiated,
            Actor::BackendWatcher,
            TransitionOptions::default(),
        )
        .unwrap();
    // A card cannot claim connected.
    let err = operation
        .transition(
            "gmail",
            TargetState::Connected,
            Actor::User,
            TransitionOptions::default(),
        )
        .unwrap_err();
    assert!(err.to_string().contains("connector gmail"));
    assert!(err.to_string().contains("initiated -> connected"));
    assert!(err.to_string().contains("by user"));
    // No edge back.
    let err = operation
        .transition(
            "gmail",
            TargetState::Pending,
            Actor::BackendWatcher,
            TransitionOptions::default(),
        )
        .unwrap_err();
    assert!(err.to_string().contains("by backend_watcher"));
    operation
        .transition(
            "gmail",
            TargetState::Connected,
            Actor::BackendWatcher,
            TransitionOptions::default(),
        )
        .unwrap();
    assert_eq!(
        operation.target("gmail").unwrap().state,
        TargetState::Connected
    );
    // IllegalTransition is a real error, not a string.
    fn assert_std_error<E: std::error::Error>(_: &E) {}
    assert_std_error(&err);
    let _: IllegalTransition = err;
}

#[test]
fn transition_returns_the_change_and_wakes_the_waiter() {
    let operation = ConnectionOperation::new(two("connector"));
    assert!(!operation.wake_is_set());
    let change = operation
        .transition(
            "gmail",
            TargetState::Initiated,
            Actor::BackendWatcher,
            detail_opts("link minted"),
        )
        .unwrap()
        .expect("state changed");
    assert_eq!(
        Value::Object(change),
        json!({
            "target": "gmail",
            "from": "pending",
            "to": "initiated",
            "actor": "backend_watcher",
            "detail": "link minted",
        })
    );
    assert!(operation.wake_is_set());
}

#[test]
fn same_state_transition_is_a_no_op_not_an_error() {
    let operation = ConnectionOperation::new(two("connector"));
    operation
        .transition(
            "gmail",
            TargetState::Initiated,
            Actor::BackendWatcher,
            TransitionOptions::default(),
        )
        .unwrap();
    operation.wake_clear();
    assert!(
        operation
            .transition(
                "gmail",
                TargetState::Initiated,
                Actor::BackendWatcher,
                TransitionOptions::default(),
            )
            .unwrap()
            .is_none()
    );
    assert!(!operation.wake_is_set());
}

#[test]
fn settle_is_exactly_once_and_stamps_not_connected() {
    let operation = ConnectionOperation::new(two("connector"));
    operation
        .transition(
            "gmail",
            TargetState::Initiated,
            Actor::BackendWatcher,
            TransitionOptions::default(),
        )
        .unwrap();
    operation
        .transition(
            "gmail",
            TargetState::Connected,
            Actor::BackendWatcher,
            TransitionOptions::default(),
        )
        .unwrap();
    assert!(operation.settle(SettleReason::Continue, None));
    let frozen = operation.result(true);
    assert!(!operation.settle(SettleReason::Deadline, None));
    assert_eq!(operation.result(true), frozen);
    let by_gmail = by_name(&frozen, "gmail");
    let by_notion = by_name(&frozen, "notion");
    assert_eq!(by_gmail.get("state").and_then(|v| v.as_str()), Some("connected"));
    // The settle reason is on the operation, never copied into a row's
    // detail (the card showed it as red text).
    assert_eq!(by_notion.get("state").and_then(|v| v.as_str()), Some("not_connected"));
    assert!(by_notion.get("detail").is_none());
    assert_eq!(
        frozen.get("settled_by").and_then(|v| v.as_str()),
        Some("continue")
    );
    assert!(operation.settled());
    assert_eq!(operation.settled_by(), Some(SettleReason::Continue));
}

#[test]
fn all_resolved_settles_on_connected_or_skipped_only() {
    let operation = ConnectionOperation::new(two("connector"));
    operation
        .transition(
            "gmail",
            TargetState::Initiated,
            Actor::BackendWatcher,
            TransitionOptions::default(),
        )
        .unwrap();
    operation
        .transition(
            "gmail",
            TargetState::Failed,
            Actor::BackendWatcher,
            detail_opts("oauth denied"),
        )
        .unwrap();
    operation
        .transition(
            "notion",
            TargetState::Skipped,
            Actor::User,
            TransitionOptions::default(),
        )
        .unwrap();
    // Failed keeps the op open.
    assert!(!operation.settle_if_all_resolved());
    operation
        .transition(
            "gmail",
            TargetState::Skipped,
            Actor::User,
            TransitionOptions::default(),
        )
        .unwrap();
    assert!(operation.settle_if_all_resolved());
    assert_eq!(operation.settled_by(), Some(SettleReason::AllResolved));
}

#[test]
fn target_keeps_the_link_and_the_mint_detail_across_transitions() {
    let operation = ConnectionOperation::new(two("connector"));
    operation
        .transition(
            "gmail",
            TargetState::Initiated,
            Actor::BackendWatcher,
            TransitionOptions {
                detail: Some(String::new()),
                connect_url: Some("https://link/gmail".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    operation
        .transition(
            "gmail",
            TargetState::Failed,
            Actor::BackendWatcher,
            detail_opts("vendor said no"),
        )
        .unwrap();
    let snap = operation.target("gmail").unwrap().snapshot(true);
    assert_eq!(
        snap.get("connect_url").and_then(|v| v.as_str()),
        Some("https://link/gmail")
    );
    assert_eq!(
        snap.get("detail").and_then(|v| v.as_str()),
        Some("vendor said no")
    );
}

#[test]
fn request_payload_carries_the_live_target_snapshot() {
    let mut target = Target::new("gmail", "connector", "reconnect");
    target.instructions = "Finish setup".to_string();
    let operation = ConnectionOperation::new(vec![target]).with_tool_call_id("call-1");
    operation
        .transition(
            "gmail",
            TargetState::Initiated,
            Actor::BackendWatcher,
            TransitionOptions {
                connect_url: Some("https://l/gmail".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    let payload = operation.request_payload();
    let targets = payload.get("targets").and_then(|v| v.as_array()).unwrap();
    assert_eq!(targets.len(), 1);
    assert_eq!(
        targets[0],
        json!({
            "name": "gmail",
            "kind": "connector",
            "action": "reconnect",
            "state": "initiated",
            "resolved": false,
            "instructions": "Finish setup",
            "connect_url": "https://l/gmail",
        })
    );
    // The model's own id keys the card to its tool row; a later op for the
    // same apps gets a new one.
    assert_eq!(
        payload.get("tool_call_id").and_then(|v| v.as_str()),
        Some("call-1")
    );
    assert!(payload.get("reason").is_none());
    assert_eq!(
        payload.get("timeout_seconds").and_then(|v| v.as_f64()),
        Some(OPERATION_DEADLINE_SECONDS)
    );
    assert_eq!(
        payload.get("seq").and_then(|v| v.as_u64()),
        Some(operation.seq())
    );
}

#[test]
fn unknown_target_is_an_illegal_transition() {
    let operation = ConnectionOperation::new(two("connector"));
    let err = operation
        .transition(
            "slack",
            TargetState::Initiated,
            Actor::BackendWatcher,
            TransitionOptions::default(),
        )
        .unwrap_err();
    assert_eq!(err, IllegalTransition("unknown target 'slack'".to_string()));
    let refresh_err = operation
        .refresh("slack", None, "nope".to_string(), Actor::User, None)
        .unwrap_err();
    assert_eq!(
        refresh_err,
        IllegalTransition("unknown target 'slack'".to_string())
    );
}

#[test]
fn refresh_replaces_link_detail_and_phase_without_a_state_change() {
    let operation = ConnectionOperation::new(two("connector"));
    operation
        .transition(
            "gmail",
            TargetState::Initiated,
            Actor::BackendWatcher,
            TransitionOptions {
                connect_url: Some("https://old/gmail".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    operation.wake_clear();
    operation
        .refresh(
            "gmail",
            Some("https://new/gmail".to_string()),
            "waiting on vendor".to_string(),
            Actor::BackendWatcher,
            Some("oauth".to_string()),
        )
        .unwrap();
    assert!(operation.wake_is_set());
    let target = operation.target("gmail").unwrap();
    assert_eq!(target.state, TargetState::Initiated);
    assert_eq!(
        target.connect_url.as_deref(),
        Some("https://new/gmail")
    );
    assert_eq!(target.detail, "waiting on vendor");
    assert_eq!(target.phase.as_deref(), Some("oauth"));
    let snap = target.snapshot(true);
    assert_eq!(
        snap.get("phase").and_then(|v| v.as_str()),
        Some("oauth")
    );
    // Phase draws only while initiated: settle stamps not_connected and the
    // phase disappears from the frozen frame.
    operation.settle(SettleReason::Deadline, Some(1_700_000_000.0));
    let snap = operation.snapshot(true);
    let frozen = by_name(&snap, "gmail");
    assert_eq!(
        frozen.get("state").and_then(|v| v.as_str()),
        Some("not_connected")
    );
    assert!(frozen.get("phase").is_none());
}

#[test]
fn connector_expiry_is_clock_only_then_user_retry() {
    let operation = ConnectionOperation::new(two("connector"));
    operation
        .transition(
            "gmail",
            TargetState::Initiated,
            Actor::BackendWatcher,
            TransitionOptions::default(),
        )
        .unwrap();
    // Only the clock may stamp expiry on an initiated connector.
    assert_eq!(
        allowed("connector", TargetState::Initiated, TargetState::Expired),
        Some(Actor::Clock)
    );
    operation
        .transition(
            "gmail",
            TargetState::Expired,
            Actor::Clock,
            TransitionOptions::default(),
        )
        .unwrap();
    operation
        .transition(
            "gmail",
            TargetState::Initiated,
            Actor::User,
            TransitionOptions::default(),
        )
        .unwrap();
    operation
        .transition(
            "gmail",
            TargetState::Connected,
            Actor::BackendWatcher,
            TransitionOptions::default(),
        )
        .unwrap();
    assert_eq!(
        operation.target("gmail").unwrap().state,
        TargetState::Connected
    );
}

#[test]
fn mcp_and_plugin_rows_match_the_contract_copy_rule() {
    for kind in ["mcp", "plugin", "skill"] {
        assert_eq!(
            allowed(kind, TargetState::Pending, TargetState::Initiated),
            Some(Actor::BackendWatcher)
        );
        assert_eq!(
            allowed(kind, TargetState::Initiated, TargetState::Connected),
            Some(Actor::BackendWatcher)
        );
        assert_eq!(
            allowed(kind, TargetState::Failed, TargetState::Initiated),
            Some(Actor::User)
        );
        assert_eq!(
            allowed(kind, TargetState::Failed, TargetState::Skipped),
            Some(Actor::User)
        );
        // No expiry edge off the mcp family: only connectors expire.
        assert_eq!(
            allowed(kind, TargetState::Initiated, TargetState::Expired),
            None
        );
    }
    // A failed catalog row (plugin/skill) is done; a failed connector is not.
    assert!(resolves("plugin", TargetState::Failed));
    assert!(resolves("skill", TargetState::Failed));
    assert!(!resolves("connector", TargetState::Failed));
    assert!(!resolves("mcp", TargetState::Failed));
    assert!(resolves("connector", TargetState::Connected));
    assert!(resolves("connector", TargetState::Skipped));
    assert!(!resolves("connector", TargetState::Pending));
}

#[test]
fn plugin_failed_settles_while_connector_failed_waits() {
    let operation = ConnectionOperation::new(vec![
        Target::new("catalog-row", "plugin", "install"),
        Target::new("other-row", "skill", "install"),
    ]);
    for name in ["catalog-row", "other-row"] {
        operation
            .transition(
                name,
                TargetState::Initiated,
                Actor::BackendWatcher,
                TransitionOptions::default(),
            )
            .unwrap();
    }
    operation
        .transition(
            "catalog-row",
            TargetState::Failed,
            Actor::BackendWatcher,
            detail_opts("install failed"),
        )
        .unwrap();
    operation
        .transition(
            "other-row",
            TargetState::Skipped,
            Actor::User,
            TransitionOptions::default(),
        )
        .unwrap();
    assert!(operation.settle_if_all_resolved());
    let frozen = operation.result(true);
    assert_eq!(
        by_name(&frozen, "catalog-row")
            .get("state")
            .and_then(|v| v.as_str()),
        Some("failed")
    );
}

#[test]
fn result_strips_card_only_fields_and_keeps_instructions_until_settled() {
    let mut target = Target::new("gmail", "connector", "connect");
    target.instructions = "Finish setup".to_string();
    target.connection_id = Some("conn-1".to_string());
    target.launch = Some({
        let mut m = Map::new();
        m.insert("kind".to_string(), Value::String("mcp".to_string()));
        m
    });
    let operation = ConnectionOperation::new(vec![target]);
    let open = operation.result(true);
    let row = by_name(&open, "gmail");
    assert!(row.get("connection_id").is_none());
    assert!(row.get("resolved").is_none());
    assert!(row.get("launch").is_none());
    assert_eq!(
        row.get("instructions").and_then(|v| v.as_str()),
        Some("Finish setup")
    );
    operation.settle(SettleReason::Interrupt, Some(1_700_000_001.0));
    let frozen = operation.result(true);
    let row = by_name(&frozen, "gmail");
    assert!(row.get("instructions").is_none());
    assert_eq!(
        frozen.get("settled_by").and_then(|v| v.as_str()),
        Some("interrupt")
    );
    // The renderer frame keeps what the model never sees.
    let frame = operation.snapshot(true);
    let frame_row = by_name(&frame, "gmail");
    assert!(frame_row.get("resolved").is_some());
    assert!(frame_row.get("connection_id").is_some());
}

#[test]
fn snapshots_hide_links_only_when_asked() {
    let operation = ConnectionOperation::new(two("connector"));
    operation
        .transition(
            "gmail",
            TargetState::Initiated,
            Actor::BackendWatcher,
            TransitionOptions {
                connect_url: Some("https://l/gmail".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        by_name(&operation.snapshot(true), "gmail")
            .get("connect_url")
            .and_then(|v| v.as_str()),
        Some("https://l/gmail")
    );
    assert!(
        by_name(&operation.snapshot(false), "gmail")
            .get("connect_url")
            .is_none()
    );
    assert!(
        by_name(&operation.result(false), "gmail")
            .get("connect_url")
            .is_none()
    );
}

#[test]
fn deadline_defaults_to_one_link_lifetime_and_clamps_at_zero() {
    let operation =
        ConnectionOperation::with_test_times(two("connector"), "op123", 1_700_000_000.0, 0.0);
    assert_eq!(operation.created_at(), 1_700_000_000.0);
    assert_eq!(
        operation.deadline_at() - operation.created_at(),
        OPERATION_DEADLINE_SECONDS
    );
    assert_eq!(
        operation.remaining_seconds(Some(1_700_000_590.0)),
        10.0
    );
    assert_eq!(operation.remaining_seconds(Some(1_700_001_000.0)), 0.0);
    assert_eq!(operation.remaining_seconds(Some(1_700_000_000.0)), 600.0);
}

#[test]
fn op_id_is_twelve_hex_chars_and_hooks_see_change_then_settle() {
    let operation = ConnectionOperation::new(two("connector"));
    let op_id = operation.op_id();
    assert_eq!(op_id.len(), 12);
    assert!(op_id.chars().all(|c| c.is_ascii_hexdigit()));
    let seen: Arc<Mutex<Vec<(Option<String>, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let probe = seen.clone();
    operation.set_on_change(Some(Arc::new(move |change, snapshot| {
        probe.lock().unwrap().push((
            change
                .as_ref()
                .and_then(|c| c.get("to"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            snapshot
                .get("op_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        ));
    })));
    operation
        .transition(
            "gmail",
            TargetState::Initiated,
            Actor::BackendWatcher,
            TransitionOptions::default(),
        )
        .unwrap();
    operation.settle(SettleReason::Deadline, Some(1_700_000_002.0));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].0.as_deref(), Some("initiated"));
    assert_eq!(seen[0].1, op_id);
    assert_eq!(seen[1].0, None);
    assert_eq!(seen[1].1, op_id);
}

#[test]
fn detached_operation_has_no_emitter_by_default() {
    let operation = detached_operation(two("connector"));
    assert!(!operation.wake_is_set());
    operation
        .transition(
            "gmail",
            TargetState::Skipped,
            Actor::User,
            TransitionOptions::default(),
        )
        .unwrap();
    assert!(operation.wake_is_set());
    assert!(!operation.settle_if_all_resolved());
    operation
        .transition(
            "notion",
            TargetState::Skipped,
            Actor::User,
            TransitionOptions::default(),
        )
        .unwrap();
    assert!(operation.settle_if_all_resolved());
}

#[test]
fn waiter_wakes_on_transition() {
    let operation = ConnectionOperation::new(two("connector"));
    operation.wake_clear();
    assert!(!operation.wait_wake_timeout(Duration::from_millis(10)));
    operation
        .transition(
            "gmail",
            TargetState::Skipped,
            Actor::User,
            TransitionOptions::default(),
        )
        .unwrap();
    assert!(operation.wait_wake_timeout(Duration::from_millis(10)));
}

#[test]
fn state_actor_and_reason_round_trip_the_wire_values() {
    assert_eq!(TargetState::NotConnected.as_str(), "not_connected");
    assert_eq!("failed".parse::<TargetState>().unwrap(), TargetState::Failed);
    assert_eq!("backend_watcher".parse::<Actor>().unwrap(), Actor::BackendWatcher);
    assert_eq!("continue".parse::<SettleReason>().unwrap(), SettleReason::Continue);
    assert!("bogus".parse::<TargetState>().is_err());
    assert!("bogus".parse::<Actor>().is_err());
    assert!("bogus".parse::<SettleReason>().is_err());
    assert_eq!(format!("{}", Actor::Clock), "clock");
    assert_eq!(format!("{}", SettleReason::Deadline), "deadline");
}
