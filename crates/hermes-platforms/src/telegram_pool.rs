//! Telegram HTTP pool generations that close only once nothing still uses them (@ `a6d60ed`).
//!
//! PARITY: `plugins/platforms/telegram/telegram_pool.py`. Closing a pool under an in-flight
//! connect or response orphans the socket when the peer later FINs it (CLOSE_WAIT until process
//! exit), and fails the requests still on that pool. A [`PoolGeneration`] counts the requests
//! and open response bodies using it; `retire()` closes it at once when idle, else when the last
//! body closes, with a grace bound so a wedged long-poll cannot pin it forever. A failed request
//! also reclaims proxy-tunnel connections left ACTIVE with no request owning them.
//!
//! Divergences: upstream is async (`asyncio`, `httpx`); this crate is single-threaded and blocking,
//! so deferred work goes through a caller-supplied [`Spawner`] and the inner pool through
//! [`PoolTransport`]. Production callers supply the real transport and scheduler; no logger is
//! used here, and close errors are swallowed (upstream logs a debug line). `nofile_soft_limit`
//! reads `/proc/self/limits` on Linux and returns `None` elsewhere (Windows has no RLIMIT_NOFILE);
//! other Unix callers can pass their own soft limit to [`fd_bounded_limits_with_soft`].

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::io::Read;
use std::rc::Rc;
use std::time::Duration;

/// Upstream `RETIRE_GRACE_S`: far past any legitimate request, so a real send is never cut off.
pub const RETIRE_GRACE_S: f64 = 3600.0;
/// Upstream `_FD_SHARE`: every Telegram pool may use at most 1/4 of RLIMIT_NOFILE.
pub const FD_SHARE: usize = 4;
/// Upstream `_PTB_CLIENTS`: the general and getUpdates clients.
pub const PTB_CLIENTS: usize = 2;
/// Upstream `_MIN_POOL_CONNECTIONS`: the cap never starves a path below four sockets.
pub const MIN_POOL_CONNECTIONS: usize = 4;
/// Upstream `MAX_FALLBACK_IPS`: bounded so the fallback walk cannot grow the pool count without limit.
pub const MAX_FALLBACK_IPS: usize = 4;

/// `httpx.Limits` subset that the descriptor-budget cap reads and rewrites.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_connections: Option<usize>,
    pub max_keepalive_connections: Option<usize>,
    pub keepalive_expiry: Option<Duration>,
}

/// Linux soft descriptor limit, or `None` when the host does not expose one (upstream Windows).
pub fn nofile_soft_limit() -> Option<usize> {
    let text = std::fs::read_to_string("/proc/self/limits").ok()?;
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        if fields.next() == Some("Max")
            && fields.next() == Some("open")
            && fields.next() == Some("files")
        {
            return fields
                .next()?
                .parse::<usize>()
                .ok()
                .filter(|soft| *soft > 0);
        }
    }
    None
}

/// Upstream `fd_bounded_limits`: `limits` with `max_connections` capped so
/// `PTB_CLIENTS × paths` pools fit in their share of the descriptor budget.
pub fn fd_bounded_limits(limits: Limits, paths: usize) -> Limits {
    fd_bounded_limits_with_soft(limits, paths, nofile_soft_limit())
}

/// Same rule with an explicit soft limit — the seam upstream's test patches via `_nofile_soft_limit`.
pub fn fd_bounded_limits_with_soft(limits: Limits, paths: usize, soft: Option<usize>) -> Limits {
    let Some(soft) = soft.filter(|soft| *soft > 0) else {
        return limits;
    };
    let Some(requested) = limits.max_connections else {
        return limits;
    };
    let cap = MIN_POOL_CONNECTIONS.max(soft / FD_SHARE / (PTB_CLIENTS * paths.max(1)));
    if requested <= cap {
        return limits;
    }
    Limits {
        max_connections: Some(cap),
        max_keepalive_connections: Some(
            limits
                .max_keepalive_connections
                .map_or(cap, |keepalive| keepalive.min(cap)),
        ),
        keepalive_expiry: limits.keepalive_expiry,
    }
}

/// Identity of one pooled connection (upstream compares `id(entry.connection)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConnectionId(pub usize);

/// The observable state of a pooled connection: upstream's `is_idle()` / `is_closed()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolConnection {
    pub id: ConnectionId,
    pub idle: bool,
    pub closed: bool,
}

