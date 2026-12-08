//! Teardown scope for terminal environments: which profile a teardown runs in,
//! and where a garbage-collected environment's cleanup may run.
//!
//! PARITY: `terminal_backends/teardown_scope.py` @ a6d60ed (171 LOC).
//!
//! The idle reaper, atexit and a collecting thread need not carry the owning
//! profile's scope, so a teardown binds it (owner home). A finalizer runs on
//! whichever thread triggered the collection, so `finalizer_must_hand_off`
//! asks for a counted worker instead of blocking an event loop or re-taking a
//! lock its own thread holds.
//!
//! DIVERGENCES (this module is the Rust home of these seams):
//! - Python `contextvars.Context` has no std equivalent; the snapshot factory
//!   in `crate::thread_context` supplies one, and home/scope/multiplex values
//!   are carried explicitly by `ScopeContext`.
//! - `asyncio._get_running_loop()` is a runtime fact Python can query. Rust
//!   executors are library-managed, so the embedding loop marks itself with
//!   `enter_async_loop` while it runs; an unmarked thread is not a loop.
//! - `ConfigBackendUnavailable` is a Python `SystemExit`. Here a
//!   `ProfileBinder` returns it as an error; no thread is ended.
//! - Upstream reads `env._owner_hermes_home`; callers pass the owner home
//!   explicitly (no environment trait exists in this crate).
//! - Upstream's reentrant `Condition` becomes a reentrant counter plus a
//!   bounded poll in `wait_for_finalizers`.

use std::cell::RefCell;
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use hermes_constants::{
    get_hermes_home, get_hermes_home_override, reset_hermes_home_override,
    set_hermes_home_override, OverrideToken,
};
use log::{debug, warn};
use parking_lot::ReentrantMutex;

use crate::thread_context::capture_snapshot;

/// Bound scope value, reduced to the fields this module reads (home and
/// hosted-ness). The full tenant/actor scope lives in the agent crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    /// Profile home (upstream `Scope.agent`).
    pub home: PathBuf,
    /// A hosted sandbox may not switch profiles.
    pub hosted: bool,
}

/// A config-plane outage while binding a profile (upstream `SystemExit`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigBackendUnavailable {
    pub message: String,
}

impl ConfigBackendUnavailable {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ConfigBackendUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl Error for ConfigBackendUnavailable {}

thread_local! {
    static TEARDOWN_STATE: RefCell<TeardownState> = const { RefCell::new(TeardownState {
        depth: 0,
        fallback: false,
        cross_profile_worker: false,
        scope: None,
        multiplex_context: None,
        async_loop: 0,
    }) };
}

struct TeardownState {
    depth: usize,
    fallback: bool,
    cross_profile_worker: bool,
    scope: Option<Scope>,
    multiplex_context: Option<bool>,
    async_loop: usize,
}

static MULTIPLEX_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Process-wide multiplex flag (upstream `_MULTIPLEX_ACTIVE`). Returns the
/// previous value.
pub fn set_multiplex_active(active: bool) -> bool {
    MULTIPLEX_ACTIVE.swap(active, Ordering::SeqCst)
}

/// True in a multiplexing process, or for a task running under multiplex
/// semantics (upstream `is_multiplex_active`).
pub fn is_multiplex_active() -> bool {
    MULTIPLEX_ACTIVE.load(Ordering::SeqCst)
        || TEARDOWN_STATE.with(|s| s.borrow().multiplex_context.unwrap_or(false))
}

/// Task-local multiplex semantics (upstream `set_multiplex_context`). Restored
/// on drop, including after a panic.
pub struct MultiplexGuard(bool);

impl Drop for MultiplexGuard {
    fn drop(&mut self) {
        TEARDOWN_STATE.with(|s| s.borrow_mut().multiplex_context = self.0);
    }
}

pub fn set_multiplex_context(active: bool) -> MultiplexGuard {
    let previous = TEARDOWN_STATE.with(|s| {
        let mut s = s.borrow_mut();
        let previous = s.multiplex_context;
        s.multiplex_context = Some(active);
        previous
    });
    MultiplexGuard(previous)
}

/// Current bound scope, if any (upstream `current_scope`).
pub fn current_scope() -> Option<Scope> {
    TEARDOWN_STATE.with(|s| s.borrow().scope.clone())
}

/// The bound scope when it is hosted, else `None`.
pub fn hosted_scope() -> Option<Scope> {
    current_scope().filter(|scope| scope.hosted)
}

/// Bind a scope on this thread until the guard drops (upstream `bind_state`).
pub struct ScopeGuard(Option<Scope>);

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        TEARDOWN_STATE.with(|s| s.borrow_mut().scope = self.0.take());
    }
}

pub fn set_scope(scope: Option<Scope>) -> ScopeGuard {
    let previous = TEARDOWN_STATE.with(|s| {
        let mut s = s.borrow_mut();
        let previous = s.scope.take();
        s.scope = scope;
        previous
    });
    ScopeGuard(previous)
}

/// A profile binding: home override plus local scope, restored on drop.
pub struct ProfileBinding {
    _home_token: OverrideToken,
    _scope_guard: ScopeGuard,
}

