//! Behavior contract for `plugins/platforms/telegram/telegram_polling_probe.py` @ a6d60ed.
//! Upstream scenarios come from `tests/gateway/test_telegram_pending_update_probe.py` and
//! `tests/gateway/test_telegram_conflict.py`. The bot result, updater state and clock are supplied
//! as data; every assertion is on the decision and counters the heartbeat loop drives.

use hermes_platforms::telegram_polling_probe::{
    PollingProbe, PollingSnapshot, ProbeOutcome, StuckConsumer, WebhookError,
    POLLING_CONFLICT_QUIET_PERIOD,
};

const NAME: &str = "telegram";

fn snapshot() -> PollingSnapshot {
    PollingSnapshot {
        teardown_started: false,
        webhook_mode: false,
        recovery_in_flight: false,
        updater_running: Some(true),
        webhook_info: Some(Ok(9)),
    }
}

#[test]
fn single_stopped_updater_probe_does_not_escalate() {
    let mut probe = PollingProbe {
        pending_stuck_count: 1,
        ..PollingProbe::default()
    };
    let mut input = snapshot();
    input.updater_running = Some(false);

    let outcome = probe.probe(input, NAME);

    assert_eq!(outcome, ProbeOutcome::Recheck);
    assert_eq!(probe.pending_stuck_count, 0);
    assert_eq!(probe.not_running_count, 1);
}

#[test]
fn two_stopped_updater_probes_trigger_recovery() {
    let mut probe = PollingProbe::default();
    let mut input = snapshot();
    input.updater_running = Some(false);

    assert_eq!(probe.probe(input, NAME), ProbeOutcome::Recheck);
    let outcome = probe.probe(input, NAME);

    assert_eq!(
        outcome,
        ProbeOutcome::Escalate(StuckConsumer {
            log_message: concat!(
                "[telegram] Telegram updater is not running (long-poll task gone); ",
                "triggering polling restart"
            )
            .to_string(),
            reason: "Telegram updater stopped while in polling mode".to_string(),
        })
    );
    assert_eq!(probe.not_running_count, 0);
}

#[test]
fn reconnect_in_flight_skips_stopped_updater_escalation() {
    let mut probe = PollingProbe {
        not_running_count: 1,
        ..PollingProbe::default()
    };
    let mut input = snapshot();
    input.updater_running = Some(false);
    input.recovery_in_flight = true;

    assert_eq!(probe.probe(input, NAME), ProbeOutcome::Idle);
    assert_eq!(probe.not_running_count, 0);
}

#[test]
fn first_stuck_pending_probe_requests_recheck() {
    let mut probe = PollingProbe::default();

    assert_eq!(probe.probe(snapshot(), NAME), ProbeOutcome::Recheck);
    assert_eq!(probe.pending_stuck_count, 1);
    assert_eq!(probe.not_running_count, 0);
}

#[test]
fn second_stuck_pending_probe_escalates_and_ends_recheck() {
    let mut probe = PollingProbe {
        pending_stuck_count: 1,
        ..PollingProbe::default()
    };

    let outcome = probe.probe(snapshot(), NAME);

    assert_eq!(
        outcome,
        ProbeOutcome::Escalate(StuckConsumer {
            log_message: concat!(
                "[telegram] getUpdates consumer appears wedged (queue not draining); ",
                "triggering polling restart"
            )
            .to_string(),
            reason: "getUpdates consumer wedged: pending updates not draining".to_string(),
        })
    );
    assert_eq!(probe.pending_stuck_count, 0);
}

#[test]
fn drained_queue_ends_recheck() {
    let mut probe = PollingProbe {
        pending_stuck_count: 1,
        ..PollingProbe::default()
    };
    let mut input = snapshot();
    input.webhook_info = Some(Ok(0));

    assert_eq!(probe.probe(input, NAME), ProbeOutcome::Idle);
    assert_eq!(probe.pending_stuck_count, 0);
}

#[test]
fn gated_and_failed_probes_are_idle() {
    let mut probe = PollingProbe {
        pending_stuck_count: 3,
        not_running_count: 4,
        ..PollingProbe::default()
    };
    let mut input = snapshot();
    input.teardown_started = true;
    assert_eq!(probe.probe(input, NAME), ProbeOutcome::Idle);
    assert_eq!(probe.pending_stuck_count, 3); // early gates do not clear counters

    input.teardown_started = false;
    input.webhook_mode = true;
    assert_eq!(probe.probe(input, NAME), ProbeOutcome::Idle);

    input.webhook_mode = false;
    input.updater_running = None;
    assert_eq!(probe.probe(input, NAME), ProbeOutcome::Idle);
    assert_eq!(probe.pending_stuck_count, 0);

    input.updater_running = Some(true);
    input.webhook_info = None;
    assert_eq!(probe.probe(input, NAME), ProbeOutcome::Idle);

    input.webhook_info = Some(Err(WebhookError::Timeout));
    assert_eq!(probe.probe(input, NAME), ProbeOutcome::Idle);
    input.webhook_info = Some(Err(WebhookError::Io));
    assert_eq!(probe.probe(input, NAME), ProbeOutcome::Idle);
}

#[test]
fn conflict_quiet_window_banks_healthy_time_across_generations() {
    let mut probe = PollingProbe {
        conflict_count: 2,
        conflict_quiet_since: Some(10.0),
        ..PollingProbe::default()
    };
    probe.bank_conflict_quiet_window(Some(40.0));
    assert_eq!(probe.conflict_quiet_banked, 30.0);
    assert_eq!(probe.conflict_quiet_since, None);

    probe.note_conflict_quiet_progress(50.0);
    assert_eq!(probe.conflict_quiet_since, Some(50.0));
    probe.note_conflict_quiet_progress(50.0 + POLLING_CONFLICT_QUIET_PERIOD - 31.0);
    assert_eq!(probe.conflict_count, 2);
    probe.note_conflict_quiet_progress(50.0 + POLLING_CONFLICT_QUIET_PERIOD - 30.0);
    assert_eq!(probe.conflict_count, 0);
    assert_eq!(probe.conflict_quiet_since, None);
    assert_eq!(probe.conflict_quiet_banked, 0.0);

    probe.conflict_count = 1;
    probe.note_conflict_quiet_progress(100.0);
    probe.bank_conflict_quiet_window(None);
    probe.conflict_count = 0;
    probe.note_conflict_quiet_progress(400.0);
    assert_eq!(probe.conflict_quiet_since, None);
}
