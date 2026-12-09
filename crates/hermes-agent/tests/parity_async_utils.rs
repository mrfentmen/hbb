//! Parity tests for `agent/async_utils.py` @ a6d60ed.
//!
//! Upstream oracle: `tests/agent/test_async_utils.py` (two cases for
//! `safe_schedule_threadsafe`); `consume_detached_task_result` has no
//! dedicated upstream test, so those cases derive from the module as oracle
//! (missing-test gap, same as `parity_iteration_budget.rs`).
//!
//! Rust has no "coroutine was never awaited" warning — dropping an
//! unscheduled task is silent by construction — so the close-on-failure
//! contract is pinned with `ran`/`Weak` probes: a rejected task never runs
//! and leaves no allocation behind.

use std::sync::{
    Arc, Barrier,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use hermes_agent::async_utils::{
    DEFAULT_LOG_MESSAGE, ScheduleLoop, ScheduledHandle, ThreadLoop, WaitError,
    consume_detached_task_result, safe_schedule_threadsafe,
};

/// Rejects every task after closing it. PARITY: the patched
/// `asyncio.run_coroutine_threadsafe` (`side_effect=RuntimeError`) in the
/// upstream scheduling-exception test.
struct RejectLoop;

impl<T, F> ScheduleLoop<T, F> for RejectLoop
where
    F: FnOnce() -> T + Send,
{
    type Handle = ();

    fn submit(&self, task: F) -> Result<(), String> {
        // PARITY: `coro.close()` on the scheduling-failure path.
        drop(task);
        Err("scheduler down".to_string())
    }
}

#[test]
fn schedule_returns_a_handle_whose_result_is_the_task_value() {
    // PARITY: upstream `test_returns_future_on_success` — real loop in a
    // background thread, `Future.result(timeout=...)` carries the value.
    let control = ThreadLoop;
    let handle: Option<ScheduledHandle<i32>> = safe_schedule_threadsafe(
        || 42,
        Some(&control),
        DEFAULT_LOG_MESSAGE,
        log::Level::Debug,
    );
    let value = handle
        .expect("accepted task")
        .result(Duration::from_secs(10))
        .expect("task value");
    assert_eq!(value, 42);
}

#[test]
fn scheduling_exception_closes_the_task_and_returns_none() {
    // PARITY: upstream `test_scheduling_exception_closes_coroutine`.
    let ran = Arc::new(AtomicBool::new(false));
    let probe = Arc::new(());
    let weak = Arc::downgrade(&probe);
    let flag = Arc::clone(&ran);
    let task = move || {
        flag.store(true, Ordering::SeqCst);
        let _keep = probe;
        7
    };
    let result =
        safe_schedule_threadsafe(task, Some(&RejectLoop), DEFAULT_LOG_MESSAGE, log::Level::Debug);
    assert!(result.is_none(), "rejected schedule returns None");
    assert!(!ran.load(Ordering::SeqCst), "rejected task must never run");
    assert!(
        weak.upgrade().is_none(),
        "rejected task must be closed (no leak)"
    );
}

#[test]
fn missing_loop_closes_the_task_and_returns_none() {
    // PARITY: the `loop is None` → `RuntimeError("loop is None")` path
    // (untested upstream); same close + log + None contract.
    let ran = Arc::new(AtomicBool::new(false));
    let probe = Arc::new(());
    let weak = Arc::downgrade(&probe);
    let flag = Arc::clone(&ran);
    let task = move || {
        flag.store(true, Ordering::SeqCst);
        let _keep = probe;
        7
    };
    let result: Option<()> = safe_schedule_threadsafe(
        task,
        None::<&RejectLoop>,
        DEFAULT_LOG_MESSAGE,
        log::Level::Debug,
    );
    assert!(result.is_none(), "missing loop returns None");
    assert!(!ran.load(Ordering::SeqCst), "task must never run");
    assert!(
        weak.upgrade().is_none(),
        "task must be closed (no leak)"
    );
}

#[test]
fn accepted_task_error_surfaces_on_result_not_at_schedule() {
    // PARITY: "`future.result()` failures are deliberately NOT handled: once
    // the loop accepts the coroutine its lifecycle belongs to the loop."
    let control = ThreadLoop;
    let handle = safe_schedule_threadsafe(
        || Err::<i32, String>("boom".to_string()),
        Some(&control),
        DEFAULT_LOG_MESSAGE,
        log::Level::Debug,
    )
    .expect("error-valued task still schedules");
    match handle.result(Duration::from_secs(10)) {
        Ok(Err(text)) => assert_eq!(text, "boom"),
        outcome => panic!("task error must reach result, got {outcome:?}"),
    }
}

#[test]
fn accepted_task_panic_surfaces_as_disconnected() {
    // A worker that dies before posting is the panic-shaped task failure;
    // scheduling still succeeds, the caller observes it on `result`.
    let control = ThreadLoop;
    let handle: Option<ScheduledHandle<i32>> = safe_schedule_threadsafe(
        || panic!("worker blew up"),
        Some(&control),
        DEFAULT_LOG_MESSAGE,
        log::Level::Debug,
    );
    match handle.expect("accepted").result(Duration::from_secs(10)) {
        Err(WaitError::Disconnected) => {}
        outcome => panic!("dead worker must disconnect, got {outcome:?}"),
    }
}

#[test]
fn giver_up_caller_detaches_and_the_timeout_is_consumable() {
    // The caller gives up (zero deadline — no sleep, the gate never opens so
    // the timeout is deterministic); the `Timeout` itself is a detached
    // outcome like any other. The worker stays parked at the gate until
    // process exit: the documented detach contract.
    let gate = Arc::new(Barrier::new(2));
    let worker_gate = Arc::clone(&gate);
    let control = ThreadLoop;
    let handle: Option<ScheduledHandle<i32>> = safe_schedule_threadsafe(
        move || {
            worker_gate.wait();
            1
        },
        Some(&control),
        DEFAULT_LOG_MESSAGE,
        log::Level::Debug,
    );
    let outcome = handle
        .expect("accepted")
        .result(Duration::from_secs(0));
    assert!(matches!(outcome, Err(WaitError::Timeout)));
    consume_detached_task_result(outcome.map(|_| ()));
}

#[test]
fn detached_ok_is_silently_consumed() {
    consume_detached_task_result::<i32, String>(Ok(42));
}

#[test]
fn detached_error_is_silently_consumed() {
    consume_detached_task_result::<i32, String>(Err("boom".to_string()));
}

#[test]
fn detached_cancelled_is_silently_consumed() {
    // PARITY: `except (asyncio.CancelledError, Exception)` — cancellation is
    // just another swallowed outcome.
    #[derive(Debug)]
    struct Cancelled;
    consume_detached_task_result::<i32, Cancelled>(Err(Cancelled));
}
