//! External worker boot parity (`cron/worker_bootstrap.py` and
//! `tests/cron/test_restart_safe_worker.py` at a6d60ed).
//! Checks deferred to CI: agent sessions do not run project code.

use std::path::{Path, PathBuf};

use hermes_cron::worker_bootstrap::{
    finish_worker_boot, worker_bootstrap, FinishOutcome, WorkerEnv, WORKER_MARKER,
};

const ROOT: &str = "/checkout/hermes";

fn marked() -> WorkerEnv {
    WorkerEnv {
        marker: Some("1".to_owned()),
    }
}

#[test]
fn worker_marker_name_is_the_launcher_contract() {
    assert_eq!(WORKER_MARKER, "_HERMES_CRON_WORKER_BOOT");
}

#[test]
fn a_marked_worker_boots_once_before_importing_cron_jobs() {
    let env = marked();
    let mut calls: Vec<PathBuf> = Vec::new();

    let booted = worker_bootstrap(&env, Path::new(ROOT), |root| {
        calls.push(root.to_path_buf());
        Ok(())
    })
    .unwrap();

    assert!(booted);
    assert_eq!(calls, vec![PathBuf::from(ROOT)]);
    // The package import's boot must not consume the marker: a relaunched
    // worker has to boot again before its ack.
    assert!(env.is_marked());
}

#[test]
fn an_unmarked_importer_never_boots() {
    let env = WorkerEnv::default();
    let mut called = false;

    let booted = worker_bootstrap(&env, Path::new(ROOT), |_| {
        called = true;
        Ok(())
    })
    .unwrap();

    assert!(!booted);
    assert!(!called);
}

#[test]
fn an_empty_marker_is_falsy_like_getenv() {
    let env = WorkerEnv {
        marker: Some(String::new()),
    };
    assert!(!env.is_marked());
    let booted = worker_bootstrap(&env, Path::new(ROOT), |_| Ok(())).unwrap();
    assert!(!booted);
}

#[test]
fn an_activation_failure_propagates_and_keeps_the_marker() {
    let env = marked();
    let error = worker_bootstrap(&env, Path::new(ROOT), |_| {
        Err("generation has no site-packages".to_owned())
    })
    .unwrap_err();

    assert!(error.contains("no site-packages"));
    assert!(env.is_marked());
}

#[test]
fn a_completed_finish_consumes_the_marker_before_job_children() {
    let mut env = marked();

    let outcome = finish_worker_boot(&mut env, || Ok(FinishOutcome::Completed)).unwrap();

    assert_eq!(outcome, FinishOutcome::Completed);
    assert!(!env.is_marked());
    assert_eq!(env.marker, None);
}

#[test]
fn a_relaunch_replays_the_worker_before_the_ack() {
    let mut env = marked();
    let mut boots = 0;
    let mut acked = false;

    worker_bootstrap(&env, Path::new(ROOT), |_| {
        boots += 1;
        Ok(())
    })
    .unwrap();
    let relaunched = finish_worker_boot(&mut env, || Ok(FinishOutcome::Relaunched)).unwrap();
    assert_eq!(relaunched, FinishOutcome::Relaunched);
    assert!(env.is_marked());
    assert!(!acked);

    // The replacement process re-boots with the marker still set, then drops
    // it only after a finish that does not relaunch.
    worker_bootstrap(&env, Path::new(ROOT), |_| {
        boots += 1;
        Ok(())
    })
    .unwrap();
    finish_worker_boot(&mut env, || {
        acked = true;
        Ok(FinishOutcome::Completed)
    })
    .unwrap();

    assert_eq!(boots, 2);
    assert!(acked);
    assert!(!env.is_marked());
}

#[test]
fn a_failed_finish_keeps_the_marker_for_the_spawn_site() {
    let mut env = marked();
    let error = finish_worker_boot(&mut env, || Err("interrupted pull".to_owned())).unwrap_err();

    assert!(error.contains("interrupted"));
    assert!(env.is_marked());
}
