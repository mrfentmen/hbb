//! Parity tests for `gateway/run_loop_acceptance.py` @ a6d60ed, derived from
//! `tests/gateway/test_loop_queued_turn.py::test_a_stopped_or_replaced_loop_drops_its_unstarted_tick_turn`
//! and the identity shapes in `gateway/session_automation.py::route_wake_identity`.

use std::sync::Mutex;

use serde_json::{json, Map, Value};

use hermes_gateway::run_loop_acceptance::{
    claim_of_identity, loop_tick_id, loop_tick_is_current, LoopTickEvent, LOOP_TICK_METADATA,
};

const KEY: &str = "agent:main:telegram:dm:1";

fn identity(token: &str) -> String {
    json!(["loop-tick", KEY, token]).to_string()
}

fn admitted(token: &str) -> LoopTickEvent {
    LoopTickEvent {
        message_id: Some(identity(token)),
        metadata: Map::new(),
    }
}

fn metadata(value: Value) -> Map<String, Value> {
    value
        .as_object()
        .expect("test metadata is an object")
        .clone()
}

#[test]
fn only_a_well_formed_loop_tick_identity_claims_a_token() {
    assert_eq!(
        claim_of_identity(Some(&identity("tok-1"))),
        Some("tok-1".to_owned())
    );
    assert_eq!(
        claim_of_identity(Some(r#"["loop-tick", "route", "tok-2"]"#)),
        Some("tok-2".to_owned())
    );
    assert_eq!(
        claim_of_identity(Some(r#"["loop-tick","route",""]"#)),
        Some(String::new())
    );

    for invalid in [
        None,
        Some("human-1"),
        Some(r#"["cron","job","1"]"#),
        Some(r#"["loop-tick-extra","route","tok"]"#),
        Some(r#"["loop-tick""#),
        Some(r#"["loop-tick",]"#),
        Some(r#"["loop-tick","route"]"#),
        Some(r#"["loop-tick","route",1]"#),
        Some(r#"["loop-tick","route","tok","extra"]"#),
    ] {
        assert_eq!(claim_of_identity(invalid), None, "{invalid:?}");
    }
}

#[test]
fn adapter_metadata_wins_but_empty_metadata_falls_back_to_the_identity() {
    let mut event = admitted("queued");
    event
        .metadata
        .insert(LOOP_TICK_METADATA.to_owned(), json!("meta"));
    assert_eq!(loop_tick_id(&event), Some("meta".to_owned()));

    event
        .metadata
        .insert(LOOP_TICK_METADATA.to_owned(), json!(""));
    assert_eq!(loop_tick_id(&event), Some("queued".to_owned()));

    event
        .metadata
        .insert(LOOP_TICK_METADATA.to_owned(), json!(7));
    assert_eq!(loop_tick_id(&event), Some("queued".to_owned()));

    let adapter = LoopTickEvent {
        message_id: None,
        metadata: metadata(json!({ "loop_tick_id": "meta-only" })),
    };
    assert_eq!(loop_tick_id(&adapter), Some("meta-only".to_owned()));

    let human = LoopTickEvent {
        message_id: Some("human-1".to_owned()),
        metadata: Map::new(),
    };
    assert_eq!(loop_tick_id(&human), None);
}

#[test]
fn a_human_turn_never_asks_about_ownership() {
    let calls = Mutex::new(Vec::new());
    let human = LoopTickEvent {
        message_id: Some("human-1".to_owned()),
        metadata: Map::new(),
    };

    assert!(loop_tick_is_current(
        |sid, tick| {
            calls
                .lock()
                .unwrap()
                .push((sid.to_owned(), tick.to_owned()));
            false
        },
        &human,
        "sid-main"
    ));
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn a_dropped_claim_turn_is_refused_in_every_session_scope() {
    let calls = Mutex::new(Vec::new());
    let mut event = admitted("tok-stopped");
    event
        .metadata
        .insert("gateway_session_id".to_owned(), json!("sid-gw"));

    assert!(!loop_tick_is_current(
        |sid, tick| {
            calls
                .lock()
                .unwrap()
                .push((sid.to_owned(), tick.to_owned()));
            false
        },
        &event,
        "sid-main"
    ));
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            ("sid-main".to_owned(), "tok-stopped".to_owned()),
            ("sid-gw".to_owned(), "tok-stopped".to_owned()),
        ]
    );

    event.metadata.remove("gateway_session_id");
    calls.lock().unwrap().clear();
    assert!(!loop_tick_is_current(
        |sid, tick| {
            calls
                .lock()
                .unwrap()
                .push((sid.to_owned(), tick.to_owned()));
            false
        },
        &event,
        "sid-main"
    ));
    assert_eq!(
        *calls.lock().unwrap(),
        vec![("sid-main".to_owned(), "tok-stopped".to_owned())]
    );
}

#[test]
fn ownership_in_any_scope_admits_the_tick_and_stops_the_scan() {
    let calls = Mutex::new(Vec::new());
    let mut event = admitted("tok-live");
    event
        .metadata
        .insert("gateway_session_id".to_owned(), json!("sid-gw"));

    assert!(loop_tick_is_current(
        |sid, tick| {
            calls
                .lock()
                .unwrap()
                .push((sid.to_owned(), tick.to_owned()));
            sid == "sid-gw" && tick == "tok-live"
        },
        &event,
        "sid-main"
    ));
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            ("sid-main".to_owned(), "tok-live".to_owned()),
            ("sid-gw".to_owned(), "tok-live".to_owned()),
        ]
    );

    calls.lock().unwrap().clear();
    assert!(loop_tick_is_current(
        |sid, _tick| {
            calls.lock().unwrap().push((sid.to_owned(), String::new()));
            true
        },
        &event,
        "sid-main"
    ));
    assert_eq!(calls.lock().unwrap().len(), 1);
}

#[test]
fn duplicate_and_unusable_gateway_scopes_are_not_checked_twice() {
    let event = admitted("tok");
    for gateway_session_id in [json!("sid-main"), json!(""), json!(7)] {
        let calls = Mutex::new(Vec::new());
        let mut event = event.clone();
        event
            .metadata
            .insert("gateway_session_id".to_owned(), gateway_session_id);

        assert!(!loop_tick_is_current(
            |sid, _tick| {
                calls.lock().unwrap().push(sid.to_owned());
                false
            },
            &event,
            "sid-main"
        ));
        assert_eq!(*calls.lock().unwrap(), vec!["sid-main".to_owned()]);
    }
}

#[test]
fn adapter_path_ticks_check_the_gateway_session_scope() {
    let calls = Mutex::new(Vec::new());
    let event = LoopTickEvent {
        message_id: None,
        metadata: metadata(json!({
            "loop_tick_id": "tok-adapter",
            "gateway_session_id": "sid-gw",
        })),
    };

    assert!(loop_tick_is_current(
        |sid, tick| {
            calls
                .lock()
                .unwrap()
                .push((sid.to_owned(), tick.to_owned()));
            sid == "sid-gw"
        },
        &event,
        "sid-main"
    ));
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            ("sid-main".to_owned(), "tok-adapter".to_owned()),
            ("sid-gw".to_owned(), "tok-adapter".to_owned()),
        ]
    );
}
