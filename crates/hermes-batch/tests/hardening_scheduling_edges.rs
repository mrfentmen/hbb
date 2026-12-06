//! Hardening tests for batch scheduling edges — vibe.md V25, tasks 251–260.
//!
//! Every test drives the real public API of `hermes-batch`: `Batch` /
//! `BatchItem` / `JobId` (from static JSONL fixture strings and from the
//! shipped `tests/fixtures/sample_batch.jsonl` via the production
//! `Batch::load` path), executed by the real `run_batch` runner, with the
//! real `Trajectory` checkpoint store (`write_atomic` / `read` /
//! `redact_secrets`) for the pause/resume flow. The only test doubles are
//! the scripted executor and helpers in THIS file, built on the crate's own
//! injection seam (`ItemExecutor`) — nothing under test is mocked, no
//! network, and no live credential anywhere (task 257).
//!
//! Scheduling policy per queue, pinned here and in the test names (task
//! 256): a batch has ONE implicit queue — its input order. There is no
//! priority field and no per-queue policy object: `run_batch` dispatches
//! items strictly in input order (FIFO) behind a counting semaphore of
//! `RunConfig::parallelism` permits, each dispatched item runs on its own
//! thread, and results always come back in input order. Input order IS the
//! priority (task 251).
//!
//! Task map — test name ↔ vibe.md V25 task (task 260: this map plus the
//! limits below ARE the documentation):
//!
//! - `v251_*` (251) priority ordering with fixtures: `BatchItem` is exactly
//!   { id, prompt } (exhaustive-struct-literal pin — a priority field would
//!   not compile), the shipped fixture runs FIFO at parallelism 1, and a
//!   batch whose input order is not lexicographically sorted still executes
//!   in input order — input order, not id order, is the priority.
//! - `v252_*` (252) starvation guard: with parallelism 2 and 8 items whose
//!   first two are slow, every later item still completes — all 8 finish,
//!   concurrency never exceeds 2, and the first later item is dispatched
//!   the moment the first permit frees (while the slow head still runs),
//!   which is the fairness mechanism: permits free on completion.
//! - `v253_*` (253) pause/resume with redacted trajectories: run → cancel
//!   mid-run → redact the first run's trajectories on disk → resume with
//!   `resume_completed` — the resumed ids are never re-executed, their
//!   checkpoints stay byte-identical, and the resumed run's NEW results are
//!   redacted too before they are trusted.
//! - `v254_*` (254) cancel with partial results preserved: the items that
//!   resolved before the pause stay `Done` with their exact usage; every
//!   paused item is `Cancelled`/`Queued` with usage `None`.
//! - `v255_*` (255) duplicate batch submission: re-running the SAME `Batch`
//!   with `resume_completed` = all ids executes nothing (checked across two
//!   duplicate submissions) and yields the same per-id outcome — idempotent
//!   by construction.
//! - `v256_*` (256) the scheduling policy per queue, pinned: FIFO dispatch
//!   (the first generation is the input prefix), bounded parallelism
//!   (observed concurrency ≤ `parallelism`), results in input order.
//! - `v257_*` (257) no scheduler test uses live credentials: the runner API
//!   has no credential parameter — pinned at compile level by exhaustive
//!   `RunConfig` / `RunReport` literals and by the `ItemExecutor` impl whose
//!   `execute` receives only `&BatchItem` and `&CancelToken` — plus a run of
//!   the shipped fixture that succeeds with nothing but those types.
//! - `v258_*` (258) no-mock audit: the real `RunnerError::Failed` and
//!   `RunnerError::Fatal` variants are exercised through the real runner,
//!   and success is bijective with the executor's `Ok` — the runner never
//!   fabricates a `Done` (no fake success paths).
//! - `v259_*` (259) secret scan for scheduler fixtures: the shipped fixture
//!   trips neither an independent std-only token-shape sweep nor the crate's
//!   own production redactor (`redact_secrets` finds 0); the in-file clean
//!   fixtures are scanned too, and the sweep is proven able to detect a
//!   planted credential (control).
//! - `v260_*` (260) the documented limits hold end to end: cancel is
//!   cooperative (a non-polling executor's late result is discarded and the
//!   item stays `Cancelled`), and resume is bare (resumed ids are `Done`
//!   with usage `None`).
//!
//! Scheduling limits and residual risks (task 260):
//!
//! - Priority is input order only: FIFO, no priority field, no reordering,
//!   no deadline- or size-based scheduling. A "higher priority" item must be
//!   submitted in an earlier batch or an earlier position.
//! - The starvation guard is implicit and coarse: permits free as items
//!   complete, so a slow head delays (but does not starve) later items.
//!   There is no fairness-cap knob, no aging, and no preemption — one long
//!   item still head-of-line-blocks one permit for its full duration.
//! - Cancellation is cooperative: an executor that never polls `CancelToken`
//!   runs to completion and has its late result discarded; the work is
//!   wasted, not preempted.
//! - The runner keeps no state between calls: pause/resume and duplicate
//!   submission are idempotent only through the caller-supplied
//!   `resume_completed` list, and resumed entries carry no usage — the real
//!   results live in the earlier run's report or checkpoint files.
//! - Redaction is a caller-side step before checkpoints are written; the
//!   runner itself never handles secrets (and takes no credentials — task
//!   257), but it also never scrubs anything.
//! - A panicking executor is not isolated (no `catch_unwind` in the
//!   runner): the panic propagates out of `run_batch` (pinned over in
//!   `hardening_scheduling.rs`, task 159).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hermes_batch::trajectories::{ItemOutcome, Trajectory, TrajectoryEvent};
use hermes_batch::{
    run_batch, Batch, BatchItem, CancelToken, ItemExecutor, JobId, JobState, RunConfig, RunReport,
    RunnerError, Usage, TRAJECTORY_FORMAT_VERSION,
};

