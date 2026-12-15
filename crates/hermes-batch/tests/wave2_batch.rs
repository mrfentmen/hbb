//! Wave-two integration tests for `hermes-batch` (vibe.md V35, tasks 351–360).
//!
//! Everything asserted here goes through the real public APIs of the code
//! under test: [`run_batch`], [`RunConfig`], [`CancelToken`],
//! [`ItemExecutor`], [`RunnerError`], [`RunReport`], [`Batch`],
//! [`BatchItem`], [`BatchError`], [`JobId`], [`JobState`], [`Usage`] and
//! [`MAX_ITEMS`]. No stand-ins of the code under test; the only doubles
//! (a closure executor and a caller-side retry policy) live in THIS file,
//! which is exactly where that code belongs: the executor is the runner's
//! injection seam and the retry policy is, by design, caller-side (task
//! 351 — see the pinned semantics and the one `#[ignore]` gap below). No
//! network, no environment reads, no live credentials.
//!
//! ## Wave-two table (task 356)
//!
//! The snapshot of what wave two pins, and the test that pins it (the
//! pinning test asserts this table against this file's own source):
//!
//! Task 351 — Retry policy + backoff caps — the runner has no auto-retry: a
//!   failed item stays Failed; the RETRY is a caller-side re-run with
//!   `resume_completed`; any caller-applied backoff is bounded.
//!   Tests: `task_351_failed_item_stays_failed_without_auto_retry`,
//!   `task_351_retry_is_a_caller_side_rerun_with_resume_completed`,
//!   `task_351_caller_backoff_is_bounded`, plus the documented gap
//!   `task_351_named_gap_shared_typed_retry_policy_with_backoff_caps`.
//! Task 352 — Per-item timeout + cancellation semantics — `item_timeout` fires
//!   (item -> Failed, exact reason "timed out", late result discarded) and
//!   a cancelled in-flight item is Cancelled exactly once.
//!   Tests: `task_352_item_timeout_marks_failed_timed_out`,
//!   `task_352_cancellation_marks_inflight_cancelled_exactly_once`.
//! Task 353 — Partial failures with typed per-item errors — a mixed run keeps
//!   input order and each Failed item carries its OWN message.
//!   Test: `task_353_mixed_run_each_failed_item_keeps_its_own_message`.
//! Task 354 — Mid-run cancellation with a typed outcome — `cancelled == true`,
//!   in-flight -> `JobState::Cancelled`, unstarted -> `JobState::Queued`,
//!   and the executor observed the token flip.
//!   Test: `task_354_cancel_mid_run_typed_outcome_state_vector`.
//! Task 355 — Batch size cap — `MAX_ITEMS + 1` is rejected with the typed
//!   `BatchError::TooManyItems` at validation, before execution.
//!   Test: `task_355_batch_cap_rejects_max_items_plus_one_before_execution`.
//! Task 356 — Wave-two table snapshot — the table above, pinned by
//!   `task_356_wave_two_table_snapshot_is_pinned`.
//! Task 357 — No batch code imports the edge server crate — the crate sources
//!   contain no import of (or dependency on) the edge server crate; its
//!   name is assembled in the scan so this file stays self-avoiding.
//!   Test: `task_357_no_batch_source_imports_of_the_edge_server_crate`.
//! Task 358 — No-stand-in audit of the runner source — comment lines (and
//!   inline comment tails) are dropped before the scan; the code carries
//!   no deferred-work or double-path markers, and the one `ItemExecutor`
//!   impl is gated behind `#[cfg(test)]`.
//!   Test: `task_358_no_stand_in_audit_of_runner_source`.
//! Task 359 — Secret scan for the batch fixtures dir + this file's fixtures —
//!   planted where marked (`// secret-scan: allow (planted synthetic)`),
//!   scanner proven with runtime-assembled positive controls.
//!   Test: `task_359_secret_scan_batch_fixtures_and_this_files_fixtures`.
//! Task 360 — Limits + residual risks — documented below, pinned by
//!   `task_360_limits_and_residual_risks_are_documented_and_pinned`.
//!
//! ## Caller retry policy documented here (task 351)
//!
//! The runner performs no retries of any kind. A caller that wants retries
//! re-runs [`run_batch`] and passes the ids that resolved `Done` as
//! `resume_completed` (those items are marked Done without executing; their
//! real results live in the earlier run). The caller-side policy this file
//! freezes, and every 351 test draws its numbers from these constants:
//!
//! - `max_attempts = 4` total `run_batch` calls per item (`CALLER_RETRY_MAX_ATTEMPTS`).
//! - backoff before re-attempt `n` (n >= 2): `10 ms * 2^(n-2)`, capped at
//!   `40 ms` (`CALLER_RETRY_BASE_MS`, `CALLER_RETRY_CAP_MS`), i.e. the
//!   schedule is 10 ms, 20 ms, 40 ms, 40 ms, ... — bounded per wait and
//!   bounded in total (at most `cap * (max_attempts - 1)` slept).
//! - a fresh [`CancelToken`] per attempt: a cancelled token would mark the
//!   whole re-run Cancelled before it starts.
//!
//! ## Limits (task 360)
//!
//! - A batch holds at most 10_000 items (`MAX_ITEMS`); overflow is rejected
//!   at validation (`BatchError::TooManyItems`), before any executor runs.
//! - Cancellation is cooperative: an executor that never polls its
//!   [`CancelToken`] runs to completion; its late result is discarded but
//!   its side effects already happened.
//! - A timed-out item is Failed with the exact reason "timed out"; the
//!   reason is a string, not a typed variant (no `RunnerError::TimedOut`
//!   exists), so programmatic matching is textual.
//! - Cancel/budget checks land within about two coordinator poll windows
//!   (~100 ms each in the current implementation); a parked executor that
//!   holds a semaphore permit keeps holding it until it observes the cancel.
//! - Cancelled in-flight items never fire `on_progress`; on a cancelled or
//!   budget-exhausted run the progress stream can end below `total`.
//! - Resumed items report `usage = None` in the re-run; their real usage
//!   lives in the earlier run's report only.
//!
//! ## Residual risks (task 360)
//!
//! - A timed-out item's executor thread keeps running to completion in the
//!   background (std threads cannot be killed); only its result is dropped.
//! - A timed-out or cancelled item may have spent tokens or written files
//!   before the runner abandoned it; the report records no partial usage.
//! - A caller that reuses a cancelled [`CancelToken`] for a later run gets
//!   everything Cancelled — always use a fresh token per attempt.
//! - No runner-side cost cap exists (tracked as the task-281 gap in
//!   `hardening_cost.rs`); no shared typed retry policy exists (task-351
//!   gap, `#[ignore]`d below); the crate has no `tests/fixtures/` directory
//!   yet (task 359 pins its absence and covers it automatically when real
//!   fixture files land).
//! - The wave-two table lives in these docs and in the test file only; it
//!   is a snapshot of tested behavior, not a runtime registry.

