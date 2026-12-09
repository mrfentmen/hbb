//! Parity tests for `cron/scheduler_worktree_maintenance.py` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_worktree_maintenance_one_sweep_at_a_time.py`,
//! `test_worktree_maintenance_once_per_repo.py`, `test_worktree_maintenance_git.py`.
//! Executable check deferred to CI (RULES §0.1).

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use hermes_cron::scheduler_worktree_maintenance::{WorktreeMaintenance, SWEEP_WAIT_SECONDS};

#[test]
fn one_sweep_at_a_time_with_a_bounded_wait() {
    let coordination = WorktreeMaintenance::default();
    assert_eq!(SWEEP_WAIT_SECONDS, 120.0);
    assert!(coordination.claim_sweep_slot(Some(0.0)));
    assert!(
        !coordination.claim_sweep_slot(Some(0.0)),
        "no parallel sweep"
    );

    let shared = Arc::new(coordination);
    let discovered = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&discovered);
    let waiter = Arc::clone(&shared);
    let handle = std::thread::spawn(move || {
        waiter.run_sweep(
            || {
                flag.store(true, Ordering::SeqCst);
                Ok::<Vec<String>, String>(Vec::new())
            },
            3600.0,
            Some(0.05),
            |_repo| Ok::<(), String>(()),
        )
    });
    assert!(
        !handle.join().unwrap(),
        "the waiting sweep must give up bounded"
    );
    assert!(
        !discovered.load(Ordering::SeqCst),
        "discovery must not fork beside the running sweep"
    );

    shared.release_sweep_slot();
    assert!(
        shared.claim_sweep_slot(Some(0.0)),
        "slot released after holder"
    );
    shared.release_sweep_slot();
}

#[test]
fn shared_repo_is_pruned_once_per_interval() {
    let coordination = WorktreeMaintenance::default();
    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("shared");
    let private = dir.path().join("private");
    fs::create_dir_all(&shared).unwrap();
    fs::create_dir_all(&private).unwrap();

    let repos = vec![
        shared.display().to_string(),
        format!("{}/./", shared.display()),
        private.display().to_string(),
    ];
    let first = coordination.claim_due_worktree_repos(&repos, 3600.0);
    assert_eq!(
        first.len(),
        2,
        "the alias must not prune the shared repo twice"
    );
    assert!(coordination
        .claim_due_worktree_repos(&repos, 3600.0)
        .is_empty());
}

#[test]
fn run_sweep_prunes_due_repos_and_releases_the_slot() {
    let coordination = WorktreeMaintenance::default();
    let dir = tempfile::tempdir().unwrap();
    let repos: Vec<String> = ["one", "two"]
        .iter()
        .map(|name| {
            let path = dir.path().join(name);
            fs::create_dir_all(&path).unwrap();
            path.display().to_string()
        })
        .collect();
    let pruned = Arc::new(Mutex::new(Vec::new()));

    let swept = coordination.run_sweep(
        || Ok::<Vec<String>, String>(repos.clone()),
        3600.0,
        None,
        |repo| {
            pruned.lock().unwrap().push(repo.to_owned());
            Ok::<(), String>(())
        },
    );
    assert!(swept);
    assert_eq!(*pruned.lock().unwrap(), repos);

    coordination.run_sweep(
        || Ok::<Vec<String>, String>(repos.clone()),
        3600.0,
        None,
        |repo| {
            pruned.lock().unwrap().push(repo.to_owned());
            Ok::<(), String>(())
        },
    );
    assert_eq!(
        *pruned.lock().unwrap(),
        repos,
        "no second prune in interval"
    );
    assert!(coordination.claim_sweep_slot(Some(0.0)), "slot released");
    coordination.release_sweep_slot();
}

#[test]
fn discovery_and_prune_errors_never_escape_or_leak_the_slot() {
    let coordination = WorktreeMaintenance::default();
    let swept = coordination.run_sweep(
        || Err::<Vec<String>, String>("discovery failed".to_owned()),
        3600.0,
        None,
        |_repo| unreachable!("discovery failed, nothing to prune"),
    );
    assert!(swept);
    assert!(coordination.claim_sweep_slot(Some(0.0)));
    coordination.release_sweep_slot();

    let repos = vec!["first".to_owned(), "second".to_owned()];
    let pruned = Arc::new(Mutex::new(Vec::new()));
    coordination.run_sweep(
        || Ok::<Vec<String>, String>(repos),
        3600.0,
        None,
        |repo| {
            pruned.lock().unwrap().push(repo.to_owned());
            if repo == "first" {
                Err::<(), String>("prune failed".to_owned())
            } else {
                Ok::<(), String>(())
            }
        },
    );
    assert_eq!(*pruned.lock().unwrap(), vec!["first", "second"]);
    assert!(
        coordination.claim_sweep_slot(Some(0.0)),
        "slot released on prune error"
    );
    coordination.release_sweep_slot();
}
