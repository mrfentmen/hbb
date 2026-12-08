//! Parity for `plugins/platforms/telegram/telegram_pool.py` @ `a6d60ed`.
//!
//! Mirrors `tests/e2e/core/platforms/test_telegram_request_pool_lifecycle.py`: the descriptor
//! budget for 2 clients × (fallback IPs + hostname) pools, unowned proxy-tunnel reclamation
//! after a failed request, a lease returned when the response body ends, grace-timer
//! cancellation on close, and an idempotent close that never masks a broken pool.
//! No network and no project execution: the inner transport and scheduler are local seams, and
//! every assertion is on observable generation state, closes, and reclaimed connections.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use hermes_platforms::telegram_pool::{
    close_unowned_connections, fd_bounded_limits_with_soft, Body, ConnectionId, Limits,
    PoolConnection, PoolGeneration, PoolTransport, PoolView, RawResponse, Request, Spawner,
    TimerHandle, RETIRE_GRACE_S,
};

// A loopback URL: the transport is a local seam, so no test may name a live vendor endpoint.
const API: &str = "http://127.0.0.1:1/bot1/getMe";

#[derive(Default)]
struct Log {
    requests: Cell<usize>,
    closes: Cell<usize>,
    closed_connections: RefCell<Vec<ConnectionId>>,
    close_error: Cell<bool>,
}

struct FakeBody {
    chunks: VecDeque<Vec<u8>>,
    closes: Rc<Cell<usize>>,
}

impl Body for FakeBody {
    fn next_chunk(&mut self) -> Option<Vec<u8>> {
        self.chunks.pop_front()
    }

    fn close(&mut self) {
        self.closes.set(self.closes.get() + 1);
    }
}

fn raw_response(body_closes: Rc<Cell<usize>>) -> RawResponse {
    RawResponse {
        status: 200,
        headers: vec![("content-type".to_string(), "application/json".to_string())],
        body: Box::new(FakeBody {
            chunks: VecDeque::from(vec![b"{}".to_vec()]),
            closes: body_closes,
        }),
    }
}

struct FakeTransport {
    responses: RefCell<VecDeque<Result<RawResponse, String>>>,
    pool: RefCell<Option<PoolView>>,
    log: Rc<Log>,
}

impl FakeTransport {
    fn new(log: Rc<Log>, responses: Vec<Result<RawResponse, String>>) -> Self {
        Self {
            responses: RefCell::new(responses.into()),
            pool: RefCell::new(None),
            log,
        }
    }

    fn with_pool(self, pool: PoolView) -> Self {
        *self.pool.borrow_mut() = Some(pool);
        self
    }
}

impl PoolTransport for FakeTransport {
    type Error = String;

    fn handle_request(&self, _request: &Request) -> Result<RawResponse, Self::Error> {
        self.log.requests.set(self.log.requests.get() + 1);
        self.responses
            .borrow_mut()
            .pop_front()
            .expect("no scripted response left")
    }

    fn pool_view(&self) -> Option<PoolView> {
        self.pool.borrow().clone()
    }

    fn close_connection(&self, id: ConnectionId) {
        self.log.closed_connections.borrow_mut().push(id);
    }

    fn close(&self) -> Result<(), String> {
        self.log.closes.set(self.log.closes.get() + 1);
        if self.log.close_error.get() {
            Err("broken pool".to_string())
        } else {
            Ok(())
        }
    }
}

struct Timer {
    handle: TimerHandle,
    delay: Duration,
    task: Option<Box<dyn FnOnce()>>,
    cancelled: bool,
}

/// A scheduler that only runs work when the test says so, like awaiting a spawned task.
#[derive(Default)]
struct ManualSpawner {
    spawned: RefCell<Vec<Box<dyn FnOnce()>>>,
    timers: RefCell<Vec<Timer>>,
    next: Cell<u64>,
}

impl ManualSpawner {
    fn run_spawned(&self) -> usize {
        let tasks = std::mem::take(&mut *self.spawned.borrow_mut());
        let count = tasks.len();
        for task in tasks {
            task();
        }
        count
    }

    fn fire_timers(&self) -> usize {
        let mut timers = self.timers.borrow_mut();
        let due: Vec<_> = timers
            .iter_mut()
            .filter(|timer| !timer.cancelled)
            .filter_map(|timer| timer.task.take())
            .collect();
        drop(timers);
        let count = due.len();
        for task in due {
            task();
        }
        count
    }

    fn timer_count(&self) -> usize {
        self.timers.borrow().len()
    }

    fn cancelled_count(&self) -> usize {
        self.timers
            .borrow()
            .iter()
            .filter(|timer| timer.cancelled)
            .count()
    }

    fn first_delay(&self) -> Option<Duration> {
        self.timers.borrow().first().map(|timer| timer.delay)
    }
}

