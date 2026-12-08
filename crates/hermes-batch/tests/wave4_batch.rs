//! Integration tests for `hermes-batch` wave four (vibe.md V45, tasks 451
//! to 460): batch hardening round four over the crate's real public API,
//! namely `Batch`, `BatchError`, `MAX_ITEMS`, the `run_batch` runner with
//! `RunConfig` and `CancelToken`, and `Trajectory::redact_secrets`.
//!
//! House rules for this file:
//! Every test exercises the real crate API. Test doubles (`Recorder`,
//! `FnExecutor`, `Oblivious`, and the `paginate` helper) live here only,
//! never in `src`; nothing mocks the code under test.
//! Coverage is documented as prose, one "Task NNN" paragraph per task, and
//! the same prose style is used for the decision table and the limits
//! block; doc lists never use bullet items.
//! Scan needles and planted fixture secrets are assembled with `concat!`
//! and `format!` so this file never contains a needle verbatim, and every
//! scan honours a documented skip comment as the only permitted exception.
//!
//! Coverage (vibe.md V45, batch hardening 4):
//! Task 451 — mixed priorities and starvation-free drain: the runner is
//!   FIFO-only, so two priority classes are two `run_batch` calls that the
//!   caller orders; the test pins that the high class drains before the
//!   low one and that the second class still drains fully, no starvation.
//! Task 452 — pause and resume preserves position: run 1 stops after k
//!   completed items; run 2 passes that completed prefix as
//!   `resume_completed` and executes exactly the input-order suffix, in
//!   order, so every item keeps its position.
//! Task 453 — oversized items rejected typed: a batch over `MAX_ITEMS` is
//!   a typed `TooManyItems`; a single huge prompt is accepted because no
//!   per-item cap exists, which an ignored test documents as the missing
//!   piece.
//! Task 454 — deadline propagation to items: the runner enforces the
//!   budget and the per-item timeout itself and the executor never sees a
//!   deadline, so an item that ignores the cancel token is still marked
//!   Cancelled by budget expiry, or Failed as timed out by the per-item
//!   sweep, at the batch level.
//! Task 455 — result pagination with stable cursors: the results Vec is
//!   the full set and pagination is caller-side slicing with stable index
//!   cursors; the cursor is the item index and a re-slice returns the
//!   same page.
//! Task 456 — the batch-4 decision table as prose, pinned by one test.
//! Task 457 — a source scan proving no batch source imports the gateway
//!   server crate, neither in source nor in the manifest.
//! Task 458 — a no-mock audit of batch-4 source with skip comments.
//! Task 459 — a secret scan over batch-4 sources and fixtures with skip
//!   comments, plus a functional redaction check.
//! Task 460 — batch-4 limits and residual risks as prose, pinned where
//!   the surface allows.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use hermes_batch::trajectories::{
    ItemOutcome, Trajectory, TrajectoryEvent, TRAJECTORY_FORMAT_VERSION,
};
use hermes_batch::{
    run_batch, Batch, BatchError, BatchItem, CancelToken, ItemExecutor, ItemResult, JobId,
    JobState, RunConfig, RunnerError, Usage, MAX_ITEMS,
};

// ---------------------------------------------------------------------------
// Test doubles and helpers (this file only; production impls call the real
// agent, per the contract documented on `ItemExecutor` in runner.rs).
// ---------------------------------------------------------------------------

fn item(id: &str, prompt: &str) -> BatchItem {
    BatchItem {
        id: JobId::try_new(id).expect("valid job id"),
        prompt: prompt.to_string(),
    }
}

/// Executes every item, records the execution order, and reports fixed
/// usage. The double for the common "item simply succeeds" case.
struct Recorder {
    executed: Mutex<Vec<String>>,
    usage: Usage,
}

impl Recorder {
    fn new(usage: Usage) -> Self {
        Self {
            executed: Mutex::new(Vec::new()),
            usage,
        }
    }

    fn executed(&self) -> Vec<String> {
        self.executed.lock().unwrap().clone()
    }
}

impl ItemExecutor for Recorder {
    fn execute(
        &self,
        item: &BatchItem,
        _cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        self.executed.lock().unwrap().push(item.id.to_string());
        Ok(Some(self.usage))
    }
}

/// Closure-based double, mirroring the pattern the crate's own unit tests
/// use. Defined here so test doubles stay in the test file.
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

/// An executor that never polls `cancel` and overshoots any deadline: it
/// models a real executor that cannot observe the runner's deadlines, which
/// is the point of Task 454.
struct Oblivious {
    run_for: Duration,
}

