//! Parity oracles for worker-thread context propagation, mirroring
//! tools/thread_context.py @ a6d60ed (a shim onto the worker-thread section
//! of tools/context.py) and the upstream oracles
//! tests/tools/test_thread_context_tool_whitelist.py and
//! tests/tools/mcp/test_mcp_elicitation_callbacks.py (capture/install/clear
//! lifecycle, whitelist enforcement, consent-hop bridge).
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_thread_context

use std::any::Any;
use std::cell::Cell;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::thread;

use hermes_tools::thread_context::{
    capture_thread_callbacks, check_thread_tool_whitelist, clear_thread_tool_whitelist,
    get_approval_callback, get_code_prompt_callback, get_current_session_id,
    get_save_login_prompt_callback, get_sudo_password_callback, get_thread_tool_whitelist,
    get_unlock_prompt_callback, propagate_context_to_thread, set_approval_callback,
    set_code_prompt_callback, set_context_snapshot_factory, set_current_session_id,
    set_save_login_prompt_callback, set_sudo_password_callback, set_thread_tool_whitelist,
    set_unlock_prompt_callback,
};

type Callback = Arc<dyn Any + Send + Sync>;

fn marker() -> Callback {
    Arc::new(42_i32)
}

thread_local! {
    // Test-side marker the fake snapshot sets around `run` to prove the
    // wrapped target executes under the captured context.
    static IN_CTX: Cell<bool> = const { Cell::new(false) };
}

/// Fake context snapshot (mirrors what the approval/gateway contextvars layer
/// will install): marks the calling thread while `f` runs.
struct FakeSnapshot;
impl hermes_tools::thread_context::ContextSnapshot for FakeSnapshot {
    fn run(&self, f: Box<dyn FnOnce() + Send>) {
        IN_CTX.with(|cell| cell.set(true));
        f();
        IN_CTX.with(|cell| cell.set(false));
    }
}

#[test]
fn propagates_approval_callback_to_worker_and_clears() {
    set_approval_callback(Some(marker()));
    let wrapped = propagate_context_to_thread(|_: ()| get_approval_callback().is_some());

    let worker = thread::spawn(move || {
        let saw = wrapped(());
        // After the wrapped call returns, the worker's callback slot must be
        // cleared (upstream finally-clear; recycled threads never hold a
        // stale reference).
        let cleared = get_approval_callback().is_none();
        (saw, cleared)
    });
    let (saw, cleared) = worker.join().unwrap();
    assert!(saw, "worker should see the parent's approval callback");
    assert!(
        cleared,
        "worker's approval callback should be cleared on exit"
    );

    // The parent thread's own slot is untouched.
    assert!(get_approval_callback().is_some());
    set_approval_callback(None);
}

#[test]
fn propagates_sudo_callback_roundtrip() {
    set_sudo_password_callback(Some(marker()));
    let wrapped = propagate_context_to_thread(|_: ()| {
        (
            get_sudo_password_callback().is_some(),
            get_approval_callback().is_none(),
        )
    });

    let worker = thread::spawn(move || {
        let (saw_sudo, no_approval) = wrapped(());
        let cleared = get_sudo_password_callback().is_none();
        (saw_sudo, no_approval, cleared)
    });
    let (saw_sudo, no_approval, cleared) = worker.join().unwrap();
    assert!(saw_sudo);
    assert!(no_approval, "unset parent callbacks are not installed");
    assert!(cleared);
    set_sudo_password_callback(None);
}

#[test]
fn no_callbacks_captured_still_runs_and_clears() {
    // Parent has no callbacks: wrapper must still invoke the target and
    // return its result.
    set_approval_callback(None);
    set_sudo_password_callback(None);
    let wrapped = propagate_context_to_thread(|x: i32| {
        let saw_any = get_approval_callback().is_none() && get_sudo_password_callback().is_none();
        (x * 2, saw_any)
    });

    let worker = thread::spawn(move || wrapped(21));
    let (doubled, saw_none) = worker.join().unwrap();
    assert_eq!(doubled, 42);
    assert!(saw_none);
}

#[test]
fn forwards_args_and_is_callable_multiple_times() {
    let wrapped = propagate_context_to_thread(|(a, b): (i32, i32)| a + b);
    assert_eq!(wrapped((1, 2)), 3);
    assert_eq!(wrapped((10, 20)), 30);
}

#[test]
fn runs_target_under_captured_context() {
    // Install the fake snapshot factory: the wrapped target must observe the
    // context entered during its run. Global seam — serialize.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    let _guard = TEST_LOCK.lock().unwrap();
    let factory: Arc<
        dyn Fn() -> Arc<dyn hermes_tools::thread_context::ContextSnapshot> + Send + Sync,
    > = Arc::new(|| Arc::new(FakeSnapshot));
    set_context_snapshot_factory(Some(factory));

    let wrapped = propagate_context_to_thread(|_: ()| IN_CTX.with(|cell| cell.get()));
    let worker = thread::spawn(move || wrapped(()));
    let saw_context = worker.join().unwrap();
    assert!(saw_context, "target must run under the captured snapshot");

    // Outside the snapshot (after run returns) the marker is cleared.
    assert!(!IN_CTX.with(|cell| cell.get()));

    set_context_snapshot_factory(None);
    // Restore default: empty snapshot still runs targets.
    let wrapped = propagate_context_to_thread(|_: ()| IN_CTX.with(|cell| cell.get()));
    assert!(!wrapped(()));
}

