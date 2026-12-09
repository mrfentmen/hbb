//! Rust parity coverage for the pinned `gateway/run_adapters_recovery` module.
//!
//! Cases are transcribed from `tests/gateway/test_multiplex_unbuilt_secondary_recovery.py`,
//! `test_reconnect_attention_suspend.py`, `test_telegram_conflict_reconnect.py`,
//! `test_multiplex_adapter_registry.py` and `gateway/restart.py`'s startup-conflict contract.
//! Executable verification is deferred to CI (RULES §0.1).

use std::collections::HashMap;

use serde_json::json;

use hermes_gateway::run_adapters_recovery::{
    adapter_unavailable_message, discount_suspended_wait, end_secondary_reconnect,
    is_foreign_startup_conflict, is_global_startup_conflict, is_token_contention,
    mark_adapter_unavailable, may_install_adapter, next_load_rearms, plugin_load_rearm_allowed,
    schedule_reconnect_allowed, secondary_attempt_outcome, should_release_slot,
    stage_or_defer_adapter, stand_down_unbuilt_secondary, startup_reconnect_gate, AttemptOutcome,
    ClaimLedger, SecondaryConnectBatch, StageDecision, StagedAdapter, StartupReconnect,
    StatusWrite, TokenContentionState, MAX_PLUGIN_LOAD_REARMS, RECONNECT_SUSPEND_GAP_SECS,
    TOKEN_CONTENTION_RECONNECT_DELAYS,
};

#[test]
fn adapter_unavailable_copy_keeps_the_hint_after_a_retry() {
    assert_eq!(
        adapter_unavailable_message("irc", false),
        "No adapter available for enabled irc; check the plugin, dependencies, and credentials."
    );
    assert_eq!(
        adapter_unavailable_message("irc", true),
        "No adapter available for enabled irc; check the plugin, dependencies, and credentials. Retrying in the background."
    );
}

#[test]
fn suspend_overrun_ages_only_entries_that_were_already_waiting() {
    let mut entries = [
        json!({"queued_at": 100.0, "attempts": 1})
            .as_object()
            .unwrap()
            .clone(),
        json!({"queued_at": 200.0, "attempts": 0})
            .as_object()
            .unwrap()
            .clone(),
    ];
    // 13 h suspend inside a 30 s idle wait.
    let waited_from = 90.0;
    let planned = 30.0;
    let now = waited_from + planned + 13.1 * 3600.0;
    discount_suspended_wait(&mut entries, waited_from, planned, now);

    let overrun = now - waited_from - planned;
    assert_eq!(
        entries[0].get("queued_at").unwrap().as_f64().unwrap(),
        100.0 + overrun
    );
    // Queued after resume: keeps its own clock.
    assert_eq!(
        entries[1].get("queued_at").unwrap().as_f64().unwrap(),
        200.0
    );

    let mut fresh = [json!({"queued_at": 100.0}).as_object().unwrap().clone()];
    discount_suspended_wait(
        &mut fresh,
        waited_from,
        planned,
        waited_from + planned + RECONNECT_SUSPEND_GAP_SECS,
    );
    assert_eq!(fresh[0].get("queued_at").unwrap().as_f64().unwrap(), 100.0);
}

#[test]
fn conflict_verdicts_match_by_code_only() {
    assert!(is_token_contention(Some("TELEGRAM_POLLING_CONFLICT")));
    assert!(is_token_contention(Some("discord_polling_conflict ")));
    assert!(!is_token_contention(Some(
        "Conflict: terminated by other getUpdates request"
    )));
    assert!(!is_token_contention(None));

    assert!(is_global_startup_conflict(Some("lock_conflict")));
    assert!(is_global_startup_conflict(Some("telegram_lock")));
    assert!(!is_global_startup_conflict(Some("auth_failed")));
    assert!(!is_global_startup_conflict(None));
    assert!(!is_foreign_startup_conflict(
        Some("telegram_lock"),
        Some("telegram_lock")
    ));
    assert!(is_foreign_startup_conflict(
        Some("telegram_lock"),
        Some("discord_lock")
    ));
}

