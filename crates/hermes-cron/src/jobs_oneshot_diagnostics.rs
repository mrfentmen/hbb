//! Operator-visible traces left in a one-shot job's output directory when a
//! recovery guard removes a job that never completed.
//!
//! PARITY: `cron/jobs_oneshot_diagnostics.py` @ a6d60ed. No upstream test file
//! targets this module directly; the text and guard contracts below come from
//! the module and its callers (`cron/jobs.py:2575,3117` and
//! `cron/missed_runs.py:154`).
//!
//! Divergences (RULES §2):
//! - `save_job_output` is supplied as a [`JobOutputWriter`] instead of being
//!   late-imported from `cron.jobs`; no output path is chosen by this crate.
//! - The stamped instant is passed in as text instead of reading
//!   `_hermes_now()`, so a written trace is reproducible.
//! - Both functions report whether the write succeeded; upstream discards the
//!   result of `_write`. The file contents and the skip conditions are unchanged.
//!
//! Executable check deferred to CI (RULES §0.1).

use crate::next_fire::ONESHOT_GRACE_SECONDS;

/// Writes a diagnostic into a job's output directory. Implemented by the
/// output owner; this crate selects no directory and no default writer.
pub trait JobOutputWriter {
    fn save_job_output(&self, job_id: &str, text: &str) -> Result<(), String>;
}

/// The job fields the two diagnostics read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticsJob<'a> {
    pub id: &'a str,
    pub name: Option<&'a str>,
    /// A recorded run means the removal was a completion race, not a wedge.
    pub last_run_at: Option<&'a str>,
    pub repeat_completed: Option<i64>,
    pub repeat_times: Option<i64>,
    pub claim_at: Option<&'a str>,
    pub claim_by: Option<&'a str>,
}

fn repeat_part(value: Option<i64>) -> String {
    value.map_or_else(|| "?".to_owned(), |number| number.to_string())
}

fn write(writer: &dyn JobOutputWriter, job: &DiagnosticsJob<'_>, text: &str, what: &str) -> bool {
    match writer.save_job_output(job.id, text) {
        Ok(()) => true,
        Err(error) => {
            log::debug!(
                "Failed to write {what} diagnostic for job '{}': {error}",
                job.id
            );
            false
        }
    }
}

/// `write_wedged`: trace a finite one-shot whose dispatch was claimed but
/// whose run was never recorded. A prior run means there is nothing to trace.
pub fn write_wedged(
    writer: &dyn JobOutputWriter,
    job: &DiagnosticsJob<'_>,
    removed_at: &str,
) -> bool {
    if job.last_run_at.is_some() {
        return false;
    }
    let written = write(
        writer,
        job,
        &format!(
            concat!(
                "# Cron job removed without producing output\n\n",
                "- job id: {id}\n",
                "- name: {name}\n",
                "- dispatch claimed: {completed}/{times}\n",
                "- run claimed at: {at} by {by}\n",
                "- removed at: {removed}\n\n",
                "This one-shot job's dispatch was claimed, but the run never ",
                "completed (`last_run_at` was never written) — the scheduler ",
                "process was most likely killed or restarted mid-execution. ",
                "The job has been removed to stop it re-firing; recreate it ",
                "to run again.\n"
            ),
            id = job.id,
            name = job.name.unwrap_or("None"),
            completed = repeat_part(job.repeat_completed),
            times = repeat_part(job.repeat_times),
            at = job.claim_at.unwrap_or("unknown"),
            by = job.claim_by.unwrap_or("unknown"),
            removed = removed_at,
        ),
        "wedged-oneshot",
    );
    if written {
        log::warn!(
            "Job '{}': removed without a completed run — diagnostic written to output dir",
            job.name.unwrap_or(job.id)
        );
    }
    written
}

/// `write_missed`: trace a never-ran one-shot retired outside the grace
/// window, so the removal is not silent.
pub fn write_missed(
    writer: &dyn JobOutputWriter,
    job: &DiagnosticsJob<'_>,
    next_run: &str,
    removed_at: &str,
) -> bool {
    write(
        writer,
        job,
        &format!(
            concat!(
                "# Cron job removed before firing (run time outside grace window)\n\n",
                "- job id: {id}\n",
                "- name: {name}\n",
                "- scheduled run time: {next_run}\n",
                "- grace window: {grace}s\n",
                "- removed at: {removed}\n\n",
                "This one-shot's run time is more than the grace window in the ",
                "past (scheduler down past the window, host asleep, or jobs.json ",
                "edited), which is outside the 'will never fire' contract ",
                "enforced at create/update/resume time. The job was removed ",
                "without running; recreate it (or use the Run button) to ",
                "schedule it again.\n"
            ),
            id = job.id,
            name = job.name.unwrap_or("None"),
            next_run = next_run,
            grace = ONESHOT_GRACE_SECONDS,
            removed = removed_at,
        ),
        "missed-oneshot",
    )
}
