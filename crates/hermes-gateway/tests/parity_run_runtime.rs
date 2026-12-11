//! Parity tests for `gateway/run_runtime.py` @ a6d60ed.
//!
//! Cases come from the pinned upstream tests: `test_session_authorities_multiplex.py`
//! (reserved homes, descriptor served set, parking), `test_runtime_bootstrap_lifecycle.py`
//! (ready/drain transitions, inbound stop order), `test_run_runtime_hot_serve_cleanup.py`
//! (stop settle bounds), `test_startup_recovery_parks_profile.py` and
//! `test_hosted_mux_runtime.py` (native recovery bindings), plus the ownership
//! guard and turn-marker rules in the module itself. No runner, provider,
//! database or socket is used: every input is a frozen value the real handler
//! reads. Executable check deferred to CI (RULES §0.1).

use hermes_gateway::run_runtime::{
    authority_tasks, clearable_turn_markers, egress_prime_targets, inbound_stop_targets,
    mark_draining, mark_ready, native_recovery_bindings, new_descriptor, park_profile,
    profile_parked, publish_served_set, release_profile_home, reserve_profile_home,
    reserved_profile_homes, settle_wait_seconds, stop_authority_turns, stop_managed_turns,
    stop_managed_worker, stop_spawning_managed, store_open_failure, unpark_profile,
    withdraw_profile_home, Adapter, AgentState, AuthorityState, LiveSession, ManagedWorker,
    ProfileHome, ReadinessRefusal, RecoveryOrigin, RecoverySession, RuntimeConfig, ServedProfile,
    SessionMarker, TicketStore, AUTHORITY_RETAINED, INBOUND_STOP_SECONDS, PARK_REASON_MAX_CHARS,
    READY_CAPABILITIES, RESTART_WAIT_REASON, RUNTIME_PROTOCOL, STOP_TAIL_RESERVE_SECONDS,
    TURN_SETTLE_SECONDS,
};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

fn home(path: &str) -> PathBuf {
    PathBuf::from(path)
}

#[test]
fn reserved_homes_put_launch_first_and_dedupe_secondaries() {
    let config = RuntimeConfig {
        multiplex_profiles: true,
        primary_profile_name: Some("launch".to_owned()),
        reserved_homes: Some(vec![
            ProfileHome {
                name: "alpha".to_owned(),
                home: home("/srv/profiles/alpha"),
            },
            ProfileHome {
                name: "same".to_owned(),
                home: home("/srv/profiles/./alpha"),
            },
            ProfileHome {
                name: "launch-again".to_owned(),
                home: home("/srv/./launch"),
            },
            ProfileHome {
                name: "beta".to_owned(),
                home: home("/srv/profiles/beta/.."),
            },
        ]),
    };
    let homes = reserved_profile_homes(&home("/srv/launch"), &config);
    assert_eq!(homes.len(), 3);
    assert_eq!(homes[0].name, "launch");
    assert_eq!(homes[0].home, home("/srv/launch"));
    assert_eq!(homes[1].name, "alpha");
    assert_eq!(homes[2].name, "beta");
    assert_eq!(homes[2].home, home("/srv/profiles"));
}

#[test]
fn without_multiplex_only_the_launch_home_is_reserved() {
    let config = RuntimeConfig {
        multiplex_profiles: false,
        reserved_homes: Some(vec![ProfileHome {
            name: "alpha".to_owned(),
            home: home("/srv/alpha"),
        }]),
        ..Default::default()
    };
    let homes = reserved_profile_homes(&home("/srv/main"), &config);
    assert_eq!(homes.len(), 1);
    assert_eq!(homes[0].name, "default");
    assert_eq!(homes[0].home, home("/srv/main"));
}