impl ItemExecutor for Oblivious {
    fn execute(
        &self,
        _item: &BatchItem,
        cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        std::thread::sleep(self.run_for);
        let _ = cancel.is_cancelled(); // deliberately never polled before this
        Ok(Some(Usage {
            input_tokens: 7,
            output_tokens: 7,
        }))
    }
}

/// Caller-side pagination over the full results Vec (Task 455). `run_batch`
/// returns every result at once; paging is a slice taken by the caller, and
/// the cursor is the INDEX of the page's first item. Slicing is a pure
/// function of (cursor, size), so a re-slice with the same cursor returns
/// the same page: cursors are stable.
fn paginate(all: &[ItemResult], cursor: usize, size: usize) -> (Vec<ItemResult>, Option<usize>) {
    let start = cursor.min(all.len());
    let end = start.saturating_add(size).min(all.len());
    let page = all[start..end].to_vec();
    let next = if end < all.len() { Some(end) } else { None };
    (page, next)
}

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Every `.rs` file under `dir`, recursively, in sorted order.
fn rs_files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("readable directory {}: {e}", dir.display()))
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rs_files_under(&path, out);
        } else if path.extension().map(|x| x == "rs").unwrap_or(false) {
            out.push(path);
        }
    }
}

/// True when `line` contains `prefix` followed by at least `min_body`
/// alphanumeric (plus underscore and dash) characters: the shape of a real
/// credential body rather than a mention in prose.
fn line_has_key_body(line: &str, prefix: &str, min_body: usize) -> bool {
    let mut from = 0;
    while let Some(rel) = line[from..].find(prefix) {
        let start = from + rel + prefix.len();
        let body = line[start..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .count();
        if body >= min_body {
            return true;
        }
        from = start;
        if from >= line.len() {
            break;
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Task 451 — mixed priorities and starvation-free drain.
// ---------------------------------------------------------------------------

#[test]
fn task_451_mixed_priorities_as_caller_ordered_lanes_drain_fully() {
    // The runner is FIFO-only: `BatchItem` carries no priority and
    // `RunConfig` has no lane knob. Two priority classes are therefore TWO
    // `run_batch` calls, high lane first: the ordering is the caller's
    // policy, not a runner feature.
    let high_batch = Batch::from_items(
        (1..=3)
            .map(|i| item(&format!("high{i}"), "urgent"))
            .collect(),
    )
    .unwrap();
    let low_batch = Batch::from_items(
        (1..=4)
            .map(|i| item(&format!("low{i}"), "background"))
            .collect(),
    )
    .unwrap();
    let recorder = Recorder::new(Usage {
        input_tokens: 2,
        output_tokens: 3,
    });

    let high_report = run_batch(
        &high_batch,
        &recorder,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    let low_report = run_batch(
        &low_batch,
        &recorder,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );

    // One shared execution log across both calls: every high item runs
    // before any low item, FIFO within each lane.
    let expected: Vec<String> = high_batch
        .items()
        .iter()
        .chain(low_batch.items().iter())
        .map(|i| i.id.to_string())
        .collect();
    let executed = recorder.executed();
    assert_eq!(
        executed, expected,
        "caller-ordered lanes: the high class fully before the low class, FIFO within each"
    );

    // Starvation-free drain: the second class still runs to completion,
    // with real usage recorded, not merely marked.
    assert!(
        high_report
            .results
            .iter()
            .all(|r| r.state == JobState::Done),
        "the high class must drain"
    );
    assert!(
        low_report.results.iter().all(|r| r.state == JobState::Done),
        "the second class must still drain fully: no starvation"
    );
    assert!(!low_report.cancelled && !low_report.budget_exhausted && low_report.fatal.is_none());
    assert_eq!(
        low_report.results[0].usage,
        Some(Usage {
            input_tokens: 2,
            output_tokens: 3,
        })
    );
}

// ---------------------------------------------------------------------------
// Task 452 — pause and resume preserves position.
// ---------------------------------------------------------------------------

#[test]
fn task_452_pause_then_resume_preserves_position() {
    const K: usize = 3;
    let batch =
        Batch::from_items((0..6).map(|i| item(&format!("pos{i}"), "work")).collect()).unwrap();
    let prefix: Vec<String> = batch.items()[..K]
        .iter()
        .map(|i| i.id.to_string())
        .collect();

    // Run 1 pauses after K completions: the progress callback cancels the
    // run at the K-th resolution. The runner is FIFO, so the completed
    // prefix is exactly the first K items in input order. Items at or past
    // the pause point park until the cancellation lands, so the boundary
    // item can have started but can never have completed. The log is shared
    // with the executor through an Arc so the test can read it afterwards.
    let run1_log = Arc::new(Mutex::new(Vec::new()));
    let park_after = prefix.clone();
    let log_for_executor = run1_log.clone();
    let pausing = FnExecutor(move |item: &BatchItem, cancel: &CancelToken| {
        let id = item.id.to_string();
        log_for_executor.lock().unwrap().push(id.clone());
        if park_after.contains(&id) {
            return Ok(Some(Usage {
                input_tokens: 1,
                output_tokens: 1,
            }));
        }
        let give_up = Instant::now() + Duration::from_secs(2);
        while !cancel.is_cancelled() && Instant::now() < give_up {
            std::thread::sleep(Duration::from_millis(2));
        }
        Err(RunnerError::Failed {
            id,
            message: "saw cancel".into(),
        })
    });
    let cancel = CancelToken::new();
    let arm = cancel.clone();
    let report1 = run_batch(
        &batch,
        &pausing,
        &RunConfig::default(),
        &cancel,
        &[],
        Some(
            &(move |resolved, _total: usize| {
                if resolved == K {
                    arm.cancel();
                }
            }),
        ),
    );

    let executed1 = run1_log.lock().unwrap().clone();
    assert!(
        executed1.starts_with(&prefix),
        "run 1 must complete the first K items in input order, got {executed1:?}"
    );
    assert!(
        executed1.len() <= K + 1,
        "at most the boundary item may have started before the pause landed, got {executed1:?}"
    );
    assert!(
        report1.results[..K]
            .iter()
            .all(|r| r.state == JobState::Done),
        "the completed prefix must be Done"
    );
    assert!(
        report1.results[K..]
            .iter()
            .all(|r| matches!(r.state, JobState::Queued | JobState::Cancelled)),
        "nothing past the pause point may be Done, got {:?}",
        report1.results
    );

    // Run 2 resumes with the completed prefix passed as resume_completed:
    // the prefix is marked Done without executing, and the remainder runs
    // IN ORDER, so the pause preserved every item's position and the
    // executed order is the input-order suffix.
    let resume: Vec<JobId> = batch.items()[..K].iter().map(|i| i.id.clone()).collect();
    let run2 = Recorder::new(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });
    let report2 = run_batch(
        &batch,
        &run2,
        &RunConfig::default(),
        &CancelToken::new(),
        &resume,
        None,
    );

    let suffix: Vec<String> = batch.items()[K..]
        .iter()
        .map(|i| i.id.to_string())
        .collect();
    assert_eq!(
        run2.executed(),
        suffix,
        "resume must execute exactly the input-order suffix, in order"
    );
    assert!(
        report2.results.iter().all(|r| r.state == JobState::Done),
        "after the resumed run every position is Done"
    );
    assert_eq!(
        report2.results[0].usage, None,
        "resumed items are marked Done without executing"
    );
    assert_eq!(
        report2.results[K].usage,
        Some(Usage {
            input_tokens: 1,
            output_tokens: 1,
        }),
        "the first executed position is the item right after the pause point"
    );
}

// ---------------------------------------------------------------------------
// Task 453 — oversized items rejected typed.
// ---------------------------------------------------------------------------

#[test]
fn task_453_batch_over_max_items_rejected_typed() {
    let over: Vec<BatchItem> = (0..=MAX_ITEMS)
        .map(|i| item(&format!("o{i}"), "p"))
        .collect();
    match Batch::from_items(over) {
        Err(BatchError::TooManyItems { max, got }) => {
            assert_eq!(max, MAX_ITEMS, "the typed error carries the cap");
            assert_eq!(
                got,
                MAX_ITEMS + 1,
                "the typed error carries the actual count"
            );
        }
        other => panic!("expected TooManyItems, got {other:?}"),
    }
}

#[test]
fn task_453_huge_prompt_item_is_valid_no_per_item_cap() {
    // The cap is batch-level only: one item with a multi-megabyte prompt
    // validates, and the runner accepts it end to end. This is the
    // documented gap; the ignored test below tracks the missing piece.
    let prompt = "x".repeat(2 * 1024 * 1024);
    let batch = Batch::from_items(vec![item("huge", &prompt)]).unwrap();
    assert_eq!(batch.items()[0].prompt.len(), prompt.len());

    let recorder = Recorder::new(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });
    let report = run_batch(
        &batch,
        &recorder,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(report.results[0].state, JobState::Done);
}

/// Task 453 — the missing per-item size limit.
///
/// What must be built: a per-item prompt cap (a `MAX_ITEM_PROMPT_BYTES`
/// style constant enforced at validation time in `Batch::from_items` and
/// the JSONL loaders) with a typed `BatchError` variant, so a single
/// multi-megabyte prompt cannot reach an executor. Today `Batch` caps only
/// the item count (`MAX_ITEMS`); the passing test above documents that a
/// huge prompt is accepted. Once the cap exists this test can be unignored
/// without edits: it pins rejection over the cap and acceptance under it.
#[test]
#[ignore = "missing infrastructure: no per-item prompt size limit exists (Task 453); build a typed cap in Batch, then unignore"]
fn task_453_ignored_per_item_size_limit_is_missing() {
    const PROPOSED_MAX_PROMPT_BYTES: usize = 512 * 1024;

    let over = "x".repeat(PROPOSED_MAX_PROMPT_BYTES + 1);
    let rejected = Batch::from_items(vec![item("over", &over)]);
    assert!(
        matches!(
            rejected,
            Err(BatchError::TooManyItems { .. } | BatchError::InvalidInput { .. })
        ),
        "the per-item cap must reject an oversized item with a typed error"
    );

    let under = "x".repeat(PROPOSED_MAX_PROMPT_BYTES);
    let accepted = Batch::from_items(vec![item("under", &under)]);
    assert!(
        accepted.is_ok(),
        "an item just under the cap must still be accepted"
    );
}

// ---------------------------------------------------------------------------
// Task 454 — deadline propagation to items.
// ---------------------------------------------------------------------------

#[test]
fn task_454_budget_expiry_cancels_items_that_ignore_the_deadline() {
    // The executor API has no deadline parameter: run_batch enforces the
    // budget itself. The only executor-visible surface is the CancelToken,
    // and the runner flips it at budget expiry, so an executor that never
    // polls it still ends up Cancelled at the batch level, and its late
    // result is discarded.
    let batch = Batch::from_items(vec![
        item("slow", "ignores every deadline"),
        item("next", "never starts"),
    ])
    .unwrap();
    let cancel = CancelToken::new();
    let config = RunConfig {
        budget: Some(Duration::from_millis(50)),
        ..Default::default()
    };

    let report = run_batch(
        &batch,
        &Oblivious {
            run_for: Duration::from_millis(150),
        },
        &config,
        &cancel,
        &[],
        None,
    );

    assert!(report.budget_exhausted, "the runner must report the expiry");
    assert!(
        cancel.is_cancelled(),
        "the runner must flip the shared token at budget expiry: that is the deadline's only path to the executor"
    );
    assert_eq!(
        report.results[0].state, JobState::Cancelled,
        "the in-flight item is cancelled at the batch level even though its executor never saw the deadline"
    );
    assert_eq!(
        report.results[0].usage, None,
        "the late result of an abandoned item is discarded"
    );
    assert!(
        matches!(
            report.results[1].state,
            JobState::Queued | JobState::Cancelled
        ),
        "the second item never completes"
    );
    assert!(
        !report.cancelled,
        "the caller did not cancel; the budget did"
    );
}

#[test]
fn task_454_per_item_timeout_enforced_by_runner_alone() {
    // Same story for the per-item deadline: the executor never sees it; the
    // runner's sweep marks the expired item Failed with the timed-out
    // reason and discards the late result. Unlike the budget path, a
    // per-item timeout does not flip the cancel token.
    let batch = Batch::from_items(vec![item("slow", "ignores every deadline")]).unwrap();
    let cancel = CancelToken::new();
    let config = RunConfig {
        item_timeout: Some(Duration::from_millis(50)),
        ..Default::default()
    };

    let report = run_batch(
        &batch,
        &Oblivious {
            run_for: Duration::from_millis(150),
        },
        &config,
        &cancel,
        &[],
        None,
    );

    assert_eq!(report.results[0].state, JobState::Failed);
    assert_eq!(report.results[0].error.as_deref(), Some("timed out"));
    assert_eq!(
        report.results[0].usage, None,
        "the late result of the timed-out item is discarded"
    );
    assert!(
        !cancel.is_cancelled(),
        "a per-item timeout is not a run-wide cancellation"
    );
    assert!(!report.cancelled && !report.budget_exhausted && report.fatal.is_none());
}

#[test]
fn task_454_late_result_after_deadline_is_failed() {
    // A zero-length deadline is expired at dispatch. Hold the coordinator in
    // the progress callback of the first result until the second executor has
    // returned, so the coordinator resumes with a queued result whose deadline
    // is already past and no sweep has claimed the item yet. Handshakes are
    // atomic flags with bounded waits; no outcome depends on a timing window.
    let entered = Arc::new(AtomicBool::new(false));
    let returned = Arc::new(AtomicBool::new(false));
    let release = Arc::new((Mutex::new(false), Condvar::new()));

    let entered_executor = entered.clone();
    let returned_helper = returned.clone();
    let release_callback = release.clone();
    let entered_callback = entered.clone();
    let release_helper = release.clone();

    let batch = Batch::from_items(vec![
        item("early", "first result"),
        item("late", "result queued after its deadline"),
    ])
    .unwrap();

    let helper = std::thread::spawn(move || {
        let cap = Instant::now() + Duration::from_secs(5);
        while !returned_helper.load(Ordering::SeqCst) {
            assert!(Instant::now() < cap, "late executor never returned");
            std::thread::yield_now();
        }
        // Let the worker finish enqueueing its result before the coordinator
        // can resume; yields only, no deadline-to-result timing window.
        for _ in 0..64 {
            std::thread::yield_now();
        }
        let (lock, cv) = &*release_helper;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    });

    let report = run_batch(
        &batch,
        &FnExecutor(move |item, _| {
            if item.id.as_str() == "late" {
                let cap = Instant::now() + Duration::from_secs(5);
                while !entered_executor.load(Ordering::SeqCst) {
                    assert!(
                        Instant::now() < cap,
                        "coordinator never entered the callback"
                    );
                    std::thread::yield_now();
                }
                returned.store(true, Ordering::SeqCst);
            }
            Ok(Some(Usage {
                input_tokens: 1,
                output_tokens: 1,
            }))
        }),
        &RunConfig {
            parallelism: 1,
            item_timeout: Some(Duration::ZERO),
            ..Default::default()
        },
        &CancelToken::new(),
        &[],
        Some(&move |_resolved, _total| {
            if !entered_callback.swap(true, Ordering::SeqCst) {
                let (lock, cv) = &*release_callback;
                let mut released = lock.lock().unwrap();
                let cap = Instant::now() + Duration::from_secs(5);
                while !*released {
                    assert!(Instant::now() < cap, "the callback was never released");
                    let (next, _) = cv
                        .wait_timeout(released, Duration::from_millis(10))
                        .unwrap();
                    released = next;
                }
            }
        }),
    );
    helper.join().unwrap();

    assert_eq!(report.results[1].state, JobState::Failed);
    assert_eq!(report.results[1].error.as_deref(), Some("timed out"));
    assert_eq!(
        report.results[1].usage, None,
        "a result queued after the deadline must not be accepted"
    );
    assert!(!report.cancelled && !report.budget_exhausted && report.fatal.is_none());
}

// ---------------------------------------------------------------------------
// Task 455 — result pagination with stable cursors.
// ---------------------------------------------------------------------------

#[test]
fn task_455_result_pagination_with_stable_index_cursors() {
    // Seven items, one failing in the middle, so pages carry mixed states.
    let batch =
        Batch::from_items((0..7).map(|i| item(&format!("pg{i}"), "work")).collect()).unwrap();
    let mixed = FnExecutor(|item: &BatchItem, _cancel: &CancelToken| {
        if item.id.as_str() == "pg3" {
            Err(RunnerError::Failed {
                id: item.id.to_string(),
                message: "boom".into(),
            })
        } else {
            Ok(Some(Usage {
                input_tokens: 1,
                output_tokens: 1,
            }))
        }
    });
    let report = run_batch(
        &batch,
        &mixed,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(report.results[3].state, JobState::Failed);

    // The results Vec is the full set; pagination slices it.
    let all = report.results.clone();
    assert_eq!(all.len(), 7);

    let mut cursor = Some(0usize);
    let mut seen: Vec<ItemResult> = Vec::new();
    let mut cursors_used: Vec<usize> = Vec::new();
    while let Some(c) = cursor {
        cursors_used.push(c);
        let (page, next) = paginate(&all, c, 3);
        // Stability: an independent re-slice with the same cursor and size
        // returns the same page and the same next cursor.
        let (repage, next_again) = paginate(&all, c, 3);
        assert_eq!(
            page, repage,
            "a re-slice with the same cursor must give the same page"
        );
        assert_eq!(next, next_again);
        // Each page is exactly the corresponding slice of the full set.
        assert_eq!(page.as_slice(), &all[c..c + page.len()]);
        seen.extend(page);
        cursor = next;
    }

    assert_eq!(cursors_used, vec![0, 3, 6], "the cursor is the item index");
    assert!(cursor.is_none(), "the walk ends after the last page");
    assert_eq!(
        seen, all,
        "concatenated pages reproduce the full result set in order"
    );

    // A page larger than the remainder clamps to the tail.
    let (tail, tail_next) = paginate(&all, 5, 10);
    assert_eq!(tail.as_slice(), &all[5..]);
    assert_eq!(tail_next, None);
}

// ---------------------------------------------------------------------------
// Task 456 — the batch-4 decision table, snapshotted as prose and pinned by
// the test below. Each entry names the task that decided it.
//
// Task 451 — priorities are caller-ordered run_batch calls, not a runner
//   feature. The runner stays strictly FIFO over one batch; the second
//   class always drains, which is where starvation-freedom comes from.
// Task 452 — pause and resume are prefix-based. A run paused after k
//   completions resumes by passing the first k ids as resume_completed;
//   the resumed run executes exactly the input-order suffix, in order.
// Task 453 — the size cap is batch-level only. More than MAX_ITEMS is a
//   typed TooManyItems; a single huge prompt is accepted, and the missing
//   per-item cap is tracked by the ignored test in Task 453.
// Task 454 — deadlines are enforced by the runner and never handed to the
//   executor. Budget expiry flips the shared CancelToken and marks
//   in-flight items Cancelled; a per-item timeout marks the item Failed
//   with a timed-out reason and does not flip the token.
// Task 455 — pagination is caller-side slicing of the full results Vec.
//   The cursor is the item index; a re-slice with the same cursor returns
//   the same page.
// ---------------------------------------------------------------------------

#[test]
fn task_456_batch4_decision_table_pinned() {
    // Task 451 row, FIFO base: input order is execution order.
    let fifo = Batch::from_items(vec![item("f1", "p"), item("f2", "p")]).unwrap();
    let recorder = Recorder::new(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });
    let fifo_report = run_batch(
        &fifo,
        &recorder,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(
        recorder.executed(),
        vec!["f1".to_string(), "f2".to_string()]
    );

    // Task 452 row: a resumed prefix is marked Done without executing, and
    // the suffix runs in order.
    let three = Batch::from_items(vec![item("d1", "p"), item("d2", "p"), item("d3", "p")]).unwrap();
    let resume = vec![three.items()[0].id.clone()];
    let resumed = Recorder::new(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });
    let resumed_report = run_batch(
        &three,
        &resumed,
        &RunConfig::default(),
        &CancelToken::new(),
        &resume,
        None,
    );
    assert_eq!(resumed.executed(), vec!["d2".to_string(), "d3".to_string()]);
    assert_eq!(resumed_report.results[0].usage, None);
    assert_eq!(resumed_report.results[1].state, JobState::Done);

    // Task 453 row: the cap is batch-level and typed.
    let over: Vec<BatchItem> = (0..=MAX_ITEMS)
        .map(|i| item(&format!("o{i}"), "p"))
        .collect();
    assert!(matches!(
        Batch::from_items(over),
        Err(BatchError::TooManyItems { .. })
    ));

    // Task 454 row: budget expiry is runner-internal; the in-flight item
    // ends Cancelled and the shared token is flipped.
    let single = Batch::from_items(vec![item("s1", "p")]).unwrap();
    let cancel = CancelToken::new();
    let config = RunConfig {
        budget: Some(Duration::from_millis(30)),
        ..Default::default()
    };
    let budget_report = run_batch(
        &single,
        &Oblivious {
            run_for: Duration::from_millis(80),
        },
        &config,
        &cancel,
        &[],
        None,
    );
    assert!(budget_report.budget_exhausted);
    assert_eq!(budget_report.results[0].state, JobState::Cancelled);
    assert!(cancel.is_cancelled());

    // Task 455 row: the cursor is the item index; a re-slice is stable.
    let (page, next) = paginate(&fifo_report.results, 1, 1);
    assert_eq!(page[0].id.as_str(), "f2");
    assert_eq!(next, None);
    let (again, next_again) = paginate(&fifo_report.results, 1, 1);
    assert_eq!(page, again);
    assert_eq!(next, next_again);
}

// ---------------------------------------------------------------------------
// Task 457 — verify no batch code imports the gateway server crate.
// ---------------------------------------------------------------------------

#[test]
fn task_457_no_gateway_imports_in_batch_source() {
    // Static scan of the batch crate: no source file may import the
    // workspace gateway server crate, by crate path, module path, or
    // re-export, and the manifest must not depend on it. The needles are
    // assembled with concat! so this test file never contains one verbatim.
    let mut files = Vec::new();
    rs_files_under(&crate_dir().join("src"), &mut files);
    for name in ["lib.rs", "runner.rs", "trajectories.rs"] {
        assert!(
            files.iter().any(|f| f.to_string_lossy().ends_with(name)),
            "scan guard: {name} must be present so the scan cannot pass vacuously"
        );
    }

    let dep_name = concat!("hermes", "-gateway");
    let lib_path = concat!("hermes", "_gateway");
    let mod_path = concat!("gateway", "::");
    let use_stmt = concat!("use ", "gateway");
    let extern_stmt = concat!("extern crate ", "gateway");

    for file in &files {
        let text = std::fs::read_to_string(file).expect("readable source file");
        for (n, line) in text.lines().enumerate() {
            for needle in [lib_path, mod_path, use_stmt, extern_stmt] {
                assert!(
                    !line.contains(needle),
                    "gateway import in batch source at {}:{}: {}",
                    file.display(),
                    n + 1,
                    line.trim()
                );
            }
        }
    }

    let manifest = std::fs::read_to_string(crate_dir().join("Cargo.toml")).expect("manifest");
    assert!(
        !manifest.contains(dep_name),
        "the batch manifest must not depend on the gateway server crate"
    );
}

// ---------------------------------------------------------------------------
// Task 458 — no-mock audit for batch-4 code, with skip comments.
// ---------------------------------------------------------------------------

#[test]
fn task_458_no_mock_audit_with_skip_comments() {
    // Audit of the batch-4 production source: no mock markers. A marker is
    // allowed only when its line carries the audit's allow marker, which is
    // the skip-comment mechanism; today the audit expects none. Test
    // doubles are a test concern and live in test files only, so only src
    // is audited here.
    let mut files = Vec::new();
    rs_files_under(&crate_dir().join("src"), &mut files);
    assert!(
        !files.is_empty(),
        "scan guard: the source directory must not be empty"
    );

    let marker = concat!("mo", "ck");
    let skip = concat!("no-mo", "ck: allow");
    for file in &files {
        let text = std::fs::read_to_string(file).expect("readable source file");
        for (n, line) in text.lines().enumerate() {
            if line.to_ascii_lowercase().contains(marker) {
                assert!(
                    line.contains(skip),
                    "unaudited mock marker at {}:{}: {}",
                    file.display(),
                    n + 1,
                    line.trim()
                );
            }
        }
    }

    // Policy pin: the crate's only ItemExecutor impl is the cfg(test) double
    // in runner.rs. A production impl added to src must update this audit
    // and justify itself, so the count is pinned at exactly one. The scan is
    // line-oriented and cannot see an impl hidden after the test module; a
    // new impl anywhere still changes the count, which forces the review.
    let runner = std::fs::read_to_string(crate_dir().join("src").join("runner.rs"))
        .expect("runner.rs must exist");
    let gate = runner
        .find("#[cfg(test)]")
        .expect("the test gate must exist in runner.rs");
    let impls: Vec<usize> = runner
        .match_indices("ItemExecutor for")
        .map(|(pos, _)| pos)
        .collect();
    assert_eq!(
        impls.len(),
        1,
        "exactly one executor impl is expected; update the no-mock audit when this surface changes"
    );
    assert!(
        impls[0] > gate,
        "the executor impl must sit behind the cfg(test) gate: no production mocks"
    );
}

// ---------------------------------------------------------------------------
// Task 459 — secret scan for batch-4 fixtures, with skip comments.
// ---------------------------------------------------------------------------

#[test]
fn task_459_secret_scan_over_batch4_sources_and_fixtures() {
    // Static scan: every Rust file in the crate (src and tests, this file
    // included) is checked for secret-shaped needles. A hit is allowed only
    // on a line carrying the scan's allow marker, which is how the planted
    // fake secret in trajectories.rs's own tests is documented. The needles
    // are assembled with concat! so this file contains none verbatim.
    let mut files = Vec::new();
    rs_files_under(&crate_dir().join("src"), &mut files);
    rs_files_under(&crate_dir().join("tests"), &mut files);
    let names: Vec<String> = files
        .iter()
        .map(|f| f.to_string_lossy().to_string())
        .collect();
    assert!(
        names.iter().any(|f| f.ends_with("runner.rs")),
        "scan guard: the crate sources must be covered"
    );
    assert!(
        names.iter().any(|f| f.ends_with("wave4_batch.rs")),
        "scan guard: this file must be covered too; its needles are assembled so it is clean"
    );

    let sk = concat!("sk", "-");
    let aws = concat!("AK", "IA");
    let github = concat!("gh", "p_");
    let slack_bot = concat!("xo", "xb-");
    let slack_user = concat!("xo", "xp-");
    let bearer = concat!("Bearer", " ");
    let pem_header = concat!("-----", "BEGIN");
    let pem_key = concat!("PRIVATE ", "KEY");
    let with_body: [(&str, usize); 6] = [
        (sk, 16),
        (aws, 16),
        (github, 30),
        (slack_bot, 10),
        (slack_user, 10),
        (bearer, 16),
    ];
    let skip = concat!("secret-sc", "an: allow");

    let mut hits = 0;
    for file in &files {
        let text = std::fs::read_to_string(file).expect("readable source file");
        for (n, line) in text.lines().enumerate() {
            // A real PEM block header names its key type; the scanner
            // implementations' own find-lines do not, so the pair is
            // required to keep this audit off tooling lines.
            let mut hit = line.contains(pem_header) && line.contains(pem_key);
            for (needle, min_body) in with_body {
                hit = hit || line_has_key_body(line, needle, min_body);
            }
            if hit {
                hits += 1;
                assert!(
                    line.contains(skip),
                    "undocumented secret-shaped hit at {}:{}: {}",
                    file.display(),
                    n + 1,
                    line.trim()
                );
            }
        }
    }
    assert!(
        hits > 0,
        "the skip-comment path must be live: the crate's one planted fake secret is the known documented hit"
    );
}

#[test]
fn task_459_planted_secrets_are_scrubbed_by_redaction() {
    // Functional complement to the static scan: the batch fixture path
    // scrubs what it plants. The fake secrets are assembled with concat!
    // and format! so this file contains no verbatim secret-shaped needle.
    let sk_key = format!("{}{}", concat!("sk", "-"), "abcdefghij1234567890");
    let bearer_token = format!("{}{}", concat!("Bearer", " "), "tok1234567890abcdef");
    let key_name = concat!("api_", "key");

    let mut trajectory = Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: "traj-459".into(),
        prompt: format!(
            "call upstream with {} and {}={} now",
            bearer_token, key_name, sk_key
        ),
        events: vec![TrajectoryEvent::ToolCall {
            name: "http".into(),
            args_json: format!("{{\"{key_name}\":\"{sk_key}\"}}"),
        }],
        outcome: ItemOutcome::Done,
        usage: None,
    };

    let redactions = trajectory.redact_secrets();
    assert!(
        redactions >= 3,
        "each planted secret must be counted, got {redactions}"
    );

    let dump = trajectory.to_json();
    assert!(!dump.contains(&sk_key), "the long key body leaked");
    assert!(
        !dump.contains("tok1234567890abcdef"),
        "the bearer token leaked"
    );
    assert!(
        dump.contains("[REDACTED]"),
        "redaction must leave its marker"
    );
    assert_eq!(
        trajectory.format_version, TRAJECTORY_FORMAT_VERSION,
        "redaction must not touch the format version"
    );
}

// ---------------------------------------------------------------------------
// Task 460 — batch-4 limits and residual risks, as prose.
//
// Limits, each pinned by a test in this file where the surface allows:
// Task 451 — priority is caller-ordered and lane-shaped: the runner has no
//   priority field, classes cannot interleave inside one run, and a class
//   larger than one run_batch call cannot preempt another mid-run.
// Task 452 — resume is prefix-based and trust-based: a pause mid-item
//   abandons that item, so the boundary item is re-run from scratch on
//   resume; nothing completed is ever re-executed.
// Task 453 — the only size limit is the batch-level item count
//   (MAX_ITEMS); a single item may be arbitrarily large, which the ignored
//   test in Task 453 tracks as missing infrastructure.
// Task 454 — deadlines are runner-internal: an executor that never polls
//   the token still delays run_batch's return until it comes back (the
//   recorded state is already terminal and the late result is discarded,
//   but the wall clock waits).
// Task 455 — pagination is caller-side index slicing: cursors are plain
//   item indexes and are only stable for an immutable results Vec.
//
// Residual risks:
// run_batch waits for in-flight executors to return even after marking
//   them Cancelled or Failed; a stuck executor stretches the run's wall
//   clock, bounded only by the per-item timeout when one is configured.
// resume_completed trusts the caller: an id is marked Done without any
//   check against the earlier run's records, so a wrong id silently skips
//   real work.
// The budget and per-item deadline sweeps tick with the coordinator's poll
//   interval (about 100 ms), so enforcement granularity is coarse.
// The scans in Tasks 457 to 459 are line-oriented string matching: a
//   needle split across lines or assembled dynamically at run time evades
//   them, and the mock audit pins only the executor impls it can count.
// There is no per-item size cap (the ignored test in Task 453 tracks it).
// ---------------------------------------------------------------------------

#[test]
fn task_460_documented_limits_are_pinned() {
    // The batch-level cap exists and equals the documented constant...
    assert_eq!(MAX_ITEMS, 10_000);
    // ...and there is no per-item cap: a one-megabyte prompt validates.
    // This is the documented gap tracked by the ignored test in Task 453.
    let prompt = "y".repeat(1024 * 1024);
    let batch = Batch::from_items(vec![item("big", &prompt)]).unwrap();
    assert_eq!(batch.len(), 1);
    assert_eq!(batch.items()[0].prompt.len(), 1024 * 1024);
}
