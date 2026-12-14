//! Parity oracles for `approval/gateway_wait.py` @ a6d60ed, mirroring
//! `tests/approval/test_approval_gateway_wait_coalesce_race.py`,
//! `test_approval_gateway_wait_identity.py` and
//! `test_approval_gateway_wait_late_choice.py`.
//! Evidence tier: unit (threads + in-process queues; no gateway, no config
//! crate — timeout/authority/owner/surface are thread-local seams defaulting
//! to the upstream fail-open values).

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

use hermes_tools::gateway_wait::{
    ApprovalEntry, ApprovalInput, Authority, GatewayDecision, PollState,
    await_coalesced_leader, await_gateway_decision, cancel_cause, canonical_approval_choice,
    clear_batch_logs_for_test, clear_hook_log_for_test, clear_session,
    find_entry_for_test, gateway_approval_surface, get_approval_timeout, hook_calls,
    hook_choice, identity_digest, poll_event, prepared_for_test, published_sessions_for_test,
    queue_len_for_test, queued_request_ids_for_test, register_gateway_settle,
    resolve_gateway_approval, same_answerers, set_approvers_only_for_test,
    set_authority_for_test, set_interrupted_for_test, set_interrupt_reason_for_test,
    set_owner_for_test, set_poll_override_for_test, set_preparing_terminal_for_test,
    set_surface_for_test, observe_gateway_settle, set_approval_timeout_for_test,
};

static SESSION_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn sess(prefix: &str) -> String {
    let n = SESSION_COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("gw-{prefix}-{n}")
}

fn approval_input() -> ApprovalInput {
    ApprovalInput::new(
        "rm -rf build",
        "d",
        "dangerous",
        vec!["dangerous".to_string()],
    )
}

fn clear_seams() {
    set_approval_timeout_for_test(None);
    set_authority_for_test(None);
    set_approvers_only_for_test(None);
    set_surface_for_test(None);
    set_owner_for_test(None);
    set_preparing_terminal_for_test(false);
    set_interrupt_reason_for_test(None);
    set_interrupted_for_test(None);
    set_poll_override_for_test(None);
}