#[test]
fn descriptor_ready_and_drain_follow_the_bootstrap_edges() {
    let mut descriptor = new_descriptor("abc123");
    assert_eq!(descriptor.instance_id, "abc123");
    assert_eq!(descriptor.runtime_protocol, RUNTIME_PROTOCOL);
    assert_eq!(descriptor.state, "starting");
    assert!(descriptor.capabilities.is_empty());

    assert_eq!(
        mark_ready(&mut descriptor, true, true, false),
        Err(ReadinessRefusal::ApiTaskDone)
    );
    assert_eq!(
        mark_ready(&mut descriptor, false, false, false),
        Err(ReadinessRefusal::NotRunning)
    );
    assert_eq!(
        mark_ready(&mut descriptor, false, true, true),
        Err(ReadinessRefusal::Draining)
    );
    assert_eq!(descriptor.state, "starting");

    assert_eq!(mark_ready(&mut descriptor, false, true, false), Ok(()));
    assert_eq!(descriptor.state, "ready");
    assert_eq!(descriptor.capabilities.len(), READY_CAPABILITIES.len());
    for capability in READY_CAPABILITIES {
        assert!(descriptor
            .capabilities
            .iter()
            .any(|item| item == capability));
    }

    descriptor.drain_reason = Some(RESTART_WAIT_REASON.to_owned());
    mark_draining(&mut descriptor);
    assert_eq!(descriptor.state, "draining");
    assert!(descriptor.capabilities.is_empty());
    assert_eq!(descriptor.drain_reason, None);
}

#[test]
fn settle_leaves_the_stop_tail_reserve_untouched() {
    assert_eq!(settle_wait_seconds(None), TURN_SETTLE_SECONDS);
    assert_eq!(settle_wait_seconds(Some(5.0)), 0.0);
    assert_eq!(settle_wait_seconds(Some(60.0)), TURN_SETTLE_SECONDS);
    assert_eq!(settle_wait_seconds(Some(20.0)), 10.0);
    assert_eq!(STOP_TAIL_RESERVE_SECONDS, 10.0);
}

#[test]
fn parked_profile_reasons_are_bounded_and_temporary() {
    let mut descriptor = new_descriptor("id");
    let long = "x".repeat(PARK_REASON_MAX_CHARS + 50);
    park_profile(&mut descriptor, "alpha", &long);
    assert!(profile_parked(&descriptor, "alpha"));
    assert_eq!(
        descriptor.parked_profiles["alpha"].chars().count(),
        PARK_REASON_MAX_CHARS
    );
    assert!(!profile_parked(&descriptor, ""));
    assert!(!profile_parked(&descriptor, "beta"));
    assert!(unpark_profile(&mut descriptor, "alpha"));
    assert!(!unpark_profile(&mut descriptor, "alpha"));
    assert!(!profile_parked(&descriptor, "alpha"));
}

#[test]
fn served_set_updates_descriptor_and_tickets_together() {
    let mut descriptor = new_descriptor("id");
    let mut tickets = TicketStore::new("id");
    let served = vec![
        ServedProfile {
            profile_id: "/srv/main".to_owned(),
            home: "/srv/main".to_owned(),
        },
        ServedProfile {
            profile_id: "/srv/alpha".to_owned(),
            home: "/srv/alpha".to_owned(),
        },
    ];
    publish_served_set(&mut descriptor, &mut tickets, served);
    assert_eq!(descriptor.served_profiles.len(), 2);
    assert!(tickets.profile_ids.contains("/srv/alpha"));
    assert!(!tickets.revoked);
    tickets.revoke();
    assert!(tickets.revoked);
}

#[test]
fn store_failure_names_the_recorded_error_not_ownership_mismatch() {
    assert_eq!(
        store_open_failure(&home("/srv/alpha"), &[]),
        "/srv/alpha/state.db is unavailable (its last open failed; retry pending)"
    );
    assert_eq!(
        store_open_failure(
            &home("/srv/alpha"),
            &["".to_owned(), "migration failed".to_owned()]
        ),
        "/srv/alpha/state.db did not open: migration failed"
    );
}

#[test]
fn reservation_grows_and_shrinks_only_the_named_home() {
    let frozen = RuntimeConfig {
        reserved_homes: None,
        ..Default::default()
    };
    assert_eq!(reserve_profile_home(None, "alpha", &home("/srv/a")), None);
    assert_eq!(withdraw_profile_home(None, &home("/srv/a")), None);
    assert_eq!(frozen.reserved_homes, None);

    let boot = vec![ProfileHome {
        name: "default".to_owned(),
        home: home("/srv/main"),
    }];
    let duplicate = reserve_profile_home(Some(&boot), "again", &home("/srv/./main"));
    assert!(duplicate.as_ref().is_some_and(|homes| homes.len() == 1));
    let grown = reserve_profile_home(Some(&boot), "alpha", &home("/srv/alpha"));
    assert!(grown.as_ref().is_some_and(|homes| homes.len() == 2));
    let shrunk = withdraw_profile_home(grown.as_deref(), &home("/srv/./alpha"));
    assert!(shrunk.as_ref().is_some_and(|homes| homes.len() == 1));
    assert_eq!(
        shrunk.as_ref().map(|homes| homes[0].name.as_str()),
        Some("default")
    );

    assert_eq!(release_profile_home(false), Ok(()));
    assert_eq!(release_profile_home(true), Err(AUTHORITY_RETAINED));
}