/// Config binding seam. The default sets the real home override and binds a
/// local scope; a host with a remote config plane may install a binder that
/// reports `ConfigBackendUnavailable` (upstream monkeypatch point).
pub type ProfileBinder =
    dyn Fn(&Path) -> Result<ProfileBinding, ConfigBackendUnavailable> + Send + Sync;

static BINDER: OnceLock<Mutex<Option<Arc<ProfileBinder>>>> = OnceLock::new();

pub fn set_profile_binder(binder: Option<Arc<ProfileBinder>>) {
    let cell = BINDER.get_or_init(|| Mutex::new(None));
    *cell.lock().unwrap() = binder;
}

/// Default binding: set the real home override and bind a local scope.
pub fn bind_profile_default(home: &Path) -> Result<ProfileBinding, ConfigBackendUnavailable> {
    let scope_guard = set_scope(Some(Scope {
        home: home.to_path_buf(),
        hosted: false,
    }));
    let home_token = set_hermes_home_override(Some(home));
    Ok(ProfileBinding {
        _home_token: home_token,
        _scope_guard: scope_guard,
    })
}

/// Bind home, secrets and terminal policy together (hydrate_secrets=False:
/// external secret sources are never hydrated during teardown).
pub fn bind_profile(home: &Path) -> Result<ProfileBinding, ConfigBackendUnavailable> {
    if let Some(binder) = BINDER.get().and_then(|cell| cell.lock().unwrap().clone()) {
        return binder(home);
    }
    bind_profile_default(home)
}

fn fallback_active() -> bool {
    TEARDOWN_STATE.with(|s| s.borrow().fallback)
}

struct FallbackGuard;

impl Drop for FallbackGuard {
    fn drop(&mut self) {
        TEARDOWN_STATE.with(|s| s.borrow_mut().fallback = false);
    }
}

fn enter_fallback() -> FallbackGuard {
    TEARDOWN_STATE.with(|s| s.borrow_mut().fallback = true);
    FallbackGuard
}

/// On a cross-profile finalizer worker nothing is bound, so a launch-profile
/// env would run without the scope multiplexed hosting requires.
fn bind_launch_home_here() -> bool {
    TEARDOWN_STATE.with(|s| {
        let s = s.borrow();
        s.cross_profile_worker && s.scope.is_none()
    }) && is_multiplex_active()
}

/// Bind local profile *home* for a body that runs outside that profile; the
/// bool yielded by the upstream context manager is returned as the first
/// tuple element: whether the body runs in that profile.
pub fn profile_home_scope<F, T>(home: Option<&Path>, teardown: bool, body: F) -> (bool, T)
where
    F: FnOnce() -> T,
{
    if fallback_active() {
        return (false, body());
    }
    let home = match home {
        Some(home) => home,
        None => return (true, body()),
    };
    let current = get_hermes_home();
    if hosted_scope().is_some() || (home == current.as_path() && !bind_launch_home_here()) {
        return (true, body());
    }
    match bind_profile(home) {
        Ok(_binding) => (true, body()),
        Err(err) => {
            if teardown {
                warn!(
                    "Config for profile {} is unavailable; running its teardown in {} instead: {}",
                    home.display(),
                    current.display(),
                    err
                );
                let _fallback = enter_fallback();
                (false, body())
            } else {
                debug!("Config for profile {} is unavailable: {}", home.display(), err);
                (false, body())
            }
        }
    }
}

struct DepthGuard(usize);

impl Drop for DepthGuard {
    fn drop(&mut self) {
        TEARDOWN_STATE.with(|s| s.borrow_mut().depth = self.0);
    }
}

/// Mark this thread as inside a teardown while the body runs. A collection
/// firing here must not run another environment's cleanup inline.
pub fn teardown_in_progress<F, T>(body: F) -> T
where
    F: FnOnce() -> T,
{
    let previous = TEARDOWN_STATE.with(|s| {
        let mut s = s.borrow_mut();
        let previous = s.depth;
        s.depth += 1;
        previous
    });
    let _guard = DepthGuard(previous);
    body()
}

/// Run an env's teardown in the profile that created it. Unscoped, sync-back
/// and persistent snapshot stores pass the launch profile's home instead.
pub fn owner_scope<F, T>(owner_home: Option<&Path>, body: F) -> T
where
    F: FnOnce() -> T,
{
    teardown_in_progress(|| profile_home_scope(owner_home, true, body).1)
}

/// True when a finalizer must hand cleanup to a worker: this thread is inside
/// a teardown or runs an event loop, or the env belongs to another profile.
pub fn finalizer_must_hand_off(owner_home: Option<&Path>) -> bool {
    let busy = TEARDOWN_STATE.with(|s| {
        let s = s.borrow();
        s.depth > 0 || s.async_loop > 0
    });
    if busy {
        return true;
    }
    match owner_home {
        Some(owner) => {
            let current = get_hermes_home();
            owner != current.as_path()
        }
        None => false,
    }
}

/// Mark this thread as running an event loop until the guard drops.
pub struct AsyncLoopGuard;

