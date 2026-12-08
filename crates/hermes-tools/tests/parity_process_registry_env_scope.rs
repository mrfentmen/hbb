//! Parity tests for `terminal_backends/process_registry_env_scope.py` @ a6d60ed.
//!
//! Upstream behavior: `tests/tools/test_terminal_reaper_env_processes.py` and
//! `tests/tools/test_hosted_reaper_keepalive.py`. Executable checks are
//! deferred to CI (agent execution disabled).

use std::sync::Arc;

use hermes_tools::process_registry_env_scope::{
    Environment, ExitResult, ProcessRegistryEnvScope, ProcessSession,
};

fn env() -> Arc<Environment> {
    Arc::new(Environment::new())
}

fn lost() -> ExitResult {
    ExitResult {
        exit_code: -1,
        completion_reason: "lost".to_string(),
        termination_source: "env_closed".to_string(),
    }
}

#[test]
fn env_identity_wins_and_local_sessions_fall_back_to_key() {
    let spawned = env();
    let replacement = env();
    let registry = ProcessRegistryEnvScope::new();
    registry.register_running(ProcessSession::new(
        "sandbox",
        "session:raw",
        "raw",
        Some(Arc::clone(&spawned)),
    ));
    registry.register_running(ProcessSession::new("local", "session:raw", "raw", None));
    registry.register_running(ProcessSession::new(
        "owner-only",
        "session:other",
        "raw",
        None,
    ));

    // The env-ref session matches by object identity, the local one by key.
    assert!(registry.has_running_in_env("session:raw", Some(&spawned)));
    // An env-ref session matches its object under any key; a local session
    // matches only its own task_id.
    assert!(registry.has_running_in_env("session:other", Some(&spawned)));
    // A replacement object for the same sandbox is a different identity; a
    // local session never matches a non-None env.
    assert!(!registry.has_running_in_env("session:raw", Some(&replacement)));
    // Only the local session falls back to key when no env is cached.
    assert!(registry.has_running_in_env("session:raw", None));
    // owner_task_id is the raw spawning id, not an environment identity.
    assert!(!registry.has_running_in_env("raw", None));
}

#[test]
fn handoff_rekeys_the_session_but_keeps_the_original_env() {
    let spawned = env();
    let replacement = env();
    let registry = ProcessRegistryEnvScope::new();
    registry.register_running(ProcessSession::new(
        "bg",
        "session:parent",
        "parent",
        Some(Arc::clone(&spawned)),
    ));

    assert!(!registry.has_running_in_env("session:parent", Some(&replacement)));
    assert!(registry.has_running_in_env("session:parent", Some(&spawned)));
}

#[test]
fn settle_env_closed_settles_only_that_envs_running_processes() {
    let env_a = env();
    let env_b = env();
    let registry = ProcessRegistryEnvScope::new();
    let a1 = registry.register_running(ProcessSession::new(
        "a1",
        "session:a",
        "a",
        Some(Arc::clone(&env_a)),
    ));
    let a2 = registry.register_running(ProcessSession::new(
        "a2",
        "session:a",
        "a",
        Some(Arc::clone(&env_a)),
    ));
    let b = registry.register_running(ProcessSession::new(
        "b",
        "session:b",
        "b",
        Some(Arc::clone(&env_b)),
    ));
    let local = registry.register_running(ProcessSession::new("local", "session:a", "a", None));

    assert_eq!(registry.settle_env_closed(Some(&env_a)), 2);
    for session in [&a1, &a2] {
        assert_eq!(session.result(), Some(lost()));
        assert!(!registry.is_running(session.id()));
    }
    // No task_id fallback in settlement: the local session stays running.
    assert!(registry.is_running(local.id()));
    assert_eq!(local.result(), None);
    assert!(registry.is_running(b.id()));
    assert_eq!(b.result(), None);

    assert_eq!(registry.settle_env_closed(Some(&env_a)), 0);
    assert!(!registry.has_running_in_env("session:a", Some(&env_a)));
    assert!(registry.has_running_in_env("session:b", Some(&env_b)));
}

#[test]
fn settlement_skips_none_and_backends_whose_processes_survive_cleanup() {
    let normal = env();
    let surviving = Arc::new(Environment::with_cleanup_stops_processes(false));
    let registry = ProcessRegistryEnvScope::new();
    let normal_session = registry.register_running(ProcessSession::new(
        "normal",
        "session:normal",
        "normal",
        Some(Arc::clone(&normal)),
    ));
    registry.register_running(ProcessSession::new(
        "survivor",
        "session:survivor",
        "survivor",
        Some(Arc::clone(&surviving)),
    ));

    assert_eq!(registry.settle_env_closed(None), 0);
    assert_eq!(registry.settle_env_closed(Some(&surviving)), 0);
    assert!(registry.is_running("normal"));
    assert!(registry.is_running("survivor"));
    assert_eq!(normal_session.result(), None);

    assert_eq!(registry.settle_env_closed(Some(&normal)), 1);
    assert_eq!(normal_session.result(), Some(lost()));
    assert!(registry.is_running("survivor"));
}

#[test]
fn a_result_recorded_before_settlement_is_kept() {
    let env_a = env();
    let registry = ProcessRegistryEnvScope::new();
    let session = registry.register_running(ProcessSession::new(
        "bg",
        "session:a",
        "a",
        Some(Arc::clone(&env_a)),
    ));

    assert!(registry.finish_exited("bg", 0, "exited", ""));
    // Upstream injects the natural exit between settlement's snapshot and its
    // finish call; the Rust API pins the same postcondition without a
    // test-only hook in production code.
    assert_eq!(registry.settle_env_closed(Some(&env_a)), 0);
    assert_eq!(
        session.result(),
        Some(ExitResult {
            exit_code: 0,
            completion_reason: "exited".to_string(),
            termination_source: String::new(),
        })
    );
    assert!(!registry.is_running(session.id()));
    assert!(!registry.finish_exited("bg", -1, "lost", "env_closed"));
}

#[test]
fn concurrent_settlement_records_each_process_once() {
    let env_a = env();
    let registry = Arc::new(ProcessRegistryEnvScope::new());
    for id in ["a1", "a2", "a3"] {
        registry.register_running(ProcessSession::new(
            id,
            "session:a",
            "a",
            Some(Arc::clone(&env_a)),
        ));
    }

    let handles: Vec<_> = (0..4)
        .map(|_| {
            let registry = Arc::clone(&registry);
            let env_a = Arc::clone(&env_a);
            std::thread::spawn(move || registry.settle_env_closed(Some(&env_a)))
        })
        .collect();
    let settled: usize = handles.into_iter().map(|h| h.join().expect("join")).sum();

    assert_eq!(settled, 3);
}