#[test]
fn staged_wave_keys_defers_a_sibling_whatsapp() {
    let discord = StagedAdapter {
        profile_name: "reviewer".into(),
        platform: "discord".into(),
        adapter_id: 1,
        claims: (Some("token-a".into()), None),
    };
    assert_eq!(discord.wave_keys(), vec!["token-a".to_owned()]);

    let whatsapp = StagedAdapter {
        platform: "whatsapp".into(),
        claims: (Some("bridge:9222".into()), Some("socket".into())),
        ..discord.clone()
    };
    assert_eq!(
        whatsapp.wave_keys(),
        vec![
            "bridge:9222".to_owned(),
            "socket".to_owned(),
            "wave:whatsapp".to_owned()
        ]
    );
    assert_eq!(whatsapp.non_none_claims(), vec!["bridge:9222", "socket"]);
}

#[test]
fn connect_batch_stages_defers_and_rolls_back_claims() {
    let item = |id: u64, platform: &str, claim: &str| StagedAdapter {
        profile_name: "reviewer".into(),
        platform: platform.into(),
        adapter_id: id,
        claims: (Some(claim.into()), None),
    };
    let mut batch = SecondaryConnectBatch::default();
    let start = batch.checkpoint();
    assert!(!batch.has_work());

    batch.stage(item(1, "discord", "token-a"));
    assert!(batch.has_pending_conflict(&["token-a".to_owned()]));
    assert_eq!(batch.staged_platforms(), vec!["discord".to_owned()]);
    assert!(batch.staged_owners.contains(&1));
    batch.defer(item(2, "whatsapp", "bridge-b"));
    assert!(batch.has_pending_conflict(&["wave:whatsapp".to_owned()]));
    assert_eq!(batch.checkpoint(), (1, 1));

    let wave = batch.take_wave();
    assert_eq!(wave.len(), 1);
    assert!(batch.staged_owners.is_empty());
    // Deferred items remain pending until their wave is taken.
    assert!(batch.has_pending_conflict(&["wave:whatsapp".to_owned()]));

    let mut batch = SecondaryConnectBatch::default();
    batch.stage(item(1, "discord", "token-a"));
    let checkpoint = batch.checkpoint();
    batch.stage(item(3, "telegram", "token-c"));
    let mut released = Vec::new();
    batch.rollback(|adapter| released.push(adapter.adapter_id), checkpoint);
    assert_eq!(released, vec![3]);
    assert_eq!(batch.staged_platforms(), vec!["discord".to_owned()]);
    assert!(batch.has_pending_conflict(&["token-a".to_owned()]));
    assert!(!batch.has_pending_conflict(&["token-c".to_owned()]));
    assert!(!batch.staged_owners.contains(&3));
}

#[test]
fn token_contention_reconnects_three_times_then_parks_a_foreign_holder() {
    let mut state = TokenContentionState::default();
    let mut delays = Vec::new();
    for _ in TOKEN_CONTENTION_RECONNECT_DELAYS {
        let decision = state.reconnect_delay(
            "a:telegram",
            "telegram",
            true,
            Some("telegram_polling_conflict"),
            None,
            100.0,
        );
        assert!(decision.retrying);
        assert!(!decision.park);
        delays.push(decision.delay);
    }
    assert_eq!(delays, TOKEN_CONTENTION_RECONNECT_DELAYS);

    let parked = state.reconnect_delay(
        "a:telegram",
        "telegram",
        true,
        Some("telegram_polling_conflict"),
        None,
        100.0,
    );
    assert!(parked.park);
    assert!(!parked.retrying);
    assert_eq!(
        parked.park_message,
        "telegram bot token is in use elsewhere: another process (another machine or a leftover gateway) \
         kept polling it through 3 reconnects. Stop that poller, then run 'hermes gateway restart'."
    );

    // A new episode after half an hour heals starts at the first delay again.
    let fresh = state.reconnect_delay(
        "a:telegram",
        "telegram",
        true,
        Some("telegram_polling_conflict"),
        None,
        100.0 + 1801.0,
    );
    assert_eq!(fresh.delay, TOKEN_CONTENTION_RECONNECT_DELAYS[0]);
    assert!(fresh.retrying);

    // Non-token fatals never consume a strike.
    let none = state.reconnect_delay("a:irc", "irc", true, Some("auth_failed"), None, 100.0);
    assert_eq!(none.delay, 0.0);
    assert!(!none.retrying && !none.park);
    let non_retryable = state.reconnect_delay(
        "a:irc",
        "irc",
        false,
        Some("irc_polling_conflict"),
        None,
        100.0,
    );
    assert!(!non_retryable.retrying);
}