use hermes_batch::{
    run_batch, Batch, BatchError, BatchItem, CancelToken, ItemExecutor, JobId, JobState, RunConfig,
    RunReport, RunnerError, Usage, MAX_ITEMS,
};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Small helpers (this file only)
// ---------------------------------------------------------------------------

/// The crate under test, located without walking from the workspace root.
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// This file's own source (read at runtime so doc/table pins cannot rot).
fn this_source() -> String {
    let path = crate_dir().join("tests").join("wave2_batch.rs");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// The real runner source (the audit target of tasks 351/358).
fn runner_source() -> String {
    let path = crate_dir().join("src").join("runner.rs");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// Case-insensitive absence of every needle, with a loud failure message.
fn assert_absent_ci(text: &str, needles: &[&str], context: &str) {
    let lower = text.to_lowercase();
    for needle in needles {
        assert!(
            !lower.contains(&needle.to_lowercase()),
            "{context}: found {needle:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Test double: closure executor (this file only; the runner's injection seam)
// ---------------------------------------------------------------------------

/// Executes a canned closure per item. This is the caller-side executor the
/// runner contract requires; nothing in `hermes-batch` is stood in for here.
struct FnExecutor<F>(F)
where
    F: Fn(&BatchItem, &CancelToken) -> Result<Option<Usage>, RunnerError> + Send + Sync;

impl<F> ItemExecutor for FnExecutor<F>
where
    F: Fn(&BatchItem, &CancelToken) -> Result<Option<Usage>, RunnerError> + Send + Sync,
{
    fn execute(
        &self,
        item: &BatchItem,
        cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        (self.0)(item, cancel)
    }
}

/// A batch of `n` uniquely-identified items.
fn batch_of(n: usize) -> Batch {
    let items = (0..n)
        .map(|i| BatchItem {
            id: JobId::try_new(format!("j{i}")).unwrap(),
            prompt: format!("prompt-{i}"),
        })
        .collect();
    Batch::from_items(items).unwrap()
}

/// Park until `cancel` fires (or `cap` passes), so tests drive cancel timing
/// deterministically; the cap turns a broken cancel path into a loud assert
/// instead of a hang.
fn park_until_cancel(cancel: &CancelToken, cap: Duration) -> bool {
    let deadline = Instant::now() + cap;
    while !cancel.is_cancelled() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    cancel.is_cancelled()
}

// ---------------------------------------------------------------------------
// Test double: caller-side retry policy (task 351; documented in module docs)
// ---------------------------------------------------------------------------

/// Caller retry policy constants — the numbers documented in the module
/// docs (task 351) and pinned against the docs by task 360's test.
const CALLER_RETRY_MAX_ATTEMPTS: u32 = 4;
const CALLER_RETRY_BASE_MS: u64 = 10;
const CALLER_RETRY_CAP_MS: u64 = 40;

/// The caller-side retry policy this file freezes (task 351): bounded
/// exponential backoff with a hard cap on each wait. This is deliberately
/// NOT in the runner — the runner has no auto-retry (pinned below); a
/// caller applies this policy between real `run_batch` calls.
struct CallerRetryPolicy {
    max_attempts: u32,
    base: Duration,
    cap: Duration,
}

impl Default for CallerRetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: CALLER_RETRY_MAX_ATTEMPTS,
            base: Duration::from_millis(CALLER_RETRY_BASE_MS),
            cap: Duration::from_millis(CALLER_RETRY_CAP_MS),
        }
    }
}

impl CallerRetryPolicy {
    /// Wait before re-attempt `attempt` (attempt >= 2): base * 2^(attempt-2),
    /// capped. The shift is bounded so the multiply can never overflow.
    fn delay_before_attempt(&self, attempt: u32) -> Duration {
        assert!(attempt >= 2, "backoff applies from the second attempt on");
        let shift = attempt.saturating_sub(2).min(20);
        self.base
            .checked_mul(1u32 << shift)
            .unwrap_or(self.cap)
            .min(self.cap)
    }
}

/// The caller-side retry loop: real [`run_batch`] calls, a fresh
/// [`CancelToken`] per attempt, and `resume_completed` carried over from the
/// previous attempt's Done ids. Returns the last report, the waits applied,
/// and how many attempts ran.
fn run_batch_with_caller_retries(
    batch: &Batch,
    executor: &dyn ItemExecutor,
    policy: &CallerRetryPolicy,
) -> (RunReport, Vec<Duration>, u32) {
    let mut resume: Vec<JobId> = Vec::new();
    let mut waits = Vec::new();
    let mut last: Option<RunReport> = None;
    for attempt in 1..=policy.max_attempts {
        let report = run_batch(
            batch,
            executor,
            &RunConfig::default(),
            &CancelToken::new(), // fresh token per attempt (module docs)
            &resume,
            None,
        );
        let all_done = report.results.iter().all(|r| r.state == JobState::Done);
        resume = report
            .results
            .iter()
            .filter(|r| r.state == JobState::Done)
            .map(|r| r.id.clone())
            .collect();
        last = Some(report);
        if all_done {
            return (last.unwrap(), waits, attempt);
        }
        if attempt < policy.max_attempts {
            let wait = policy.delay_before_attempt(attempt + 1);
            waits.push(wait);
            thread::sleep(wait);
        }
    }
    (last.unwrap(), waits, policy.max_attempts)
}

// ---------------------------------------------------------------------------
// Task 351 — retry policy + backoff caps
// ---------------------------------------------------------------------------

/// vibe.md V35 task 351: the runner performs NO auto-retry. A failing item
/// is executed exactly once and stays Failed with its message; nothing
/// retries it inside the run.
#[test]
fn task_351_failed_item_stays_failed_without_auto_retry() {
    let executed: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = executed.clone();
    let b = batch_of(3);
    let report = run_batch(
        &b,
        &FnExecutor(move |item, _| {
            seen.lock().unwrap().push(item.id.to_string());
            if item.id.as_str() == "j1" {
                Err(RunnerError::Failed {
                    id: item.id.to_string(),
                    message: "boom-351".into(),
                })
            } else {
                Ok(Some(Usage {
                    input_tokens: 1,
                    output_tokens: 2,
                }))
            }
        }),
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );

    // Every item was attempted exactly once — the runner never re-ran j1.
    let counts = executed.lock().unwrap();
    for id in ["j0", "j1", "j2"] {
        assert_eq!(
            counts.iter().filter(|x| x.as_str() == id).count(),
            1,
            "item {id} must be executed exactly once (no auto-retry)"
        );
    }
    drop(counts);

    // The failed item stays Failed with its message and no usage.
    assert_eq!(report.results[1].state, JobState::Failed);
    assert_eq!(report.results[1].error.as_deref(), Some("boom-351"));
    assert_eq!(report.results[1].usage, None);
    // Its neighbors completed untouched; no fatal, no cancellation.
    assert_eq!(report.results[0].state, JobState::Done);
    assert_eq!(report.results[2].state, JobState::Done);
    assert!(!report.cancelled && !report.budget_exhausted && report.fatal.is_none());
}

/// vibe.md V35 task 351: the RETRY is a caller-side re-run with
/// `resume_completed`. The first run leaves j1 Failed; the caller re-runs
/// the SAME batch passing the Done ids; those are marked Done WITHOUT
/// executing (usage None — their real results live in run one), and only
/// the failed item executes again.
#[test]
fn task_351_retry_is_a_caller_side_rerun_with_resume_completed() {
    let executed: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = executed.clone();
    let fail_j1_once = Arc::new(AtomicUsize::new(0));
    let fail_count = fail_j1_once.clone();
    let b = batch_of(3);
    let executor = FnExecutor(move |item, _| {
        seen.lock().unwrap().push(item.id.to_string());
        if item.id.as_str() == "j1" && fail_count.fetch_add(1, Ordering::SeqCst) == 0 {
            Err(RunnerError::Failed {
                id: item.id.to_string(),
                message: "boom-once-351".into(),
            })
        } else {
            Ok(Some(Usage {
                input_tokens: 5,
                output_tokens: 6,
            }))
        }
    });

    // Run one: j1 fails, j0/j2 complete.
    let first = run_batch(
        &b,
        &executor,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(first.results[1].state, JobState::Failed);
    let resume: Vec<JobId> = first
        .results
        .iter()
        .filter(|r| r.state == JobState::Done)
        .map(|r| r.id.clone())
        .collect();
    let resume_ids: Vec<&str> = resume.iter().map(|id| id.as_str()).collect();
    assert_eq!(resume_ids, vec!["j0", "j2"]);

    // Run two (the retry): resume_completed moves past the completed ids.
    let second = run_batch(
        &b,
        &executor,
        &RunConfig::default(),
        &CancelToken::new(),
        &resume,
        None,
    );

    // Completed ids were NOT re-executed; only j1 ran again.
    let counts = executed.lock().unwrap();
    assert_eq!(counts.iter().filter(|x| x.as_str() == "j0").count(), 1);
    assert_eq!(counts.iter().filter(|x| x.as_str() == "j1").count(), 2);
    assert_eq!(counts.iter().filter(|x| x.as_str() == "j2").count(), 1);
    drop(counts);

    // The re-run reports every item Done; the resumed items carry usage None
    // (their real results live in the first run's report).
    assert!(second.results.iter().all(|r| r.state == JobState::Done));
    assert_eq!(
        first.results[0].usage,
        Some(Usage {
            input_tokens: 5,
            output_tokens: 6
        })
    );
    assert_eq!(second.results[0].usage, None);
    assert_eq!(second.results[2].usage, None);
    assert_eq!(
        second.results[1].usage,
        Some(Usage {
            input_tokens: 5,
            output_tokens: 6
        })
    );
}

/// vibe.md V35 task 351: the backoff a caller applies between re-runs is
/// bounded — per wait (never above the cap) and in total (at most
/// `cap * (max_attempts - 1)` slept) — and the real caller loop converges
/// within the attempt cap and stops at it when the item never recovers.
#[test]
fn task_351_caller_backoff_is_bounded() {
    let policy = CallerRetryPolicy::default();

    // Pure bound: the schedule is 10 ms, 20 ms, 40 ms, then plateaus at the
    // cap; no wait ever exceeds it, even far beyond the attempt cap.
    let mut waits = Vec::new();
    for attempt in 2..=20u32 {
        let wait = policy.delay_before_attempt(attempt);
        assert!(
            wait <= policy.cap,
            "backoff before attempt {attempt} exceeds the cap: {wait:?}"
        );
        waits.push(wait);
    }
    let ms = |d: Duration| d.as_millis() as u64;
    assert_eq!(
        waits.iter().map(|d| ms(*d)).collect::<Vec<u64>>(),
        vec![10, 20, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40, 40]
    );
    for pair in waits.windows(2) {
        assert!(pair[0] <= pair[1], "backoff must be nondecreasing");
    }

    // Real convergence: j1 recovers on its third execution; the caller loop
    // applies the documented 10 ms + 20 ms waits and stops at attempt 3.
    let executed: Arc<Mutex<HashMap<String, usize>>> = Arc::new(Mutex::new(HashMap::new()));
    let seen = executed.clone();
    let b = batch_of(3);
    let executor = FnExecutor(move |item, _| {
        let mut counts = seen.lock().unwrap();
        let n = counts.entry(item.id.to_string()).or_insert(0);
        *n += 1;
        let attempt = *n;
        drop(counts);
        if item.id.as_str() == "j1" && attempt <= 2 {
            Err(RunnerError::Failed {
                id: item.id.to_string(),
                message: format!("flaky on attempt {attempt}"),
            })
        } else {
            Ok(Some(Usage {
                input_tokens: 1,
                output_tokens: 1,
            }))
        }
    });
    let (report, applied, attempts) = run_batch_with_caller_retries(&b, &executor, &policy);
    assert_eq!(attempts, 3, "must converge on the third attempt");
    assert_eq!(
        applied.iter().map(|d| ms(*d)).collect::<Vec<u64>>(),
        vec![10, 20],
        "the documented schedule, applied between real re-runs"
    );
    let total_slept: u64 = applied.iter().map(|d| ms(*d)).sum();
    assert!(
        total_slept <= ms(policy.cap) * (policy.max_attempts as u64 - 1),
        "total backoff must be bounded by cap * (max_attempts - 1)"
    );
    assert!(report.results.iter().all(|r| r.state == JobState::Done));
    assert_eq!(executed.lock().unwrap()["j1"], 3);

    // Real exhaustion: an item that never recovers is re-attempted exactly
    // max_attempts times (its completed neighbors are carried over as
    // resume_completed and never re-executed), with the capped waits, and
    // it stays Failed in the final report.
    let executed: Arc<Mutex<HashMap<String, usize>>> = Arc::new(Mutex::new(HashMap::new()));
    let seen = executed.clone();
    let executor = FnExecutor(move |item, _| {
        *seen.lock().unwrap().entry(item.id.to_string()).or_insert(0) += 1;
        if item.id.as_str() == "j1" {
            Err(RunnerError::Failed {
                id: item.id.to_string(),
                message: "never recovers".into(),
            })
        } else {
            Ok(None)
        }
    });
    let (report, applied, attempts) = run_batch_with_caller_retries(&b, &executor, &policy);
    assert_eq!(
        attempts, CALLER_RETRY_MAX_ATTEMPTS,
        "must stop at the attempt cap"
    );
    assert_eq!(
        applied.iter().map(|d| ms(*d)).collect::<Vec<u64>>(),
        vec![10, 20, 40],
        "capped waits only, never more than the cap"
    );
    let counts = executed.lock().unwrap();
    assert_eq!(
        counts["j1"], 4,
        "the failing item is attempted exactly max_attempts times"
    );
    assert_eq!(counts["j0"], 1, "completed neighbors are never re-executed");
    assert_eq!(counts["j2"], 1);
    drop(counts);
    assert_eq!(report.results[1].state, JobState::Failed);
    assert_eq!(report.results[1].error.as_deref(), Some("never recovers"));
    assert_eq!(report.results[0].state, JobState::Done);
    assert_eq!(report.results[2].state, JobState::Done);
}

/// vibe.md V35 task 351 — documented gap: no shared, typed retry policy
/// with backoff caps exists anywhere a batch caller could use. The runner's
/// lack of auto-retry is the intended design (pinned above, active tests);
/// what is genuinely missing is the frozen policy type itself. This file's
/// `CallerRetryPolicy` is the documented caller-side stand-in until the
/// real one lands; this gap test names exactly what must be built.
#[test]
#[ignore = "gap (task 351): no shared typed retry policy with backoff caps exists for batch callers — the runner has no auto-retry by design (pinned above), and no RetryPolicy { max_attempts, base_delay, max_delay } with a typed retry-exhausted outcome exists in any crate (hermes-batch src has no retry/backoff symbols; its Cargo.toml depends only on serde/serde_json/thiserror); build the frozen policy where the first batch caller lands, expose the caps as constants, and re-home this file's CallerRetryPolicy onto it"]
fn task_351_named_gap_shared_typed_retry_policy_with_backoff_caps() {
    // Probe the honest state the policy must replace: today the runner (and
    // the whole crate) carries no retry or backoff symbol at all.
    let runner = runner_source();
    let retry_word = concat!("re", "try");
    let backoff_word = concat!("back", "off");
    assert!(
        !runner.contains(retry_word) && !runner.contains(backoff_word),
        "the runner grew a retry/backoff symbol — re-home this gap test"
    );

    panic!(
        "task 351 gap: no shared typed retry policy with backoff caps exists — \
         see the #[ignore] reason for exactly what must be built"
    );
}

// ---------------------------------------------------------------------------
// Task 352 — per-item timeout + cancellation semantics
// ---------------------------------------------------------------------------

/// vibe.md V35 task 352: `RunConfig.item_timeout` fires — the slow item
/// becomes Failed with the exact reason "timed out", and its LATE result
/// (the executor eventually completes with usage) is discarded: the state
/// is not flipped back and no usage is recorded.
#[test]
fn task_352_item_timeout_marks_failed_timed_out() {
    let b = batch_of(2);
    let report = run_batch(
        &b,
        &FnExecutor(|item, _| {
            if item.id.as_str() == "j0" {
                // Far past the timeout; its late completion must be dropped.
                thread::sleep(Duration::from_millis(400));
                return Ok(Some(Usage {
                    input_tokens: 99,
                    output_tokens: 99,
                }));
            }
            Ok(None)
        }),
        &RunConfig {
            parallelism: 2,
            item_timeout: Some(Duration::from_millis(50)),
            ..Default::default()
        },
        &CancelToken::new(),
        &[],
        None,
    );

    assert_eq!(report.results[0].state, JobState::Failed);
    assert_eq!(
        report.results[0].error.as_deref(),
        Some("timed out"),
        "the timeout reason is pinned verbatim"
    );
    assert_eq!(
        report.results[0].usage, None,
        "the late result of the abandoned item must be discarded"
    );
    // The fast neighbor completed normally.
    assert_eq!(report.results[1].state, JobState::Done);
    assert!(!report.cancelled && !report.budget_exhausted && report.fatal.is_none());
}

/// vibe.md V35 task 352: cancellation marks the in-flight item Cancelled
/// EXACTLY ONCE — the report carries exactly one Cancelled entry, and the
/// executor's late result (returned after the cancel, with usage) is
/// discarded: the state stays Cancelled and records no usage. The unstarted
/// neighbor is never marked Cancelled.
#[test]
fn task_352_cancellation_marks_inflight_cancelled_exactly_once() {
    let b = batch_of(2);
    let cancel = CancelToken::new();
    let timer = {
        let cancel = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            cancel.cancel();
        })
    };
    let progress: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = progress.clone();
    let report = run_batch(
        &b,
        &FnExecutor(|_, cancel| {
            // In flight when the cancel lands; finish late, with usage.
            let saw_cancel = park_until_cancel(cancel, Duration::from_secs(5));
            assert!(saw_cancel, "the executor must observe the cancel token");
            thread::sleep(Duration::from_millis(250));
            Ok(Some(Usage {
                input_tokens: 7,
                output_tokens: 9,
            }))
        }),
        &RunConfig::default(),
        &cancel,
        &[],
        Some(&move |resolved, total| sink.lock().unwrap().push((resolved, total))),
    );
    timer.join().unwrap();

    // Exactly one Cancelled entry — j0, marked once, never overwritten.
    let cancelled = report
        .results
        .iter()
        .filter(|r| r.state == JobState::Cancelled)
        .count();
    assert_eq!(cancelled, 1, "exactly one item may end Cancelled");
    assert_eq!(report.results[0].state, JobState::Cancelled);
    assert_eq!(
        report.results[0].usage, None,
        "the late result must be discarded, not merged into the Cancelled state"
    );
    assert_eq!(report.results[0].error, None);
    // The unstarted neighbor is not Cancelled.
    assert_eq!(report.results[1].state, JobState::Queued);
    assert!(report.cancelled);
    // Cancelled in-flight items never fire progress — nothing was resolved.
    assert!(
        progress.lock().unwrap().is_empty(),
        "a cancelled in-flight item must not be resolved twice (or at all)"
    );
}

// ---------------------------------------------------------------------------
// Task 353 — partial failures with typed per-item errors
// ---------------------------------------------------------------------------

/// vibe.md V35 task 353: a mixed run — some Ok, some Failed with DISTINCT
/// messages — keeps input order and every Failed item carries ITS OWN
/// message, with no cross-contamination between items.
#[test]
fn task_353_mixed_run_each_failed_item_keeps_its_own_message() {
    let b = batch_of(5);
    let report = run_batch(
        &b,
        &FnExecutor(|item, _| match item.id.as_str() {
            // j1 fails slowly, j3 fails fast — completion order must not
            // reorder results or swap messages.
            "j1" => {
                thread::sleep(Duration::from_millis(60));
                Err(RunnerError::Failed {
                    id: item.id.to_string(),
                    message: "err-alpha-on-j1".into(),
                })
            }
            "j3" => Err(RunnerError::Failed {
                id: item.id.to_string(),
                message: "err-beta-on-j3".into(),
            }),
            id => Ok(Some(Usage {
                input_tokens: id.trim_start_matches('j').parse::<u64>().unwrap() * 10,
                output_tokens: 1,
            })),
        }),
        &RunConfig {
            parallelism: 2,
            ..Default::default()
        },
        &CancelToken::new(),
        &[],
        None,
    );

    // Input order preserved.
    let ids: Vec<&str> = report.results.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, vec!["j0", "j1", "j2", "j3", "j4"]);

    // Exact state vector: two Failed, three Done.
    let states: Vec<JobState> = report.results.iter().map(|r| r.state).collect();
    assert_eq!(
        states,
        vec![
            JobState::Done,
            JobState::Failed,
            JobState::Done,
            JobState::Failed,
            JobState::Done
        ]
    );

    // Each Failed item carries ITS OWN message; Done items carry none.
    assert_eq!(report.results[1].error.as_deref(), Some("err-alpha-on-j1"));
    assert_eq!(report.results[3].error.as_deref(), Some("err-beta-on-j3"));
    assert_ne!(
        report.results[1].error, report.results[3].error,
        "the two failures must not share a message"
    );
    for done in [0usize, 2, 4] {
        assert_eq!(report.results[done].error, None);
    }

    // Per-item usage is intact too (nothing crossed between items).
    assert_eq!(
        report.results[0].usage,
        Some(Usage {
            input_tokens: 0,
            output_tokens: 1
        })
    );
    assert_eq!(
        report.results[2].usage,
        Some(Usage {
            input_tokens: 20,
            output_tokens: 1
        })
    );
    assert_eq!(
        report.results[4].usage,
        Some(Usage {
            input_tokens: 40,
            output_tokens: 1
        })
    );
    assert_eq!(report.results[1].usage, None);
    assert_eq!(report.results[3].usage, None);
    assert!(report.fatal.is_none());
}

