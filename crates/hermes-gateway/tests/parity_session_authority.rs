//! Session authority parity (`gateway/session_authority.py` and
//! `tests/gateway/test_session_authority*.py` at a6d60ed).
//! Checks deferred to CI: agent sessions do not run project code.

use hermes_gateway::session_authority::{
    Admission, AdmissionStatus, AuthorityRefusal, ExecutionState, GateRefusal, LiveSession,
    RunningSlot, SessionActor, SessionAuthority, SessionRef, SessionSource,
};

const SID: &str = "s";
const ROUTE: &str = "route";

fn session_ref() -> SessionRef {
    SessionRef {
        profile_id: "p".to_owned(),
        session_id: SID.to_owned(),
    }
}

fn actor(subject: &str, capabilities: &[&str]) -> SessionActor {
    SessionActor {
        profile_id: "p".to_owned(),
        subject: subject.to_owned(),
        capabilities: capabilities.iter().map(|cap| (*cap).to_owned()).collect(),
    }
}

fn authority() -> SessionAuthority {
    let mut authority = SessionAuthority {
        profile_id: "p".to_owned(),
        instance_id: "instance".to_owned(),
        epoch: 7,
        ..Default::default()
    };
    authority.sessions.insert(
        SID.to_owned(),
        LiveSession {
            source: SessionSource::Messaging {
                route: ROUTE.to_owned(),
            },
            route: ROUTE.to_owned(),
            detached: false,
        },
    );
    authority.generations.insert(SID.to_owned(), 7);
    authority.execution_generation.insert(SID.to_owned(), 7);
    authority.executing.insert(SID.to_owned(), 7);
    authority.admissions.insert(
        SID.to_owned(),
        vec![Admission {
            admission_id: "a".to_owned(),
            seq: 1,
            status: AdmissionStatus::Started,
        }],
    );
    authority
}

fn next_generation(authority: &mut SessionAuthority, generation: i64) {
    authority.generations.insert(SID.to_owned(), generation);
    authority
        .execution_generation
        .insert(SID.to_owned(), generation);
    authority.executing.insert(SID.to_owned(), generation);
}

#[test]
fn a_stop_before_adoption_reaches_the_stale_agent_and_is_latched_for_the_new_one() {
    let mut authority = authority();
    authority
        .cached_agents
        .insert(ROUTE.to_owned(), "stale".to_owned());

    let stop = authority.interrupt(&session_ref(), 7).unwrap();
    assert_eq!(stop.interrupt_agent.as_deref(), Some("stale"));
    assert!(stop.delivered_stop);
    assert!(stop.latch_pending_stop);

    let adopted = authority.adopt_agent(SID, 7, "fresh".to_owned());
    assert!(
        adopted.interrupt,
        "the rebuilt agent must start interrupted"
    );
    assert!(!adopted.clear_interrupt);
    assert!(authority.pending_stops.is_empty());

    authority.settle_generation(SID, 7);
    assert!(authority.adopted.is_empty());

    next_generation(&mut authority, 8);
    let later = authority.adopt_agent(SID, 8, "fresh".to_owned());
    assert!(!later.interrupt, "the latch was the earlier generation's");
    assert!(!later.clear_interrupt);
}

#[test]
fn a_stop_for_a_returned_turn_never_cancels_the_next_one() {
    let mut authority = authority();
    authority
        .cached_agents
        .insert(ROUTE.to_owned(), "agent".to_owned());
    authority.executing.remove(SID);

    let late = authority.interrupt(&session_ref(), 7).unwrap();
    assert_eq!(late.interrupt_agent, None);
    assert!(!late.latch_pending_stop);
    assert!(!late.delivered_stop);

    next_generation(&mut authority, 8);
    let early = authority.interrupt(&session_ref(), 8).unwrap();
    assert_eq!(early.interrupt_agent.as_deref(), Some("agent"));
    assert!(early.latch_pending_stop, "no real running slot yet");
}

#[test]
fn a_stop_after_adoption_reaches_the_adopted_agent_after_cache_eviction() {
    let mut authority = authority();
    authority
        .adopted
        .insert(SID.to_owned(), (7, "fresh".to_owned()));

    let stop = authority.interrupt(&session_ref(), 7).unwrap();
    assert_eq!(stop.interrupt_agent.as_deref(), Some("fresh"));
    assert!(!stop.latch_pending_stop);

    authority.settle_generation(SID, 7);
    assert!(authority.adopted.is_empty());
}

#[test]
fn a_stop_delivered_to_an_earlier_agent_is_cleared_on_adoption() {
    let mut authority = authority();
    authority.delivered_stops.insert(SID.to_owned(), 6);

    let adopted = authority.adopt_agent(SID, 7, "fresh".to_owned());
    assert!(adopted.clear_interrupt);
    assert!(!adopted.interrupt);
}

#[test]
fn steers_only_reach_the_generation_that_latched_them() {
    let mut authority = authority();
    authority.pending_steers.insert(
        SID.to_owned(),
        (7, vec!["first".to_owned(), "second".to_owned()]),
    );

    let adopted = authority.adopt_agent(SID, 7, "fresh".to_owned());
    assert_eq!(
        adopted.steers,
        vec!["first".to_owned(), "second".to_owned()]
    );

    authority
        .pending_steers
        .insert(SID.to_owned(), (7, vec!["wrong-generation".to_owned()]));
    let later = authority.adopt_agent(SID, 8, "fresh".to_owned());
    assert!(later.steers.is_empty());
}