// ---------------------------------------------------------------------------
// Static fixtures
// ---------------------------------------------------------------------------

const FOUR_ITEMS_JSONL: &str = r#"{"id":"j0","prompt":"summarize alpha"}
{"id":"j1","prompt":"summarize beta"}
{"id":"j2","prompt":"summarize gamma"}
{"id":"j3","prompt":"summarize delta"}
"#;

const FIVE_ITEMS_JSONL: &str = r#"{"id":"j0","prompt":"draft j0"}
{"id":"j1","prompt":"draft j1"}
{"id":"j2","prompt":"draft j2"}
{"id":"j3","prompt":"draft j3"}
{"id":"j4","prompt":"draft j4"}
"#;

const SIX_ITEMS_JSONL: &str = r#"{"id":"j0","prompt":"queue item j0"}
{"id":"j1","prompt":"queue item j1"}
{"id":"j2","prompt":"queue item j2"}
{"id":"j3","prompt":"queue item j3"}
{"id":"j4","prompt":"queue item j4"}
{"id":"j5","prompt":"queue item j5"}
"#;

const EIGHT_ITEMS_JSONL: &str = r#"{"id":"j0","prompt":"fairness probe j0"}
{"id":"j1","prompt":"fairness probe j1"}
{"id":"j2","prompt":"fairness probe j2"}
{"id":"j3","prompt":"fairness probe j3"}
{"id":"j4","prompt":"fairness probe j4"}
{"id":"j5","prompt":"fairness probe j5"}
{"id":"j6","prompt":"fairness probe j6"}
{"id":"j7","prompt":"fairness probe j7"}
"#;

/// Input order deliberately NOT lexicographic (task 251): execution must
/// follow this order, not sorted-id order.
const UNSORTED_IDS_JSONL: &str = r#"{"id":"zulu","prompt":"last by id, first by input"}
{"id":"alpha","prompt":"first by id, second by input"}
{"id":"mike","prompt":"middle by id, third by input"}
"#;

/// Pause/resume fixture carrying a planted fake secret (task 253): the run
/// captures it into trajectories unredacted, the caller redacts between the
/// runs, and the resumed run's new captures must redact cleanly too.
// secret-scan: allow (planted fake secret in test fixture, v253 flow only)
const FOUR_PLANTED_JSONL: &str = r#"{"id":"j0","prompt":"run job with api_key=canary_secret_value_42"}
{"id":"j1","prompt":"run job with api_key=canary_secret_value_42"}
{"id":"j2","prompt":"run job with api_key=canary_secret_value_42"}
{"id":"j3","prompt":"run job with api_key=canary_secret_value_42"}
"#;

/// Fixtures that must scan clean of token-like strings (task 259). The
/// planted-canary fixture above is deliberately NOT in this list.
const CLEAN_FIXTURES: &[&str] = &[
    FOUR_ITEMS_JSONL,
    FIVE_ITEMS_JSONL,
    SIX_ITEMS_JSONL,
    EIGHT_ITEMS_JSONL,
    UNSORTED_IDS_JSONL,
];

// ---------------------------------------------------------------------------
// Test doubles (live in this file only — the crate's own injection seam)
// ---------------------------------------------------------------------------

/// Shared run recorder: execution log, start/end instants per id, and a
/// concurrency gauge.
#[derive(Clone, Default)]
struct Recorder {
    executed: Arc<Mutex<Vec<String>>>,
    starts: Arc<Mutex<Vec<(String, Instant)>>>,
    ends: Arc<Mutex<Vec<(String, Instant)>>>,
    in_flight: Arc<AtomicUsize>,
    max_in_flight: Arc<AtomicUsize>,
}

impl Recorder {
    fn enter(&self) {
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_in_flight.fetch_max(now, Ordering::SeqCst);
    }

    fn exit(&self) {
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
    }

    fn log_start(&self, id: &str) {
        self.starts
            .lock()
            .unwrap()
            .push((id.to_string(), Instant::now()));
    }

    fn log_end(&self, id: &str) {
        self.ends
            .lock()
            .unwrap()
            .push((id.to_string(), Instant::now()));
    }

    fn executed(&self) -> Vec<String> {
        self.executed.lock().unwrap().clone()
    }