impl Spawner for ManualSpawner {
    fn spawn(&self, task: Box<dyn FnOnce()>) {
        self.spawned.borrow_mut().push(task);
    }

    fn schedule(&self, delay: Duration, task: Box<dyn FnOnce()>) -> TimerHandle {
        let handle = TimerHandle::new(self.next.get());
        self.next.set(self.next.get() + 1);
        self.timers.borrow_mut().push(Timer {
            handle,
            delay,
            task: Some(task),
            cancelled: false,
        });
        handle
    }

    fn cancel(&self, handle: TimerHandle) {
        if let Some(timer) = self
            .timers
            .borrow_mut()
            .iter_mut()
            .find(|timer| timer.handle == handle)
        {
            timer.cancelled = true;
            timer.task = None;
        }
    }
}

#[test]
fn descriptor_cap_fits_two_clients_times_paths_into_a_quarter_of_the_limit() {
    let limits = Limits {
        max_connections: Some(512),
        max_keepalive_connections: Some(5),
        keepalive_expiry: Some(Duration::from_secs(30)),
    };
    let capped = fd_bounded_limits_with_soft(limits, 7, Some(1024)); // 6 fallback IPs + hostname

    assert_eq!(capped.max_connections, Some(18)); // 1024 / 4 / (2 * 7), floored
    assert_eq!(capped.max_keepalive_connections, Some(5));
    assert_eq!(capped.keepalive_expiry, Some(Duration::from_secs(30)));
    assert!(2 * 7 * capped.max_connections.unwrap() <= 1024 / 4);
}

#[test]
fn small_override_and_keepalive_off_survive_the_cap() {
    let small = Limits {
        max_connections: Some(4),
        max_keepalive_connections: None,
        keepalive_expiry: None,
    };
    assert_eq!(fd_bounded_limits_with_soft(small, 7, Some(1024)), small);

    let no_keepalive = Limits {
        max_connections: Some(512),
        max_keepalive_connections: Some(0),
        keepalive_expiry: None,
    };
    let capped = fd_bounded_limits_with_soft(no_keepalive, 7, Some(1024));
    assert!(capped.max_connections < no_keepalive.max_connections);
    assert_eq!(capped.max_keepalive_connections, Some(0));
    assert_eq!(
        fd_bounded_limits_with_soft(no_keepalive, 7, None),
        no_keepalive
    );
    assert_eq!(
        fd_bounded_limits_with_soft(
            Limits {
                max_connections: None,
                ..no_keepalive
            },
            7,
            Some(1024),
        )
        .max_connections,
        None
    );
    // Zero paths still means the one hostname path.
    assert_eq!(
        fd_bounded_limits_with_soft(no_keepalive, 0, Some(1024)).max_connections,
        Some(128)
    );
}

#[test]
fn failed_request_reclaims_only_unowned_active_connections() {
    let pool = PoolView {
        connections: vec![
            PoolConnection {
                id: ConnectionId(1),
                idle: false,
                closed: false,
            }, // tunnel left ACTIVE: reclaim
            PoolConnection {
                id: ConnectionId(2),
                idle: true,
                closed: false,
            }, // idle: keep
            PoolConnection {
                id: ConnectionId(3),
                idle: false,
                closed: true,
            }, // closed: keep
            PoolConnection {
                id: ConnectionId(4),
                idle: false,
                closed: false,
            }, // owned by a request: keep
        ],
        request_connections: vec![Some(ConnectionId(4)), None],
    };
    let log = Rc::new(Log::default());
    let transport =
        FakeTransport::new(Rc::clone(&log), vec![Err("ConnectError".to_string())]).with_pool(pool);
    let manual = Rc::new(ManualSpawner::default());
    let spawner: Rc<dyn Spawner> = manual.clone();
    let generation = PoolGeneration::new(transport, spawner);

    let error = generation
        .handle_request(&Request::new("POST", API))
        .expect_err("a failed connect propagates");
    assert_eq!(error, "ConnectError");
    assert_eq!(generation.active(), 0);
    assert_eq!(manual.run_spawned(), 1);
    assert_eq!(*log.closed_connections.borrow(), vec![ConnectionId(1)]);
    assert_eq!(
        log.closes.get(),
        0,
        "a failed request on an active generation does not retire it"
    );

    let mut reclaimed = Vec::new();
    close_unowned_connections(
        &PoolView {
            connections: vec![PoolConnection {
                id: ConnectionId(9),
                idle: false,
                closed: false,
            }],
            request_connections: vec![],
        },
        |id| reclaimed.push(id),
    );
    assert_eq!(reclaimed, vec![ConnectionId(9)]);
}