#[test]
fn authorize_checks_identity_capabilities_and_live_presence() {
    let authority = authority();
    let allowed = actor("u", &["session:control"]);
    assert!(authority
        .authorize(&allowed, &session_ref(), "session:control")
        .is_ok());

    let mut wrong_profile = allowed.clone();
    wrong_profile.profile_id = "other".to_owned();
    assert_eq!(
        authority.authorize(&wrong_profile, &session_ref(), "session:control"),
        Err(AuthorityRefusal::ProfileMismatch)
    );

    let no_capability = actor("u", &[]);
    assert_eq!(
        authority.authorize(&no_capability, &session_ref(), "session:control"),
        Err(AuthorityRefusal::PermissionDenied)
    );

    let missing = SessionRef {
        profile_id: "p".to_owned(),
        session_id: "gone".to_owned(),
    };
    assert_eq!(
        authority.authorize(&allowed, &missing, "session:control"),
        Err(AuthorityRefusal::NotFound)
    );
}

#[test]
fn a_local_session_only_admits_its_owner_or_an_operator() {
    let mut authority = authority();
    if let Some(live) = authority.sessions.get_mut(SID) {
        live.source = SessionSource::Local {
            user_id: "owner".to_owned(),
        };
    }
    let stranger = actor("stranger", &["session:read"]);
    assert_eq!(
        authority.authorize(&stranger, &session_ref(), "session:read"),
        Err(AuthorityRefusal::PermissionDenied)
    );
    let operator = actor("stranger", &["session:read", "session:operator"]);
    assert!(authority
        .authorize(&operator, &session_ref(), "session:read")
        .is_ok());
}

#[test]
fn a_draining_or_retired_authority_refuses_admission() {
    let mut authority = authority();
    assert!(authority.gate_refusal().is_none());
    authority.retiring = true;
    assert_eq!(
        authority.gate_refusal(),
        Some(GateRefusal(AuthorityRefusal::RuntimeDraining))
    );

    let allowed = actor("u", &["session:control"]);
    assert_eq!(
        authority.authorize(&allowed, &session_ref(), "session:control"),
        Err(AuthorityRefusal::RuntimeDraining)
    );

    authority.retiring = false;
    authority.retired = true;
    assert_eq!(
        authority.authorize(&allowed, &session_ref(), "session:control"),
        Err(AuthorityRefusal::RuntimeRetired)
    );
}

#[test]
fn handle_state_and_approval_fences_follow_pending_rows() {
    let mut authority = authority();
    let handle = authority.handle(&session_ref()).unwrap();
    assert_eq!(handle.execution_state, ExecutionState::Running);
    assert_eq!(handle.execution_generation, 7);
    assert!(authority
        .check_approval_generation(&session_ref(), 7)
        .is_ok());
    assert_eq!(
        authority.check_approval_generation(&session_ref(), 8),
        Err(AuthorityRefusal::StaleGeneration)
    );

    authority.admissions.get_mut(SID).unwrap()[0].status = AdmissionStatus::Unknown;
    assert_eq!(
        authority.handle(&session_ref()).unwrap().execution_state,
        ExecutionState::Unknown
    );
    assert_eq!(
        authority.check_approval_generation(&session_ref(), 7),
        Err(AuthorityRefusal::StaleGeneration)
    );

    authority.admissions.get_mut(SID).unwrap().clear();
    assert_eq!(
        authority.handle(&session_ref()).unwrap().execution_state,
        ExecutionState::Idle
    );
}

#[test]
fn a_stale_generation_stop_is_refused() {
    let mut authority = authority();
    assert_eq!(
        authority.interrupt(&session_ref(), 8),
        Err(AuthorityRefusal::StaleGeneration)
    );
    let decision = authority.interrupt(&session_ref(), 7).unwrap();
    assert_eq!(decision.interrupt_agent, None);
    assert!(decision.latch_pending_stop);
}

#[test]
fn a_worker_callback_matches_only_the_executing_generation() {
    let authority = authority();
    assert!(authority.publish_execution(SID, 7));
    assert!(!authority.publish_execution(SID, 6));
    assert!(!authority.publish_execution("gone", 7));
}

#[test]
fn naming_a_lane_detaches_other_views_and_moves_the_named_one() {
    let mut authority = authority();
    authority.sessions.insert(
        "other".to_owned(),
        LiveSession {
            source: SessionSource::Messaging {
                route: "next-route".to_owned(),
            },
            route: "next-route".to_owned(),
            detached: false,
        },
    );
    authority.name_lane(
        "next-route",
        SID,
        SessionSource::Messaging {
            route: "next-route".to_owned(),
        },
    );

    assert!(authority.sessions["other"].detached);
    assert_eq!(authority.sessions[SID].route, "next-route");
    assert_eq!(authority.sessions["other"].route, "next-route");
}

#[test]
fn admission_identity_follows_the_compression_lineage() {
    let mut authority = authority();
    authority
        .lineage
        .insert("branch".to_owned(), SID.to_owned());
    authority.lineage.insert(SID.to_owned(), "root".to_owned());

    assert_eq!(authority.logical_owner("branch"), "root");
    assert_eq!(authority.logical_owner("unknown"), "unknown");
    assert_eq!(authority.physical_target(SID), "branch");
}

#[test]
fn a_pending_sentinel_is_not_a_turns_own_agent() {
    let mut authority = authority();
    authority
        .running
        .insert(ROUTE.to_owned(), RunningSlot::Pending);
    let decision = authority.interrupt(&session_ref(), 7).unwrap();
    assert_eq!(decision.interrupt_agent, None);
    assert!(decision.latch_pending_stop);
}
