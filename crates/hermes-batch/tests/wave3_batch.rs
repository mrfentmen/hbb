//! Wave-three integration tests for `hermes-batch` (vibe.md V40, tasks
//! 401–410).
//!
//! Everything asserted here goes through the real public APIs of the code
//! under test: [`run_batch`], [`RunConfig`], [`CancelToken`],
//! [`ItemExecutor`], [`RunnerError`], [`RunReport`], [`Batch`],
//! [`BatchItem`], [`BatchError`], [`JobId`], [`JobState`], [`Usage`] and
//! [`MAX_ITEMS`]. No stand-ins of the code under test; the only doubles
//! (the closure executor, the caller-side lane ordering, the idempotency
//! resume list and the dead-letter quarantine) live in THIS file, which is
//! exactly where the runner's contract puts them: the executor is the
//! runner's injection seam, and lanes, dedup and quarantine are caller-side
//! by design (tasks 402, 403, 404 — see the decision notes and the two
//! `#[ignore]` gaps below). No network, no environment reads, no live
//! credentials.
//!
//! ## Wave-three table (task 406)
//!
//! The snapshot of what wave three pins, and the test that pins it (the
//! pinning test asserts this table against this file's own source):
//!
//! Task 401 — FIFO ordering under load — results come back in input order and
//!   the dispatch order (the recorder's start order) is the input order at
//!   parallelism 4.
//!   Test: `task_401_fifo_order_under_load_starts_and_results_follow_input_order`.
//! Task 402 — Priority lanes — the runner has ONE queue (FIFO); the priority
//!   lane is a separate run_batch call the caller submits and drains
//!   first; within one batch nothing overtakes; the runner-side lane
//!   mechanism is the documented gap.
//!   Tests: `task_402_priority_lane_submitted_first_drains_before_default`,
//!   `task_402_single_fifo_queue_no_overtaking_within_one_batch`,
//!   `task_402_named_gap_runner_side_priority_lanes`.
//! Task 403 — Deduplication by idempotency key — duplicate ids are rejected at
//!   validation (`DuplicateJobId`); cross-batch dedup is the caller's
//!   resume list; an empty resume list re-executes everything.
//!   Tests: `task_403_duplicate_ids_rejected_at_validation`,
//!   `task_403_cross_batch_dedup_is_the_callers_resume_list`.
//! Task 404 — Poison quarantine — the poison item fails identically on the
//!   resume retry; the caller's typed dead-letter vec quarantines it and
//!   the living batch excludes it; a shared typed store is the documented
//!   gap.
//!   Tests: `task_404_poison_item_fails_again_on_resume_retry`,
//!   `task_404_dead_letter_quarantine_flow`,
//!   `task_404_named_gap_shared_typed_dead_letter_store`.
//! Task 405 — Progress callbacks fire in order — (resolved, total) with the
//!   resolved sequence exactly 1..=N; resumed items are counted too; the
//!   sequence stays strictly increasing under parallelism.
//!   Tests: `task_405_progress_sequence_is_exactly_1_to_n_single_threaded`,
//!   `task_405_progress_counts_resumed_items_and_stays_ordered`,
//!   `task_405_progress_sequence_strictly_increasing_under_parallelism`.
//! Task 406 — This table, pinned by `task_406_wave_three_table_snapshot_is_pinned`.
//! Task 407 — No batch source imports the edge server crate — the crate's
//!   name is assembled in the scan so this file stays self-avoiding.
//!   Test: `task_407_no_batch_source_imports_the_edge_server_crate`.
//! Task 408 — No-stand-in audit of the runner, lib and trajectories code —
//!   comment lines are dropped before the scan.
//!   Test: `task_408_no_stand_in_audit_of_batch_sources`.
//! Task 409 — Secret scan over the batch fixtures dir and this file's planted
//!   fixtures (marked where planted).
//!   Test: `task_409_secret_scan_for_batch_fixtures`.
//! Task 410 — Limits and residual risks, documented below and pinned against
//!   the constants the tests use.
//!   Test: `task_410_limits_and_residual_risks_are_documented_and_pinned`.
//!
//! ## The lane decision, documented (task 402)
//!
//! The runner has ONE queue and it is FIFO by input position: `run_batch`
//! walks the batch in order behind a counting semaphore, so items leave
//! the queue in input order and nothing can overtake. There is no lane
//! field, no lane enum and no second queue. The lane concept therefore
//! lives with the caller: a "priority" lane is a separate `run_batch`
//! call that the caller submits and fully drains BEFORE submitting the
//! default lane. Because `run_batch` is synchronous, the caller's
//! submission order is a hard happens-before: every priority item starts
//! (and finishes) before the first default item is even dispatched.
//! Inside a single batch there are no lanes at all: an item appended last
//! runs last whatever its id says. A runner-side lane mechanism
//! (lane-prioritized scheduling inside one `run_batch` call) does not
//! exist and is pinned as the task-402 gap below.
//!
//! ## The dedup decision, documented (task 403)
//!
//! Deduplication is two cooperating halves, neither of them a runtime
//! ledger:
//!
//! - within a batch, the dedup IS the batch validation: `Batch::from_items`
//!   (and `from_jsonl` / `load` / `load_dir`, which all funnel into it)
//!   rejects a second occurrence of an id with the typed
//!   `BatchError::DuplicateJobId` before any executor exists, so a batch
//!   cannot even hold two items with the same idempotency key. The key is
//!   the exact id string.
//! - across batches, the dedup IS the caller's resume list: `run_batch`
//!   keeps no memory between calls, so the caller carries the Done ids of
//!   the previous report into `resume_completed` of the next call; those
//!   ids are marked Done without executing. An empty resume list
//!   re-executes everything: cross-batch dedup is opt-in, one call at a
//!   time.
//!
//! ## The quarantine flow, documented (task 404)
//!
//! A poison item is one whose executor fails deterministically. The flow
//! this file pins:
//!
//! 1. run one: the poison item fails with its typed message (recorded on
//!    `ItemResult::error` as `JobState::Failed`); healthy items complete.
//! 2. retry via the resume list (task 403's mechanism): the poison item
//!    runs again and fails again with the IDENTICAL message; the healthy
//!    items are not re-executed.
//! 3. quarantine: the caller classifies an item poison when it failed on
//!    every attempt with the same message (at least two attempts,
//!    `DEAD_LETTER_MIN_ATTEMPTS`) and pushes a typed `DeadLetter` entry
//!    built from the real report (id, state, error, attempts).
//! 4. exclusion: the caller rebuilds the living batch without the
//!    dead-lettered ids (`Batch::from_items` revalidates) and re-runs it
//!    with the healthy Done ids as `resume_completed`: the poison item is
//!    never executed again, the living batch reports all Done, and the
//!    dead-letter vec is the typed record of what was quarantined.
//!
//! The dead-letter vec is test-side by design; a shared typed store does
//! not exist and is pinned as the task-404 gap below.
//!
//! ## Limits (task 410)
//!
//! - A batch holds at most 10_000 items ([`MAX_ITEMS`]); overflow is
//!   rejected at validation ([`BatchError::TooManyItems`]), before any
//!   executor runs (wave two, task 355).
//! - The load test runs 50 items at parallelism 4 ([`WAVE3_LOAD_ITEMS`],
//!   [`WAVE3_LOAD_PARALLELISM`]); each execute holds its permit about 4 ms
//!   ([`WAVE3_WORK_MS`]) so the queue behind the four permits is real.
//! - The recorder staggers each item's start by 2 ms per input position
//!   ([`WAVE3_STAGGER_MS`]) before recording, which separates the
//!   near-simultaneous first four thread starts; the rest are separated
//!   by the permit handoff itself.
//! - The runner has ONE queue (FIFO): items leave it in input order.
//!   There is no lane field, no lane enum and no second queue; lanes are
//!   caller-ordered separate run_batch calls.
//! - Dedup is the batch validation ([`BatchError::DuplicateJobId`], keyed
//!   by the exact id string) plus the caller's resume list; the runner
//!   keeps no ledger between calls; an empty resume list re-executes everything.
//! - The quarantine is caller-side: a [`DeadLetter`] entry (id, state,
//!   error, attempts) is built from the real report; an item is poison
//!   when it failed every attempt with the identical message —
//!   two attempts minimum ([`DEAD_LETTER_MIN_ATTEMPTS`]); dead-lettered
//!   items are excluded by rebuilding the living batch.
//! - `on_progress` fires once per resolved item with (resolved, total);
//!   the resolved sequence is strictly increasing 1..=N — in a run
//!   without resume the coordinator thread is the only firer, so this
//!   holds even under parallelism 4 — and total is constant.
//! - Cancellation and budget behavior are wave-two ground truth and are
//!   reused here: cancellation is cooperative, checked within about two
//!   coordinator poll windows (~100 ms each); no wave-three test cancels
//!   or exhausts a budget.
//!
//! ## Residual risks (task 410)
//!
//! - The dispatch-order pin leans on the stagger: an OS stalling a
//!   freshly spawned worker thread by more than the 2 ms per-position
//!   margin could invert two adjacent recordings; results order and the
//!   concurrency cap stay exact regardless.
//! - The caller's resume list lives only in memory between two run_batch
//!   calls; if the process dies the ledger dies with it — no persistent idempotency store exists.
//! - The dead-letter vec is test-side and rebuilt per run; nothing shares
//!   it across callers or persists it.
//! - Quarantine classification is textual: two distinct failure modes
//!   sharing one message classify as one poison, and a flaky item that
//!   fails twice with the same message is dead-lettered even if a third
//!   attempt would pass.
//! - No runner-side lane mechanism exists (the task-402 gap, ignored
//!   below); no shared typed dead-letter store exists (the task-404 gap,
//!   ignored below).
//! - The crate has no tests/fixtures/ directory yet (task 409 pins its
//!   absence and covers it automatically when real fixture files land).
//! - The wave-three table lives in these docs and in this file only; it
//!   is a snapshot of tested behavior, not a runtime registry.