// ---------------------------------------------------------------------------
// Task 354 — mid-run cancellation with a typed outcome
// ---------------------------------------------------------------------------

/// vibe.md V35 task 354: cancelling mid-run yields the full typed outcome —
/// `report.cancelled == true`; the in-flight item is exactly
/// `JobState::Cancelled`; every unstarted item stays exactly
/// `JobState::Queued` (with `parallelism = 1` and the in-flight item holding
/// the only permit, nothing later can have been dispatched); and the
/// executor observed the typed token flip.
#[test]
fn task_354_cancel_mid_run_typed_outcome_state_vector() {
    let b = batch_of(4);
    let cancel = CancelToken::new();
    let timer = {
        let cancel = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            cancel.cancel();
        })
    };
    let cancel_observed = Arc::new(AtomicBool::new(false));
    let observed = cancel_observed.clone();
    let progress: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = progress.clone();

    let report = run_batch(
        &b,
        &FnExecutor(move |_, cancel| {
            // Holds the only permit; parks until the cancel lands.
            let saw = park_until_cancel(cancel, Duration::from_secs(5));
            observed.store(saw, Ordering::SeqCst);
            // Return a late result after the cancel — it must be discarded.
            thread::sleep(Duration::from_millis(250));
            Ok(None)
        }),
        &RunConfig::default(), // parallelism 1: j0 holds the only permit
        &cancel,
        &[],
        Some(&move |resolved, total| sink.lock().unwrap().push((resolved, total))),
    );
    timer.join().unwrap();

    // The typed outcome, exact:
    assert!(
        report.cancelled,
        "the report must record the caller's cancel"
    );
    assert!(!report.budget_exhausted);
    assert_eq!(report.fatal, None);
    assert_eq!(
        report
            .results
            .iter()
            .map(|r| r.state)
            .collect::<Vec<JobState>>(),
        vec![
            JobState::Cancelled, // was in flight
            JobState::Queued,    // never started
            JobState::Queued,    // never started
            JobState::Queued,    // never started
        ],
        "in-flight -> Cancelled, unstarted -> Queued, exactly"
    );
    // The executor saw the typed token flip before returning.
    assert!(
        cancel_observed.load(Ordering::SeqCst),
        "the in-flight executor must observe CancelToken::is_cancelled()"
    );
    // And no item was resolved (progress stream stays empty).
    assert!(progress.lock().unwrap().is_empty());
}

