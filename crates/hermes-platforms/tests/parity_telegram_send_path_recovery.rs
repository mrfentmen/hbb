//! Parity for `plugins/platforms/telegram/telegram_send_path_recovery.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_telegram_send_path_recovery_sweep.py`: one
//! degraded -> healthy edge sweeps the adapter's own platform/profile once, an
//! edge during a running sweep coalesces into one rerun, and a refused final
//! whose `failed` row lands after that sweep re-arms it. No async: the caller
//! drives each settle-and-sweep pass.

use std::cell::{Cell, RefCell};

use hermes_platforms::telegram_send_path_recovery::{
    DeliveryResult, Recovery, RuntimeStatus, SweepPass,
};

#[test]
fn recovery_edge_sweeps_once_for_the_adapters_own_identity() {
    let mut recovery = Recovery::new("telegram", Some("work".to_string()));
    recovery.begin_degraded_generation();

    let statuses = RefCell::new(Vec::new());
    let replays = Cell::new(0);
    let write_status = |status: RuntimeStatus| statuses.borrow_mut().push(status);
    let replay_notices = || replays.set(replays.get() + 1);
    assert!(recovery.mark_send_path_recovered(write_status, replay_notices));

    assert!(!recovery.degraded);
    let written = statuses.borrow();
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].status, "connected");
    assert_eq!(written[0].platform_state, "connected");
    assert_eq!(written[0].error_code, None);
    assert_eq!(written[0].error_message, None);
    drop(written);
    assert_eq!(replays.get(), 1);
    assert!(recovery.task_active());

    let pass = recovery.sweep_pass(|platform, profile| {
        assert_eq!(platform, "telegram");
        assert_eq!(profile, Some("work"));
        0
    });
    assert_eq!(pass, SweepPass::Done);
    assert_eq!(recovery.sweeps(), 1);
    assert!(!recovery.task_active());

    // Healthy polling is not another degraded -> healthy edge.
    assert_eq!(
        recovery.sweep_pass(|_, _| panic!("no sweep is pending")),
        SweepPass::NoTask
    );
}

#[test]
fn edges_during_a_running_sweep_coalesce_into_one_rerun() {
    let mut recovery = Recovery::new("telegram", Some("work".to_string()));
    assert!(recovery.schedule_sweep());
    assert!(!recovery.schedule_sweep());
    assert!(!recovery.schedule_sweep());
    assert!(recovery.rerun());

    let pass = recovery.sweep_pass(|_, _| 0);
    assert_eq!(pass, SweepPass::Done);
    assert_eq!(recovery.sweeps(), 1);

    // A flap while the sweep was in flight re-arms exactly one more pass.
    assert!(recovery.schedule_sweep());
    assert_eq!(recovery.sweep_pass(|_, _| 0), SweepPass::Done);
    assert_eq!(recovery.sweeps(), 2);
}

#[test]
fn a_refusal_whose_failed_row_lands_after_recovery_rearms_the_sweep() {
    let mut recovery = Recovery::new("telegram", Some("work".to_string()));
    recovery.begin_degraded_generation();
    recovery.mark_send_path_recovered(|_: RuntimeStatus| {}, || {});
    assert_eq!(recovery.sweep_pass(|_, _| 0), SweepPass::Done);

    let refused = DeliveryResult {
        success: false,
        error: Some("send_path_degraded".to_string()),
    };
    assert!(recovery.schedule_if_refused(&refused));
    assert_eq!(recovery.sweep_pass(|_, _| 1), SweepPass::Done);
    assert_eq!(recovery.sweeps(), 2);
    assert_eq!(recovery.last_delivered(), 1);

    let healthy = DeliveryResult {
        success: true,
        error: None,
    };
    assert!(!recovery.schedule_if_refused(&healthy));
    let other = DeliveryResult {
        success: false,
        error: Some("boom".to_string()),
    };
    assert!(!recovery.schedule_if_refused(&other));
}

#[test]
fn no_runner_degraded_or_stopped_adapters_do_not_sweep() {
    let mut no_runner = Recovery::new("telegram", None);
    no_runner.has_runner = false;
    assert!(!no_runner.schedule_sweep());
    assert_eq!(
        no_runner.sweep_pass(|_, _| panic!("no runner seam")),
        SweepPass::NoTask
    );

    let mut degraded = Recovery::new("telegram", None);
    degraded.begin_degraded_generation();
    assert!(degraded.schedule_sweep());
    assert_eq!(
        degraded.sweep_pass(|_, _| panic!("still degraded")),
        SweepPass::Skipped
    );
    assert_eq!(degraded.sweeps(), 0);

    let mut stopped = Recovery::new("telegram", None);
    stopped.running = false;
    assert!(stopped.schedule_sweep());
    assert_eq!(
        stopped.sweep_pass(|_, _| panic!("not running")),
        SweepPass::Skipped
    );
    assert_eq!(stopped.sweeps(), 0);
}

#[test]
fn a_healthy_adapter_is_not_a_recovery_edge() {
    let mut recovery = Recovery::new("telegram", None);
    let statuses = Cell::new(0);
    let replays = Cell::new(0);
    let write_status = |_: RuntimeStatus| statuses.set(statuses.get() + 1);
    let replay_notices = || replays.set(replays.get() + 1);
    assert!(!recovery.mark_send_path_recovered(write_status, replay_notices));
    assert_eq!(statuses.get(), 0);
    assert_eq!(replays.get(), 0);
    assert!(!recovery.task_active());
}
