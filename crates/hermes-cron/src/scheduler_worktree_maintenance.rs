//! Process-wide coordination for the cron tick's worktree prune
//! (`cron/scheduler_worktree_maintenance.py` @ a6d60ed). Upstream behavior
//! tests: `tests/cron/test_worktree_maintenance_*.py`.
//!
//! One process ticks every served profile. Each due profile may dispatch its
//! own sweep, so two guards are needed: one sweep at a time (including
//! discovery) and one prune per canonical repo per interval. Errors never
//! propagate — GC is hygiene, not scheduling.
//!
//! Divergences (RULES §2, documented because these contracts are not ported):
//! - Upstream uses module globals and a `threading.Semaphore`. Here the caller
//!   owns one `WorktreeMaintenance` (share it via `Arc` for process-wide
//!   behavior); no global state is hidden in this crate.
//! - Repo discovery and `_prune_stale_worktrees` belong to other lanes and
//!   are injected as closures, so this crate does not shell out to `git`.
//! - `run_sweep` returns whether the slot was taken; upstream returns None.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Bounded so a wedged sweep cannot park a profile's thread forever (`:26`).
pub const SWEEP_WAIT_SECONDS: f64 = 120.0;

#[derive(Default)]
struct Slot {
    taken: bool,
}

/// The state the process shares across profile sweeps.
#[derive(Default)]
pub struct WorktreeMaintenance {
    slot: Mutex<Slot>,
    available: Condvar,
    last_prune: Mutex<HashMap<String, Instant>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// `os.path.realpath` followed by `os.path.normcase` (`:51`).
fn canonical_repo(repo: &str) -> String {
    let path = Path::new(repo);
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| {
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("/"))
                .join(path)
        };
        let mut normalized = PathBuf::new();
        for part in absolute.components() {
            match part {
                Component::ParentDir => {
                    normalized.pop();
                }
                Component::CurDir => {}
                other => normalized.push(other.as_os_str()),
            }
        }
        normalized
    });
    let text = resolved.to_string_lossy().into_owned();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

impl WorktreeMaintenance {
    /// `claim_sweep_slot` (`:33-36`): wait up to `wait_seconds` (default
    /// [`SWEEP_WAIT_SECONDS`]) for the sweep ahead of us.
    pub fn claim_sweep_slot(&self, wait_seconds: Option<f64>) -> bool {
        let limit = wait_seconds.unwrap_or(SWEEP_WAIT_SECONDS);
        let deadline = Instant::now() + Duration::from_secs_f64(limit.max(0.0));
        let mut slot = lock(&self.slot);
        while slot.taken {
            let now = Instant::now();
            let Some(remaining) = deadline.checked_duration_since(now) else {
                return false;
            };
            let (guard, _) = self
                .available
                .wait_timeout(slot, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            slot = guard;
        }
        slot.taken = true;
        true
    }

    /// `release_sweep_slot` (`:38-40`). Must be called by whoever claimed it.
    pub fn release_sweep_slot(&self) {
        lock(&self.slot).taken = false;
        self.available.notify_one();
    }

    /// `claim_due_worktree_repos` (`:42-56`): repos without a prune stamp in
    /// the last `interval_seconds`, stamped as claimed in this same call.
    pub fn claim_due_worktree_repos(
        &self,
        repos: &[impl AsRef<str>],
        interval_seconds: f64,
    ) -> Vec<String> {
        let now = Instant::now();
        let interval = Duration::from_secs_f64(interval_seconds.max(0.0));
        let mut last = lock(&self.last_prune);
        let mut due = Vec::new();
        for repo in repos {
            let name = repo.as_ref();
            let key = canonical_repo(name);
            let eligible = match last.get(&key) {
                None => true,
                Some(stamp) => now
                    .checked_duration_since(*stamp)
                    .is_some_and(|elapsed| elapsed >= interval),
            };
            if eligible {
                last.insert(key, now);
                due.push(name.to_owned());
            }
        }
        due
    }

    /// `run_sweep` (`:59-83`): discover, claim, then prune. Discovery and
    /// prune failures stay inside this method; the slot is always released.
    pub fn run_sweep<D, P, E>(
        &self,
        discover: D,
        interval_seconds: f64,
        wait_seconds: Option<f64>,
        mut prune: P,
    ) -> bool
    where
        D: FnOnce() -> Result<Vec<String>, E>,
        P: FnMut(&str) -> Result<(), E>,
    {
        if !self.claim_sweep_slot(wait_seconds) {
            log::debug!("Cron worktree maintenance skipped: another sweep is still running");
            return false;
        }
        match discover() {
            Ok(repos) => {
                for repo in self.claim_due_worktree_repos(&repos, interval_seconds) {
                    if prune(&repo).is_err() {
                        log::debug!("Cron worktree maintenance failed for {repo}");
                    }
                }
            }
            Err(_) => log::debug!("Cron worktree maintenance skipped"),
        }
        self.release_sweep_slot();
        true
    }
}