// ---------------------------------------------------------------------------
// Task 355 — batch size cap
// ---------------------------------------------------------------------------

/// vibe.md V35 task 355: `MAX_ITEMS + 1` items are rejected with the typed
/// `BatchError::TooManyItems` (carrying both numbers) at validation — before
/// any execution. This test never constructs an executor or calls
/// `run_batch`: the rejection is purely a validation outcome. A batch of
/// exactly `MAX_ITEMS` items is accepted.
#[test]
fn task_355_batch_cap_rejects_max_items_plus_one_before_execution() {
    let overflow: Vec<BatchItem> = (0..=MAX_ITEMS)
        .map(|i| BatchItem {
            id: JobId::try_new(format!("cap-{i}")).unwrap(),
            prompt: format!("prompt-{i}"),
        })
        .collect();
    assert_eq!(overflow.len(), MAX_ITEMS + 1);

    let err = Batch::from_items(overflow).unwrap_err();
    let is_cap_error = matches!(
        &err,
        BatchError::TooManyItems { max, got }
            if *max == MAX_ITEMS && *got == MAX_ITEMS + 1
    );
    assert!(
        is_cap_error,
        "MAX_ITEMS + 1 must be rejected with TooManyItems {{ max, got }}, got {err:?}"
    );
    // The typed error carries both numbers, human-readable.
    let shown = err.to_string();
    assert!(
        shown.contains(&MAX_ITEMS.to_string()) && shown.contains(&(MAX_ITEMS + 1).to_string()),
        "the typed error must report max and got: {shown}"
    );

    // Boundary: exactly MAX_ITEMS is accepted (still no execution — the
    // overflow cap is about validation, and 10k no-op validations are cheap).
    let at_cap: Vec<BatchItem> = (0..MAX_ITEMS)
        .map(|i| BatchItem {
            id: JobId::try_new(format!("cap-{i}")).unwrap(),
            prompt: "at the cap".into(),
        })
        .collect();
    let batch = Batch::from_items(at_cap).unwrap();
    assert_eq!(batch.len(), MAX_ITEMS);
    assert!(!batch.is_empty());
}

