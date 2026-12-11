//! Parity tests for `gateway/run_shutdown.py` @ a6d60ed.
//!
//! Upstream: `tests/gateway/test_restart_drain.py`,
//! `tests/gateway/test_runtime_downgrade_exit.py`, `tests/gateway/test_stuck_loop.py`,
//! `tests/gateway/test_restart_wait_unreal_work.py`,
//! `tests/gateway/test_scale_to_zero.py`.
//! Executable check deferred to CI (RULES §0.1).

use hermes_gateway::run_shutdown::{
    active_async_delegation_count, active_work_count, awaitable_work_count, delivery_target_key,
    effective_watchdog_leash, looks_like_telegram_private_chat_id, notice_allowed,
    read_json_counts, resolve_gateway_exit_verdict, restart_loop_guard_config, send_error,
    send_failed, should_emit_long_running_notification, shutdown_watchdog_snapshot,
    stuck_loop_session_keys, ExitState, ExitVerdict, StopContext, WatchdogState, STUCK_LOOP_FILE,
    STUCK_LOOP_THRESHOLD,
};
use serde_json::json;

#[test]
fn exit_verdict_follows_failure_code_signal_and_service_restart() {
    assert_eq!(
        resolve_gateway_exit_verdict(&ExitState::default(), false),
        ExitVerdict::Success
    );
    let failed = ExitState {
        should_exit_with_failure: true,
        exit_reason: Some("skew".to_owned()),
        ..ExitState::default()
    };
    assert_eq!(
        resolve_gateway_exit_verdict(&failed, false),
        ExitVerdict::Failure
    );
    let coded = ExitState {
        exit_code: Some(42),
        ..ExitState::default()
    };
    assert_eq!(
        resolve_gateway_exit_verdict(&coded, true),
        ExitVerdict::Exit(42)
    );
    assert_eq!(
        resolve_gateway_exit_verdict(&ExitState::default(), true),
        ExitVerdict::Failure
    );
    let restart_signal = ExitState {
        restart_requested: true,
        ..ExitState::default()
    };
    assert_eq!(
        resolve_gateway_exit_verdict(&restart_signal, true),
        ExitVerdict::Success
    );
    let service = ExitState {
        restart_via_service: true,
        ..ExitState::default()
    };
    assert_eq!(
        resolve_gateway_exit_verdict(&service, false),
        ExitVerdict::Exit(75)
    );
}

#[test]
fn send_result_classification_uses_explicit_failure() {
    let failed = json!({"success": false, "error": "boom"});
    assert!(send_failed(&failed));
    assert_eq!(send_error(&failed), "boom");
    assert!(!send_failed(&json!({"success": true})));
    assert_eq!(
        send_error(&json!({"success": false})),
        "send returned success=False"
    );
    assert!(!send_failed(&serde_json::Value::Null));
}

#[test]
fn telegram_private_chat_ids_get_a_profile_scoped_dedup_key() {
    assert!(looks_like_telegram_private_chat_id("12345"));
    assert!(!looks_like_telegram_private_chat_id("-100123"));
    assert!(!looks_like_telegram_private_chat_id("not-a-number"));

    let group = delivery_target_key("telegram", "-100123", Some("7"), Some("sec"));
    assert_eq!(group.platform, "telegram");
    assert_eq!(group.thread_id.as_deref(), Some("7"));

    let private = delivery_target_key("telegram", "42", Some(""), Some("sec"));
    assert_eq!(private.platform, "sec:telegram");
    assert_eq!(private.thread_id, None);

    let launch_profile = delivery_target_key("telegram", "42", None, Some("default"));
    assert_eq!(launch_profile.platform, "telegram");
    let other_platform = delivery_target_key("discord", "42", None, Some("sec"));
    assert_eq!(other_platform.platform, "discord");
}