#[test]
fn retired_busy_generation_closes_once_when_its_body_ends() {
    let log = Rc::new(Log::default());
    let body_closes = Rc::new(Cell::new(0));
    let transport = FakeTransport::new(
        Rc::clone(&log),
        vec![Ok(raw_response(Rc::clone(&body_closes)))],
    );
    let manual = Rc::new(ManualSpawner::default());
    let spawner: Rc<dyn Spawner> = manual.clone();
    let generation = PoolGeneration::new(transport, spawner);

    let mut response = generation
        .handle_request(&Request::new("POST", API))
        .expect("the inner transport serves the request");
    assert_eq!(response.status, 200);
    assert_eq!(response.stream.next_chunk(), Some(b"{}".to_vec()));
    assert_eq!(generation.active(), 1);

    generation.retire();
    assert!(generation.is_retired());
    assert!(!generation.is_closed());
    assert_eq!(manual.timer_count(), 1);
    assert_eq!(manual.first_delay(), Some(Duration::from_secs(3600)));
    assert_eq!(RETIRE_GRACE_S, 3600.0);

    response.stream.close();
    assert_eq!(body_closes.get(), 1);
    assert_eq!(generation.active(), 0);
    assert_eq!(manual.run_spawned(), 1);
    assert!(generation.is_closed());
    assert_eq!(log.closes.get(), 1);
    assert_eq!(
        manual.cancelled_count(),
        1,
        "the grace timer must not hold the closed generation"
    );

    response.stream.close();
    assert_eq!(manual.run_spawned(), 0);
    assert_eq!(log.closes.get(), 1);
}

#[test]
fn grace_bound_closes_a_wedged_body_without_double_closing() {
    let log = Rc::new(Log::default());
    let body_closes = Rc::new(Cell::new(0));
    let transport = FakeTransport::new(
        Rc::clone(&log),
        vec![Ok(raw_response(Rc::clone(&body_closes)))],
    );
    let manual = Rc::new(ManualSpawner::default());
    let spawner: Rc<dyn Spawner> = manual.clone();
    let generation = PoolGeneration::new(transport, spawner);

    let mut response = generation
        .handle_request(&Request::new("POST", API))
        .expect("the inner transport serves the request");
    generation.retire();
    assert!(generation.has_grace());

    assert_eq!(manual.fire_timers(), 1, "the timer spawns the close");
    assert!(
        !generation.is_closed(),
        "the close is deferred to the spawn"
    );
    assert_eq!(manual.run_spawned(), 1);
    assert!(generation.is_closed());

    response.stream.close();
    assert_eq!(body_closes.get(), 1);
    assert_eq!(
        manual.run_spawned(),
        1,
        "the late release still spawns a close"
    );
    assert_eq!(log.closes.get(), 1, "but the idempotent close is a no-op");
}

#[test]
fn idle_retire_closes_at_once_and_a_broken_pool_does_not_panic() {
    let log = Rc::new(Log::default());
    log.close_error.set(true);
    let transport = FakeTransport::new(Rc::clone(&log), vec![]);
    let manual = Rc::new(ManualSpawner::default());
    let spawner: Rc<dyn Spawner> = manual.clone();
    let generation = PoolGeneration::new(transport, spawner);

    generation.retire();
    assert!(generation.is_closed());
    assert_eq!(log.closes.get(), 1);
    assert_eq!(manual.timer_count(), 0);

    generation.aclose();
    assert_eq!(log.closes.get(), 1);
    assert_eq!(manual.run_spawned(), 0);
}

#[test]
fn the_next_request_uses_a_fresh_generation_after_retirement() {
    let old_log = Rc::new(Log::default());
    let new_log = Rc::new(Log::default());
    let body_closes = Rc::new(Cell::new(0));
    let manual = Rc::new(ManualSpawner::default());
    let old_spawner: Rc<dyn Spawner> = manual.clone();
    let old_transport =
        FakeTransport::new(Rc::clone(&old_log), vec![Ok(raw_response(body_closes))]);
    let old = PoolGeneration::new(old_transport, old_spawner);

    let mut first = old
        .handle_request(&Request::new("POST", API))
        .expect("the first generation serves its request");
    old.aclose();
    assert!(!old.is_closed(), "a busy generation drains before closing");
    first.stream.close();
    manual.run_spawned();
    assert!(old.is_closed());

    let new_spawner: Rc<dyn Spawner> = manual.clone();
    let new_transport = FakeTransport::new(
        Rc::clone(&new_log),
        vec![Ok(raw_response(Rc::new(Cell::new(0))))],
    );
    let fresh = PoolGeneration::new(new_transport, new_spawner);
    let second = fresh
        .handle_request(&Request::new("POST", API))
        .expect("a fresh generation serves the next request");
    assert_eq!(second.status, 200);
    assert_eq!(new_log.requests.get(), 1);
    assert_eq!(old_log.requests.get(), 1);
}
