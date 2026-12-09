//! Parity tests for `gateway/run_busy.py` @ a6d60ed.
//!
//! Upstream: `tests/gateway/test_stop_thread_sibling.py`,
//! `test_restart_redelivery_dedup.py`, and busy-mode guard tests. Executable
//! check deferred to CI (RULES §0.1).

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use hermes_gateway::run_busy::{
    active_session_rejection, approval_input_words, busy_slash_route, busy_steer_ack_enabled,
    chat_scoped_run_keys, command_handler_table, destructive_optout_note,
    is_goal_continuation_event, is_stale_restart_redelivery, plaintext_approval_words,
    promote_queued_event, queue_depth, queue_during_drain_enabled, rescue_orphaned_overflow,
    route_plaintext_approval, run_confirmed_destructive_slash, same_chat_key_slots, same_chat_runs,
    sibling_thread_run_keys, stale_without_marker, strip_slot, tail_has_slot, BusyCommand,
    BusySlashRoute, RestartDecision, RestartMarker, SourceRef,
};

fn source(thread: Option<&str>, chat_type: &str) -> SourceRef {
    SourceRef {
        platform: "discord".to_owned(),
        chat_type: chat_type.to_owned(),
        chat_id: "chan1".to_owned(),
        scope_id: None,
        thread_id: thread.map(str::to_owned),
    }
}

#[test]
fn whole_slot_matching_never_matches_a_prefix_id() {
    assert_eq!(strip_slot("ab", "ab"), Some(String::new()));
    assert_eq!(strip_slot("ab:rest", "ab"), Some("rest".to_owned()));
    assert_eq!(strip_slot("abc", "ab"), None);
    assert!(tail_has_slot("thr1:userB", "thr1"));
    assert!(!tail_has_slot("thread1:userB", "thr1"));
}

#[test]
fn same_chat_matching_handles_colons_and_slack_scope() {
    let prefix = "agent:main:discord:";
    assert_eq!(
        same_chat_key_slots(
            "agent:main:discord:group:chan1:userB",
            prefix,
            "chan1",
            None
        ),
        Some(("group".to_owned(), "userB".to_owned()))
    );
    let matrix = "!room:example.org";
    assert_eq!(
        same_chat_key_slots(
            &format!("agent:main:discord:group:{matrix}:userB"),
            prefix,
            matrix,
            None
        ),
        Some(("group".to_owned(), "userB".to_owned()))
    );
    assert_eq!(
        same_chat_key_slots(
            "agent:main:slack:group:ws2:chan1:userB",
            "agent:main:slack:",
            "chan1",
            Some("ws1")
        ),
        None
    );
    assert_eq!(
        same_chat_key_slots(
            "agent:main:slack:group:chan1:userB",
            "agent:main:slack:",
            "chan1",
            Some("ws1")
        ),
        Some(("group".to_owned(), "userB".to_owned()))
    );
}

#[test]
fn stop_selects_sibling_thread_runs_in_the_same_profile() {
    let src = source(Some("thr1"), "forum");
    let own = "agent:work:discord:forum:chan1:thr1:userA";
    let keys = vec![
        "agent:work:discord:forum:chan1:thr1:userB".to_owned(),
        "agent:main:discord:forum:chan1:thr1:userB".to_owned(),
        "agent:work:discord:forum:chan1:thr2:userC".to_owned(),
        own.to_owned(),
    ];
    let runs = same_chat_runs(&src, own, &keys, "chan1");
    assert_eq!(runs.len(), 2, "own key excluded, other profile excluded");
    assert_eq!(
        sibling_thread_run_keys(&src, &runs),
        vec!["agent:work:discord:forum:chan1:thr1:userB".to_owned()]
    );
    assert_eq!(
        chat_scoped_run_keys(&src, &runs),
        vec!["agent:work:discord:forum:chan1:thr1:userB".to_owned()]
    );

    let nonthread = source(None, "group");
    assert!(sibling_thread_run_keys(&nonthread, &runs).is_empty());
    assert_eq!(chat_scoped_run_keys(&nonthread, &runs).len(), 2);
}

#[test]
fn approval_words_are_deduplicated_and_gated() {
    let words = approval_input_words(
        "approve",
        &[
            "approval.inputs.approve".to_owned(),
            "yes, y, approve, TAK".to_owned(),
            "tak, yes".to_owned(),
        ],
    );
    assert_eq!(
        words,
        vec![
            "yes".to_owned(),
            "y".to_owned(),
            "approve".to_owned(),
            "tak".to_owned()
        ]
    );

    let table = plaintext_approval_words(|key| {
        if key == "approve" || key == "deny" {
            vec!["yes".to_owned(), "tak".to_owned()]
        } else {
            vec![key.to_owned()]
        }
    });
    assert_eq!(
        table.get("👍"),
        Some(&("approve".to_owned(), String::new()))
    );
    assert_eq!(
        table.get("tak"),
        Some(&("approve".to_owned(), String::new()))
    );
    assert_eq!(
        table.get("always"),
        Some(&("approve".to_owned(), "always".to_owned()))
    );
    assert_eq!(
        route_plaintext_approval(" YES ", true, true, &table),
        Some(("approve".to_owned(), String::new()))
    );
    assert_eq!(route_plaintext_approval("yes", false, true, &table), None);
    assert_eq!(route_plaintext_approval("yes", true, false, &table), None);
}