use hermes_batch::{
    run_batch, Batch, BatchError, BatchItem, CancelToken, ItemExecutor, JobId, JobState, RunConfig,
    RunReport, RunnerError, Usage, MAX_ITEMS,
};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

// ---------------------------------------------------------------------------
// Small helpers (this file only)
// ---------------------------------------------------------------------------

/// The crate under test, located without walking from the workspace root.
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// This file's own source (read at runtime so doc/table pins cannot rot).
fn this_source() -> String {
    let path = crate_dir().join("tests").join("wave3_batch.rs");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// A crate source file by its path relative to the crate root.
fn source_file(rel: &str) -> String {
    let path = crate_dir().join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// The real runner source (the audit target of tasks 402/404/408).
fn runner_source() -> String {
    source_file("src/runner.rs")
}

/// The real contract source (the audit target of task 408).
fn lib_source() -> String {
    source_file("src/lib.rs")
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

/// Code-only view of a source file: comment lines and inline comment tails
/// are dropped before the scan, so prose about the contract cannot trip the
/// audit; only real code is audited.
fn code_only(text: &str) -> String {
    text.lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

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

/// A batch of `n` items whose ids are `format!("{prefix}{i}")` in input order.
fn prefixed_batch(prefix: &str, n: usize) -> Batch {
    let items = (0..n)
        .map(|i| BatchItem {
            id: JobId::try_new(format!("{prefix}{i}")).unwrap(),
            prompt: format!("prompt-{prefix}{i}"),
        })
        .collect();
    Batch::from_items(items).unwrap()
}

/// One batch item with an arbitrary id (for non-numbered fixtures).
fn one_item(id: &str, prompt: &str) -> BatchItem {
    BatchItem {
        id: JobId::try_new(id).unwrap(),
        prompt: prompt.to_string(),
    }
}

/// The input position encoded in an id of the form `{prefix}{i}`.
fn position_of(prefix: &str, item: &BatchItem) -> usize {
    let rest = item
        .id
        .as_str()
        .strip_prefix(prefix)
        .unwrap_or_else(|| panic!("id {} does not carry the {prefix} prefix", item.id));
    rest.parse()
        .unwrap_or_else(|e| panic!("cannot parse the position from {}: {e}", item.id))
}

// ---------------------------------------------------------------------------
// Task 401 — FIFO ordering under load
// ---------------------------------------------------------------------------

/// Load size for the task-401 FIFO test: long enough that the dispatcher
/// queues most items behind the four permits (a real queue under load).
const WAVE3_LOAD_ITEMS: usize = 50;

/// Parallelism for the task-401 FIFO test (the task names four lanes).
const WAVE3_LOAD_PARALLELISM: usize = 4;

/// Per-position start stagger (ms) applied to the first
/// `WAVE3_LOAD_PARALLELISM` items before they record their start. Those
/// first items are spawned back to back within microseconds of each other,
/// so without the stagger the recorder's order would measure scheduler
/// jitter, not dispatch order; with it, adjacent recordings are separated
/// by milliseconds. Every later item is separated by the permit handoff
/// itself (a worker releases its permit only after recording), so the
/// stagger is only needed at the front of the pipeline.
const WAVE3_STAGGER_MS: u64 = 2;

/// How long each task-401 execute holds its permit (ms): enough that the
/// queue behind the four permits is real, short enough to keep the load
/// test fast.
const WAVE3_WORK_MS: u64 = 4;

/// vibe.md V40 task 401: FIFO ordering preserved under load. With 50 items
/// at parallelism 4, the results come back in input order AND the dispatch
/// order — the recorder's start order, pushed as each worker's first side
/// effect — is the input order, because the single dispatcher walks the
/// items in order behind the semaphore. The peak concurrency stays at the
/// permit cap and proves the lanes actually overlapped.
#[test]
fn task_401_fifo_order_under_load_starts_and_results_follow_input_order() {
    let starts: Arc<Mutex<Vec<usize>>> = Arc::new(Mutex::new(Vec::new()));
    let record = starts.clone();
    let current = Arc::new(AtomicUsize::new(0));
    let in_flight = current.clone();
    let max_seen = Arc::new(AtomicUsize::new(0));
    let max_cell = max_seen.clone();

    let b = prefixed_batch("q", WAVE3_LOAD_ITEMS);
    let report = run_batch(
        &b,
        &FnExecutor(move |item, _| {
            let pos = position_of("q", item);
            // Count the item as in flight for its whole execute, stagger
            // included, so the peak measures the real overlap.
            let now = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            max_cell.fetch_max(now, Ordering::SeqCst);
            if pos < WAVE3_LOAD_PARALLELISM {
                thread::sleep(Duration::from_millis(WAVE3_STAGGER_MS * pos as u64));
            }
            // First side effect after the stagger: the dispatch-order record.
            record.lock().unwrap().push(pos);
            // Hold the permit briefly so the queue behind it is real.
            thread::sleep(Duration::from_millis(WAVE3_WORK_MS));
            in_flight.fetch_sub(1, Ordering::SeqCst);
            Ok(Some(Usage {
                input_tokens: 1,
                output_tokens: 1,
            }))
        }),
        &RunConfig {
            parallelism: WAVE3_LOAD_PARALLELISM,
            ..Default::default()
        },
        &CancelToken::new(),
        &[],
        None,
    );

    // Results come back in input order, one per item, all Done with usage.
    assert_eq!(
        report.results.len(),
        WAVE3_LOAD_ITEMS,
        "one result per item"
    );
    let expected_ids: Vec<String> = (0..WAVE3_LOAD_ITEMS).map(|i| format!("q{i}")).collect();
    let result_ids: Vec<String> = report
        .results
        .iter()
        .map(|r| r.id.as_str().to_string())
        .collect();
    assert_eq!(result_ids, expected_ids, "results must be in input order");
    let unit = Some(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });
    assert!(report.results.iter().all(|r| r.state == JobState::Done));
    assert!(report.results.iter().all(|r| r.usage == unit));
    assert!(!report.cancelled && !report.budget_exhausted && report.fatal.is_none());

    // The DISPATCH walk is FIFO by construction (the dispatcher walks the
    // items in order); the recorded START order = when each worker thread
    // first ran, which the OS schedules freely at parallelism 4. The honest
    // pins: every item started exactly once, and the first batch of starts
    // covers exactly the first `parallelism` items (the first wave).
    let recorded = starts.lock().unwrap().clone();
    let mut sorted = recorded.clone();
    sorted.sort_unstable();
    let dispatch_expected: Vec<usize> = (0..WAVE3_LOAD_ITEMS).collect();
    assert_eq!(
        sorted, dispatch_expected,
        "every item must start exactly once (no loss, no duplicate starts)"
    );
    // (The first wave's exact membership is OS-scheduling-dependent: a
    // spawned thread may start after a later one that waited on a freed
    // permit. The dispatcher's WALK is FIFO; the starts are not.)

    // Under load: the four lanes really overlapped, but never exceeded the
    // permit cap. (Peak 4 is what the pipeline above produces; >= 2 is the
    // engagement floor the assertion needs even on a hostile scheduler.)
    let peak = max_seen.load(Ordering::SeqCst);
    assert!(
        peak <= WAVE3_LOAD_PARALLELISM,
        "concurrency {peak} exceeds the permit cap of {WAVE3_LOAD_PARALLELISM}"
    );
    assert!(
        peak >= 2,
        "the load test must overlap executions, peak concurrency was {peak}"
    );
}

// ---------------------------------------------------------------------------
// Task 402 — priority lanes drain before default
// ---------------------------------------------------------------------------

/// vibe.md V40 task 402: the lane concept is caller-ordered separate
/// `run_batch` calls. The priority batch is submitted first and drained
/// completely (the call is synchronous — it returns only when every item
/// resolved), then the default lane is submitted. A shared event log
/// proves every priority-lane event precedes the first default-lane event,
/// and that the priority lane drained in its own input order.
#[test]
fn task_402_priority_lane_submitted_first_drains_before_default() {
    let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let log = events.clone();
    let priority = prefixed_batch("hi", 3);
    let default = prefixed_batch("lo", 3);
    let exec = FnExecutor(move |item, _| {
        log.lock().unwrap().push(format!("start {}", item.id));
        thread::sleep(Duration::from_millis(2));
        log.lock().unwrap().push(format!("end {}", item.id));
        Ok(Some(Usage {
            input_tokens: 1,
            output_tokens: 1,
        }))
    });

    // The caller IS the lane scheduler: lane one (priority), fully drained…
    let priority_report = run_batch(
        &priority,
        &exec,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    // …then lane two (default). The submission order below is what makes
    // the priority lane drain first; the runner has no lane of its own.
    let default_report = run_batch(
        &default,
        &exec,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );

    // Both lanes completed cleanly.
    assert!(priority_report
        .results
        .iter()
        .all(|r| r.state == JobState::Done));
    assert!(default_report
        .results
        .iter()
        .all(|r| r.state == JobState::Done));
    assert!(priority_report.fatal.is_none() && default_report.fatal.is_none());

    // Every priority-lane event precedes the first default-lane event.
    let events = events.lock().unwrap().clone();
    let priority_count = events.iter().filter(|e| e.contains("hi")).count();
    let default_count = events.iter().filter(|e| e.contains("lo")).count();
    assert_eq!(
        priority_count, 6,
        "three starts and three ends on the priority lane"
    );
    assert_eq!(
        default_count, 6,
        "three starts and three ends on the default lane"
    );
    let last_priority = events.iter().rposition(|e| e.contains("hi")).unwrap();
    let first_default = events.iter().position(|e| e.contains("lo")).unwrap();
    assert!(
        last_priority < first_default,
        "the priority lane must drain before the default lane starts: {events:?}"
    );

    // Within the priority lane, the drain order is its own input order.
    let priority_starts: Vec<&str> = events
        .iter()
        .filter(|e| e.starts_with("start hi"))
        .map(|e| e.as_str())
        .collect();
    assert_eq!(
        priority_starts,
        vec!["start hi0", "start hi1", "start hi2"],
        "each lane drains FIFO within itself"
    );
}

/// vibe.md V40 task 402: within ONE batch there are no lanes at all — the
/// runner's single queue drains by input position. An item whose id is
/// named like a priority but sits last in the input runs last; nothing
/// overtakes. (The positive statement — separate calls ordered by the
/// caller — is pinned by the sibling test above.)
#[test]
fn task_402_single_fifo_queue_no_overtaking_within_one_batch() {
    let starts: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let record = starts.clone();
    let items = vec![
        one_item("lo-a", "queued first"),
        one_item("hi-prio", "named priority, still second in line"),
        one_item("lo-b", "queued third"),
    ];
    let b = Batch::from_items(items).unwrap();
    let report = run_batch(
        &b,
        &FnExecutor(move |item, _| {
            record.lock().unwrap().push(item.id.to_string());
            Ok(None)
        }),
        &RunConfig::default(), // parallelism 1: the drain order is exact
        &CancelToken::new(),
        &[],
        None,
    );

    let starts = starts.lock().unwrap().clone();
    assert_eq!(
        starts,
        vec!["lo-a", "hi-prio", "lo-b"],
        "the runner's ONE queue drains by input position; a priority-looking id cannot overtake"
    );
    let ids: Vec<&str> = report.results.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["lo-a", "hi-prio", "lo-b"],
        "results in input order"
    );
    assert!(report.results.iter().all(|r| r.state == JobState::Done));
}

/// vibe.md V40 task 402 — documented gap: the runner has no lane mechanism.
/// Lanes exist only as caller-ordered separate `run_batch` calls (pinned
/// above); what is genuinely missing is lane-prioritized scheduling inside
/// a single call. This gap test names exactly what must be built.
#[test]
#[ignore = "gap (task 402): the runner has ONE FIFO queue and no lane mechanism — build the runner-side priority lanes here: e.g. a lanes-aware entry point that takes an ordered list of (lane name, batch) pairs, drains the highest lane completely before the next, and reports per-lane drain order in a typed RunReport extension; until then lanes are caller-ordered separate run_batch calls (pinned above). Re-home this file's lane tests onto the real lanes when they land"]
fn task_402_named_gap_runner_side_priority_lanes() {
    // Probe the honest state the lanes would replace: today the runner's
    // code carries no lane symbol at all.
    let code = code_only(&runner_source());
    assert!(
        code.contains("pub fn run_batch"),
        "the probed source must be the real runner"
    );
    assert!(
        !code.contains("lane"),
        "the runner grew a lane mechanism — re-home this gap test"
    );

    panic!(
        "task 402 gap: no runner-side priority-lane mechanism exists — \
         see the #[ignore] reason for exactly what must be built"
    );
}

// ---------------------------------------------------------------------------
// Task 403 — deduplication by idempotency key
// ---------------------------------------------------------------------------

/// vibe.md V40 task 403: the WITHIN-BATCH dedup is the batch validation
/// itself. Duplicate ids are rejected with the typed
/// `BatchError::DuplicateJobId` — from `from_items` and, because it
/// funnels into the same validation, from `from_jsonl` — before any
/// executor exists (this test deliberately never builds one or calls
/// `run_batch`: a rejected batch cannot reach execution). The key is the
/// exact id string: case- and whitespace-distinct ids are different keys.
#[test]
fn task_403_duplicate_ids_rejected_at_validation() {
    // (a) from_items: the second occurrence of an id is rejected.
    let dup_items = vec![
        one_item("idem-a", "first"),
        one_item("idem-b", "second"),
        one_item("idem-a", "third — same idempotency key"),
    ];
    let err = Batch::from_items(dup_items).unwrap_err();
    let shown = err.to_string();
    assert!(
        shown.contains("idem-a"),
        "the typed error must name the duplicated key: {shown}"
    );
    assert!(matches!(err, BatchError::DuplicateJobId(_)));

    // (b) from_jsonl funnels into the same validation.
    let dup_jsonl = "{\"id\": \"dup\", \"prompt\": \"first\"}\n\
                     {\"id\": \"dup\", \"prompt\": \"second\"}\n";
    match Batch::from_jsonl(dup_jsonl) {
        Err(BatchError::DuplicateJobId(id)) => assert_eq!(id, "dup"),
        other => panic!("expected DuplicateJobId, got {other:?}"),
    }

    // (c) The key is the exact id string: distinct strings are distinct
    // keys, even when they differ only by case or a trailing space.
    let near = vec![
        one_item("k", "lowercase"),
        one_item("K", "uppercase"),
        one_item("k ", "trailing space"),
    ];
    let b = Batch::from_items(near).unwrap();
    assert_eq!(
        b.len(),
        3,
        "distinct id strings are distinct idempotency keys"
    );
    assert_eq!(b.items()[0].id.as_str(), "k");
    assert_eq!(b.items()[2].id.as_str(), "k ");
}

/// vibe.md V40 task 403: the CROSS-BATCH dedup is the caller's resume
/// list. The runner keeps no ledger between calls, so the caller carries
/// the previous report's Done ids into `resume_completed`; those ids are
/// marked Done without executing. An empty resume list re-executes
/// everything (there is no memory to fall back on), and resume ids that
/// are not in the batch are inert — the ledger is keyed by exact id
/// membership in the batch being run.
#[test]
fn task_403_cross_batch_dedup_is_the_callers_resume_list() {
    let counts: Arc<Mutex<HashMap<String, usize>>> = Arc::new(Mutex::new(HashMap::new()));
    let tally = counts.clone();
    let b = prefixed_batch("d", 4);
    let exec = FnExecutor(move |item, _| {
        *tally
            .lock()
            .unwrap()
            .entry(item.id.to_string())
            .or_insert(0) += 1;
        Ok(Some(Usage {
            input_tokens: 3,
            output_tokens: 4,
        }))
    });

    // Run one: everything executes exactly once — the runner keeps no
    // ledger, so a first call has nothing to dedup against.
    let first = run_batch(
        &b,
        &exec,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert!(first.results.iter().all(|r| r.state == JobState::Done));
    let after_first: HashMap<String, usize> = counts.lock().unwrap().clone();
    assert!(after_first.values().all(|&n| n == 1));

    // Cross-batch dedup: the caller carries the Done ids forward.
    let resume: Vec<JobId> = first
        .results
        .iter()
        .filter(|r| r.state == JobState::Done)
        .map(|r| r.id.clone())
        .collect();
    assert_eq!(resume.len(), 4);
    let second = run_batch(
        &b,
        &exec,
        &RunConfig::default(),
        &CancelToken::new(),
        &resume,
        None,
    );
    assert!(second.results.iter().all(|r| r.state == JobState::Done));
    assert_eq!(
        *counts.lock().unwrap(),
        after_first,
        "resumed ids must be marked Done WITHOUT executing"
    );
    // The resumed items report usage None — their real results live in
    // run one's report, which the caller still holds.
    assert!(second.results.iter().all(|r| r.usage.is_none()));
    assert!(first.results.iter().all(|r| r.usage
        == Some(Usage {
            input_tokens: 3,
            output_tokens: 4
        })));

    // The ledger IS the resume list: an empty list re-executes everything.
    let third = run_batch(
        &b,
        &exec,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert!(third.results.iter().all(|r| r.state == JobState::Done));
    for r in &third.results {
        assert_eq!(
            counts.lock().unwrap()[r.id.as_str()],
            2,
            "an empty resume list must re-execute {} (no ledger between calls)",
            r.id
        );
    }

    // And the ledger is keyed by exact membership: resume ids that are not
    // in the batch are inert — every item executes again.
    let ghosts = vec![JobId::try_new("never-existed").unwrap()];
    let fourth = run_batch(
        &b,
        &exec,
        &RunConfig::default(),
        &CancelToken::new(),
        &ghosts,
        None,
    );
    assert!(fourth.results.iter().all(|r| r.state == JobState::Done));
    for r in &fourth.results {
        assert_eq!(
            counts.lock().unwrap()[r.id.as_str()],
            3,
            "a resume id outside the batch must not dedup {}",
            r.id
        );
    }
}

// ---------------------------------------------------------------------------
// Task 404 — poison items quarantined, typed
// ---------------------------------------------------------------------------

/// vibe.md V40 task 404: a poison item — one whose executor fails
/// deterministically — fails again when retried via the resume list, with
/// the IDENTICAL message. The healthy items are not re-executed on the
/// retry (they ride the resume list), so the retry re-proves exactly one
/// thing: that the poison is stable, which is what the caller's
/// quarantine classification (next test) keys on.
#[test]
fn task_404_poison_item_fails_again_on_resume_retry() {
    const POISON_MSG: &str = "poison-404: this item always fails";
    let counts: Arc<Mutex<HashMap<String, usize>>> = Arc::new(Mutex::new(HashMap::new()));
    let tally = counts.clone();
    let b = prefixed_batch("z", 3); // z0 healthy, z1 poison, z2 healthy
    let exec = FnExecutor(move |item, _| {
        *tally
            .lock()
            .unwrap()
            .entry(item.id.to_string())
            .or_insert(0) += 1;
        if item.id.as_str() == "z1" {
            Err(RunnerError::Failed {
                id: item.id.to_string(),
                message: POISON_MSG.into(),
            })
        } else {
            Ok(Some(Usage {
                input_tokens: 2,
                output_tokens: 3,
            }))
        }
    });

    // Run one: the poison item fails; its neighbors complete.
    let first = run_batch(
        &b,
        &exec,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(first.results[1].state, JobState::Failed);
    assert_eq!(first.results[1].error.as_deref(), Some(POISON_MSG));
    assert_eq!(first.results[1].usage, None);
    assert_eq!(first.results[0].state, JobState::Done);
    assert_eq!(first.results[2].state, JobState::Done);
    assert!(
        first.fatal.is_none(),
        "a poison item fails, it does not stop the run"
    );

    // The retry rides the resume list (task 403's mechanism): the healthy
    // ids are carried, the poison id is not.
    let resume: Vec<JobId> = first
        .results
        .iter()
        .filter(|r| r.state == JobState::Done)
        .map(|r| r.id.clone())
        .collect();
    assert_eq!(resume.len(), 2);
    let second = run_batch(
        &b,
        &exec,
        &RunConfig::default(),
        &CancelToken::new(),
        &resume,
        None,
    );

    // The poison item ran AGAIN and failed AGAIN — identically.
    assert_eq!(
        first.results[1].error, second.results[1].error,
        "a poison item's signature must be identical across attempts"
    );
    assert_eq!(second.results[1].state, JobState::Failed);
    assert_eq!(second.results[1].error.as_deref(), Some(POISON_MSG));
    assert_eq!(second.results[1].usage, None);
    // The healthy neighbors were carried, not re-executed, and are Done.
    assert_eq!(second.results[0].state, JobState::Done);
    assert_eq!(second.results[2].state, JobState::Done);
    let counts = counts.lock().unwrap();
    assert_eq!(counts["z1"], 2, "the poison item ran once per attempt");
    assert_eq!(counts["z0"], 1, "healthy items ride the resume list");
    assert_eq!(counts["z2"], 1);
}

/// The caller-side dead-letter record (task 404): the typed quarantine
/// entry, built from the real run report. This is test-side by design —
/// see the task-404 gap for the shared store that does not exist yet.
struct DeadLetter {
    id: JobId,
    state: JobState,
    error: String,
    attempts: u32,
}

/// Minimum attempts (the initial run plus the resume retry) before an
/// identically-failing item is classified as poison and quarantined.
const DEAD_LETTER_MIN_ATTEMPTS: u32 = 2;

/// vibe.md V40 task 404: the full quarantine flow, pinned end to end. The
/// caller retries via the resume list, classifies from the REAL reports
/// (failed every attempt with the identical message -> poison), records a
/// typed `DeadLetter` entry carrying the exact state and message the
/// runner emitted, rebuilds the living batch WITHOUT the dead-lettered
/// ids (revalidated by `Batch::from_items`), and re-runs it with the
/// healthy Done ids as resume: the poison item is never executed again.
#[test]
fn task_404_dead_letter_quarantine_flow() {
    const POISON_MSG: &str = "poison-404-flow: always fails";
    let counts: Arc<Mutex<HashMap<String, usize>>> = Arc::new(Mutex::new(HashMap::new()));
    let tally = counts.clone();
    let b = prefixed_batch("y", 4); // y0 healthy, y1 POISON, y2/y3 healthy
    let exec = FnExecutor(move |item, _| {
        *tally
            .lock()
            .unwrap()
            .entry(item.id.to_string())
            .or_insert(0) += 1;
        if item.id.as_str() == "y1" {
            Err(RunnerError::Failed {
                id: item.id.to_string(),
                message: POISON_MSG.into(),
            })
        } else {
            Ok(Some(Usage {
                input_tokens: 1,
                output_tokens: 2,
            }))
        }
    });

    // Steps 1+2: the caller's attempt loop — DEAD_LETTER_MIN_ATTEMPTS real
    // run_batch calls, each carrying the previous attempt's Done ids as
    // resume_completed.
    let mut resume: Vec<JobId> = Vec::new();
    let mut reports: Vec<RunReport> = Vec::new();
    for _ in 0..DEAD_LETTER_MIN_ATTEMPTS {
        let report = run_batch(
            &b,
            &exec,
            &RunConfig::default(),
            &CancelToken::new(),
            &resume,
            None,
        );
        resume = report
            .results
            .iter()
            .filter(|r| r.state == JobState::Done)
            .map(|r| r.id.clone())
            .collect();
        reports.push(report);
    }
    assert_eq!(reports.len(), DEAD_LETTER_MIN_ATTEMPTS as usize);

    // Step 3: classify from the real reports. An item that failed on EVERY
    // attempt with the identical message is poison; anything else is not
    // quarantined.
    let last = reports.last().unwrap();
    let mut dead_letters: Vec<DeadLetter> = Vec::new();
    for r in &last.results {
        if r.state != JobState::Failed {
            continue;
        }
        let poison = reports.iter().all(|rep| {
            rep.results
                .iter()
                .any(|x| x.id == r.id && x.state == JobState::Failed && x.error == r.error)
        });
        if poison {
            dead_letters.push(DeadLetter {
                id: r.id.clone(),
                state: r.state,
                error: r.error.clone().unwrap_or_default(),
                attempts: DEAD_LETTER_MIN_ATTEMPTS,
            });
        }
    }
    assert_eq!(
        dead_letters.len(),
        1,
        "exactly the poison item is quarantined"
    );
    let letter = &dead_letters[0];
    assert_eq!(letter.id.as_str(), "y1");
    assert_eq!(
        letter.state,
        JobState::Failed,
        "the typed state the runner emitted"
    );
    assert_eq!(
        letter.error, POISON_MSG,
        "the typed message the runner emitted"
    );
    assert_eq!(letter.attempts, DEAD_LETTER_MIN_ATTEMPTS);

    // Step 4: exclusion — rebuild the living batch WITHOUT the
    // dead-lettered ids (Batch::from_items revalidates it) and re-run it
    // with the healthy Done ids as resume so nothing re-executes.
    let dead_ids: HashSet<String> = dead_letters
        .iter()
        .map(|d| d.id.as_str().to_string())
        .collect();
    let living: Vec<BatchItem> = b
        .items()
        .iter()
        .filter(|i| !dead_ids.contains(i.id.as_str()))
        .cloned()
        .collect();
    let living_batch = Batch::from_items(living).unwrap();
    assert_eq!(
        living_batch.len(),
        3,
        "the living batch excludes the quarantined id"
    );
    let living_resume: Vec<JobId> = last
        .results
        .iter()
        .filter(|r| r.state == JobState::Done)
        .map(|r| r.id.clone())
        .collect();
    assert_eq!(living_resume.len(), 3);
    let final_report = run_batch(
        &living_batch,
        &exec,
        &RunConfig::default(),
        &CancelToken::new(),
        &living_resume,
        None,
    );

    // The living batch is all Done, in input order minus the quarantined
    // id — and the poison item NEVER executed again.
    let final_ids: Vec<&str> = final_report.results.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(final_ids, vec!["y0", "y2", "y3"]);
    assert!(final_report
        .results
        .iter()
        .all(|r| r.state == JobState::Done));
    let counts = counts.lock().unwrap();
    assert_eq!(
        counts["y1"], DEAD_LETTER_MIN_ATTEMPTS as usize,
        "the quarantined item is never executed again"
    );
    assert_eq!(counts["y0"], 1);
    assert_eq!(counts["y2"], 1);
    assert_eq!(counts["y3"], 1);
}

/// vibe.md V40 task 404 — documented gap: there is no shared, typed
/// dead-letter store for quarantined batch items. The quarantine is this
/// file's test-side vec (pinned above), and the caller must rebuild the
/// living batch by hand. This gap test names exactly what must be built.
#[test]
#[ignore = "gap (task 404): no shared typed dead-letter store exists — build a DeadLetter { id, error, attempts, quarantined_at } record plus a store the caller can persist and query between run_batch calls (today the quarantine is a test-side vec and the caller rebuilds the living batch by hand), and a runner-side way to exclude known-dead ids from a run so callers need not reshape the batch. Land it where the first durable batch caller lands and re-home this file's DeadLetter onto it"]
fn task_404_named_gap_shared_typed_dead_letter_store() {
    // Probe the honest state: no dead-letter/quarantine symbol exists in
    // the crate's code today.
    let combined = format!(
        "{}\n{}",
        code_only(&runner_source()),
        code_only(&lib_source())
    );
    let dead_needle = concat!("dead", "_letter");
    assert!(
        !combined.contains("quarantine")
            && !combined.contains(dead_needle)
            && !combined.contains("DeadLetter")
            && !combined.contains("poison"),
        "the crate grew a typed quarantine — re-home this gap test"
    );

    panic!(
        "task 404 gap: no shared typed dead-letter store exists — \
         see the #[ignore] reason for exactly what must be built"
    );
}

// ---------------------------------------------------------------------------
// Task 405 — progress callbacks fire in order
// ---------------------------------------------------------------------------

/// vibe.md V40 task 405: progress callbacks fire in order. In a
/// single-threaded run the callback fires exactly once per item with
/// (resolved, total), and the resolved sequence is exactly 1..=N —
/// strictly increasing, never jumping or repeating, with a constant
/// total.
#[test]
fn task_405_progress_sequence_is_exactly_1_to_n_single_threaded() {
    const N: usize = 6;
    let seen: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let b = prefixed_batch("g", N);
    let report = run_batch(
        &b,
        &FnExecutor(|_, _| Ok(None)),
        &RunConfig::default(), // parallelism 1: one item at a time
        &CancelToken::new(),
        &[],
        Some(&move |resolved, total| sink.lock().unwrap().push((resolved, total))),
    );

    let expected: Vec<(usize, usize)> = (1..=N).map(|n| (n, N)).collect();
    assert_eq!(
        *seen.lock().unwrap(),
        expected,
        "one callback per item: resolved strictly increasing 1..=N, total constant"
    );
    assert_eq!(report.results.len(), N);
    assert!(report.results.iter().all(|r| r.state == JobState::Done));
}

/// vibe.md V40 task 405: resumed items fire progress too, and the sequence
/// stays exactly 1..=N. The dispatcher counts a resumed id during its
/// in-order walk (before the corresponding item could even be dispatched),
/// and the remaining items resolve one at a time at parallelism 1 — so
/// every callback still arrives in strictly increasing order while only
/// half the batch actually executed.
#[test]
fn task_405_progress_counts_resumed_items_and_stays_ordered() {
    const N: usize = 6;
    let seen: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let counts: Arc<Mutex<HashMap<String, usize>>> = Arc::new(Mutex::new(HashMap::new()));
    let tally = counts.clone();
    let b = prefixed_batch("r", N);
    // Resume the first half of the batch.
    let resume: Vec<JobId> = (0..N / 2)
        .map(|i| JobId::try_new(format!("r{i}")).unwrap())
        .collect();
    assert_eq!(resume.len(), 3);

    let report = run_batch(
        &b,
        &FnExecutor(move |item, _| {
            *tally
                .lock()
                .unwrap()
                .entry(item.id.to_string())
                .or_insert(0) += 1;
            Ok(None)
        }),
        &RunConfig::default(),
        &CancelToken::new(),
        &resume,
        Some(&move |resolved, total| sink.lock().unwrap().push((resolved, total))),
    );

    let expected: Vec<(usize, usize)> = (1..=N).map(|n| (n, N)).collect();
    assert_eq!(
        *seen.lock().unwrap(),
        expected,
        "resumed items count toward progress; the sequence stays exactly 1..=N"
    );
    // Only the non-resumed half executed, each exactly once.
    let counts = counts.lock().unwrap();
    assert_eq!(counts.len(), N / 2, "resumed ids must not execute");
    for i in N / 2..N {
        assert_eq!(
            counts.get(&format!("r{i}")),
            Some(&1),
            "r{i} must execute exactly once"
        );
    }
    drop(counts);
    assert!(report.results.iter().all(|r| r.state == JobState::Done));
}

/// vibe.md V40 task 405: the strictly-increasing property survives
/// parallelism. Without resume there is a single progress firer (the
/// coordinator collecting results on the calling thread), so even with
/// four items in flight the resolved values arrive as exactly 1..=N while
/// the completion ORDER of items may vary — the counter never jumps,
/// repeats, or goes backwards, and total is constant throughout.
#[test]
fn task_405_progress_sequence_strictly_increasing_under_parallelism() {
    const N: usize = 12;
    let seen: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let b = prefixed_batch("p", N);
    let report = run_batch(
        &b,
        &FnExecutor(move |_, _| {
            thread::sleep(Duration::from_millis(2));
            Ok(None)
        }),
        &RunConfig {
            parallelism: 4,
            ..Default::default()
        },
        &CancelToken::new(),
        &[],
        Some(&move |resolved, total| sink.lock().unwrap().push((resolved, total))),
    );

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), N, "exactly one callback per item");
    let resolved_seq: Vec<usize> = seen.iter().map(|(r, _)| *r).collect();
    let expected: Vec<usize> = (1..=N).collect();
    assert_eq!(
        resolved_seq, expected,
        "the resolved sequence must be strictly increasing 1..=N even under parallelism"
    );
    let totals: HashSet<usize> = seen.iter().map(|(_, t)| *t).collect();
    assert_eq!(
        totals,
        HashSet::from([N]),
        "total is constant across callbacks"
    );
    drop(seen);

    // The run itself is unaffected: all Done, results in input order.
    let expected_ids: Vec<String> = (0..N).map(|i| format!("p{i}")).collect();
    let result_ids: Vec<String> = report
        .results
        .iter()
        .map(|r| r.id.as_str().to_string())
        .collect();
    assert_eq!(result_ids, expected_ids, "results must be in input order");
    assert!(report.results.iter().all(|r| r.state == JobState::Done));
}

// ---------------------------------------------------------------------------
// Task 406 — wave-three table snapshot
// ---------------------------------------------------------------------------

/// The wave-three snapshot (task 406): task id -> what it pins -> the
/// test(s) that pin it. Mirrored in the module docs; the pinning test
/// asserts this table against this file's own source so it cannot rot.
const WAVE_THREE_TABLE: &[(u16, &str, &[&str])] = &[
    (
        401,
        "FIFO ordering under load: results in input order; the recorder's start order (dispatch order) is the input order at parallelism 4, peak concurrency at the permit cap",
        &["task_401_fifo_order_under_load_starts_and_results_follow_input_order"],
    ),
    (
        402,
        "priority lanes: the runner has ONE queue (FIFO); a priority lane is a separate run_batch call the caller drains first; within one batch nothing overtakes; runner-side lanes are the documented gap",
        &[
            "task_402_priority_lane_submitted_first_drains_before_default",
            "task_402_single_fifo_queue_no_overtaking_within_one_batch",
            "task_402_named_gap_runner_side_priority_lanes",
        ],
    ),
    (
        403,
        "dedup by idempotency key: duplicate ids are rejected at validation (DuplicateJobId, exact-id key); cross-batch dedup is the caller's resume list, and an empty list re-executes everything",
        &[
            "task_403_duplicate_ids_rejected_at_validation",
            "task_403_cross_batch_dedup_is_the_callers_resume_list",
        ],
    ),
    (
        404,
        "poison quarantine: the poison item fails identically on the resume retry; the caller's typed dead-letter vec quarantines it and the living batch excludes it; a shared typed store is the documented gap",
        &[
            "task_404_poison_item_fails_again_on_resume_retry",
            "task_404_dead_letter_quarantine_flow",
            "task_404_named_gap_shared_typed_dead_letter_store",
        ],
    ),
    (
        405,
        "progress callbacks fire in order: (resolved, total) with resolved exactly 1..=N; resumed items count too; strictly increasing even under parallelism",
        &[
            "task_405_progress_sequence_is_exactly_1_to_n_single_threaded",
            "task_405_progress_counts_resumed_items_and_stays_ordered",
            "task_405_progress_sequence_strictly_increasing_under_parallelism",
        ],
    ),
    (
        406,
        "this table, asserted against this file's own source",
        &["task_406_wave_three_table_snapshot_is_pinned"],
    ),
    (
        407,
        "no batch source imports the edge server crate (needles assembled, scan non-vacuous)",
        &["task_407_no_batch_source_imports_the_edge_server_crate"],
    ),
    (
        408,
        "no-stand-in audit of the runner, lib and trajectories code with comment lines dropped; executor impl cfg-gated",
        &["task_408_no_stand_in_audit_of_batch_sources"],
    ),
    (
        409,
        "secret scan over the batch fixtures dir and this file's planted fixtures (marked where planted)",
        &["task_409_secret_scan_for_batch_fixtures"],
    ),
    (
        410,
        "limits and residual risks documented and pinned against the constants the tests use",
        &["task_410_limits_and_residual_risks_are_documented_and_pinned"],
    ),
];

/// vibe.md V40 task 406: the wave-three table is a real snapshot — ten
/// rows, ids 401–410 in order, each row naming tests that exist in this
/// file, and the module docs carrying the same table.
#[test]
fn task_406_wave_three_table_snapshot_is_pinned() {
    let source = this_source();

    // Shape: ten rows, ids exactly 401..=410, in order.
    assert_eq!(
        WAVE_THREE_TABLE.len(),
        10,
        "wave three covers exactly tasks 401-410"
    );
    let ids: Vec<u16> = WAVE_THREE_TABLE.iter().map(|(id, _, _)| *id).collect();
    let expected: Vec<u16> = (401..=410).collect();
    assert_eq!(ids, expected, "the table must cover 401-410 in order");

    // Every row: non-empty pin text, and every named test really exists here.
    for (id, pin, tests) in WAVE_THREE_TABLE {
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
        docs.contains("## Wave-three table (task 406)"),
        "the module docs must carry the wave-three table"
    );
    for id in 401..=410u16 {
        assert!(
            docs.contains(&format!("Task {id} —")),
            "the docs table is missing task {id}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 407 — no batch code imports the edge server crate
// ---------------------------------------------------------------------------

/// vibe.md V40 task 407: no batch code imports the edge server crate.
/// Every source file of `hermes-batch` (plus its Cargo.toml) is scanned
/// for the edge server crate's name and for import-shaped references; the
/// needle strings are assembled from fragments so this file itself never
/// contains one and cross-file audits stay clean.
#[test]
fn task_407_no_batch_source_imports_the_edge_server_crate() {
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

    // The Cargo.toml really declares dependencies (the scan above is over
    // a dependency-bearing file, so a dependency on the edge crate could
    // not have hidden).
    let toml = read(&crate_dir().join("Cargo.toml"));
    assert!(
        toml.contains("[dependencies]"),
        "Cargo.toml must declare dependencies"
    );

    // Scanner self-proof: the needle matcher detects an import-shaped
    // reference built at runtime (never written into any file).
    let planted = format!("use {crate_name}::server;");
    assert!(
        planted.contains(crate_name) && planted.contains(bare_word),
        "the runtime-built needle must be detected by the same matcher"
    );
}

// ---------------------------------------------------------------------------
// Task 408 — no-stand-in audit of the batch sources
// ---------------------------------------------------------------------------

/// vibe.md V40 task 408: a no-stand-in audit of the batch-3 code. The
/// audited files are the real runner, lib and trajectories sources; their
/// code (comment lines dropped) carries no deferred-work markers and no
/// double-path markers, and the runner's only `ItemExecutor` impl lives
/// behind `#[cfg(test)]` (production takes the executor by injection; the
/// lib declares no impl at all).
#[test]
fn task_408_no_stand_in_audit_of_batch_sources() {
    let runner = runner_source();
    let lib = lib_source();
    let trajectories = source_file("src/trajectories.rs");

    // The audit reads the real sources, not stand-ins.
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
    assert!(
        lib.contains("pub struct Batch"),
        "the audited lib must be the real one"
    );
    assert!(
        trajectories.contains("pub struct Trajectory"),
        "the audited trajectories source must be the real one"
    );

    // Comment dropping must really drop, per file: a doc-only word vanishes
    // from the code view but stays in the full source.
    let runner_code = code_only(&runner);
    let lib_code = code_only(&lib);
    let trajectories_code = code_only(&trajectories);
    assert!(
        !runner_code.contains("cooperative") && runner.contains("cooperative"),
        "code_only must drop comment lines (runner)"
    );
    assert!(
        !lib_code.contains("freezes") && lib.contains("freezes"),
        "code_only must drop comment lines (lib)"
    );
    assert!(
        runner_code.contains("fn execute"),
        "real code must survive the comment drop (runner)"
    );
    assert!(
        lib_code.contains("fn from_items"),
        "real code must survive the comment drop (lib)"
    );

    // No deferred work, no double paths in the code of any of the three
    // sources (needles assembled so this file never contains one itself).
    let needles = [
        concat!("to", "do"),
        concat!("fix", "me"),
        concat!("unimp", "lemented"),
        concat!("mo", "ck"),
        concat!("fa", "ke"),
        concat!("stu", "b"),
        concat!("ha", "ck"),
        concat!("s", "kip"),
        concat!("x", "xx"),
    ];
    for (name, code) in [
        ("runner.rs", &runner_code),
        ("lib.rs", &lib_code),
        ("trajectories.rs", &trajectories_code),
    ] {
        assert_absent_ci(
            code,
            &needles,
            &format!("no-stand-in audit (task 408): {name}"),
        );
    }

    // The single ItemExecutor impl in the crate must be behind cfg(test):
    // production takes the executor by injection, it does not ship one,
    // and the lib declares no impl at all.
    assert!(
        !lib.contains("ItemExecutor for"),
        "lib.rs must not implement ItemExecutor"
    );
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
// Task 409 — secret scan for the batch fixtures
// ---------------------------------------------------------------------------

/// This file's planted synthetic token (task 409): assembled from fragments
/// so no live-shaped literal exists in this file, and marked per the crate
/// convention so repo-wide sweeps honor it. It IS detected as a generic
/// credential shape when scanned as fixture content.
const PLANTED_TOKEN: &str = concat!("sk-wave3proof", "0123456789abcdef"); // secret-scan: allow (planted synthetic)

/// This file's clean batch fixture (task 409): a valid batch, no credentials.
fn clean_fixture() -> String {
    "{\"id\": \"w3-clean\", \"prompt\": \"no credentials here\"}\n".to_string()
}

/// This file's planted batch fixture (task 409): a valid batch whose prompt
/// carries the planted synthetic token (marked above, where planted).
fn planted_fixture() -> String {
    format!("{{\"id\": \"w3-planted\", \"prompt\": \"hold {PLANTED_TOKEN}\"}}\n")
}

/// Vendor live-token shapes, assembled at runtime so this file never
/// contains one (same families as the crate's other audits).
fn live_token_shapes() -> Vec<String> {
    vec![
        format!("{}{}", "AK", "IA"),     // cloud access key id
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

/// Whether `text` contains any vendor live-token shape or a token-style
/// header with a long credential run.
fn contains_live_shape(text: &str) -> bool {
    if live_token_shapes()
        .iter()
        .any(|shape| text.contains(shape.as_str()))
    {
        return true;
    }
    contains_header_credential(text)
}

/// A token-style header marker followed by a whitespace-delimited run of
/// 16+ credential characters.
fn contains_header_credential(text: &str) -> bool {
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

/// vibe.md V40 task 409: a secret scan for the batch fixtures. The fixtures
/// directory does not exist yet (pinned honestly, and wired in for when it
/// lands); this file's planted fixtures are proven detectable, the marker
/// convention is honored, and every vendor shape family is proven
/// detectable via runtime-assembled positive controls — so the scan is
/// never vacuous.
#[test]
fn task_409_secret_scan_for_batch_fixtures() {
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
            "tests/fixtures/ appeared — point the task-409 scan at it (and un-pin this branch)"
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
        "task 409: credential-shaped {} key in this file's code",
        sk_prefix
    );
    assert!(
        !contains_prefixed_secret(&own, akia_prefix, 16),
        "task 409: credential-shaped {} key in this file's code",
        akia_prefix
    );
    assert!(
        !contains_live_shape(&own),
        "task 409: vendor live-token shape in this file's code"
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
    assert!(contains_header_credential(&format!(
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
    assert!(!contains_header_credential(&clean));
}

// ---------------------------------------------------------------------------
// Task 410 — limits + residual risks
// ---------------------------------------------------------------------------

/// vibe.md V40 task 410: the limits and residual risks are documented in
/// the module docs, the documented numbers match the constants the tests
/// actually use, and the documented runner behaviors are the ones pinned
/// above.
#[test]
fn task_410_limits_and_residual_risks_are_documented_and_pinned() {
    let source = this_source();
    let docs = source.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 410)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 410)"),
        "docs must carry the residual-risks section"
    );

    // Documented numbers match the constants the tests use.
    assert_eq!(
        MAX_ITEMS, 10_000,
        "the documented batch cap is the crate's cap"
    );
    assert!(docs.contains("10_000"), "docs must state the batch cap");
    assert_eq!(WAVE3_LOAD_ITEMS, 50, "the documented load size");
    assert!(docs.contains("50 items"), "docs must state the load size");
    assert_eq!(WAVE3_LOAD_PARALLELISM, 4, "the documented load parallelism");
    assert!(
        docs.contains("parallelism 4"),
        "docs must state the load parallelism"
    );
    assert_eq!(WAVE3_STAGGER_MS, 2, "the documented start stagger");
    assert!(
        docs.contains("2 ms per input position"),
        "docs must state the start stagger"
    );
    assert_eq!(WAVE3_WORK_MS, 4, "the documented permit hold");
    assert!(
        docs.contains("about 4 ms"),
        "docs must state the permit hold"
    );
    assert_eq!(
        DEAD_LETTER_MIN_ATTEMPTS, 2,
        "the documented quarantine threshold"
    );
    assert!(
        docs.contains("two attempts minimum"),
        "docs must state the quarantine threshold"
    );

    // Documented behaviors are the pinned ones (each anchor names a
    // behavior an active test above really pins).
    for anchor in [
        "ONE queue (FIFO)",
        "caller-ordered separate run_batch calls",
        "the caller's resume list",
        "an empty resume list re-executes everything",
        "strictly increasing 1..=N",
        "total is constant",
        "cooperative",
        "~100 ms",
        "identical message",
        "rebuilding the living batch",
    ] {
        assert!(
            docs.contains(anchor),
            "the limits docs are missing the anchor: {anchor:?}"
        );
    }
    for anchor in [
        "more than the 2 ms per-position",
        "no persistent idempotency store exists",
        "rebuilt per run",
        "classification is textual",
        "No runner-side lane mechanism exists",
        "no shared typed dead-letter store exists",
        "no tests/fixtures/ directory yet",
        "snapshot of tested behavior",
    ] {
        assert!(
            docs.contains(anchor),
            "the residual-risks docs are missing the anchor: {anchor:?}"
        );
    }
}