/// Upstream `transport._pool`: its connections and the connection each request entry owns.
#[derive(Debug, Clone, Default)]
pub struct PoolView {
    pub connections: Vec<PoolConnection>,
    pub request_connections: Vec<Option<ConnectionId>>,
}

/// Connections neither idle, closed, nor serving a live request — the tunnels httpcore leaves
/// ACTIVE after a failed TLS-over-CONNECT handshake, each holding a pool slot forever.
pub fn unowned_active_connections(pool: &PoolView) -> Vec<ConnectionId> {
    let owned: HashSet<ConnectionId> = pool.request_connections.iter().flatten().copied().collect();
    pool.connections
        .iter()
        .filter(|conn| !owned.contains(&conn.id) && !conn.idle && !conn.closed)
        .map(|conn| conn.id)
        .collect()
}

/// Upstream `_close_unowned_connections`: schedule a real close for each reclaimed connection.
/// `close` is the transport's own close path, never a canned success.
pub fn close_unowned_connections(pool: &PoolView, mut close: impl FnMut(ConnectionId)) {
    for id in unowned_active_connections(pool) {
        close(id);
    }
}

/// A response body chunk source. `close` releases the socket back to the pool or discards it.
pub trait Body {
    fn next_chunk(&mut self) -> Option<Vec<u8>>;
    fn close(&mut self) {}
}

/// Adapter for any real blocking body (`reqwest::blocking::Response` implements `Read`).
pub struct ReadBody<R: Read>(pub R);

impl<R: Read> Body for ReadBody<R> {
    fn next_chunk(&mut self) -> Option<Vec<u8>> {
        let mut chunk = [0u8; 8192];
        match self.0.read(&mut chunk) {
            Ok(0) | Err(_) => None,
            Ok(n) => Some(chunk[..n].to_vec()),
        }
    }
}

/// Upstream `_LeasedStream`: closing the body returns this generation's lease exactly once.
pub struct LeasedStream {
    body: Option<Box<dyn Body>>,
    on_close: Option<Box<dyn FnOnce()>>,
}

impl LeasedStream {
    pub fn new(body: Box<dyn Body>, on_close: Box<dyn FnOnce()>) -> Self {
        Self {
            body: Some(body),
            on_close: Some(on_close),
        }
    }

    pub fn next_chunk(&mut self) -> Option<Vec<u8>> {
        self.body.as_mut()?.next_chunk()
    }

    pub fn is_open(&self) -> bool {
        self.body.is_some()
    }

    /// Upstream `aclose()`: the body closes first, then the lease is released in a `finally`.
    pub fn close(&mut self) {
        struct ReleaseGuard(Option<Box<dyn FnOnce()>>);
        impl Drop for ReleaseGuard {
            fn drop(&mut self) {
                if let Some(release) = self.0.take() {
                    release();
                }
            }
        }
        let body = self.body.take();
        let _guard = ReleaseGuard(self.on_close.take());
        if let Some(mut body) = body {
            body.close();
        }
    }
}

impl Drop for LeasedStream {
    fn drop(&mut self) {
        self.close();
    }
}

impl fmt::Debug for LeasedStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LeasedStream")
            .field("open", &self.body.is_some())
            .finish()
    }
}

/// The unmodified response returned by the inner transport, before the lease is attached.
pub struct RawResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Body>,
}

/// A response whose stream returns the generation's lease when it closes.
#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub stream: LeasedStream,
}

/// An HTTP request. Callers convert their own request type into this shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub url: String,
}

impl Request {
    pub fn new(method: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            method: method.into(),
            url: url.into(),
        }
    }
}

/// The real pool behind a generation. No method here returns a fabricated success: a caller
/// implements these against its HTTP client and its pool's own bookkeeping.
pub trait PoolTransport: 'static {
    type Error;

    fn handle_request(&self, request: &Request) -> Result<RawResponse, Self::Error>;
    /// `None` when the pool does not expose its connections (upstream's early return).
    fn pool_view(&self) -> Option<PoolView> {
        None
    }
    fn close_connection(&self, id: ConnectionId);
    /// Upstream's `AsyncHTTPTransport.aclose()`; errors are swallowed by [`PoolGeneration`].
    fn close(&self) -> Result<(), String>;
}

/// Handle for a scheduled close, cancellable before it fires (upstream's `asyncio.TimerHandle`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimerHandle(u64);

impl TimerHandle {
    pub fn new(id: u64) -> Self {
        Self(id)
    }
}

