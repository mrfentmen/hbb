//! Parity oracles for `terminal_backends/teardown_scope.py` @ a6d60ed.
//!
//! Upstream tests mirrored:
//! - `tests/tools/test_env_teardown_profile_scope.py` (owner home, hosted
//!   scope, no leak, config-backend outage, nested fallback, launch bind,
//!   collected context).
//! - `tests/terminal_backends/test_sync_back_gc_stall.py` (hand-off rules,
//!   exit drain timeout/completion).
//!
//! Evidence tier: unit (in-process, no live services). Checks deferred to CI.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use hermes_constants::{
    get_hermes_home, get_hermes_home_override, reset_hermes_home_override,
    set_hermes_home_override,
};
use hermes_tools::teardown_scope::{
    bind_profile, bind_profile_default, current_scope, enter_async_loop, finalizer_must_hand_off,
    is_multiplex_active, owner_scope, pending_finalizers, profile_home_scope, set_multiplex_active,
    set_multiplex_context, set_profile_binder, set_scope, start_finalizer_worker,
    teardown_in_progress, wait_for_finalizers, ConfigBackendUnavailable, Scope,
};

// The module owns process-wide seams (binder, multiplex flag, finalizer
// counter). Keep these tests from racing each other over them.
static TEST_LOCK: Mutex<()> = Mutex::new(());

struct BinderGuard;

impl Drop for BinderGuard {
    fn drop(&mut self) {
        set_profile_binder(None);
    }
}

struct MuxGuard(bool);

impl Drop for MuxGuard {
    fn drop(&mut self) {
        set_multiplex_active(self.0);
    }
}

#[test]
fn owner_teardown_resolves_owner_home_without_leaking() {
    let _lock = TEST_LOCK.lock().unwrap();
    let launch = get_hermes_home();
    let dir = tempfile::tempdir().unwrap();
    let owner = dir.path().join("profiles/reviewer");
    let owner_worker = owner.clone();

    // A fresh thread carries no profile context, as the idle reaper does.
    let seen = thread::spawn(move || owner_scope(Some(&owner_worker), || get_hermes_home()))
        .join()
        .unwrap();

    assert_eq!(seen, owner);
    assert_eq!(get_hermes_home(), launch);
    assert!(current_scope().is_none());
}

#[test]
fn env_without_owner_home_is_torn_down_unchanged() {
    let _lock = TEST_LOCK.lock().unwrap();
    let launch = get_hermes_home();
    assert_eq!(owner_scope(None, || get_hermes_home()), launch);
}

#[test]
fn teardown_inside_a_hosted_scope_leaves_the_hosted_scope_bound() {
    let _lock = TEST_LOCK.lock().unwrap();
    let launch = get_hermes_home();
    let dir = tempfile::tempdir().unwrap();
    let owner = dir.path().join("profiles/reviewer");
    let hosted = Scope {
        home: dir.path().join("sandbox").to_path_buf(),
        hosted: true,
    };
    let _installed = set_scope(Some(hosted.clone()));

    let (home, scope) = owner_scope(Some(&owner), || (get_hermes_home(), current_scope()));

    assert_eq!(home, launch);
    assert_eq!(scope, Some(hosted));
}

#[test]
fn unbindable_owner_falls_back_and_keeps_nested_scopes_in_one_profile() {
    let _lock = TEST_LOCK.lock().unwrap();
    let launch = get_hermes_home();
    let dir = tempfile::tempdir().unwrap();
    let owner = dir.path().join("profiles/unbindable");
    let other = dir.path().join("profiles/other");
    let target = owner.clone();
    set_profile_binder(Some(Arc::new(move |home: &Path| {
        if home == target {
            Err(ConfigBackendUnavailable::new("remote config is unreachable"))
        } else {
            bind_profile_default(home)
        }
    })));
    let _binder = BinderGuard;

    let result = owner_scope(Some(&owner), || {
        let first = get_hermes_home();
        let nested = profile_home_scope(Some(&other), true, || get_hermes_home());
        (first, nested)
    });

    assert_eq!(result.0, launch);
    assert!(!result.1.0, "teardown fallback must yield false");
    assert_eq!(result.1.1, launch, "nested scope switched profile");

    // Without teardown the bind is still attempted and refused; no fallback
    // is installed, so a later teardown tries (and fails) again.
    let plain = profile_home_scope(Some(&owner), false, || get_hermes_home());
    assert!(!plain.0);
    assert_eq!(plain.1, launch);
    let again = profile_home_scope(Some(&owner), true, || get_hermes_home());
    assert!(!again.0);
    assert_eq!(again.1, launch);
}

#[test]
fn hand_off_rules_cover_teardown_loop_and_foreign_owner() {
    let _lock = TEST_LOCK.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let owner = dir.path().join("profiles/other");

    assert!(!finalizer_must_hand_off(None));
    assert!(finalizer_must_hand_off(Some(&owner)));
    assert!(teardown_in_progress(|| finalizer_must_hand_off(None)));
    let _loop = enter_async_loop();
    assert!(finalizer_must_hand_off(None));
    drop(_loop);
    assert!(!finalizer_must_hand_off(None));
}