impl Drop for AsyncLoopGuard {
    fn drop(&mut self) {
        TEARDOWN_STATE.with(|s| s.borrow_mut().async_loop -= 1);
    }
}

pub fn enter_async_loop() -> AsyncLoopGuard {
    TEARDOWN_STATE.with(|s| s.borrow_mut().async_loop += 1);
    AsyncLoopGuard
}

static FINALIZERS: OnceLock<ReentrantMutex<usize>> = OnceLock::new();

fn finalizer_state() -> &'static ReentrantMutex<usize> {
    FINALIZERS.get_or_init(|| ReentrantMutex::new(0))
}

struct DoneGuard;

impl Drop for DoneGuard {
    fn drop(&mut self) {
        *finalizer_state().lock() -= 1;
    }
}

/// Live finalizer workers (exposed for the exit-drain contract test).
pub fn pending_finalizers() -> usize {
    *finalizer_state().lock()
}

/// Failure to create the worker thread (upstream `RuntimeError` on start).
#[derive(Debug)]
pub struct SpawnError(std::io::Error);

impl fmt::Display for SpawnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot start finalizer worker: {}", self.0)
    }
}

impl Error for SpawnError {}

/// The thread-local state a finalizer worker inherits. Same-profile workers
/// copy it; cross-profile workers get an empty context so `run` binds owner.
#[derive(Clone)]
struct ScopeContext {
    scope: Option<Scope>,
    multiplex_context: Option<bool>,
    home_override: Option<String>,
}

impl ScopeContext {
    fn capture() -> Self {
        Self {
            scope: current_scope(),
            multiplex_context: TEARDOWN_STATE.with(|s| s.borrow().multiplex_context),
            home_override: get_hermes_home_override(),
        }
    }

    fn empty() -> Self {
        Self {
            scope: None,
            multiplex_context: None,
            home_override: None,
        }
    }

    fn install(self) -> ContextGuard {
        let previous = TEARDOWN_STATE.with(|s| {
            let mut s = s.borrow_mut();
            let previous = (
                s.scope.take(),
                s.multiplex_context,
                s.cross_profile_worker,
            );
            s.scope = self.scope;
            s.multiplex_context = self.multiplex_context;
            s.cross_profile_worker = false;
            previous
        });
        let home_token = self
            .home_override
            .as_deref()
            .map(|home| set_hermes_home_override(Some(home)));
        ContextGuard {
            scope: previous.0,
            multiplex_context: previous.1,
            cross_profile_worker: previous.2,
            home_token,
        }
    }
}

struct ContextGuard {
    scope: Option<Scope>,
    multiplex_context: Option<bool>,
    cross_profile_worker: bool,
    home_token: Option<OverrideToken>,
}

impl Drop for ContextGuard {
    fn drop(&mut self) {
        TEARDOWN_STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.scope = self.scope.take();
            s.multiplex_context = self.multiplex_context;
            s.cross_profile_worker = self.cross_profile_worker;
        });
        if let Some(token) = self.home_token.take() {
            reset_hermes_home_override(token);
        }
    }
}

/// Run *run* on a counted worker that `wait_for_finalizers` drains. The count
/// is incremented before `spawn` so a drain cannot miss a starting worker;
/// only a refused spawn is counted down here.
pub fn start_finalizer_worker<F>(
    run: F,
    name: &str,
    owner_home: Option<&Path>,
) -> Result<(), SpawnError>
where
    F: FnOnce() + Send + 'static,
{
    let current = get_hermes_home();
    let same_profile = owner_home.is_none_or(|home| home == current.as_path());
    let context = if same_profile {
        Some(capture_snapshot())
    } else {
        None
    };
    let scope = if same_profile {
        ScopeContext::capture()
    } else {
        ScopeContext::empty()
    };

    *finalizer_state().lock() += 1;
    let worker = thread::Builder::new().name(name.to_string()).spawn(move || {
        let _done = DoneGuard;
        let _context = scope.install();
        TEARDOWN_STATE.with(|s| s.borrow_mut().cross_profile_worker = !same_profile);
        let body: Box<dyn FnOnce() + Send> = Box::new(run);
        match context {
            Some(context) => context.run(body),
            None => body(),
        }
    });
    match worker {
        Ok(_) => Ok(()),
        Err(err) => {
            *finalizer_state().lock() -= 1;
            Err(SpawnError(err))
        }
    }
}

/// Wait for collected environments' cleanup workers. False when the timeout
/// ran out first. The reentrant count lets a worker register from a thread
/// that already holds the drain state.
pub fn wait_for_finalizers(timeout: Duration) -> bool {
    let deadline = Instant::now().checked_add(timeout);
    loop {
        if pending_finalizers() == 0 {
            return true;
        }
        let now = Instant::now();
        if deadline.is_some_and(|deadline| now >= deadline) {
            return pending_finalizers() == 0;
        }
        let remaining = deadline
            .map(|deadline| deadline.saturating_duration_since(now))
            .unwrap_or(Duration::from_millis(1));
        thread::sleep(remaining.min(Duration::from_millis(1)));
    }
}