    fn first_starts(&self, n: usize) -> Vec<String> {
        self.starts
            .lock()
            .unwrap()
            .iter()
            .take(n)
            .map(|(id, _)| id.clone())
            .collect()
    }

    fn start_map(&self) -> HashMap<String, Instant> {
        self.starts.lock().unwrap().iter().cloned().collect()
    }

    fn end_map(&self) -> HashMap<String, Instant> {
        self.ends.lock().unwrap().iter().cloned().collect()
    }

    fn max_concurrency(&self) -> usize {
        self.max_in_flight.load(Ordering::SeqCst)
    }
}

/// Scripted executor: runs a closure per item (the crate's `ItemExecutor`
/// injection seam — the ONLY seam this file uses), recording starts, ends,
/// and observed concurrency in the shared [`Recorder`].
/// The scripted-executor closure type.
type ScriptFn = Box<dyn Fn(&BatchItem) -> Result<Option<Usage>, RunnerError> + Send + Sync>;

struct Scripted {
    recorder: Recorder,
    f: ScriptFn,
}

impl Scripted {
    fn new(
        recorder: Recorder,
        f: impl Fn(&BatchItem) -> Result<Option<Usage>, RunnerError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            recorder,
            f: Box::new(f),
        }
    }
}

impl ItemExecutor for Scripted {
    fn execute(
        &self,
        item: &BatchItem,
        _cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        self.recorder.enter();
        self.recorder.log_start(item.id.as_str());
        let result = (self.f)(item);
        self.recorder.log_end(item.id.as_str());
        self.recorder
            .executed
            .lock()
            .unwrap()
            .push(item.id.as_str().to_string());
        self.recorder.exit();
        result
    }
}

/// Deterministic per-item usage derived from the trailing digits of an id,
/// so each item's usage is distinct and assertable.
fn usage_for(id: &str) -> Usage {
    let digits: String = id.chars().filter(|c| c.is_ascii_digit()).collect();
    let n: u64 = digits.parse().unwrap_or(0);
    Usage {
        input_tokens: 100 + n,
        output_tokens: 200 + n,
    }
}

fn shipped_fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample_batch.jsonl")
}

// ---------------------------------------------------------------------------
// Checkpoint helpers for task 253
// ---------------------------------------------------------------------------

/// Write one unredacted trajectory for `item` into `dir` (what a capturing
/// executor produces before the caller's redaction step).
fn write_checkpoint(dir: &Path, item: &BatchItem) {
    let t = Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: item.id.to_string(),
        prompt: item.prompt.clone(),
        events: vec![TrajectoryEvent::Message {
            role: "assistant".into(),
            content: format!("captured {}", CANARY),
        }],
        outcome: ItemOutcome::Done,
        usage: Some(usage_for(item.id.as_str())),
    };
    t.write_atomic(&dir.join(format!("{}.json", item.id)))
        .unwrap();
}

/// Read every trajectory in `dir`, run the crate's real `redact_secrets`,
/// and write the redacted trajectory back. Returns the per-file redaction
/// counts.
fn redact_dir(dir: &Path) -> Vec<(PathBuf, usize)> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "json").unwrap_or(false))
        .collect();
    files.sort();
    let mut counts = Vec::new();
    for p in files {
        let mut t = Trajectory::read(&p).unwrap();
        let n = t.redact_secrets();
        t.write_atomic(&p).unwrap();
        counts.push((p, n));
    }
    counts
}

/// Whether any file under `dir` still contains `needle`.
fn dir_contains(dir: &Path, needle: &str) -> bool {
    fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter_map(|p| fs::read_to_string(&p).ok())
        .any(|s| s.contains(needle))
}

/// Whole-directory snapshot (sorted paths + contents) for byte-identity
/// checks.
fn read_all(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    files.sort();
    files
        .iter()
        .map(|p| (p.clone(), fs::read_to_string(p).unwrap()))
        .collect()
}

// ---------------------------------------------------------------------------
// Compile-level shape pins (tasks 251, 257)
// ---------------------------------------------------------------------------

/// Compile-level pin (task 251): `BatchItem` is exactly { id, prompt }. This
/// literal is exhaustive — if a `priority` field (or any other field) were
/// added to `BatchItem`, this file would not compile. That is the
/// documentation that `Batch` has no priority knob: input order is the
/// priority.
fn pin_batch_item_shape() -> BatchItem {
    BatchItem {
        id: JobId::try_new("shape-pin").unwrap(),
        prompt: "shape pin".into(),
    }
}

/// Compile-level pin (task 257): `RunConfig` is exhaustively listed — the
/// runner's only tuning knobs are parallelism, item_timeout, budget. There
/// is no credential, adapter, endpoint, or key field; adding one breaks this
/// literal.
fn pin_run_config_shape() -> RunConfig {
    RunConfig {
        parallelism: 1,
        item_timeout: None,
        budget: None,
    }
}