type SeenSame = (thread::ThreadId, PathBuf, Option<Scope>, bool);

#[test]
fn same_profile_finalizer_keeps_the_collecting_context() {
    let _lock = TEST_LOCK.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("profiles/reviewer");
    let caller = thread::current().id();

    let token = set_hermes_home_override(Some(&home));
    let _scope = set_scope(Some(Scope {
        home: home.clone(),
        hosted: false,
    }));
    let _mux = set_multiplex_context(true);

    let seen: Arc<Mutex<Option<SeenSame>>> = Arc::new(Mutex::new(None));
    let worker_seen = Arc::clone(&seen);
    let owner = home.clone();
    start_finalizer_worker(
        move || {
            let record = (
                thread::current().id(),
                get_hermes_home(),
                current_scope(),
                is_multiplex_active(),
            );
            *worker_seen.lock().unwrap() = Some(record);
        },
        "hermes-env-finalize-test-same",
        Some(&owner),
    )
    .unwrap();

    assert!(wait_for_finalizers(Duration::from_secs(10)));
    drop(_mux);
    drop(_scope);
    reset_hermes_home_override(token);

    let (tid, seen_home, seen_scope, mux) = seen.lock().unwrap().take().unwrap();
    assert_ne!(tid, caller, "cleanup ran on the collecting thread");
    assert_eq!(seen_home, home);
    assert_eq!(
        seen_scope,
        Some(Scope {
            home: home.clone(),
            hosted: false,
        })
    );
    assert!(mux);
}

#[derive(Debug)]
struct CrossObservation {
    before_scope: Option<Scope>,
    before_override: Option<String>,
    multiplex: bool,
    bound: bool,
    bound_home: PathBuf,
    bound_scope: Option<Scope>,
}

#[test]
fn cross_profile_finalizer_binds_the_launch_scope_under_multiplex() {
    let _lock = TEST_LOCK.lock().unwrap();
    let launch = get_hermes_home();
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("profiles/other");

    let previous_mux = set_multiplex_active(true);
    let _mux = MuxGuard(previous_mux);
    let token = set_hermes_home_override(Some(&other));
    let _scope = set_scope(Some(Scope {
        home: other.clone(),
        hosted: false,
    }));

    let seen: Arc<Mutex<Option<CrossObservation>>> = Arc::new(Mutex::new(None));
    let worker_seen = Arc::clone(&seen);
    let owner = other.clone();
    let launch_worker = launch.clone();
    start_finalizer_worker(
        move || {
            let before_scope = current_scope();
            let before_override = get_hermes_home_override();
            let multiplex = is_multiplex_active();
            let bound = profile_home_scope(Some(&launch_worker), true, || {
                (get_hermes_home(), current_scope())
            });
            *worker_seen.lock().unwrap() = Some(CrossObservation {
                before_scope,
                before_override,
                multiplex,
                bound: bound.0,
                bound_home: bound.1.0,
                bound_scope: bound.1.1,
            });
        },
        "hermes-env-finalize-test-cross",
        Some(&owner),
    )
    .unwrap();

    assert!(wait_for_finalizers(Duration::from_secs(10)));
    drop(_scope);
    reset_hermes_home_override(token);

    let observed = seen.lock().unwrap().take().unwrap();
    assert_eq!(observed.before_scope, None, "collector scope leaked");
    assert_eq!(observed.before_override, None, "collector home leaked");
    assert!(observed.multiplex, "process multiplex flag was not inherited");
    assert!(observed.bound, "launch scope was not rebound");
    assert_eq!(observed.bound_home, launch);
    assert_eq!(
        observed.bound_scope,
        Some(Scope {
            home: launch,
            hosted: false,
        })
    );
}

#[test]
fn exit_drain_times_out_then_completes() {
    let _lock = TEST_LOCK.lock().unwrap();
    let started = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let worker_started = Arc::clone(&started);
    let worker_release = Arc::clone(&release);

    start_finalizer_worker(
        move || {
            worker_started.store(true, Ordering::SeqCst);
            while !worker_release.load(Ordering::SeqCst) {
                thread::yield_now();
            }
        },
        "hermes-env-finalize-test-drain",
        None,
    )
    .unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    while !started.load(Ordering::SeqCst) && Instant::now() < deadline {
        thread::yield_now();
    }
    assert!(started.load(Ordering::SeqCst), "worker never started");
    assert!(
        !wait_for_finalizers(Duration::from_millis(40)),
        "drain returned while cleanup was still running"
    );

    release.store(true, Ordering::SeqCst);
    assert!(wait_for_finalizers(Duration::from_secs(10)));
    assert_eq!(pending_finalizers(), 0);
}
