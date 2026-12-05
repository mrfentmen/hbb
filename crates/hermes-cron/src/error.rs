//! Typed errors — the `ValueError` equivalents of `parse_schedule`
//! (`cron/jobs.py:857-864`) and the job-knob invariants
//! (`cron/jobs_invariants.py:45-66`).

use thiserror::Error;

/// Usage text raised with every unparseable schedule. The accepted forms are
/// pinned by `cron/jobs.py:791-864`; the exact wording is not pinned by the
/// contract (upstream raises `ValueError(SCHEDULE_USAGE)`-shaped text).
pub const SCHEDULE_USAGE: &str = "invalid schedule; use one of: \
`30m` (recurring interval), `every 30m` / `every 2h`, a cron expression like \
`0 9 * * *`, a natural language schedule like `every monday 9am` or \
`weekdays at 9am`, an ISO timestamp like `2026-03-08T09:00:00`, or \
`in 30m` / `in 2h`";

/// ValueError-equivalent typed errors for the cron scheduling core.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CronError {
    /// Unparseable schedule input (`cron/jobs.py:857-864`).
    #[error("{0}")]
    InvalidSchedule(String),
    /// Job knob validation failure (`cron/jobs_invariants.py:45-66`).
    #[error("{0}")]
    InvalidJob(String),
}

/// Build the schedule error carrying the input and the usage text.
pub fn invalid_schedule(input: &str) -> CronError {
    CronError::InvalidSchedule(format!("{input}: {SCHEDULE_USAGE}"))
}