fn wait_until(mut cond: impl FnMut() -> bool, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !cond() {
        if Instant::now() > deadline {
            panic!("timed out waiting for {what}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn coalesced_pre_hooks(session: &str) -> usize {
    hook_calls()
        .iter()
        .filter(|h| h.session_key == session && h.name == "pre_approval_request" && h.coalesced)
        .count()
}

// ── pure ─────────────────────────────────────────────────────────────────

#[test]
fn identity_digest_is_sha256_hex() {
    clear_seams();
    // SHA-256("") is a fixed vector.
    assert_eq!(
        identity_digest(""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    let a = identity_digest("deploy --token aaa");
    let b = identity_digest("deploy --token bbb");
    assert_eq!(a.len(), 64);
    assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(a, b);
    assert_eq!(a, identity_digest("deploy --token aaa"));
    clear_seams();
}

#[test]
fn same_answerers_matches_upstream() {
    clear_seams();
    let open = Authority {
        requester_id: "r1".to_string(),
        approvers: vec!["*".to_string()],
        approvers_only: None,
    };
    let open2 = Authority {
        requester_id: "r2".to_string(),
        approvers: vec!["*".to_string()],
        approvers_only: None,
    };
    // Default ("*", anyone admitted) adopts regardless of requester.
    assert!(same_answerers(&open, &open2));
    // approvers_only mismatch never adopts.
    let mut only = open.clone();
    only.approvers_only = Some(true);
    assert!(!same_answerers(&only, &open));
    assert!(!same_answerers(&open, &only));
    // Same requester + same list adopts.
    let named = Authority {
        requester_id: "r1".to_string(),
        approvers: vec!["alice".to_string()],
        approvers_only: None,
    };
    let named2 = named.clone();
    assert!(same_answerers(&named, &named2));
    // Another requester's deny must not answer this wait.
    let other = Authority {
        requester_id: "r2".to_string(),
        approvers: vec!["alice".to_string()],
        approvers_only: None,
    };
    assert!(!same_answerers(&named, &other));
    // Same requester but different approver list must not adopt.
    let different = Authority {
        requester_id: "r1".to_string(),
        approvers: vec!["bob".to_string()],
        approvers_only: None,
    };
    assert!(!same_answerers(&named, &different));
    clear_seams();
}

#[test]
fn hook_choice_matches_upstream() {
    clear_seams();
    assert_eq!(hook_choice(true, Some("session"), None), "session");
    assert_eq!(hook_choice(true, None, None), "timeout");
    assert_eq!(hook_choice(false, Some("session"), None), "timeout");
    assert_eq!(hook_choice(false, None, None), "timeout");
    assert_eq!(hook_choice(true, Some("session"), Some("torn down")), "cancelled");
    assert_eq!(hook_choice(false, None, Some("torn down")), "cancelled");
    clear_seams();
}

#[test]
fn cancel_cause_matches_upstream() {
    clear_seams();
    let session = sess("cancel-cause");
    clear_session(&session);
    let input = approval_input();
    set_approval_timeout_for_test(Some(60));
    let entry = ApprovalEntry::new(&session, &input, None);
    // Timeout never carries a cause.
    assert_eq!(cancel_cause(PollState::Timeout, &entry), None);
    // A real answer never carries a cause.
    *entry.result.lock().unwrap() = Some("session".to_string());
    assert_eq!(cancel_cause(PollState::Set, &entry), None);
    *entry.result.lock().unwrap() = None;
    // Withdrawn with no stamp reports the turn ending under the prompt.
    assert_eq!(
        cancel_cause(PollState::Set, &entry),
        Some("the turn ended before the prompt was answered".to_string())
    );
    *entry.cancelled.lock().unwrap() = Some("the session ended".to_string());
    assert_eq!(
        cancel_cause(PollState::Set, &entry),
        Some("the session ended".to_string())
    );
    // Interrupted reads the per-thread cause channel.
    set_interrupt_reason_for_test(Some(Some("delegation teardown".to_string())));
    assert_eq!(
        cancel_cause(PollState::Interrupted, &entry),
        Some("delegation teardown".to_string())
    );
    set_interrupt_reason_for_test(Some(None));
    assert_eq!(
        cancel_cause(PollState::Interrupted, &entry),
        Some("turn interrupted".to_string())
    );
    clear_session(&session);
    clear_seams();
}

#[test]
fn canonical_choice_folds_case_and_aliases() {
    clear_seams();
    assert_eq!(canonical_approval_choice("ONCE"), "once");
    assert_eq!(canonical_approval_choice("  Session  "), "session");
    assert_eq!(canonical_approval_choice("approve"), "once");
    assert_eq!(canonical_approval_choice("approved"), "once");
    assert_eq!(canonical_approval_choice("allow"), "once");
    assert_eq!(canonical_approval_choice("deny"), "deny");
    clear_seams();
}

#[test]
fn entry_defaults_match_upstream() {
    clear_seams();
    let session = sess("entry-defaults");
    clear_session(&session);
    set_approval_timeout_for_test(Some(60));
    let input = approval_input();
    let entry = ApprovalEntry::new(&session, &input, None);
    // Born deny-only; identity keys the executed command; request_id fresh.
    assert!(*entry.card_deny_only.lock().unwrap());
    assert_eq!(entry.identity, identity_digest("rm -rf build"));
    let data = entry.data.lock().unwrap();
    assert_eq!(data.timeout_s, 60);
    assert_eq!(data.request_id.len(), 32);
    assert!(data.request_id.chars().all(|c| c.is_ascii_hexdigit()));
    drop(data);
    assert!(entry.result.lock().unwrap().is_none());
    assert!(entry.reason.lock().unwrap().is_none());
    assert!(entry.cancelled.lock().unwrap().is_none());
    assert!(!*entry.expired.lock().unwrap());
    // An explicit identity overrides the displayed command.
    let entry2 = ApprovalEntry::new(&session, &input, Some("rm -rf build # real"));
    assert_eq!(entry2.identity, identity_digest("rm -rf build # real"));
    assert_ne!(entry.identity, entry2.identity);
    clear_session(&session);
    clear_seams();
}

// ── coalesce race ────────────────────────────────────────────────────────

#[test]
fn follower_adopts_the_leaders_timeout_instead_of_hanging() {
    clear_seams();
    let session = sess("coalesce-timeout");
    clear_session(&session);
    set_approval_timeout_for_test(Some(2));
    let input = approval_input();
    let input2 = input.clone();
    let s1 = session.clone();
    let s2 = session.clone();
    let leader = std::thread::spawn(move || {
        set_approval_timeout_for_test(Some(2));
        let d = await_gateway_decision(&s1, |_| Ok(()), &input, None, None);
        set_approval_timeout_for_test(None);
        d
    });
    // Wait for the leader's prompt, then start the follower.
    wait_until(|| queue_len_for_test(&session) == 1, "the leader's prompt");
    let follower = std::thread::spawn(move || {
        set_approval_timeout_for_test(Some(2));
        let d = await_gateway_decision(&s2, |_| Ok(()), &input2, None, None);
        set_approval_timeout_for_test(None);
        d
    });
    let leader_decision = leader.join().unwrap();
    follower.join().unwrap();
    // Both unresolved; the follower is marked coalesced; nothing left to /approve.
    assert_eq!(
        (leader_decision.resolved, leader_decision.choice, leader_decision.reason),
        (false, None, None)
    );
    let follows = coalesced_pre_hooks(&session);
    assert_eq!(follows, 1);
    let follower_hooks: Vec<_> = hook_calls()
        .into_iter()
        .filter(|h| {
            h.session_key == session && h.name == "post_approval_response" && h.coalesced
        })
        .collect();
    assert_eq!(follower_hooks.len(), 1);
    assert_eq!(follower_hooks[0].choice, "timeout");
    assert_eq!(queue_len_for_test(&session), 0);
    assert_eq!(resolve_gateway_approval(&session, "once", false, None, None), 0);
    clear_session(&session);
    clear_seams();
}

#[test]
fn follower_wakes_when_the_leaders_notify_fails() {
    clear_seams();
    let session = sess("coalesce-notify-fail");
    clear_session(&session);
    let input = approval_input();
    let input2 = input.clone();
    let s1 = session.clone();
    let s2 = session.clone();
    let leader = std::thread::spawn(move || {
        set_approval_timeout_for_test(Some(5));
        let sess_clone = s1.clone();
        let d = await_gateway_decision(
            &s1,
            |_| {
                // Wait until the follower is blocked on the leader's event,
                // then fail delivery.
                wait_until(
                    || coalesced_pre_hooks(&sess_clone) == 1,
                    "the follower waiting",
                );
                Err("platform send failed".to_string())
            },
            &input,
            None,
            None,
        );
        set_approval_timeout_for_test(None);
        d
    });
    wait_until(|| queue_len_for_test(&session) == 1, "the leader's prompt");
    let follower = std::thread::spawn(move || {
        set_approval_timeout_for_test(Some(5));
        let d = await_gateway_decision(&s2, |_| Ok(()), &input2, None, None);
        set_approval_timeout_for_test(None);
        d
    });
    let leader_decision = leader.join().unwrap();
    let follower_decision = follower.join().unwrap();
    assert!(leader_decision.notify_failed);
    assert!(!leader_decision.resolved);
    assert_eq!(leader_decision.choice, None);
    assert_eq!(leader_decision.cancelled.as_deref(), Some("the approval prompt could not be delivered"));
    assert!(!follower_decision.resolved);
    assert_eq!(follower_decision.choice, None);
    assert!(follower_decision.coalesced);
    assert!(follower_decision.cancelled.is_some());
    assert_eq!(queue_len_for_test(&session), 0);
    assert_eq!(resolve_gateway_approval(&session, "once", false, None, None), 0);
    clear_session(&session);
    clear_seams();
}

#[test]
fn identical_requests_racing_to_lead_send_one_prompt() {
    clear_seams();
    let session = sess("coalesce-race");
    clear_session(&session);
    let notified = Arc::new(AtomicUsize::new(0));
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let s = session.clone();
        let input = approval_input();
        let notified = notified.clone();
        let barrier = barrier.clone();
        handles.push(std::thread::spawn(move || {
            set_approval_timeout_for_test(Some(10));
            barrier.wait();
            let d = await_gateway_decision(
                &s,
                |_| {
                    notified.fetch_add(1, Ordering::SeqCst);
                    // Hold the prompt until the test resolves it.
                    Ok(())
                },
                &input,
                None,
                None,
            );
            set_approval_timeout_for_test(None);
            d
        }));
    }
    wait_until(
        || notified.load(Ordering::SeqCst) == 1 && coalesced_pre_hooks(&session) == 1,
        "one prompt and one follower",
    );
    assert_eq!(notified.load(Ordering::SeqCst), 1);
    assert_eq!(queue_len_for_test(&session), 1);
    assert_eq!(
        resolve_gateway_approval(&session, "session", true, None, None),
        1
    );
    let mut decisions: Vec<GatewayDecision> =
        handles.into_iter().map(|h| h.join().unwrap()).collect();
    decisions.sort_by_key(|d| d.coalesced);
    assert_eq!(decisions.len(), 2);
    assert_eq!(
        decisions
            .iter()
            .map(|d| (d.resolved, d.choice.clone(), d.coalesced))
            .collect::<Vec<_>>(),
        vec![
            (true, Some("session".to_string()), false),
            (true, Some("session".to_string()), true),
        ]
    );
    clear_session(&session);
    clear_seams();
}

#[test]
fn followers_released_by_once_share_one_fresh_prompt() {
    clear_seams();
    let session = sess("coalesce-once");
    clear_session(&session);
    let notified = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::new();
    for _ in 0..3 {
        let s = session.clone();
        let input = approval_input();
        let notified = notified.clone();
        handles.push(std::thread::spawn(move || {
            set_approval_timeout_for_test(Some(10));
            let d = await_gateway_decision(
                &s,
                |_| {
                    notified.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
                &input,
                None,
                None,
            );
            set_approval_timeout_for_test(None);
            d
        }));
    }
    wait_until(|| notified.load(Ordering::SeqCst) == 1, "the leader's prompt");
    wait_until(|| coalesced_pre_hooks(&session) == 2, "both followers waiting");
    assert_eq!(resolve_gateway_approval(&session, "once", false, None, None), 1);
    // Released followers re-prompt once and coalesce behind the first.
    wait_until(
        || notified.load(Ordering::SeqCst) == 2 && coalesced_pre_hooks(&session) == 3,
        "released followers re-prompted",
    );
    assert_eq!(notified.load(Ordering::SeqCst), 2);
    assert_eq!(queue_len_for_test(&session), 1);
    // Answer each remaining execution once.
    while handles.iter().any(|h| !h.is_finished()) {
        resolve_gateway_approval(&session, "once", true, None, None);
        std::thread::sleep(Duration::from_millis(20));
    }
    let decisions: Vec<GatewayDecision> =
        handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert!(decisions.iter().all(|d| d.choice.as_deref() == Some("once")));
    clear_session(&session);
    clear_seams();
}

// ── identity ─────────────────────────────────────────────────────────────

#[test]
fn commands_that_render_alike_each_get_their_own_prompt() {
    clear_seams();
    let session = sess("identity-distinct");
    clear_session(&session);
    let notified = Arc::new(AtomicUsize::new(0));
    let displayed = ApprovalInput::new("deploy --token ***", "d", "dangerous", vec!["dangerous".to_string()]);
    let s1 = session.clone();
    let s2 = session.clone();
    let n1 = notified.clone();
    let n2 = notified.clone();
    let t1 = std::thread::spawn(move || {
        set_approval_timeout_for_test(Some(10));
        let d = await_gateway_decision(&s1, |_| { n1.fetch_add(1, Ordering::SeqCst); Ok(()) }, &displayed, None, Some("deploy --token aaa"));
        set_approval_timeout_for_test(None);
        d
    });
    wait_until(|| notified.load(Ordering::SeqCst) == 1, "the first prompt");
    let displayed2 = ApprovalInput::new("deploy --token ***", "d", "dangerous", vec!["dangerous".to_string()]);
    let t2 = std::thread::spawn(move || {
        set_approval_timeout_for_test(Some(10));
        let d = await_gateway_decision(&s2, |_| { n2.fetch_add(1, Ordering::SeqCst); Ok(()) }, &displayed2, None, Some("deploy --token bbb"));
        set_approval_timeout_for_test(None);
        d
    });
    wait_until(
        || notified.load(Ordering::SeqCst) == 2 || coalesced_pre_hooks(&session) == 1,
        "the second request to settle",
    );
    let prompts = notified.load(Ordering::SeqCst);
    resolve_gateway_approval(&session, "session", true, None, None);
    let d1 = t1.join().unwrap();
    let d2 = t2.join().unwrap();
    assert_eq!(prompts, 2);
    assert!(!d1.coalesced && !d2.coalesced);
    clear_session(&session);
    clear_seams();
}

#[test]
fn the_same_executed_command_still_coalesces() {
    clear_seams();
    let session = sess("identity-same");
    clear_session(&session);
    let notified = Arc::new(AtomicUsize::new(0));
    let displayed = ApprovalInput::new("deploy --token ***", "d", "dangerous", vec!["dangerous".to_string()]);
    let s1 = session.clone();
    let s2 = session.clone();
    let n1 = notified.clone();
    let n2 = notified.clone();
    let t1 = std::thread::spawn(move || {
        set_approval_timeout_for_test(Some(10));
        let d = await_gateway_decision(&s1, |_| { n1.fetch_add(1, Ordering::SeqCst); Ok(()) }, &displayed, None, Some("deploy --token aaa"));
        set_approval_timeout_for_test(None);
        d
    });
    wait_until(|| notified.load(Ordering::SeqCst) == 1, "the first prompt");
    let displayed2 = ApprovalInput::new("deploy --token ***", "d", "dangerous", vec!["dangerous".to_string()]);
    let t2 = std::thread::spawn(move || {
        set_approval_timeout_for_test(Some(10));
        let d = await_gateway_decision(&s2, |_| { n2.fetch_add(1, Ordering::SeqCst); Ok(()) }, &displayed2, None, Some("deploy --token aaa"));
        set_approval_timeout_for_test(None);
        d
    });
    wait_until(
        || notified.load(Ordering::SeqCst) == 2 || coalesced_pre_hooks(&session) == 1,
        "the second request to settle",
    );
    let prompts = notified.load(Ordering::SeqCst);
    resolve_gateway_approval(&session, "session", true, None, None);
    let d1 = t1.join().unwrap();
    let d2 = t2.join().unwrap();
    assert_eq!(prompts, 1);
    let mut coalesced = [d1.coalesced, d2.coalesced];
    coalesced.sort_unstable();
    assert_eq!(coalesced, [false, true]);
    clear_session(&session);
    clear_seams();
}

// ── late choice ──────────────────────────────────────────────────────────

#[test]
fn choice_landing_after_the_deadline_check_is_resolved() {
    clear_seams();
    let session = sess("late-choice");
    clear_session(&session);
    clear_hook_log_for_test();
    set_approval_timeout_for_test(Some(60));
    let input = approval_input();
    let settle_reasons = Arc::new(Mutex::new(Vec::new()));
    let settle_reasons2 = settle_reasons.clone();
    set_poll_override_for_test(Some(Arc::new(move |_event, session_key, _| {
        let rid = queued_request_ids_for_test(session_key)[0].clone();
        assert!(register_gateway_settle(session_key, &rid, Arc::new(move |reason: &str| {
            settle_reasons2.lock().unwrap().push(reason.to_string());
        })));
        assert_eq!(resolve_gateway_approval(session_key, "once", false, None, None), 1);
        PollState::Timeout
    })));
    let decision = await_gateway_decision(&session, |_| Ok(()), &input, None, None);
    set_poll_override_for_test(None);
    assert_eq!(
        (decision.resolved, decision.choice, decision.reason),
        (true, Some("once".to_string()), None)
    );
    assert_eq!(*settle_reasons.lock().unwrap(), vec!["resolved".to_string()]);
    let posts: Vec<_> = hook_calls()
        .into_iter()
        .filter(|h| h.session_key == session && h.name == "post_approval_response" && !h.coalesced)
        .collect();
    assert!(posts.iter().any(|h| h.choice == "once"));
    assert_eq!(queue_len_for_test(&session), 0);
    clear_session(&session);
    clear_seams();
}

#[test]
fn plain_timeout_still_reports_unresolved() {
    clear_seams();
    let session = sess("plain-timeout");
    clear_session(&session);
    set_approval_timeout_for_test(Some(60));
    set_poll_override_for_test(Some(Arc::new(|_, _, _| PollState::Timeout)));
    let decision = await_gateway_decision(&session, |_| Ok(()), &approval_input(), None, None);
    set_poll_override_for_test(None);
    assert_eq!(
        (decision.resolved, decision.choice, decision.reason),
        (false, None, None)
    );
    assert_eq!(resolve_gateway_approval(&session, "once", false, None, None), 0);
    clear_session(&session);
    clear_seams();
}

#[test]
fn multiple_observers_and_settle_run_on_expiry() {
    clear_seams();
    let session = sess("expiry-hooks");
    clear_session(&session);
    set_approval_timeout_for_test(Some(60));
    set_poll_override_for_test(Some(Arc::new(|_, _, _| PollState::Timeout)));
    let outcomes = Arc::new(Mutex::new(Vec::new()));
    let o1 = outcomes.clone();
    let o2 = outcomes.clone();
    await_gateway_decision(
        &session,
        |data| {
            assert!(register_gateway_settle(
                &session,
                &data.request_id,
                Arc::new(move |reason: &str| o1.lock().unwrap().push(("notice", reason.to_string()))),
            ));
            assert!(observe_gateway_settle(
                &session,
                &data.request_id,
                Arc::new(move |reason: &str| o2.lock().unwrap().push(("card", reason.to_string()))),
            ));
            Ok(())
        },
        &approval_input(),
        None,
        None,
    );
    set_poll_override_for_test(None);
    let outcomes = outcomes.lock().unwrap().clone();
    assert_eq!(
        outcomes,
        vec![
            ("notice", "timeout".to_string()),
            ("card", "timeout".to_string()),
        ]
    );
    clear_session(&session);
    clear_seams();
}

#[test]
fn prompt_and_wait_use_same_profile_timeout_when_config_changes() {
    clear_seams();
    let session = sess("profile-timeout");
    clear_session(&session);
    set_approval_timeout_for_test(Some(3600));
    let seen_prompt = Arc::new(Mutex::new(Vec::new()));
    let seen_wait = Arc::new(Mutex::new(Vec::new()));
    let sp = seen_prompt.clone();
    let sw = seen_wait.clone();
    set_poll_override_for_test(Some(Arc::new(move |_, _, timeout| {
        sw.lock().unwrap().push(timeout.unwrap_or(0));
        PollState::Timeout
    })));
    let decision = await_gateway_decision(
        &session,
        |data| {
            sp.lock().unwrap().push(data.timeout_s);
            set_approval_timeout_for_test(Some(300));
            Ok(())
        },
        &approval_input(),
        None,
        None,
    );
    set_poll_override_for_test(None);
    assert!(!decision.resolved);
    assert_eq!(*seen_prompt.lock().unwrap(), vec![3600]);
    assert_eq!(*seen_wait.lock().unwrap(), vec![3600]);
    clear_session(&session);
    clear_seams();
}

#[test]
fn gateway_approval_captures_routed_profiles_timeout() {
    clear_seams();
    let session = sess("routed-timeout");
    clear_session(&session);
    let mut observed = Vec::new();
    for timeout in [300u64, 3600u64] {
        set_approval_timeout_for_test(Some(timeout));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        set_poll_override_for_test(Some(Arc::new(move |_, _, t| {
            seen2.lock().unwrap().push(t.unwrap_or(0));
            PollState::Timeout
        })));
        await_gateway_decision(
            &session,
            |data| {
                observed.push(data.timeout_s);
                Ok(())
            },
            &approval_input(),
            None,
            None,
        );
        observed.push(seen.lock().unwrap()[0]);
    }
    set_poll_override_for_test(None);
    assert_eq!(observed, vec![300, 300, 3600, 3600]);
    clear_session(&session);
    clear_seams();
}

#[test]
fn coalesced_follower_waits_the_leaders_captured_timeout() {
    clear_seams();
    let session = sess("follower-captured");
    clear_session(&session);
    set_approval_timeout_for_test(Some(3600));
    let leader = ApprovalEntry::new(&session, &approval_input(), None);
    // Leader entry already carries 3600; the live config moves to 300.
    set_approval_timeout_for_test(Some(300));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    set_poll_override_for_test(Some(Arc::new(move |_, _, timeout| {
        seen2.lock().unwrap().push(timeout.unwrap_or(0));
        PollState::Timeout
    })));
    let decision = await_coalesced_leader(&session, &leader, "rm -rf build");
    set_poll_override_for_test(None);
    let decision = decision.unwrap();
    assert!(!decision.resolved);
    assert_eq!(*seen.lock().unwrap(), vec![3600]);
    clear_session(&session);
    clear_seams();
}

#[test]
fn leader_publishes_its_timeout_before_the_pre_request_hooks() {
    clear_seams();
    let session = sess("publish-before-hooks");
    clear_session(&session);
    clear_hook_log_for_test();
    clear_batch_logs_for_test();
    set_approval_timeout_for_test(Some(3600));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    set_poll_override_for_test(Some(Arc::new(move |_, _, timeout| {
        seen2.lock().unwrap().push(timeout.unwrap_or(0));
        PollState::Timeout
    })));
    await_gateway_decision(&session, |_| Ok(()), &approval_input(), None, None);
    set_poll_override_for_test(None);
    // The prompt carried the captured timeout and the wait used the same one;
    // the entry was registered before either hook ran.
    assert_eq!(*seen.lock().unwrap(), vec![3600]);
    let prepared = prepared_for_test();
    assert!(prepared.iter().any(|(s, _)| s == &session));
    assert!(published_sessions_for_test().contains(&session));
    let pres: Vec<_> = hook_calls()
        .into_iter()
        .filter(|h| h.session_key == session && h.name == "pre_approval_request" && !h.coalesced)
        .collect();
    assert_eq!(pres.len(), 1);
    assert_eq!(queue_len_for_test(&session), 0);
    clear_session(&session);
    clear_seams();
}

#[test]
fn resolve_commits_the_choice_before_releasing_the_approval_lock() {
    clear_seams();
    let session = sess("commit-atomic");
    clear_session(&session);
    set_approval_timeout_for_test(Some(10));
    // Enqueue via a blocked waiter, grab the Arc, resolve, and check the
    // commit landed on the entry the waiter will read.
    let s = session.clone();
    let waiter = std::thread::spawn(move || {
        set_approval_timeout_for_test(Some(10));
        let d = await_gateway_decision(&s, |_| Ok(()), &approval_input(), None, None);
        set_approval_timeout_for_test(None);
        d
    });
    wait_until(|| queue_len_for_test(&session) == 1, "the prompt");
    let rid = queued_request_ids_for_test(&session)[0].clone();
    let entry = find_entry_for_test(&session, &rid).unwrap();
    assert_eq!(resolve_gateway_approval(&session, "once", false, Some("fine"), None), 1);
    // Committed under the queue lock: result + reason + fired event.
    assert_eq!(entry.result.lock().unwrap().as_deref(), Some("once"));
    assert_eq!(entry.reason.lock().unwrap().as_deref(), Some("fine"));
    assert!(entry.event.is_set());
    let decision = waiter.join().unwrap();
    assert_eq!(decision.choice.as_deref(), Some("once"));
    assert_eq!(decision.reason.as_deref(), Some("fine"));
    clear_session(&session);
    clear_seams();
}

#[test]
fn withdrawn_entry_settles_with_a_wire_reason() {
    clear_seams();
    let session = sess("withdrawn");
    clear_session(&session);
    set_approval_timeout_for_test(Some(60));
    let reasons = Arc::new(Mutex::new(Vec::new()));
    let r2 = reasons.clone();
    set_poll_override_for_test(Some(Arc::new(move |_event, session_key, _| {
        let rid = queued_request_ids_for_test(session_key)[0].clone();
        assert!(register_gateway_settle(
            session_key,
            &rid,
            Arc::new(move |reason: &str| r2.lock().unwrap().push(reason.to_string())),
        ));
        clear_session(session_key);
        PollState::Set
    })));
    let decision = await_gateway_decision(&session, |_| Ok(()), &approval_input(), None, None);
    set_poll_override_for_test(None);
    assert_eq!(decision.choice, None);
    assert!(decision.cancelled.is_some());
    assert_eq!(*reasons.lock().unwrap(), vec!["session_closed".to_string()]);
    clear_session(&session);
    clear_seams();
}

// ── owner / preparing / surface ──────────────────────────────────────────

#[test]
fn different_owners_do_not_coalesce() {
    clear_seams();
    let session = sess("owner-fence");
    clear_session(&session);
    let notified = Arc::new(AtomicUsize::new(0));
    let s1 = session.clone();
    let s2 = session.clone();
    let n1 = notified.clone();
    let n2 = notified.clone();
    let t1 = std::thread::spawn(move || {
        set_approval_timeout_for_test(Some(5));
        set_owner_for_test(Some(Some("owner-a".to_string())));
        let d = await_gateway_decision(&s1, |_| { n1.fetch_add(1, Ordering::SeqCst); Ok(()) }, &approval_input(), None, None);
        set_owner_for_test(None);
        set_approval_timeout_for_test(None);
        d
    });
    wait_until(|| notified.load(Ordering::SeqCst) == 1, "the first prompt");
    let t2 = std::thread::spawn(move || {
        set_approval_timeout_for_test(Some(5));
        set_owner_for_test(Some(Some("owner-b".to_string())));
        let d = await_gateway_decision(&s2, |_| { n2.fetch_add(1, Ordering::SeqCst); Ok(()) }, &approval_input(), None, None);
        set_owner_for_test(None);
        set_approval_timeout_for_test(None);
        d
    });
    wait_until(
        || notified.load(Ordering::SeqCst) == 2 || coalesced_pre_hooks(&session) == 1,
        "the second request to settle",
    );
    let prompts = notified.load(Ordering::SeqCst);
    resolve_gateway_approval(&session, "deny", true, None, None);
    t1.join().unwrap();
    t2.join().unwrap();
    assert_eq!(prompts, 2);
    clear_session(&session);
    clear_seams();
}

#[test]
fn preparing_terminal_approval_skips_coalescing() {
    clear_seams();
    let session = sess("preparing");
    clear_session(&session);
    set_approval_timeout_for_test(Some(5));
    // Leader enqueues first.
    let s = session.clone();
    let waiter = std::thread::spawn(move || {
        set_approval_timeout_for_test(Some(5));
        let d = await_gateway_decision(&s, |_| Ok(()), &approval_input(), None, None);
        set_approval_timeout_for_test(None);
        d
    });
    wait_until(|| queue_len_for_test(&session) == 1, "the prompt");
    // While preparing, an identical request must not coalesce.
    set_preparing_terminal_for_test(true);
    set_poll_override_for_test(Some(Arc::new(|_, _, _| PollState::Timeout)));
    let second = await_gateway_decision(&session, |_| Ok(()), &approval_input(), None, None);
    set_poll_override_for_test(None);
    set_preparing_terminal_for_test(false);
    assert!(!second.resolved);
    assert!(!second.coalesced);
    resolve_gateway_approval(&session, "deny", true, None, None);
    waiter.join().unwrap();
    clear_session(&session);
    clear_seams();
}

#[test]
fn approval_surface_defaults_to_gateway() {
    clear_seams();
    assert_eq!(gateway_approval_surface(), "gateway");
    set_surface_for_test(Some("cli".to_string()));
    assert_eq!(gateway_approval_surface(), "cli");
    clear_seams();
}

#[test]
fn approval_timeout_defaults_and_clamps() {
    clear_seams();
    assert_eq!(get_approval_timeout(), 300);
    set_approval_timeout_for_test(Some(u64::MAX));
    assert_eq!(get_approval_timeout(), hermes_tools::gateway_wait::MAX_SAFE_TIMEOUT_S);
    clear_seams();
}

#[test]
fn poll_event_respects_timeout_and_interrupt() {
    use hermes_tools::gateway_wait::ApprovalEvent;
    clear_seams();
    // Fired event returns Set immediately.
    let fired = ApprovalEvent::new();
    fired.set();
    assert_eq!(poll_event(&fired, "gw-poll-set", Some(60)), PollState::Set);
    // Unfired event with zero timeout returns Timeout without blocking.
    let idle = ApprovalEvent::new();
    assert_eq!(poll_event(&idle, "gw-poll-timeout", Some(0)), PollState::Timeout);
    // Forced interrupt wins over the wait.
    set_interrupted_for_test(Some(true));
    set_interrupt_reason_for_test(Some(Some("stop".to_string())));
    assert_eq!(poll_event(&idle, "gw-poll-interrupt", Some(60)), PollState::Interrupted);
    clear_seams();
}