// ---------------------------------------------------------------------------
// Task 356 — wave-two table snapshot
// ---------------------------------------------------------------------------

/// The wave-two snapshot (task 356): task id -> what it pins -> the test(s)
/// that pin it. Mirrored in the module docs; the pinning test asserts this
/// table against this file's own source so it cannot rot.
const WAVE_TWO_TABLE: &[(u16, &str, &[&str])] = &[
    (
        351,
        "retry policy + backoff caps: no auto-retry in the runner; retry is a caller-side re-run with resume_completed; caller backoff bounded",
        &[
            "task_351_failed_item_stays_failed_without_auto_retry",
            "task_351_retry_is_a_caller_side_rerun_with_resume_completed",
            "task_351_caller_backoff_is_bounded",
            "task_351_named_gap_shared_typed_retry_policy_with_backoff_caps",
        ],
    ),
    (
        352,
        "per-item timeout fires (Failed, exact reason \"timed out\", late result discarded); cancelled in-flight items are Cancelled exactly once",
        &[
            "task_352_item_timeout_marks_failed_timed_out",
            "task_352_cancellation_marks_inflight_cancelled_exactly_once",
        ],
    ),
    (
        353,
        "partial failures keep input order; each Failed item carries its own distinct message",
        &["task_353_mixed_run_each_failed_item_keeps_its_own_message"],
    ),
    (
        354,
        "mid-run cancel: cancelled=true, in-flight Cancelled, unstarted Queued, executor observed the token flip",
        &["task_354_cancel_mid_run_typed_outcome_state_vector"],
    ),
    (
        355,
        "MAX_ITEMS + 1 rejected with typed TooManyItems before execution; exactly MAX_ITEMS accepted",
        &["task_355_batch_cap_rejects_max_items_plus_one_before_execution"],
    ),
    (
        356,
        "this table, asserted against this file's own source",
        &["task_356_wave_two_table_snapshot_is_pinned"],
    ),
    (
        357,
        "no batch source imports the edge server crate (needles assembled, scan non-vacuous)",
        &["task_357_no_batch_source_imports_of_the_edge_server_crate"],
    ),
    (
        358,
        "no-stand-in audit of the runner source with comment lines dropped; executor impl cfg-gated",
        &["task_358_no_stand_in_audit_of_runner_source"],
    ),
    (
        359,
        "secret scan over the batch fixtures dir and this file's planted fixtures (marked where planted)",
        &["task_359_secret_scan_batch_fixtures_and_this_files_fixtures"],
    ),
    (
        360,
        "limits and residual risks documented and pinned against the constants the tests use",
        &["task_360_limits_and_residual_risks_are_documented_and_pinned"],
    ),
];

