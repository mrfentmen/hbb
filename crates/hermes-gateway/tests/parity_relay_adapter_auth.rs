//! Parity tests for `gateway/relay/adapter_auth.py` @ a6d60ed.
//!
//! Cases mirror the upstream relay auth expectations: a missing credential is
//! retryable and fails the connect, a terminal 4401 revocation is not, the
//! monitor is one-shot, and a failed notification never clears the fatal.

use std::cell::{Cell, RefCell};
use std::future::{ready, Future};
use std::pin::Pin;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
use std::time::Duration;

use hermes_gateway::relay::adapter_auth::{
    watch_for_revocation, RelayAuthLifecycle, RelayAuthTransport, CREDENTIALS_MISSING_CODE,
    DEFAULT_POLL_INTERVAL_S, DISABLED_CODE, DISABLED_MESSAGE,
};

/// Minimal same-thread executor: every future used here resolves without an
/// external wake-up. Pattern from `qqbot/keyboards.rs` in this crate.
fn block_on<F>(mut future: F) -> F::Output
where
    F: Future,
{
    fn raw_waker() -> RawWaker {
        fn no_op(_: *const ()) {}
        fn clone(_: *const ()) -> RawWaker {
            raw_waker()
        }
        let vtable = &RawWakerVTable::new(clone, no_op, no_op, no_op);
        RawWaker::new(std::ptr::null(), vtable)
    }

    // SAFETY: the no-op waker never dereferences its null data pointer.
    let waker = unsafe { Waker::from_raw(raw_waker()) };
    let mut cx = Context::from_waker(&waker);
    // SAFETY: `future` is a stack local and is not moved after pinning.
    let mut future = unsafe { Pin::new_unchecked(&mut future) };
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(output) => return output,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

struct TestTransport<'a> {
    revoked: &'a Cell<bool>,
    checks: Cell<usize>,
}

impl RelayAuthTransport for TestTransport<'_> {
    fn auth_revoked(&self) -> bool {
        self.checks.set(self.checks.get() + 1);
        self.revoked.get()
    }
}

#[test]
fn missing_credentials_sets_retryable_fatal_and_fails_connect() {
    let mut lifecycle = RelayAuthLifecycle::default();
    let connected = lifecycle.await_relay_credentials("gatewayId was revoked");

    assert!(!connected);
    let fatal = lifecycle.fatal_error().expect("fatal recorded");
    assert_eq!(fatal.code, CREDENTIALS_MISSING_CODE);
    assert_eq!(fatal.message, "gatewayId was revoked");
    assert!(fatal.retryable);
}

#[test]
fn revocation_monitor_is_one_shot_and_can_be_rearmed_after_exit() {
    let mut lifecycle = RelayAuthLifecycle::default();
    assert!(lifecycle.start_revocation_monitor());
    assert!(lifecycle.revocation_monitor_running());
    assert!(!lifecycle.start_revocation_monitor());

    lifecycle.revocation_monitor_finished();
    assert!(lifecycle.start_revocation_monitor());
}

#[test]
fn no_transport_leaves_both_fatal_and_notification_alone() {
    let mut lifecycle = RelayAuthLifecycle::default();
    assert!(lifecycle.start_revocation_monitor());
    let notified = Cell::new(0);

    block_on(watch_for_revocation(
        &mut lifecycle,
        None,
        DEFAULT_POLL_INTERVAL_S,
        |_| -> std::future::Ready<()> {
            panic!("no transport: nothing to sleep for")
        },
        || {
            notified.set(notified.get() + 1);
            ready(Ok::<(), ()>(()))
        },
    ));

    assert!(lifecycle.fatal_error().is_none());
    assert_eq!(notified.get(), 0);
    assert!(!lifecycle.revocation_monitor_running());
    assert!(lifecycle.start_revocation_monitor());
}

#[test]
fn already_revoked_transition_disables_adapter_without_sleeping() {
    let mut lifecycle = RelayAuthLifecycle::default();
    let revoked = Cell::new(true);
    let transport = TestTransport {
        revoked: &revoked,
        checks: Cell::new(0),
    };
    let notified = Cell::new(0);

    block_on(watch_for_revocation(
        &mut lifecycle,
        Some(&transport),
        DEFAULT_POLL_INTERVAL_S,
        |_| -> std::future::Ready<()> {
            panic!("revoked: must not sleep before setting fatal")
        },
        || {
            notified.set(notified.get() + 1);
            ready(Ok::<(), ()>(()))
        },
    ));

    assert_eq!(transport.checks.get(), 1);
    assert_eq!(notified.get(), 1);
    let fatal = lifecycle.fatal_error().expect("revocation fatal");
    assert_eq!(fatal.code, DISABLED_CODE);
    assert_eq!(fatal.message, DISABLED_MESSAGE);
    assert!(!fatal.retryable);
}

#[test]
fn watcher_polls_until_revocation_then_notifies_once() {
    let mut lifecycle = RelayAuthLifecycle::default();
    let revoked = Cell::new(false);
    let transport = TestTransport {
        revoked: &revoked,
        checks: Cell::new(0),
    };
    let sleeps = Cell::new(0);
    let intervals = RefCell::new(Vec::new());
    let notified = Cell::new(0);

    block_on(watch_for_revocation(
        &mut lifecycle,
        Some(&transport),
        DEFAULT_POLL_INTERVAL_S,
        |interval| {
            intervals.borrow_mut().push(interval);
            let n = sleeps.get() + 1;
            sleeps.set(n);
            if n == 2 {
                revoked.set(true);
            }
            ready(())
        },
        || {
            notified.set(notified.get() + 1);
            ready(Ok::<(), ()>(()))
        },
    ));

    assert_eq!(transport.checks.get(), 3);
    assert_eq!(sleeps.get(), 2);
    assert_eq!(
        *intervals.borrow(),
        vec![Duration::from_secs(1), Duration::from_secs(1)]
    );
    assert_eq!(notified.get(), 1);
    assert_eq!(
        lifecycle.fatal_error().expect("revocation fatal").code,
        DISABLED_CODE
    );
}

#[test]
fn notification_failure_keeps_fatal_and_non_positive_interval_yields_immediately() {
    let mut lifecycle = RelayAuthLifecycle::default();
    let revoked = Cell::new(true);
    let transport = TestTransport {
        revoked: &revoked,
        checks: Cell::new(0),
    };
    let notified = Cell::new(0);

    block_on(watch_for_revocation(
        &mut lifecycle,
        Some(&transport),
        -1.0,
        |interval| {
            assert_eq!(interval, Duration::ZERO);
            ready(())
        },
        || {
            notified.set(notified.get() + 1);
            ready(Err::<(), _>("notify unavailable"))
        },
    ));

    assert_eq!(notified.get(), 1);
    let fatal = lifecycle.fatal_error().expect("revocation fatal");
    assert_eq!(fatal.code, DISABLED_CODE);
    assert!(!fatal.retryable);
}