#[test]
fn plugin_rearms_stop_after_three_successful_attempts() {
    let mut rearms = 0usize;
    for _ in 0..5 {
        if plugin_load_rearm_allowed(rearms) {
            rearms = next_load_rearms(rearms, true);
        }
    }
    assert_eq!(rearms, MAX_PLUGIN_LOAD_REARMS);
    assert_eq!(next_load_rearms(1, false), 1);
    assert_eq!(
        next_load_rearms(MAX_PLUGIN_LOAD_REARMS, true),
        MAX_PLUGIN_LOAD_REARMS
    );
}

#[test]
fn status_writes_name_the_unavailable_cause_and_the_stand_down_reason() {
    let retrying = mark_adapter_unavailable("irc", true, None);
    assert_eq!(
        retrying,
        StatusWrite {
            platform_state: "retrying",
            error_code: Some("adapter_unavailable".into()),
            error_message: adapter_unavailable_message("irc", true),
            needs_attention: None,
        }
    );
    let fatal = mark_adapter_unavailable("irc", false, Some(true));
    assert_eq!(fatal.platform_state, "fatal");
    assert_eq!(fatal.needs_attention, Some(true));
    assert_eq!(
        stand_down_unbuilt_secondary("disabled in config"),
        StatusWrite {
            platform_state: "disabled",
            error_code: None,
            error_message: "disabled in config".into(),
            needs_attention: Some(false),
        }
    );
    assert_eq!(
        stand_down_unbuilt_secondary("no bot credential configured").error_message,
        "no bot credential configured"
    );
}

#[test]
fn holds_are_owner_scoped_and_a_newer_owner_keeps_the_claim() {
    let mut ledger = ClaimLedger::default();
    ledger.hold(
        "reviewer",
        "irc",
        1,
        vec!["token-a".into(), "bridge-b".into()],
    );
    ledger.release("reviewer", "irc", 2); // a stale owner cannot drop it
    assert_eq!(
        ledger
            .held_claim_owners(None)
            .get("token-a")
            .map(String::as_str),
        Some("reviewer")
    );
    ledger.hold("reviewer", "irc", 2, vec!["token-a".into()]);
    ledger.release("reviewer", "irc", 1); // the superseded hold must not drop the newer one
    assert_eq!(
        ledger
            .held_claim_owners(None)
            .get("token-a")
            .map(String::as_str),
        Some("reviewer")
    );
    ledger.release("reviewer", "irc", 2);
    assert!(ledger.held_claim_owners(None).is_empty());

    ledger.hold("reviewer", "irc", 3, vec!["token-a".into()]);
    ledger.release("reviewer", "irc", 3);
    ledger.hold_teardown(9, "reviewer", "irc", vec!["token-a".into()]);
    assert_eq!(
        ledger
            .held_claim_owners(Some(("reviewer", "irc")))
            .get("token-a"),
        None
    );
    assert_eq!(
        ledger
            .held_claim_owners(None)
            .get("token-a")
            .map(String::as_str),
        Some("reviewer")
    );
    ledger.release("reviewer", "irc", 9);
    assert!(ledger.held_claim_owners(None).is_empty());
}