#[test]
fn worker_thread_gets_its_own_empty_slots_by_default() {
    // A bare std::thread starts with no callback slots (the motivation for
    // propagate_context_to_thread in the first place).
    set_approval_callback(Some(marker()));
    let saw_main = get_approval_callback().is_some();
    let worker_sees = thread::spawn(|| get_approval_callback().is_some())
        .join()
        .unwrap();
    assert!(saw_main);
    assert!(!worker_sees, "bare workers start with empty callback slots");
    set_approval_callback(None);
}

#[test]
fn propagates_tool_whitelist_to_worker_and_clears() {
    // Mirrors tests/tools/test_thread_context_tool_whitelist.py: a parallel
    // worker enforces the dispatching thread's whitelist, and a reused worker
    // keeps nothing from a previous call.
    let allowed: HashSet<String> = ["skill_manage".to_owned()].into_iter().collect();
    set_thread_tool_whitelist(Some(allowed), Some("only skill_manage; {tool_name} denied"));
    let wrapped =
        propagate_context_to_thread(|tool: &'static str| check_thread_tool_whitelist(tool));

    let outcome = thread::spawn(move || {
        let blocked = wrapped("web_search");
        let allowed = wrapped("skill_manage");
        // Same worker thread, back to back: the first call's install must be
        // cleared before the second runs, yet both see the parent capture.
        let cleared = get_thread_tool_whitelist().is_none();
        (blocked, allowed, cleared)
    })
    .join()
    .unwrap();
    assert_eq!(outcome.0.as_deref(), Some("only skill_manage; web_search denied"));
    assert_eq!(outcome.1, None);
    assert!(outcome.2, "reused worker must not keep the whitelist");

    // Dispatched from a live (unrestricted) turn the same tool is allowed.
    clear_thread_tool_whitelist();
    let wrapped =
        propagate_context_to_thread(|tool: &'static str| check_thread_tool_whitelist(tool));
    let outcome = thread::spawn(move || wrapped("web_search")).join().unwrap();
    assert_eq!(outcome, None);
}

#[test]
fn propagates_vault_callbacks_and_session_id_and_clears() {
    set_unlock_prompt_callback(Some(marker()));
    set_save_login_prompt_callback(Some(marker()));
    set_code_prompt_callback(Some(marker()));
    set_current_session_id(Some(Arc::new("sess-1".to_owned())));
    let wrapped = propagate_context_to_thread(|_: ()| {
        (
            get_unlock_prompt_callback().is_some(),
            get_save_login_prompt_callback().is_some(),
            get_code_prompt_callback().is_some(),
            get_current_session_id().as_deref().map(str::to_owned),
        )
    });

    let worker = thread::spawn(move || {
        let seen = wrapped(());
        let cleared = get_unlock_prompt_callback().is_none()
            && get_save_login_prompt_callback().is_none()
            && get_code_prompt_callback().is_none()
            && get_current_session_id().is_none();
        (seen, cleared)
    });
    let ((saw_unlock, saw_save, saw_code, saw_session), cleared) = worker.join().unwrap();
    assert!(saw_unlock && saw_save && saw_code);
    assert_eq!(saw_session.as_deref(), Some("sess-1"));
    assert!(cleared, "vault slots must clear on worker exit");

    // Parent keeps its own installs.
    assert!(get_unlock_prompt_callback().is_some());
    assert_eq!(get_current_session_id().as_deref().map(|s| s.as_str()), Some("sess-1"));
    set_unlock_prompt_callback(None);
    set_save_login_prompt_callback(None);
    set_code_prompt_callback(None);
    set_current_session_id(None);
}

#[test]
fn capture_thread_callbacks_roundtrip_for_consent_hop() {
    // Mirrors tests/tools/mcp/test_mcp_elicitation_callbacks.py: the consent
    // hop captures the turn thread's callbacks, replays them for one call on
    // a reused executor thread, and clears them afterwards.
    set_approval_callback(Some(marker()));
    set_current_session_id(Some(Arc::new("sess-9".to_owned())));
    let allowed: HashSet<String> = ["pay".to_owned()].into_iter().collect();
    set_thread_tool_whitelist(Some(allowed), None);

    let installs = capture_thread_callbacks();
    assert!(!installs.is_empty());
    assert!(installs.sudo.is_none(), "unset slots stay absent");

    let worker = thread::spawn(move || {
        installs.install_non_none();
        let seen = (
            get_approval_callback().is_some(),
            get_current_session_id().is_some(),
            check_thread_tool_whitelist("pay"),
            check_thread_tool_whitelist("other"),
        );
        hermes_tools::thread_context::clear_propagated_callbacks();
        let cleared = get_approval_callback().is_none()
            && get_current_session_id().is_none()
            && get_thread_tool_whitelist().is_none();
        (seen, cleared)
    });
    let ((saw_approval, saw_session, pay, other), cleared) = worker.join().unwrap();
    assert!(saw_approval && saw_session);
    assert_eq!(pay, None);
    assert!(other.is_some(), "whitelist must travel with the capture");
    assert!(cleared, "reused executor thread must be clean after the hop");

    // Parent thread untouched by the worker replay.
    assert!(get_approval_callback().is_some());
    set_approval_callback(None);
    set_current_session_id(None);
    clear_thread_tool_whitelist();
}

#[test]
fn empty_capture_installs_nothing() {
    set_approval_callback(None);
    set_sudo_password_callback(None);
    set_unlock_prompt_callback(None);
    set_save_login_prompt_callback(None);
    set_code_prompt_callback(None);
    set_current_session_id(None);
    clear_thread_tool_whitelist();
    let installs = capture_thread_callbacks();
    assert!(installs.is_empty());
}