/// Upstream's `asyncio` seams: spawn a close now, or after the grace delay, and cancel a timer.
pub trait Spawner {
    fn spawn(&self, task: Box<dyn FnOnce()>);
    fn schedule(&self, delay: Duration, task: Box<dyn FnOnce()>) -> TimerHandle;
    fn cancel(&self, handle: TimerHandle);
}

#[derive(Default)]
struct State {
    active: isize,
    retired: bool,
    closed: bool,
    grace: Option<TimerHandle>,
}

struct Shared<T: PoolTransport> {
    inner: Rc<T>,
    state: Rc<RefCell<State>>,
    spawner: Rc<dyn Spawner>,
}

impl<T: PoolTransport> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self {
            inner: Rc::clone(&self.inner),
            state: Rc::clone(&self.state),
            spawner: Rc::clone(&self.spawner),
        }
    }
}

impl<T: PoolTransport> Shared<T> {
    /// Upstream `_release`: the last request on a retired generation spawns its close.
    fn release(&self) {
        let should_close = {
            let mut state = self.state.borrow_mut();
            state.active -= 1;
            state.retired && state.active <= 0
        };
        if should_close {
            self.spawn_close();
        }
    }

    fn spawn_close(&self) {
        let shared = self.clone();
        self.spawner.spawn(Box::new(move || shared.close_now()));
    }

    /// Upstream `_close`: idempotent; drop the grace timer that holds this generation.
    fn close_now(&self) {
        let grace = {
            let mut state = self.state.borrow_mut();
            if state.closed {
                return;
            }
            state.closed = true;
            state.grace.take()
        };
        if let Some(grace) = grace {
            self.spawner.cancel(grace);
        }
        // A broken pool's close never masks the caller's error.
        let _ = self.inner.close();
    }
}

/// One real inner pool plus the count of requests and open bodies still using it.
pub struct PoolGeneration<T: PoolTransport> {
    shared: Shared<T>,
}

impl<T: PoolTransport> PoolGeneration<T> {
    pub fn new(inner: T, spawner: Rc<dyn Spawner>) -> Self {
        Self {
            shared: Shared {
                inner: Rc::new(inner),
                state: Rc::new(RefCell::new(State::default())),
                spawner,
            },
        }
    }

    /// Upstream `handle_async_request`: a failed request reclaims unowned connections and gives
    /// back its lease; a successful one hands the caller a body that gives it back on close.
    pub fn handle_request(&self, request: &Request) -> Result<Response, T::Error> {
        self.shared.state.borrow_mut().active += 1;
        match self.shared.inner.handle_request(request) {
            Ok(raw) => {
                let shared = self.shared.clone();
                Ok(Response {
                    status: raw.status,
                    headers: raw.headers,
                    stream: LeasedStream::new(raw.body, Box::new(move || shared.release())),
                })
            }
            Err(err) => {
                if let Some(pool) = self.shared.inner.pool_view() {
                    let inner = Rc::clone(&self.shared.inner);
                    close_unowned_connections(&pool, |id| {
                        let inner = Rc::clone(&inner);
                        self.shared
                            .spawner
                            .spawn(Box::new(move || inner.close_connection(id)));
                    });
                }
                self.shared.release();
                Err(err)
            }
        }
    }

    /// Upstream `mark_retired`: no new generation is handed out after this point.
    pub fn mark_retired(&self) {
        self.shared.state.borrow_mut().retired = true;
    }

    /// Upstream `retire`: close now if idle, else on the last release, or after the grace bound.
    pub fn retire(&self) {
        self.mark_retired();
        let (active, grace) = {
            let state = self.shared.state.borrow();
            (state.active, state.grace)
        };
        if active <= 0 {
            self.shared.close_now();
            return;
        }
        if grace.is_none() {
            let shared = self.shared.clone();
            let handle = self.shared.spawner.schedule(
                Duration::from_secs_f64(RETIRE_GRACE_S),
                Box::new(move || shared.spawn_close()),
            );
            self.shared.state.borrow_mut().grace = Some(handle);
        }
    }

    /// Upstream `aclose` is `retire`: a busy generation stays usable until its bodies drain.
    pub fn aclose(&self) {
        self.retire();
    }

    pub fn active(&self) -> isize {
        self.shared.state.borrow().active
    }

    pub fn is_retired(&self) -> bool {
        self.shared.state.borrow().retired
    }

    pub fn is_closed(&self) -> bool {
        self.shared.state.borrow().closed
    }

    pub fn has_grace(&self) -> bool {
        self.shared.state.borrow().grace.is_some()
    }
}