#[test]
fn authority_tasks_keeps_the_first_occurrence_of_each_task() {
    let tasks = authority_tasks(vec![
        "a".to_owned(),
        "b".to_owned(),
        "a".to_owned(),
        "c".to_owned(),
        "b".to_owned(),
    ]);
    assert_eq!(tasks, vec!["a", "b", "c"]);
}

#[test]
fn managed_worker_stop_skips_closed_and_already_signalled() {
    let mut worker = ManagedWorker {
        closed: false,
        stop_signalled: false,
        stop_cause: None,
    };
    assert_eq!(stop_managed_worker(&mut worker, Some("shutdown")), 1);
    assert_eq!(worker.stop_cause.as_deref(), Some("shutdown"));
    assert_eq!(stop_managed_worker(&mut worker, Some("restart")), 0);
    assert_eq!(worker.stop_cause.as_deref(), Some("shutdown"));
    worker.closed = true;
    assert_eq!(stop_managed_worker(&mut worker, None), 0);
}

#[test]
fn spawning_stop_latches_generation_and_reason() {
    let mut authority = AuthorityState {
        managed_spawning: HashMap::from([
            ("s1".to_owned(), 7),
            ("s2".to_owned(), 8),
            ("s3".to_owned(), 9),
        ]),
        managed_workers: HashMap::from([(
            "s3".to_owned(),
            ManagedWorker {
                closed: false,
                stop_signalled: false,
                stop_cause: None,
            },
        )]),
        ..Default::default()
    };
    authority.pending_stops.insert("s1".to_owned(), 6);
    assert_eq!(stop_spawning_managed(&mut authority, Some("shutdown")), 2);
    assert_eq!(authority.pending_stops["s1"], 7);
    assert_eq!(
        authority.pending_stop_causes["s1"],
        (7, "shutdown".to_owned())
    );
    assert_eq!(authority.pending_stops["s2"], 8);
    assert_eq!(
        authority.pending_stop_causes["s2"],
        (8, "shutdown".to_owned())
    );
    assert!(!authority.pending_stops.contains_key("s3"));
}

#[test]
fn stop_authority_turns_signals_each_turn_once() {
    let mut authority = AuthorityState {
        managed_workers: HashMap::from([(
            "m1".to_owned(),
            ManagedWorker {
                closed: false,
                stop_signalled: false,
                stop_cause: None,
            },
        )]),
        managed_spawning: HashMap::from([("s1".to_owned(), 1)]),
        ..Default::default()
    };
    let sessions = vec![
        LiveSession {
            session_id: "p1".to_owned(),
            route: "r1".to_owned(),
            generation: Some(2),
        },
        LiveSession {
            session_id: "a1".to_owned(),
            route: "r2".to_owned(),
            generation: Some(3),
        },
        LiveSession {
            session_id: "i1".to_owned(),
            route: "r3".to_owned(),
            generation: Some(4),
        },
        LiveSession {
            session_id: "none".to_owned(),
            route: "r4".to_owned(),
            generation: None,
        },
        LiveSession {
            session_id: "m1".to_owned(),
            route: "r5".to_owned(),
            generation: Some(5),
        },
    ];
    let running = HashMap::from([
        ("r2".to_owned(), AgentState::Pending),
        (
            "r3".to_owned(),
            AgentState::Managed(ManagedWorker {
                closed: false,
                stop_signalled: false,
                stop_cause: None,
            }),
        ),
    ]);
    assert_eq!(
        stop_authority_turns(&mut authority, &sessions, &running, true, Some("shutdown")),
        5
    );
    assert_eq!(authority.pending_stops["p1"], 2);
    assert_eq!(authority.pending_stops["a1"], 3);
    assert!(!authority.pending_stops.contains_key("i1"));
    assert!(authority.managed_workers["m1"].stop_signalled);
    assert_eq!(
        authority.managed_workers["m1"].stop_cause.as_deref(),
        Some("shutdown")
    );
    assert_eq!(
        stop_authority_turns(&mut authority, &[], &HashMap::new(), false, None),
        1
    );
}