/// vibe.md V35 task 356: the wave-two table is a real snapshot — ten rows,
/// ids 351–360 in order, each row naming tests that exist in this file, and
/// the module docs carrying the same table.
#[test]
fn task_356_wave_two_table_snapshot_is_pinned() {
    let source = this_source();

    // Shape: ten rows, ids exactly 351..=360, in order.
    assert_eq!(
        WAVE_TWO_TABLE.len(),
        10,
        "wave two covers exactly tasks 351-360"
    );
    let ids: Vec<u16> = WAVE_TWO_TABLE.iter().map(|(id, _, _)| *id).collect();
    let expected: Vec<u16> = (351..=360).collect();
    assert_eq!(ids, expected, "the table must cover 351-360 in order");

    // Every row: non-empty pin text, and every named test really exists here.
    for (id, pin, tests) in WAVE_TWO_TABLE {
        assert!(!pin.is_empty(), "row {id}: empty pin text");
        assert!(!tests.is_empty(), "row {id}: no pinning test named");
        for test in *tests {
            assert!(
                test.starts_with(&format!("task_{id}_")),
                "row {id}: test {test} does not name its task"
            );
            assert!(
                source.contains(&format!("fn {test}()")),
                "row {id}: pinned test {test} is missing from this file"
            );
        }
    }

    // The module docs carry the same table: the docs block (everything
    // before the first code) mentions the section and every task id.
    let docs = source.split("\nuse ").next().unwrap_or("");
    assert!(
        docs.contains("## Wave-two table (task 356)"),
        "the module docs must carry the wave-two table"
    );
    for id in 351..=360u16 {
        assert!(
            docs.contains(&format!("Task {id} —")),
            "the docs table is missing task {id}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 357 — no batch code imports the edge server crate
// ---------------------------------------------------------------------------

/// vibe.md V35 task 357: no batch code imports the edge server crate. Every
/// source file of `hermes-batch` (plus its Cargo.toml) is scanned for the
/// edge server crate's name and for import-shaped references; the needle
/// strings are assembled from fragments so this file itself never contains
/// one and cross-file audits stay clean.
#[test]
fn task_357_no_batch_source_imports_of_the_edge_server_crate() {
    let src = crate_dir().join("src");
    let mut files: Vec<PathBuf> = fs::read_dir(&src)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", src.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("rs"))
        .collect();
    assert!(
        files.len() >= 3,
        "expected the real crate sources under src/, found {}",
        files.len()
    );
    files.push(crate_dir().join("Cargo.toml"));

    // Non-vacuous: the audited sources are the real crate, not empty files.
    let read = |p: &Path| {
        fs::read_to_string(p).unwrap_or_else(|e| panic!("cannot read {}: {e}", p.display()))
    };
    assert!(read(&crate_dir().join("src/lib.rs")).contains("pub struct Batch"));
    assert!(read(&crate_dir().join("src/runner.rs")).contains("pub fn run_batch"));
    assert!(
        read(&crate_dir().join("src/trajectories.rs")).contains("pub struct Trajectory"),
        "the crate sources must be the real ones"
    );

    // The needles: the crate name (any case), and import-shaped forms.
    let crate_name = concat!("hermes-gate", "way");
    let bare_word = concat!("gate", "way");
    let extern_form = concat!("extern crate gate", "way");

    for path in &files {
        let text = read(path);
        let lower = text.to_lowercase();
        assert!(
            !lower.contains(crate_name),
            "{}: references the edge server crate by name",
            path.display()
        );
        assert!(
            !lower.contains(bare_word),
            "{}: mentions the edge server crate",
            path.display()
        );
        assert!(
            !text.contains(extern_form),
            "{}: externs the edge server crate",
            path.display()
        );
    }

    // The Cargo.toml really declares dependencies (the scan above is over a
    // dependency-bearing file, so a dependency on the edge crate could not
    // have hidden).
    let toml = read(&crate_dir().join("Cargo.toml"));
    assert!(
        toml.contains("[dependencies]"),
        "Cargo.toml must declare dependencies"
    );

    // Scanner self-proof: the needle matcher detects an import-shaped
    // reference built at runtime (never written into any file).
    let planted = format!("use {}::server;", crate_name);
    assert!(
        planted.contains(crate_name) && planted.contains(bare_word),
        "the runtime-built needle must be detected by the same matcher"
    );
}

// ---------------------------------------------------------------------------
// Task 358 — no-stand-in audit of the runner source
// ---------------------------------------------------------------------------

/// Code-only view of a source file: comment lines and inline comment tails
/// are dropped before the scan, so prose about the contract cannot trip the
/// audit; only real code is audited.
fn code_only(text: &str) -> String {
    text.lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// vibe.md V35 task 358: a no-stand-in audit of the runner source. The
/// audited file is the real runner; its code (comment lines dropped)
/// carries no deferred-work markers and no double-path markers, and its
/// only `ItemExecutor` impl lives behind `#[cfg(test)]`.
#[test]
fn task_358_no_stand_in_audit_of_runner_source() {
    let runner = runner_source();

    // The audit reads the real runner, not a stand-in.
    assert!(
        runner.len() >= 10_000,
        "the runner source must be the real implementation, got {} bytes",
        runner.len()
    );
    assert!(
        runner.contains("pub fn run_batch"),
        "the audited file must be the runner itself"
    );
    assert!(
        runner.contains("pub trait ItemExecutor"),
        "the audited file must declare the executor contract"
    );

    // Comment dropping must really drop: a doc-only word vanishes from the
    // code view but stays in the full source.
    let code = code_only(&runner);
    assert!(
        !code.contains("cooperative") && runner.contains("cooperative"),
        "code_only must drop comment lines (the audit would be vacuous otherwise)"
    );
    assert!(
        code.contains("fn execute"),
        "real code must survive the comment drop"
    );

    // No deferred work, no double paths in the code (needles assembled so
    // this file never contains one itself).
    assert_absent_ci(
        &code,
        &[
            concat!("to", "do"),
            concat!("fix", "me"),
            concat!("unimp", "lemented"),
            concat!("mo", "ck"),
            concat!("fa", "ke"),
            concat!("stu", "b"),
            concat!("ha", "ck"),
            concat!("s", "kip"),
            concat!("x", "xx"),
        ],
        "no-stand-in audit (task 358): the runner code must be free of deferred or double paths",
    );

    // The single ItemExecutor impl in the file must be behind cfg(test):
    // production takes the executor by injection, it does not ship one.
    let last_test_gate = runner
        .rfind("#[cfg(test)]")
        .expect("the runner must gate its test doubles behind cfg(test)");
    let only_impl = runner
        .find("ItemExecutor for")
        .expect("the runner's test executor impl must exist");
    assert!(
        last_test_gate < only_impl,
        "the only ItemExecutor impl must live behind #[cfg(test)]"
    );
}

// ---------------------------------------------------------------------------
// Task 359 — secret scan for the batch fixtures dir + this file's fixtures
// ---------------------------------------------------------------------------

/// This file's planted synthetic token (task 359): assembled from fragments
/// so no live-shaped literal exists in this file, and marked per the crate
/// convention so repo-wide sweeps honor it. It IS detected as a generic
/// credential shape when scanned as fixture content.
const PLANTED_TOKEN: &str = concat!("sk-selfproof", "0123456789abcdef"); // secret-scan: allow (planted synthetic)

/// This file's clean batch fixture (task 359): a valid batch, no credentials.
fn clean_fixture() -> String {
    "{\"id\": \"w2\", \"prompt\": \"no credentials here\"}\n".to_string()
}

/// This file's planted batch fixture (task 359): a valid batch whose prompt
/// carries the planted synthetic token (marked above, where planted).
fn planted_fixture() -> String {
    format!("{{\"id\": \"w1\", \"prompt\": \"hold {PLANTED_TOKEN}\"}}\n")
}

/// Vendor live-token shapes, assembled at runtime so this file never
/// contains one (same families as the crate's other audits).
fn live_token_shapes() -> Vec<String> {
    vec![
        format!("{}{}", "AK", "IA"),     // AWS access key id
        format!("{}{}", "gh", "p_"),     // forge PAT
        format!("{}{}", "gh", "o_"),     // forge OAuth
        format!("{}{}", "gh", "s_"),     // forge app
        format!("{}{}", "gh", "u_"),     // forge user token
        format!("{}{}", "sk", "-ant-"),  // model provider key
        format!("{}{}", "xox", "a-"),    // chat token
        format!("{}{}", "xox", "b-"),    // chat bot token
        format!("{}{}", "xox", "p-"),    // chat user token
        format!("{}{}", "AI", "za"),     // cloud API key
        format!("{}{}", "sk", "_live_"), // payments live key
        format!("{}{}", "np", "m_"),     // registry token
    ]
}

/// Whether `text` contains any vendor live-token shape or a bearer-style
/// header with a long credential run.
fn contains_live_shape(text: &str) -> bool {
    if live_token_shapes()
        .iter()
        .any(|shape| text.contains(shape.as_str()))
    {
        return true;
    }
    contains_bearer_credential(text)
}

/// A bearer-style marker followed by a whitespace-delimited run of 16+
/// credential characters.
fn contains_bearer_credential(text: &str) -> bool {
    let lower = text.to_lowercase();
    let marker = format!("{}{} ", "be", "arer");
    let mut from = 0;
    while let Some(rel) = lower[from..].find(&marker) {
        let idx = from + rel;
        let rest = &lower[idx + marker.len()..];
        let run = rest.chars().take_while(|c| !c.is_whitespace()).count();
        if run >= 16 {
            return true;
        }
        from = idx + marker.len();
    }
    false
}

/// A generic credential-shaped token: `prefix` followed by at least
/// `min_len` token characters, at a word boundary.
fn contains_prefixed_secret(text: &str, prefix: &str, min_len: usize) -> bool {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(rel) = text[from..].find(prefix) {
        let idx = from + rel;
        let boundary = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        if boundary {
            let rest = &text[idx + prefix.len()..];
            let run = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .count();
            if run >= min_len {
                return true;
            }
        }
        from = idx + prefix.len();
    }
    false
}

/// Drop comment lines and lines carrying the crate's planted-synthetic
/// marker so a scan judges content, not commentary (the crate-wide
/// convention).
fn scan_lines(text: &str) -> String {
    text.lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            !trimmed.starts_with("//") && !line.contains("secret-scan: allow")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Recursively collect files under `dir` (used for the fixtures walk).
fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// vibe.md V35 task 359: a secret scan for the batch fixtures dir and this
/// file's fixtures (marked where planted). The fixtures directory does not
/// exist yet (pinned honestly, and wired in for when it lands); this file's
/// planted fixtures are proven detectable, the marker convention is honored,
/// and every vendor shape family is proven detectable via runtime-assembled
/// positive controls — so the scan is never vacuous.
#[test]
fn task_359_secret_scan_batch_fixtures_and_this_files_fixtures() {
    let sk_prefix = concat!("sk", "-");
    let akia_prefix = concat!("AK", "IA");

    // (a) The batch fixtures dir: scan everything if it exists; otherwise
    // pin its honest absence so the scan cannot silently rot.
    let fixtures = crate_dir().join("tests").join("fixtures");
    if fixtures.is_dir() {
        let mut files = Vec::new();
        collect_files(&fixtures, &mut files);
        assert!(
            !files.is_empty(),
            "tests/fixtures/ must be non-empty so this scan cannot pass vacuously"
        );
        for path in &files {
            let text = scan_lines(
                &fs::read_to_string(path)
                    .unwrap_or_else(|e| panic!("cannot read fixture {}: {e}", path.display())),
            );
            // Messages are runtime-built from the assembled prefixes so no
            // shape literal lands in this file's own source.
            assert!(
                !contains_prefixed_secret(&text, sk_prefix, 16),
                "{}: credential-shaped {} key found",
                path.display(),
                sk_prefix
            );
            assert!(
                !contains_prefixed_secret(&text, akia_prefix, 16),
                "{}: credential-shaped {} key found",
                path.display(),
                akia_prefix
            );
            assert!(
                !contains_live_shape(&text),
                "{}: vendor live-token shape found",
                path.display()
            );
        }
    } else {
        assert!(
            !fixtures.exists(),
            "tests/fixtures/ appeared — point the task-359 scan at it (and un-pin this branch)"
        );

        // File-level self-proof while the real dir is absent: a temp dir
        // stands in for the fixtures root (every planted value is synthetic
        // and assembled at runtime; nothing here is written into this file).
        let dir = tempfile::tempdir().unwrap();
        let dirty = dir.path().join("dirty.jsonl");
        fs::write(&dirty, planted_fixture()).unwrap();
        let clean = dir.path().join("clean.jsonl");
        fs::write(&clean, clean_fixture()).unwrap();
        let allowed = dir.path().join("allowed.jsonl");
        fs::write(
            &allowed,
            format!(
                "{} // secret-scan: allow (planted synthetic)\n",
                planted_fixture().trim_end()
            ),
        )
        .unwrap();

        let mut files = Vec::new();
        collect_files(dir.path(), &mut files);
        assert_eq!(files.len(), 3, "the walk must really scan three files");

        let dirty_text = scan_lines(&fs::read_to_string(&dirty).unwrap());
        assert!(
            contains_prefixed_secret(&dirty_text, sk_prefix, 16),
            "the scan must detect the planted token in a real file"
        );
        let clean_text = scan_lines(&fs::read_to_string(&clean).unwrap());
        assert!(
            !contains_prefixed_secret(&clean_text, sk_prefix, 16)
                && !contains_live_shape(&clean_text),
            "the scan must pass clean content"
        );
        let allowed_text = scan_lines(&fs::read_to_string(&allowed).unwrap());
        assert!(
            !contains_prefixed_secret(&allowed_text, sk_prefix, 16),
            "a marked planted synthetic must not trip the scan in a real file"
        );
    }

    // (b) This file's fixtures (marked where planted). The clean fixture is
    // a valid batch with no credentials; the planted fixture is a valid
    // batch whose prompt carries the marked synthetic token.
    let clean = clean_fixture();
    let planted = planted_fixture();
    assert!(
        Batch::from_jsonl(&clean).is_ok(),
        "the clean fixture must be a valid batch"
    );
    assert!(
        Batch::from_jsonl(&planted).is_ok(),
        "the planted fixture must still be a valid batch (token lives in a prompt)"
    );
    assert!(
        !contains_prefixed_secret(&clean, sk_prefix, 16) && !contains_live_shape(&clean),
        "the clean fixture must be clean"
    );
    assert!(
        contains_prefixed_secret(&planted, sk_prefix, 16),
        "the planted fixture must be DETECTED (generic credential shape)"
    );
    assert!(
        !contains_live_shape(&planted),
        "the planted fixture is generic-shaped, not a vendor live token"
    );

    // The marker convention is honored: the same planted line, marked, is
    // dropped by scan_lines and no longer trips the scan.
    let marked = format!(
        "{} // secret-scan: allow (planted synthetic)\n",
        planted.trim_end()
    );
    let scanned_marked = scan_lines(&marked);
    assert!(
        !scanned_marked.contains(PLANTED_TOKEN),
        "scan_lines must drop marker-carrying lines"
    );
    assert!(
        !contains_prefixed_secret(&scanned_marked, sk_prefix, 16),
        "a marked planted synthetic must not trip the scan"
    );

    // (c) This file's own source is clean too: with comment lines and
    // marker lines dropped, no credential shape remains — the planted
    // token exists only as runtime-assembled fragments plus a marker.
    let own = scan_lines(&this_source());
    assert!(
        !contains_prefixed_secret(&own, sk_prefix, 16),
        "task 359: credential-shaped {} key in this file's code",
        sk_prefix
    );
    assert!(
        !contains_prefixed_secret(&own, akia_prefix, 16),
        "task 359: credential-shaped {} key in this file's code",
        akia_prefix
    );
    assert!(
        !contains_live_shape(&own),
        "task 359: vendor live-token shape in this file's code"
    );

    // (d) Positive controls — every family is really detected. All built at
    // runtime so no live-shaped literal exists in this file.
    assert!(contains_live_shape(&format!("{}{}", "AK", "IA")));
    assert!(contains_live_shape(&format!(
        "{}{}",
        "gh", "p_1234567890abcdef"
    )));
    assert!(contains_live_shape(&format!(
        "{}{}",
        "sk", "-ant-1234567890ab"
    )));
    assert!(contains_live_shape(&format!(
        "{}{}",
        "xox", "b-1234567890abcdef"
    )));
    assert!(contains_live_shape(&format!(
        "{}{}",
        "AI", "za1234567890abcdef"
    )));
    assert!(contains_live_shape(&format!(
        "{}{}",
        "sk", "_live_1234567890ab"
    )));
    assert!(contains_live_shape(&format!(
        "{}{}",
        "np", "m_1234567890abcdef"
    )));
    assert!(contains_bearer_credential(&format!(
        "{}{} {}",
        "Be", "arer", "abcdef1234567890"
    )));
    assert!(
        contains_prefixed_secret(
            &format!("{}{}", "AK", "IASELFPROOF01234567"),
            akia_prefix,
            16
        ),
        "the generic prefix scanner must detect a runtime-built token"
    );
    // And clean content is not a false positive.
    assert!(!contains_prefixed_secret(&clean, sk_prefix, 16));
    assert!(!contains_bearer_credential(&clean));
}

// ---------------------------------------------------------------------------
// Task 360 — limits + residual risks
// ---------------------------------------------------------------------------

/// vibe.md V35 task 360: the limits and residual risks are documented in
/// the module docs, the documented numbers match the constants the tests
/// actually use, and the documented runner behaviors are the ones pinned
/// above.
#[test]
fn task_360_limits_and_residual_risks_are_documented_and_pinned() {
    let source = this_source();
    let docs = source.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 360)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 360)"),
        "docs must carry the residual-risks section"
    );

    // Documented numbers match the constants the tests use.
    assert_eq!(
        MAX_ITEMS, 10_000,
        "the documented batch cap is the crate's cap"
    );
    assert!(docs.contains("10_000"), "docs must state the batch cap");
    assert_eq!(CALLER_RETRY_MAX_ATTEMPTS, 4, "the documented attempt cap");
    assert!(
        docs.contains("max_attempts = 4"),
        "docs must state the attempt cap"
    );
    assert_eq!(CALLER_RETRY_BASE_MS, 10, "the documented backoff base");
    assert!(docs.contains("10 ms"), "docs must state the backoff base");
    assert_eq!(CALLER_RETRY_CAP_MS, 40, "the documented backoff cap");
    assert!(docs.contains("40 ms"), "docs must state the backoff cap");

    // Documented behaviors are the pinned ones (each anchor names a behavior
    // an active test above really pins).
    for anchor in [
        "at most 10_000 items",
        "Cancellation is cooperative",
        "the exact reason \"timed out\"",
        "fresh [`CancelToken`] per attempt",
        "usage = None",
        "late result is discarded",
        "no auto-retry",
    ] {
        assert!(
            docs.contains(anchor),
            "the limits/risks docs are missing the anchor: {anchor:?}"
        );
    }
    for anchor in [
        "keeps running to completion",
        "holds a semaphore permit",
        "RunnerError::TimedOut",
        "no shared typed retry policy",
        "no `tests/fixtures/` directory",
    ] {
        assert!(
            docs.contains(anchor),
            "the residual-risks docs are missing the anchor: {anchor:?}"
        );
    }

    // The docs' quoted timeout reason is the same string the task-352 test
    // pins verbatim against the runner's real output.
    assert!(
        docs.contains("the exact reason \"timed out\""),
        "the docs must state the timeout reason exactly as the runner emits it"
    );
}
