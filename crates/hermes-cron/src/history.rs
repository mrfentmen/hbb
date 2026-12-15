//! Run-history caps and rotation (contract §65; machine-readable:
//! `verification/fixtures/cron/run-history.json`).
//!
//! Upstream bounds history in three places: per-job run-output files
//! (`_CRON_OUTPUT_DEFAULT_KEEP = 50`, `cron/jobs.py:3291`), the execution
//! ledger's terminal rows (`MAX_TERMINAL_EXECUTIONS = 1000`,
//! `cron/executions.py:33`), and counted missed slots
//! (`_MAX_COUNTED_SLOTS`, pinned as `MAX_COUNTED_SLOTS` in lib.rs).

/// `_CRON_OUTPUT_DEFAULT_KEEP` (`cron/jobs.py:3291`): run-output `.md`
/// files kept per job.
pub const RUN_OUTPUT_KEEP: usize = 50;

/// `MAX_TERMINAL_EXECUTIONS` (`cron/executions.py:33`): terminal ledger
/// rows kept per profile.
pub const MAX_TERMINAL_EXECUTIONS: usize = 1000;

/// Keep the newest `keep` entries of an oldest-first history; the oldest
/// rotate off first (upstream `_prune_job_output` sorts newest-first and
/// deletes `files[keep:]`, cron/jobs.py:3299-3315). `keep == 0` disables
/// pruning, as upstream.
pub fn rotate<T>(mut history: Vec<T>, keep: usize) -> Vec<T> {
    if keep > 0 && history.len() > keep {
        history.drain(..history.len() - keep);
    }
    history
}
