//! External cron worker dependency boot (`cron/worker_bootstrap.py` @ a6d60ed).
//!
//! Upstream behavior test: `tests/cron/test_restart_safe_worker.py`
//! (`test_marked_worker_boots_dependencies_before_cron_jobs`,
//! `test_relaunch_replays_the_worker_before_its_ack`, and the marker-consumption
//! case). `-m cron.scheduler` runs the package before the module, and the
//! package's first import already needs a dependency. A marked worker boots the
//! committed PM generation before that import and keeps the lease; an unmarked
//! importer owns its dependencies and must not be re-booted.
//!
//! Divergences (RULES §2): Rust has no Python PM. Dependency activation and
//! source-update relaunch are injected callbacks; the caller maps
//! [`WorkerEnv`] onto the real process environment and performs any re-exec.
//! A genuine activation failure propagates so the worker exits before its
//! ownership ack; PM's legitimate no-ops return normally.

use std::path::Path;

/// `_HERMES_CRON_WORKER_BOOT`: set in the child env by the launcher, consumed
/// only after the boot finishes without a relaunch.
pub const WORKER_MARKER: &str = "_HERMES_CRON_WORKER_BOOT";

/// The bootstrap's outcome: a relaunch re-runs the worker before its ack, so
/// the marker must survive for the new process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinishOutcome {
    Completed,
    Relaunched,
}

/// The worker's view of the process environment. The caller owns the real env
/// and applies the marker removal after [`finish_worker_boot`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkerEnv {
    pub marker: Option<String>,
}

impl WorkerEnv {
    /// Read the marker from `std::env`; an empty value is falsy upstream.
    pub fn from_process() -> Self {
        Self {
            marker: std::env::var(WORKER_MARKER).ok(),
        }
    }

    /// `os.environ.get(WORKER_MARKER)` truthiness.
    pub fn is_marked(&self) -> bool {
        self.marker
            .as_deref()
            .is_some_and(|value| !value.is_empty())
    }

    /// `os.environ.pop(WORKER_MARKER, None)`.
    pub fn remove_marker(&mut self) {
        self.marker = None;
    }
}

/// `worker_bootstrap`: run PM's dependency boot in the marked worker, again
/// after a relaunch. Returns whether activation ran. The marker is left set so
/// `finish_worker_boot` can replay the worker after a relaunch.
pub fn worker_bootstrap<F>(
    env: &WorkerEnv,
    project_root: &Path,
    activate: F,
) -> Result<bool, String>
where
    F: FnOnce(&Path) -> Result<(), String>,
{
    if !env.is_marked() {
        return Ok(false);
    }
    activate(project_root)?;
    Ok(true)
}

/// `finish_worker_boot`: run `hermes_bootstrap` before the worker reads its
/// payload. A relaunch replays the whole worker, so the marker stays set;
/// otherwise it is consumed before any job child inherits the environment.
pub fn finish_worker_boot<F>(env: &mut WorkerEnv, boot: F) -> Result<FinishOutcome, String>
where
    F: FnOnce() -> Result<FinishOutcome, String>,
{
    let outcome = boot()?;
    if outcome == FinishOutcome::Completed {
        env.remove_marker();
    }
    Ok(outcome)
}