#[test]
fn busy_mode_and_slot_demotion_decisions() {
    assert!(queue_during_drain_enabled(true, "queue"));
    assert!(queue_during_drain_enabled(true, "steer"));
    assert!(!queue_during_drain_enabled(true, "interrupt"));
    assert!(!queue_during_drain_enabled(false, "queue"));
    assert!(is_goal_continuation_event(
        "[Continuing toward your standing goal]\nGoal: ship"
    ));
    assert!(!is_goal_continuation_event("a real /queue follow-up"));

    assert!(active_session_rejection(Some(2), false, 2));
    assert!(!active_session_rejection(Some(2), false, 1));
    assert!(!active_session_rejection(Some(2), true, 5));
    assert!(!active_session_rejection(None, false, 50));

    assert!(busy_steer_ack_enabled(Some(" YES "), false));
    assert!(!busy_steer_ack_enabled(Some("0"), true));
    assert!(busy_steer_ack_enabled(None, true));
}

#[test]
fn busy_slash_route_prefers_special_then_dispatch_then_reject() {
    let plain = BTreeMap::from([("status".to_owned(), "_handle_status_command".to_owned())]);
    let special = BusyCommand {
        name: "stop".to_owned(),
        busy_policy: "reject".to_owned(),
        busy_handler: Some("stop".to_owned()),
    };
    assert_eq!(
        busy_slash_route(&special, &plain, false),
        BusySlashRoute::Special("_busy_stop_command".to_owned())
    );

    let dispatch = BusyCommand {
        name: "status".to_owned(),
        busy_policy: "dispatch".to_owned(),
        busy_handler: None,
    };
    assert_eq!(
        busy_slash_route(&dispatch, &plain, false),
        BusySlashRoute::Plain("_handle_status_command".to_owned())
    );

    let model = BusyCommand {
        name: "model".to_owned(),
        busy_policy: "reject".to_owned(),
        busy_handler: Some("model".to_owned()),
    };
    assert_eq!(
        busy_slash_route(&model, &plain, false),
        BusySlashRoute::Reject(Some("gateway.busy.reject_model".to_owned()))
    );
    assert_eq!(
        busy_slash_route(&model, &plain, true),
        BusySlashRoute::Reject(Some("gateway.busy.reject_codex_runtime".to_owned()))
    );

    let handlers = command_handler_table(&["bg", "sethome", "status"]);
    assert_eq!(handlers["bg"], "_handle_background_command");
    assert_eq!(handlers["sethome"], "_handle_set_home_command");
    assert_eq!(handlers["status"], "_handle_status_command");
}

#[test]
fn destructive_confirm_outcomes_keep_the_ack_honest() {
    let translate_note = |key: &str| key.to_owned();
    assert_eq!(
        destructive_optout_note(false, translate_note),
        "gateway.confirm.destructive_optout_save_failed"
    );
    let cancelled = run_confirmed_destructive_slash(
        "cancel",
        "/new",
        || "executed".to_owned(),
        || true,
        |key, command| format!("{key}:{command}"),
    );
    assert_eq!(cancelled, "gateway.confirm.cancelled:/new");

    let once = run_confirmed_destructive_slash(
        "once",
        "/new",
        || "done".to_owned(),
        || panic!("once must not persist"),
        |key, command| format!("{key}:{command}"),
    );
    assert_eq!(once, "done");

    let always = run_confirmed_destructive_slash(
        "always",
        "/new",
        || "done".to_owned(),
        || true,
        |key, command| format!("{key}:{command}"),
    );
    assert!(always.starts_with("donegateway.confirm.destructive_optout:"));
}

#[test]
fn restart_redelivery_is_scoped_and_one_shot() {
    let now = Duration::from_secs(1_700_000_300);
    let marker = RestartMarker {
        platform: "telegram".to_owned(),
        update_id: 900,
        transport_profile: Some("alpha".to_owned()),
        requested_at: Some(Duration::from_secs(1_700_000_000)),
    };
    assert_eq!(
        is_stale_restart_redelivery(
            "telegram",
            Some(100),
            Some("beta"),
            Some(&marker),
            true,
            now
        ),
        RestartDecision {
            stale: false,
            consume_boot_signal: false
        }
    );
    assert_eq!(
        is_stale_restart_redelivery(
            "telegram",
            Some(900),
            Some("alpha"),
            Some(&marker),
            true,
            now
        ),
        RestartDecision {
            stale: true,
            consume_boot_signal: true
        }
    );
    assert!(
        !is_stale_restart_redelivery(
            "telegram",
            Some(901),
            Some("alpha"),
            Some(&marker),
            false,
            now
        )
        .stale,
        "a fresh update id is never a redelivery"
    );
    assert_eq!(
        stale_without_marker(true, Duration::from_secs(1_700_000_280), now),
        RestartDecision {
            stale: true,
            consume_boot_signal: true
        }
    );
    assert!(!stale_without_marker(true, now - Duration::from_secs(61), now).stale);
}

#[test]
fn fifo_helpers_preserve_arrival_order() {
    let mut overflow = VecDeque::from(["b".to_owned(), "c".to_owned()]);
    assert_eq!(
        promote_queued_event(&mut overflow, None),
        Some("b".to_owned())
    );
    assert_eq!(
        promote_queued_event(&mut overflow, Some("a".to_owned())),
        Some("a".to_owned())
    );
    assert_eq!(queue_depth(&overflow, true), 2);

    let mut overflow = VecDeque::from(["a".to_owned(), "b".to_owned(), "c".to_owned()]);
    let mut slot = None;
    assert_eq!(
        rescue_orphaned_overflow(&mut overflow, &mut slot),
        Some("a".to_owned())
    );
    assert_eq!(slot, Some("b".to_owned()));
    assert_eq!(overflow, VecDeque::from(["c".to_owned()]));
}