#[test]
fn staging_refuses_live_claims_defers_wave_conflicts_and_stages_free_adapters() {
    let candidate = StagedAdapter {
        profile_name: "reviewer".into(),
        platform: "discord".into(),
        adapter_id: 1,
        claims: (Some("token-a".into()), None),
    };
    let mut claimed = HashMap::new();
    claimed.insert("token-a".to_owned(), "owner".to_owned());
    let mut ledger = ClaimLedger::default();
    let mut batch = SecondaryConnectBatch::default();
    assert_eq!(
        stage_or_defer_adapter(
            &candidate,
            &claimed,
            &mut ledger,
            &mut batch,
            true,
            &HashMap::new()
        ),
        StageDecision::Refused
    );
    assert!(!batch.has_work());

    // A provisional hold from another staged adapter defers the sibling, never refuses it.
    let mut provisional = ClaimLedger::default();
    provisional.hold("other", "discord", 10, vec!["token-b".into()]);
    let sibling = StagedAdapter {
        adapter_id: 2,
        claims: (Some("token-b".into()), None),
        ..candidate.clone()
    };
    let mut batch = SecondaryConnectBatch::default();
    batch.stage(StagedAdapter {
        profile_name: "other".into(),
        platform: "discord".into(),
        adapter_id: 10,
        claims: (Some("token-b".into()), None),
    });
    assert_eq!(
        stage_or_defer_adapter(
            &sibling,
            &HashMap::new(),
            &mut provisional,
            &mut batch,
            true,
            &HashMap::new(),
        ),
        StageDecision::Deferred
    );
    assert_eq!(batch.deferred.len(), 1);

    let mut batch = SecondaryConnectBatch::default();
    assert_eq!(
        stage_or_defer_adapter(
            &candidate,
            &HashMap::new(),
            &mut ledger,
            &mut batch,
            true,
            &HashMap::new(),
        ),
        StageDecision::Staged
    );
    assert_eq!(batch.staged_platforms(), vec!["discord".to_owned()]);
}

#[test]
fn attempt_triage_and_end_decisions_match_the_upstream_tuples() {
    assert_eq!(
        secondary_attempt_outcome(false, true, true, false, false).as_tuple(Some(true)),
        (false, None)
    );
    assert_eq!(
        secondary_attempt_outcome(true, false, true, false, false).as_tuple(Some(true)),
        (false, None)
    );
    assert_eq!(
        secondary_attempt_outcome(true, true, true, false, true).as_tuple(Some(true)),
        (false, None)
    );
    assert_eq!(
        secondary_attempt_outcome(true, true, false, false, false).as_tuple(None),
        (false, None)
    );
    let healable = secondary_attempt_outcome(true, true, false, true, false);
    assert_eq!(healable, AttemptOutcome::Healable);
    assert_eq!(healable.as_tuple(None), (false, Some(false)));
    assert_eq!(
        secondary_attempt_outcome(true, true, true, false, false).as_tuple(Some(true)),
        (true, Some(true))
    );

    // (None, None) gives up and drops a never-built platform's bot ownership.
    assert_eq!(
        end_secondary_reconnect(false, None, false, true, true),
        hermes_gateway::run_adapters_recovery::EndDecision {
            final_stop: true,
            disown: true,
        }
    );
    // (None, False) keeps retrying; a connected adapter that lost its slot stops but does not disown.
    assert!(!end_secondary_reconnect(false, Some(false), false, true, true).final_stop);
    let installed = end_secondary_reconnect(true, Some(true), false, true, true);
    assert!(installed.final_stop && !installed.disown);
    // A non-retryable fatal ends the loop for good.
    assert!(end_secondary_reconnect(true, Some(false), true, false, false).final_stop);
    assert!(!end_secondary_reconnect(true, Some(false), true, true, false).final_stop);
}

#[test]
fn slot_release_and_startup_gates_never_steal_a_newer_task() {
    assert!(should_release_slot(None, 7));
    assert!(should_release_slot(Some(7), 7));
    assert!(!should_release_slot(Some(8), 7));
    assert!(may_install_adapter(true, false, false, Some(7), 7));
    assert!(!may_install_adapter(true, false, true, Some(7), 7));
    assert!(!may_install_adapter(true, false, false, Some(8), 7));
    assert!(!may_install_adapter(false, false, false, None, 7));

    assert_eq!(startup_reconnect_gate(false, false), StartupReconnect::Skip);
    assert_eq!(
        startup_reconnect_gate(true, true),
        StartupReconnect::ParkFatal
    );
    assert_eq!(
        startup_reconnect_gate(true, false),
        StartupReconnect::Bridge
    );

    assert!(schedule_reconnect_allowed(true, true, false, false));
    assert!(!schedule_reconnect_allowed(false, true, false, false));
    assert!(!schedule_reconnect_allowed(true, false, false, false));
    assert!(!schedule_reconnect_allowed(true, true, true, false));
    assert!(!schedule_reconnect_allowed(true, true, false, true));
}