#[test]
fn watchdog_leash_is_clamped_only_for_a_signal_stop() {
    let resolve = |drain: f64| drain + 60.0;
    assert_eq!(
        effective_watchdog_leash(180.0, resolve, false, Some(60.0), 10.0, 10.0),
        240.0
    );
    assert_eq!(
        effective_watchdog_leash(180.0, resolve, true, Some(60.0), 10.0, 10.0),
        50.0
    );
    assert_eq!(
        effective_watchdog_leash(180.0, resolve, true, None, 10.0, 10.0),
        240.0
    );
}

#[test]
fn a_failing_delegation_probe_counts_as_zero() {
    assert_eq!(active_async_delegation_count(|| Ok::<_, ()>(3)), 3);
    assert_eq!(active_async_delegation_count(|| Err::<i64, _>(())), 0);
}

#[test]
fn restart_loop_guard_defaults_and_overrides() {
    assert_eq!(restart_loop_guard_config(None), (3, 60, 300));
    let section = json!({
        "max_restarts": 0,
        "window_seconds": -5,
        "max_gap_seconds": 120,
    });
    let section = section.as_object().unwrap();
    assert_eq!(restart_loop_guard_config(Some(section)), (0, 60, 120));
}

#[test]
fn stuck_loop_counts_suspend_only_at_the_threshold() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join(STUCK_LOOP_FILE);
    std::fs::write(&path, "\u{feff}{\"session:a\":3,\"session:b\":2}").unwrap();
    let counts = read_json_counts(&path).unwrap();
    assert_eq!(
        stuck_loop_session_keys(&counts, STUCK_LOOP_THRESHOLD),
        vec!["session:a".to_owned()]
    );
    assert!(read_json_counts(&home.path().join("missing")).is_none());
}

#[test]
fn work_totals_exclude_wedged_units_from_the_restart_wait() {
    assert_eq!(active_work_count(1, 2, 3, 4, 5, 6), 21);
    assert_eq!(awaitable_work_count(5, 2, 1, 1), 5);
    assert_eq!(awaitable_work_count(1, 5, 0, 0), 0);
}

#[test]
fn shutdown_notices_and_heartbeats_respect_their_flags() {
    assert!(notice_allowed(true));
    assert!(!notice_allowed(false));

    assert!(should_emit_long_running_notification(
        true,
        false,
        false,
        false,
        Some(true)
    ));
    assert!(!should_emit_long_running_notification(
        true,
        false,
        true,
        false,
        Some(true)
    ));
    assert!(!should_emit_long_running_notification(
        true,
        false,
        false,
        true,
        Some(true)
    ));
    assert!(!should_emit_long_running_notification(
        true,
        true,
        false,
        false,
        Some(true)
    ));
    assert!(!should_emit_long_running_notification(
        true,
        false,
        false,
        false,
        Some(false)
    ));
    assert!(!should_emit_long_running_notification(
        false,
        false,
        false,
        false,
        Some(true)
    ));
}

#[test]
fn watchdog_snapshot_reports_the_full_stop_state() {
    let state = WatchdogState {
        restart_requested: false,
        draining: true,
        running: true,
        active_agents: 2,
        active_cron_jobs: 1,
        active_api_runs: 0,
        restart_drain_timeout: 180.0,
        launchd_exit_timeout_s: Some(60.0),
    };
    let ctx = StopContext {
        deferred_count: 1,
        started_at: Some(100.0),
        timed_out: false,
        drain_elapsed: 0.0,
        api_live: 0,
    };
    let snapshot = shutdown_watchdog_snapshot(&state, &ctx, 150.0, 240.0, 105.0);
    assert_eq!(snapshot.len(), 12);
    assert_eq!(snapshot.get("draining"), Some(&json!(true)));
    assert_eq!(snapshot.get("active_agents"), Some(&json!(2)));
    assert_eq!(
        snapshot.get("active_deferred_agent_workers"),
        Some(&json!(1))
    );
    assert_eq!(snapshot.get("phase_elapsed_s"), Some(&json!(5.0)));
    assert_eq!(snapshot.get("launchd_exit_timeout_s"), Some(&json!(60.0)));
}
