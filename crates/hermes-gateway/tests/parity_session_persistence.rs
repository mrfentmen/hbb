//! Parity tests for `gateway/session_persistence.py` @ a6d60ed.
//!
//! Upstream: `tests/gateway/test_session_db_recovery.py`,
//! `test_sessiondb_loop_guard.py`, `test_hosted_mux_runtime.py`. Executable
//! check deferred to CI (RULES §0.1).

use std::collections::HashSet;

use hermes_gateway::session_persistence::{
    apply_to_held_row, chat_labels_meta_key, fails_only_on_platform, is_live_system_guard,
    routing_data, sessions_json_data, stale_entry_verdict, strip_retired_mirror, with_platform,
    PersistDecision, RoutingState, StaleVerdict,
};
use serde_json::{json, Map, Value};

fn row(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

#[test]
fn held_row_substitution_restores_the_original_platform() {
    let original = row(json!({
        "session_id": "s1",
        "platform": "mobile",
        "origin": {"platform": "mobile", "chat_id": "c1"}
    }));
    let stand_in = with_platform(&original, "local");
    assert_eq!(stand_in["platform"], json!("local"));
    assert_eq!(stand_in["origin"]["platform"], json!("local"));
    assert_eq!(stand_in["session_id"], json!("s1"));

    assert!(fails_only_on_platform(
        &original,
        |platform| platform == Some("mobile"),
        |data| data["origin"]["chat_id"] == json!("c1")
    ));
    assert!(!fails_only_on_platform(
        &original,
        |platform| platform == Some("mobile"),
        |_data| false
    ));

    let unchanged = apply_to_held_row(&original, |_entry| false);
    assert_eq!(unchanged, None);
    let changed = apply_to_held_row(&original, |entry| {
        entry.insert("session_id".to_owned(), json!("s2"));
        true
    })
    .unwrap();
    assert_eq!(changed["session_id"], json!("s2"));
    assert_eq!(changed["origin"]["platform"], json!("mobile"));
}

#[test]
fn routing_index_helpers_keep_the_durable_order() {
    assert!(is_live_system_guard("live-system guard tripped"));
    assert!(!is_live_system_guard("ordinary sqlite error"));
    assert_eq!(
        chat_labels_meta_key("telegram", Some("ws1"), "chat1"),
        "gateway_chat_labels:telegram:ws1:chat1"
    );

    let held = row(json!({"k1": {"session_id": "held"}}));
    let live = row(json!({"k1": {"session_id": "live"}, "k2": {"session_id": "other"}}));
    let merged = routing_data(&held, &live);
    assert_eq!(merged["k1"]["session_id"], json!("live"));
    assert_eq!(merged["k2"]["session_id"], json!("other"));

    let mut state = RoutingState {
        held: row(json!({"held-key": {"session_id": "s1"}})),
        live: row(json!({"live-key": {"session_id": "s1"}})),
        ..Default::default()
    };
    let targets = HashSet::from(["s1".to_owned()]);
    assert_eq!(
        state.route_keys_for_sessions(&targets),
        vec!["live-key".to_owned(), "held-key".to_owned()]
    );
    state.drop_routes(&["live-key".to_owned(), "held-key".to_owned()]);
    assert!(state.live.is_empty() && state.held.is_empty());
    assert_eq!(state.next_generation(), 1);
    assert_eq!(state.next_generation(), 2);
}

#[test]
fn persist_decision_fences_stale_writes_and_folds_faster_upserts() {
    let mut state = RoutingState {
        persisted_generation: 5,
        ..Default::default()
    };
    let data = row(json!({"k": {"session_id": "s1"}}));
    assert_eq!(
        state.persist_decision(data.clone(), 5, true, &HashSet::new()),
        PersistDecision::Skipped
    );

    state.fast_persisted.insert(
        "fast".to_owned(),
        (7, r#"{"session_id":"s7"}"#.to_owned()),
    );
    state.fast_persisted.insert(
        "old-fast".to_owned(),
        (3, r#"{"session_id":"s3"}"#.to_owned()),
    );
    let retired = HashSet::from(["k".to_owned()]);
    let decision = state.persist_decision(data, 6, true, &retired);
    let PersistDecision::Persist {
        data,
        write_mirror,
    } = decision
    else {
        panic!("generation 6 must persist");
    };
    assert!(!write_mirror, "state.db committed and mirror writing is off");
    assert!(!data.contains_key("k"), "retired route must be dropped");
    assert_eq!(data["fast"]["session_id"], json!("s7"));
    assert!(!data.contains_key("old-fast"));
    assert_eq!(state.persisted_generation, 6);
    assert!(state.fast_persisted.contains_key("fast"));
    assert!(!state.fast_persisted.contains_key("old-fast"));

    let mirror = sessions_json_data(&data);
    assert_eq!(
        mirror["_README"],
        Value::String(hermes_gateway::session_persistence::SESSIONS_JSON_README.to_owned())
    );
}

#[test]
fn mirror_strip_and_stale_verdicts_match_upstream() {
    let mirror = row(json!({
        "_README": "old",
        "live": {"session_id": "s1"},
        "retired": {"session_id": "s2"},
        "malformed": {"session_id": 7}
    }));
    let targets = HashSet::from(["s2".to_owned()]);
    let kept = strip_retired_mirror(&mirror, Some(&targets), |_key, sid| sid == "s2");
    assert!(kept.contains_key("_README"));
    assert!(kept.contains_key("live"));
    assert!(!kept.contains_key("retired"));
    assert!(kept.contains_key("malformed"));

    assert_eq!(
        stale_entry_verdict("s1", None, None),
        StaleVerdict::Prune
    );
    assert_eq!(
        stale_entry_verdict("s1", Some("s1"), None),
        StaleVerdict::Keep
    );
    assert_eq!(
        stale_entry_verdict("s1", Some("s2"), None),
        StaleVerdict::Repoint("s2".to_owned())
    );
    assert_eq!(
        stale_entry_verdict("s1", None, Some("s3")),
        StaleVerdict::Repoint("s3".to_owned())
    );
    assert_eq!(
        stale_entry_verdict("s1", None, Some("s1")),
        StaleVerdict::Keep
    );
}