/// Compile-level pin (task 257): `RunReport` is exactly these four fields —
/// results, cancelled, budget_exhausted, fatal. No credential material and
/// no connection handles flow back from the runner.
fn pin_run_report_shape() -> RunReport {
    RunReport {
        results: Vec::new(),
        cancelled: false,
        budget_exhausted: false,
        fatal: None,
    }
}

// ---------------------------------------------------------------------------
// Task 251 — priority ordering with fixtures: input order IS the priority
// ---------------------------------------------------------------------------

#[test]
fn v251_input_order_is_the_priority_fifo_over_shipped_fixture() {
    let _ = pin_batch_item_shape();

    let fixture = shipped_fixture_path();
    assert!(
        fixture.exists(),
        "the shipped fixture is missing at {}: the fixture-driven scheduling tests (251, 259) need it — restore it on the batch lane (V2 task 30)",
        fixture.display()
    );
    let batch = Batch::load(&fixture).expect("shipped fixture parses");
    let input_ids: Vec<String> = batch.items().iter().map(|i| i.id.to_string()).collect();
    assert_eq!(input_ids, vec!["job-001", "job-002", "job-003"]);

    let rec = Recorder::default();
    let report = run_batch(
        &batch,
        &Scripted::new(rec.clone(), |item| Ok(Some(usage_for(item.id.as_str())))),
        &RunConfig::default(), // parallelism 1: strict FIFO
        &CancelToken::new(),
        &[],
        None,
    );

    // Execution order equals fixture input order: input order IS priority.
    assert_eq!(rec.executed(), input_ids);
    assert!(report.results.iter().all(|r| r.state == JobState::Done));
    // The report also preserves input order (no reordering on the way out).
    let result_ids: Vec<&str> = report.results.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(result_ids, vec!["job-001", "job-002", "job-003"]);
}

