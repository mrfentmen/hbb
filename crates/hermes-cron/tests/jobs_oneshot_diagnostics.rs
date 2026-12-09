//! Upstream-derived parity tests for `cron/jobs_oneshot_diagnostics.py` @
//! a6d60ed. No dedicated upstream test file exists; these cases follow the
//! module's text and its callers in `cron/jobs.py` and `cron/missed_runs.py`.
//! Executable check deferred to CI (RULES §0.1).

use std::cell::RefCell;

use hermes_cron::jobs_oneshot_diagnostics::{
    write_missed, write_wedged, DiagnosticsJob, JobOutputWriter,
};

#[derive(Default)]
struct RecordingWriter {
    writes: RefCell<Vec<(String, String)>>,
    fail: bool,
}

impl JobOutputWriter for RecordingWriter {
    fn save_job_output(&self, job_id: &str, text: &str) -> Result<(), String> {
        if self.fail {
            return Err("output dir is read-only".to_owned());
        }
        self.writes
            .borrow_mut()
            .push((job_id.to_owned(), text.to_owned()));
        Ok(())
    }
}

fn writes(writer: &RecordingWriter) -> Vec<(String, String)> {
    writer.writes.borrow().clone()
}

fn full_job() -> DiagnosticsJob<'static> {
    DiagnosticsJob {
        id: "j1",
        name: Some("Brief"),
        last_run_at: None,
        repeat_completed: Some(1),
        repeat_times: Some(1),
        claim_at: Some("2026-12-09T00:00:00Z"),
        claim_by: Some("scheduler-1"),
    }
}

#[test]
fn wedged_diagnostic_records_the_claim_and_the_removal() {
    let writer = RecordingWriter::default();
    let job = full_job();
    let id = "j1";
    let name = "Brief";
    let completed = "1";
    let times = "1";
    let at = "2026-12-09T00:00:00Z";
    let by = "scheduler-1";
    let removed = "2026-12-09T00:05:00Z";
    let expected = format!(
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
        id = id,
        name = name,
        completed = completed,
        times = times,
        at = at,
        by = by,
        removed = removed,
    );

    assert!(write_wedged(&writer, &job, removed));
    assert_eq!(writes(&writer), vec![(id.to_owned(), expected)]);
}

#[test]
fn a_recorded_run_is_not_a_wedge_and_writes_nothing() {
    let writer = RecordingWriter::default();
    let job = DiagnosticsJob {
        last_run_at: Some("2026-12-09T00:00:00Z"),
        ..full_job()
    };

    assert!(!write_wedged(&writer, &job, "2026-12-09T00:05:00Z"));
    assert!(writes(&writer).is_empty());
}

#[test]
fn wedged_diagnostic_uses_upstream_defaults_for_missing_fields() {
    let writer = RecordingWriter::default();
    let job = DiagnosticsJob {
        id: "j2",
        name: None,
        last_run_at: None,
        repeat_completed: None,
        repeat_times: None,
        claim_at: None,
        claim_by: None,
    };
    let id = "j2";
    let name = "None";
    let completed = "?";
    let times = "?";
    let at = "unknown";
    let by = "unknown";
    let removed = "2026-12-09T00:05:00Z";
    let expected = format!(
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
        id = id,
        name = name,
        completed = completed,
        times = times,
        at = at,
        by = by,
        removed = removed,
    );

    assert!(write_wedged(&writer, &job, removed));
    assert_eq!(writes(&writer), vec![(id.to_owned(), expected)]);
}

#[test]
fn a_failed_diagnostic_write_never_breaks_the_caller() {
    let writer = RecordingWriter {
        fail: true,
        ..RecordingWriter::default()
    };

    assert!(!write_wedged(&writer, &full_job(), "2026-12-09T00:05:00Z"));
    assert!(!write_missed(
        &writer,
        &full_job(),
        "2026-12-08T09:00:00Z",
        "removed"
    ));
    assert!(writes(&writer).is_empty());
}

#[test]
fn missed_diagnostic_records_the_slot_and_grace_window() {
    let writer = RecordingWriter::default();
    let job = full_job();
    let id = "j1";
    let name = "Brief";
    let next_run = "2026-12-08T09:00:00Z";
    let grace = 120;
    let removed = "2026-12-09T00:05:00Z";
    let expected = format!(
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
        id = id,
        name = name,
        next_run = next_run,
        grace = grace,
        removed = removed,
    );

    assert!(write_missed(&writer, &job, next_run, removed));
    assert_eq!(writes(&writer), vec![(id.to_owned(), expected)]);
}