#[test]
fn stop_managed_turns_sums_signals_across_authorities() {
    let mut authorities = vec![
        AuthorityState {
            managed_workers: HashMap::from([(
                "m1".to_owned(),
                ManagedWorker {
                    closed: false,
                    stop_signalled: false,
                    stop_cause: None,
                },
            )]),
            ..Default::default()
        },
        AuthorityState {
            managed_spawning: HashMap::from([("m2".to_owned(), 4)]),
            ..Default::default()
        },
    ];
    assert_eq!(stop_managed_turns(&mut authorities, Some("shutdown")), 2);
    assert_eq!(
        authorities[0].managed_workers["m1"].stop_cause.as_deref(),
        Some("shutdown")
    );
    assert_eq!(
        authorities[1].pending_stop_causes["m2"],
        (4, "shutdown".to_owned())
    );
}

#[test]
fn native_bindings_only_cover_pending_owners_with_restored_origins() {
    let sessions = vec![
        RecoverySession {
            session_id: "s1".to_owned(),
            owner: "o1".to_owned(),
            origin: Some(RecoveryOrigin {
                session_id: "s1".to_owned(),
                platform: "telegram".to_owned(),
                chat_id: "c1".to_owned(),
                user_id: "u1".to_owned(),
            }),
            adapter: Some(Adapter {
                name: "telegram".to_owned(),
                has_stop_inbound: true,
                prime_routing_cache: true,
            }),
        },
        RecoverySession {
            session_id: "s2".to_owned(),
            owner: "other".to_owned(),
            origin: Some(RecoveryOrigin {
                session_id: "s2".to_owned(),
                platform: "slack".to_owned(),
                chat_id: "c2".to_owned(),
                user_id: "u2".to_owned(),
            }),
            adapter: None,
        },
        RecoverySession {
            session_id: "s3".to_owned(),
            owner: "o1".to_owned(),
            origin: None,
            adapter: None,
        },
    ];
    let pending = BTreeSet::from(["o1".to_owned()]);
    let bindings = native_recovery_bindings(&sessions, &pending);
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].owner, "o1");
    assert_eq!(egress_prime_targets(&bindings), vec!["s1"]);
}

#[test]
fn inbound_stops_cover_both_groups_in_order() {
    let adapter = |name: &str, seam: bool| Adapter {
        name: name.to_owned(),
        has_stop_inbound: seam,
        prime_routing_cache: false,
    };
    let primary = vec![adapter("telegram", true), adapter("api", false)];
    let groups = vec![
        vec![adapter("discord", true)],
        vec![adapter("slack", true), adapter("webhook", false)],
    ];
    assert_eq!(
        inbound_stop_targets(&primary, &groups),
        vec!["telegram", "discord", "slack"]
    );
    assert_eq!(INBOUND_STOP_SECONDS, 10.0);
}

#[test]
fn only_unknown_owners_lose_their_turn_marker() {
    let sessions = vec![
        SessionMarker {
            session_id: "s1".to_owned(),
            session_key: "key1".to_owned(),
            active_turn_token: Some("tok1".to_owned()),
            admission_owner: "lost".to_owned(),
        },
        SessionMarker {
            session_id: "s2".to_owned(),
            session_key: "key2".to_owned(),
            active_turn_token: Some("tok2".to_owned()),
            admission_owner: "done".to_owned(),
        },
        SessionMarker {
            session_id: "s3".to_owned(),
            session_key: "key3".to_owned(),
            active_turn_token: None,
            admission_owner: "lost".to_owned(),
        },
    ];
    let unknown = BTreeSet::from(["lost".to_owned()]);
    assert_eq!(
        clearable_turn_markers(&sessions, &unknown),
        vec![("key1".to_owned(), "tok1".to_owned())]
    );
}