#[test]
fn v251_input_order_beats_lexicographic_id_order() {
    let batch = Batch::from_jsonl(UNSORTED_IDS_JSONL).unwrap();
    let rec = Recorder::default();
    let report = run_batch(
        &batch,
        &Scripted::new(rec.clone(), |_item| Ok(Some(usage_for("0")))),
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    // Not sorted by id: the queue keeps submission (input) order.
    assert_eq!(rec.executed(), vec!["zulu", "alpha", "mike"]);
    assert!(report.results.iter().all(|r| r.state == JobState::Done));
}

// ---------------------------------------------------------------------------
// Task 252 — starvation guard: slow head must not starve later items
// ---------------------------------------------------------------------------

#[test]
fn v252_slow_head_does_not_starve_later_items_all_eight_finish() {
    let batch = Batch::from_jsonl(EIGHT_ITEMS_JSONL).unwrap();
    let rec = Recorder::default();
    let report = run_batch(
        &batch,
        &Scripted::new(rec.clone(), |item| {
            let id = item.id.to_string();
            // First two items hold their permits a long time.
            if id == "j0" {
                std::thread::sleep(Duration::from_millis(600));
            } else if id == "j1" {
                std::thread::sleep(Duration::from_millis(150));
            } else {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(Some(usage_for(&id)))
        }),
        &RunConfig {
            parallelism: 2,
            ..Default::default()
        },
        &CancelToken::new(),
        &[],
        None,
    );

    // The headline guarantee: all 8 items finish — nothing is starved.
    assert!(report.results.iter().all(|r| r.state == JobState::Done));
    assert_eq!(report.results.len(), 8);
    assert_eq!(rec.end_map().len(), 8);

    // Bounded parallelism held while it happened.
    assert!(rec.max_concurrency() <= 2);

    // The fairness mechanism, pinned: the first permit freed at j1's
    // completion, so j2 was dispatched while the slow head j0 still held
    // the other permit — later items are delayed by the head, not starved.
    let start_map = rec.start_map();
    let end_map = rec.end_map();
    assert!(
        start_map["j2"] < end_map["j0"],
        "j2 must be scheduled while j0 (the slow head) still runs"
    );
}

// ---------------------------------------------------------------------------
// Task 253 — pause/resume with redacted trajectories
// ---------------------------------------------------------------------------

#[test]
fn v253_pause_redact_resume_new_results_redacted_too() {
    let dir1 = tempfile::tempdir().unwrap();
    let dir2 = tempfile::tempdir().unwrap();
    let batch = Batch::from_jsonl(FOUR_PLANTED_JSONL).unwrap();

    // Run 1: parallelism 1, pause (cancel) as soon as the first item
    // resolves. The capturing executor writes UNREDACTED trajectories.
    let rec1 = Recorder::default();
    let cancel1 = CancelToken::new();
    let pause = cancel1.clone();
    let dir1_path = dir1.path().to_path_buf();
    let report1 = run_batch(
        &batch,
        &Scripted::new(rec1.clone(), move |item| {
            write_checkpoint(&dir1_path, item);
            Ok(Some(usage_for(item.id.as_str())))
        }),
        &RunConfig::default(),
        &cancel1,
        &[],
        Some(&move |resolved: usize, _total: usize| {
            if resolved >= 1 {
                pause.cancel();
            }
        }),
    );
    assert!(report1.cancelled, "the pause was caller-requested");
    // RACE NOTE: the cancel lands when the first item RESOLVES; with
    // parallelism 1 the dispatcher may have already started j1 (the
    // executor does not poll the cancel token), so j1 may complete before
    // the cancel is observed. j0 is always first; at most one racer.
    assert_eq!(
        rec1.executed().first().map(String::as_str),
        Some("j0"),
        "j0 is always the first executed item"
    );
    assert!(
        rec1.executed().len() <= 2,
        "at most j0 plus one racer: {:?}",
        rec1.executed()
    );
    assert_eq!(report1.results[0].state, JobState::Done);
    assert!(report1.results[1..].iter().all(|r| matches!(
        r.state,
        JobState::Cancelled | JobState::Queued | JobState::Done
    )));

    // Redact run 1's captured results on disk (the caller-side step).
    let redacted1 = redact_dir(dir1.path());
    assert_eq!(
        redacted1.len(),
        rec1.executed().len(),
        "one checkpoint per executed item"
    );
    let done_ids_count = report1
        .results
        .iter()
        .filter(|r| r.state == JobState::Done)
        .count();
    assert!(
        done_ids_count >= 1 && done_ids_count <= rec1.executed().len(),
        "every executed item is Done or a discarded racer: {done_ids_count} done, {} executed",
        rec1.executed().len()
    );
    for (_, n) in &redacted1 {
        assert!(*n >= 1, "each run-1 trajectory carried the planted secret");
    }
    assert!(
        !dir_contains(dir1.path(), CANARY),
        "run-1 trajectories must be clean after redaction"
    );
    let before_resume = read_all(dir1.path());

    // Run 2 (resume): SAME batch, resume_completed = run 1's Done ids. New
    // checkpoints are captured unredacted again.
    let rec2 = Recorder::default();
    let dir2_path = dir2.path().to_path_buf();
    let done_ids: Vec<JobId> = report1
        .results
        .iter()
        .filter(|r| r.state == JobState::Done)
        .map(|r| r.id.clone())
        .collect();
    assert!(
        !done_ids.is_empty() && done_ids.len() <= rec1.executed().len(),
        "Done = j0 plus any racer whose result was recorded: {} done, {} executed",
        done_ids.len(),
        rec1.executed().len()
    );
    let report2 = run_batch(
        &batch,
        &Scripted::new(rec2.clone(), move |item| {
            write_checkpoint(&dir2_path, item);
            Ok(Some(usage_for(item.id.as_str())))
        }),
        &RunConfig::default(),
        &CancelToken::new(),
        &done_ids,
        None,
    );

    // The resumed ids were never re-executed and their checkpoints were
    // never rewritten by the resume.
    let expected_resume: Vec<String> = batch
        .items()
        .iter()
        .map(|i| i.id.to_string())
        .filter(|id| !done_ids.iter().any(|d| d.as_str() == id))
        .collect();
    assert_eq!(rec2.executed(), expected_resume);
    assert_eq!(read_all(dir1.path()), before_resume);

    // The resumed run's NEW results are redacted too, before being trusted.
    let redacted2 = redact_dir(dir2.path());
    assert_eq!(
        redacted2.len(),
        rec2.executed().len(),
        "one checkpoint per newly executed item"
    );
    for (_, n) in &redacted2 {
        assert!(
            *n >= 1,
            "each resumed-run trajectory carried the planted secret"
        );
    }
    assert!(
        !dir_contains(dir2.path(), CANARY),
        "resumed-run trajectories must be clean after redaction"
    );

    // Resume outcome: completed item stays Done (bare), new items Done.
    assert_eq!(report2.results[0].state, JobState::Done);
    assert!(report2.results[1..]
        .iter()
        .all(|r| r.state == JobState::Done));
    assert!(!report2.cancelled && report2.fatal.is_none());
}

// ---------------------------------------------------------------------------
// Task 254 — cancel with partial results preserved
// ---------------------------------------------------------------------------

#[test]
fn v254_cancel_keeps_partial_results_done_items_keep_usage() {
    let batch = Batch::from_jsonl(EIGHT_ITEMS_JSONL).unwrap();
    let cancel = CancelToken::new();
    let pause = cancel.clone();
    let report = run_batch(
        &batch,
        &Scripted::new(Recorder::default(), |item| {
            std::thread::sleep(Duration::from_millis(60));
            Ok(Some(usage_for(item.id.as_str())))
        }),
        &RunConfig {
            parallelism: 2,
            ..Default::default()
        },
        &cancel,
        &[],
        Some(&move |resolved: usize, _total: usize| {
            if resolved >= 2 {
                pause.cancel();
            }
        }),
    );

    assert!(report.cancelled);
    // The items that resolved before the pause keep their exact usage.
    for (idx, result) in report.results.iter().take(2).enumerate() {
        assert_eq!(result.state, JobState::Done, "item j{idx}");
        assert_eq!(
            result.usage,
            Some(usage_for(&format!("j{idx}"))),
            "Done items keep usage"
        );
    }
    // Everything else was paused: no further item completed, none invented.
    for r in &report.results[2..] {
        assert!(
            matches!(r.state, JobState::Cancelled | JobState::Queued),
            "unexpected state {:?} for {}",
            r.state,
            r.id
        );
        assert_eq!(r.usage, None, "paused items carry no usage");
    }
    assert!(!report.budget_exhausted && report.fatal.is_none());
}

// ---------------------------------------------------------------------------
// Task 255 — duplicate batch submission is idempotent
// ---------------------------------------------------------------------------

#[test]
fn v255_duplicate_submission_with_all_ids_resume_never_reexecutes() {
    let batch = Batch::from_jsonl(FIVE_ITEMS_JSONL).unwrap();
    let rec = Recorder::default();
    let exec = Scripted::new(rec.clone(), |item| Ok(Some(usage_for(item.id.as_str()))));

    // First submission runs everything.
    let first = run_batch(
        &batch,
        &exec,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert!(first.results.iter().all(|r| r.state == JobState::Done));

    // Duplicate submissions: the SAME batch re-run with resume_completed =
    // every id must execute nothing.
    let all_ids: Vec<JobId> = batch.items().iter().map(|i| i.id.clone()).collect();
    let executed_before = rec.executed().len();
    let second = run_batch(
        &batch,
        &exec,
        &RunConfig::default(),
        &CancelToken::new(),
        &all_ids,
        None,
    );
    let third = run_batch(
        &batch,
        &exec,
        &RunConfig::default(),
        &CancelToken::new(),
        &all_ids,
        None,
    );

    assert_eq!(
        rec.executed().len(),
        executed_before,
        "duplicate submissions must not re-execute any item"
    );
    for r in second.results.iter().chain(third.results.iter()) {
        assert_eq!(r.state, JobState::Done, "duplicate outcome for {}", r.id);
    }
    // Idempotent outcome: per-id states identical across all submissions.
    for idx in 0..batch.len() {
        assert_eq!(first.results[idx].state, second.results[idx].state);
        assert_eq!(first.results[idx].state, third.results[idx].state);
        // Resumed entries carry no usage in the duplicate report: the real
        // result lives in the first submission's report.
        assert_eq!(second.results[idx].usage, None);
    }
    assert!(!second.cancelled && !second.budget_exhausted && second.fatal.is_none());
    assert!(!third.cancelled && !third.budget_exhausted && third.fatal.is_none());
}

// ---------------------------------------------------------------------------
// Task 256 — scheduling policy per queue, pinned
// ---------------------------------------------------------------------------

#[test]
fn v256_policy_fifo_dispatch_bounded_parallelism_input_order_results() {
    // The policy under test (module docs): one implicit queue per batch —
    // dispatch in input order (FIFO) behind `parallelism` permits; results
    // in input order.
    let batch = Batch::from_jsonl(SIX_ITEMS_JSONL).unwrap();
    let rec = Recorder::default();
    let report = run_batch(
        &batch,
        &Scripted::new(rec.clone(), |_item| {
            std::thread::sleep(Duration::from_millis(50));
            Ok(None)
        }),
        &RunConfig {
            parallelism: 2,
            ..Default::default()
        },
        &CancelToken::new(),
        &[],
        None,
    );

    // FIFO: the first dispatched generation is exactly the input prefix.
    let first_two = rec.first_starts(2);
    assert_eq!(
        first_two.iter().cloned().collect::<HashSet<String>>(),
        HashSet::from(["j0".to_string(), "j1".to_string()]),
        "the first generation dispatched must be the input prefix"
    );

    // Bounded parallelism: exactly the permit count ran concurrently, never
    // more.
    assert_eq!(rec.max_concurrency(), 2);
    assert!(rec.max_concurrency() <= 2);

    // Results come back in input order regardless of completion order.
    let result_ids: Vec<&str> = report.results.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(result_ids, vec!["j0", "j1", "j2", "j3", "j4", "j5"]);
    assert!(report.results.iter().all(|r| r.state == JobState::Done));
}

// ---------------------------------------------------------------------------
// Task 257 — no scheduler test uses live credentials
// ---------------------------------------------------------------------------

#[test]
fn v257_scheduler_api_takes_no_credentials() {
    // Compile-level pins: the runner's entire parameter surface is
    // (batch, executor, config, cancel, resume_completed, on_progress) —
    // no credential parameter exists — and its types carry no credential
    // fields (the exhaustive literals above would not compile if one were
    // added). The `ItemExecutor` impl in this file pins the executor seam:
    // `execute` receives only `&BatchItem` and `&CancelToken`.
    let _ = pin_run_config_shape();
    let _ = pin_run_report_shape();

    // The run itself involves nothing but those types: no client, no token,
    // no environment lookups, no network.
    let fixture = shipped_fixture_path();
    assert!(
        fixture.exists(),
        "the shipped fixture is missing at {}: the fixture-driven scheduling tests (251, 259) need it — restore it on the batch lane (V2 task 30)",
        fixture.display()
    );
    let batch = Batch::load(&fixture).unwrap();
    let rec = Recorder::default();
    let report = run_batch(
        &batch,
        &Scripted::new(rec.clone(), |item| {
            // No credential is available here to leak — and none is needed.
            Ok(Some(usage_for(item.id.as_str())))
        }),
        &pin_run_config_shape(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert!(report.results.iter().all(|r| r.state == JobState::Done));
    assert_eq!(rec.executed().len(), 3);
}

// ---------------------------------------------------------------------------
// Task 258 — no-mock audit: real error variants, no fake success paths
// ---------------------------------------------------------------------------

#[test]
fn v258_no_mock_audit_real_error_variants_no_fake_success() {
    // The code under test is the real runner (semaphore, dispatcher,
    // coordinator, resume logic); `ItemExecutor` is the ONLY injection
    // point, and the doubles live in this file. Here the two real
    // `RunnerError` variants are driven through it, and success is checked
    // to be bijective with the executor's `Ok`.
    let batch = Batch::from_jsonl(FOUR_ITEMS_JSONL).unwrap();

    // Real `RunnerError::Failed`: one item fails, the run continues.
    let report = run_batch(
        &batch,
        &Scripted::new(Recorder::default(), |item| {
            if item.id.as_str() == "j1" {
                Err(RunnerError::Failed {
                    id: item.id.to_string(),
                    message: "boom-258".into(),
                })
            } else {
                Ok(Some(usage_for(item.id.as_str())))
            }
        }),
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(report.results[1].state, JobState::Failed);
    assert_eq!(report.results[1].error.as_deref(), Some("boom-258"));
    // No fake success: Done appears exactly where the executor returned Ok.
    let done: HashSet<String> = report
        .results
        .iter()
        .filter(|r| r.state == JobState::Done)
        .map(|r| r.id.to_string())
        .collect();
    assert_eq!(
        done,
        HashSet::from(["j0".to_string(), "j2".to_string(), "j3".to_string()]),
        "Done must map 1:1 to executor Ok — no fabricated successes"
    );

    // Real `RunnerError::Fatal`: scheduling stops, unstarted stay Queued.
    let report = run_batch(
        &batch,
        &Scripted::new(Recorder::default(), |item| {
            if item.id.as_str() == "j2" {
                // Hold the only permit while the fatal from j1 is
                // processed, so j3 can never start (deterministic).
                std::thread::sleep(Duration::from_millis(150));
            }
            if item.id.as_str() == "j1" {
                Err(RunnerError::Fatal("fatal-258".into()))
            } else {
                Ok(None)
            }
        }),
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(report.fatal.as_deref(), Some("fatal-258"));
    assert_eq!(report.results[1].state, JobState::Failed);
    assert_eq!(report.results[0].state, JobState::Done);
    // j2 was dispatched before the fatal was observed (it holds the permit
    // while the fatal processes) — it may finish. j3 must never start.
    assert!(matches!(
        report.results[2].state,
        JobState::Done | JobState::Queued
    ));
    assert_eq!(report.results[3].state, JobState::Queued);
    // And no fake success on the fatal path either: Done = j0 plus j2 if it
    // finished before the fatal was observed (never j1/j3).
    let done_count = report
        .results
        .iter()
        .filter(|r| r.state == JobState::Done)
        .count();
    assert!(
        (1..=2).contains(&done_count),
        "Done is j0 plus at most the in-flight j2: got {done_count}"
    );
}

// ---------------------------------------------------------------------------
// Task 259 — secret scan for scheduler fixtures
// ---------------------------------------------------------------------------

/// Planted fake secret used by the v253 redaction flow.
// secret-scan: allow (planted fake secret in test fixture, v253 flow only)
const CANARY: &str = "api_key=canary_secret_value_42";

/// Independent std-only token-shape sweep (task 259): deliberately paranoid
/// scanners for common credential shapes. The scheduler fixtures must trip
/// none of them.
fn token_like_findings(text: &str) -> Vec<String> {
    const KEYWORDS: [&str; 8] = [
        "token",
        "api_key",
        "apikey",
        "secret",
        "password",
        "authorization",
        "passwd",
        "key",
    ];
    let mut findings = Vec::new();
    let words: Vec<&str> = text.split_whitespace().collect();
    for (i, word) in words.iter().enumerate() {
        let lower = word.to_ascii_lowercase();
        // key=value / key: value with a secret-ish key, attached in one
        // word, or the key ending the word with its value in the next.
        for kw in KEYWORDS {
            if let Some(pos) = lower.find(kw) {
                let tail = &lower[pos + kw.len()..];
                let attached = tail.starts_with('=') || tail.starts_with(':');
                let value_in_next_word = (tail == "=" || tail == ":") && i + 1 < words.len();
                if attached || value_in_next_word {
                    findings.push(format!("secret-key pattern at word {i}: {word}"));
                    break;
                }
            }
        }
        // A bare `Bearer <value>` marker followed by a credential word.
        let bare = lower.trim_matches(|c| c == '"' || c == '\'');
        if bare == "bearer" && i + 1 < words.len() {
            findings.push(format!("bearer credential at word {i}"));
        }
        // `sk-` style keys with a 16+ body (same rule as the crate's own
        // redactor, so `sk-learn` survives).
        if let Some(pos) = lower.find("sk-") {
            let body: String = lower[pos + 3..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            if body.len() >= 16 {
                findings.push(format!("sk-style key at word {i}"));
            }
        }
        // Well-known vendor prefixes.
        for prefix in ["ghp_", "github_pat_", "xoxb-", "xoxp-", "akia"] {
            if lower.starts_with(prefix) {
                findings.push(format!("vendor key at word {i}"));
            }
        }
        // Long opaque blobs: 24+ chars of base64ish material with a digit.
        let blob = word.len() >= 24
            && word
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '_' | '-'))
            && word.chars().any(|c| c.is_ascii_digit());
        if blob {
            findings.push(format!("opaque token-like blob at word {i}"));
        }
    }
    findings
}

#[test]
fn v259_shipped_fixture_secret_scan() {
    let path = shipped_fixture_path();
    assert!(
        path.exists(),
        "the shipped fixture is missing at {}: the scheduler fixtures secret scan (259) needs it — restore it on the batch lane (V2 task 30)",
        path.display()
    );
    let content = fs::read_to_string(&path).unwrap();

    // Independent sweep: no token-like strings anywhere in the fixture.
    let findings = token_like_findings(&content);
    assert!(
        findings.is_empty(),
        "shipped scheduler fixture tripped the secret scan: {findings:?}"
    );

    // The crate's own production detector agrees: zero redactions.
    let mut probe = Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: "fixture-scan".into(),
        prompt: content,
        events: Vec::new(),
        outcome: ItemOutcome::Done,
        usage: None,
    };
    assert_eq!(
        probe.redact_secrets(),
        0,
        "the production redactor found secrets in the shipped fixture"
    );

    // The in-file scheduling fixtures are scanned too (the planted-canary
    // fixture used by v253 is excluded by design — see its marker comment).
    for fixture in CLEAN_FIXTURES {
        let findings = token_like_findings(fixture);
        assert!(
            findings.is_empty(),
            "scheduler test fixture tripped the secret scan: {findings:?}"
        );
    }

    // Control: the sweep actually detects planted credentials.
    let planted = "Authorization: Bearer sk-abcdefghijklmnop123456 with api_key=hunter2 and ghp_0123456789abcdefghijklmnopqrstuvwxyz"; // secret-scan: allow (planted fake secret in test fixture)
    assert!(
        !token_like_findings(planted).is_empty(),
        "secret-scan self-check failed: the sweep cannot detect a planted credential"
    );
}

// ---------------------------------------------------------------------------
// Task 260 — scheduling limits and residual risks, held end to end
// ---------------------------------------------------------------------------

#[test]
fn v260_documented_limits_hold_cooperative_cancel_and_bare_resume() {
    let batch = Batch::from_jsonl(FOUR_ITEMS_JSONL).unwrap();

    // Limit 1 (module docs): cancellation is cooperative. An executor that
    // never polls the token keeps running; the runner stops waiting, marks
    // the in-flight item Cancelled, and DISCARDS the late result — the
    // report never flips to Done after cancellation.
    let cancel = CancelToken::new();
    let late = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(60));
        late.cancel();
    });
    let report = run_batch(
        &batch,
        &Scripted::new(Recorder::default(), |_item| {
            // Ignores the cancel token on purpose (the residual risk).
            std::thread::sleep(Duration::from_millis(400));
            Ok(Some(Usage {
                input_tokens: 7,
                output_tokens: 9,
            }))
        }),
        &RunConfig::default(),
        &cancel,
        &[],
        None,
    );
    assert!(report.cancelled);
    assert_eq!(report.results[0].state, JobState::Cancelled);
    assert_eq!(
        report.results[0].usage, None,
        "the late result of a cancelled item was discarded, not recorded"
    );
    assert!(report.results[1..]
        .iter()
        .all(|r| r.state == JobState::Queued));

    // Limit 2 (module docs): resume is bare — resumed ids are marked Done
    // WITHOUT usage; the real usage lives in the earlier run's report or
    // checkpoint files.
    let rec = Recorder::default();
    let report2 = run_batch(
        &batch,
        &Scripted::new(rec.clone(), |item| Ok(Some(usage_for(item.id.as_str())))),
        &RunConfig::default(),
        &CancelToken::new(),
        &[JobId::try_new("j0").unwrap(), JobId::try_new("j1").unwrap()],
        None,
    );
    assert_eq!(report2.results[0].state, JobState::Done);
    assert_eq!(
        report2.results[0].usage, None,
        "resumed entries carry no usage"
    );
    assert_eq!(report2.results[1].state, JobState::Done);
    assert_eq!(report2.results[1].usage, None);
    assert_eq!(report2.results[2].usage, Some(usage_for("j2")));
    assert_eq!(rec.executed(), vec!["j2", "j3"]);
}
