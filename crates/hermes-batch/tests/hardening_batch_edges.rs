//! Hardening tests for batch durability edges — vibe.md V20, tasks 201–210.
//!
//! Every test drives the real public API of `hermes-batch`: `Batch` /
//! `BatchItem` / `JobId`, the real `run_batch` runner, and the real
//! `Trajectory` checkpoint store (`write_atomic` / `read` / `redact_secrets`)
//! against real files in temp dirs. The only test doubles are the scripted
//! executors and helpers in THIS file, built on the crate's own injection
//! seam (`ItemExecutor`) — nothing under test is mocked, no network, and no
//! live caller anywhere (task 209 runs the shipped fixture instead).
//!
//! Task map — test name ↔ vibe.md V20 task (task 210: this map plus the
//! durability limits below ARE the documentation):
//!
//! - `v201_*` (201) a batch interrupted mid-trajectory — some items `Done`,
//!   one `Failed` — resumes via `resume_completed`: of the items already
//!   attempted, only the failure is re-executed; completed items are never
//!   re-run (their checkpoints stay byte-identical) and never-started items
//!   run for the first time.
//! - `v202_*` (202) a corrupt checkpoint file read back is a TYPED
//!   `TrajectoryError` (`Corrupt` for non-JSON bytes, `InvalidFormat` for
//!   JSON that is not a v1 trajectory) — never a panic, never a silent
//!   repair. Invalid UTF-8 surfaces as the typed `Io` variant (documented
//!   edge, still no panic).
//! - `v203_*` (203) per-batch trajectory storage is bounded per file: N
//!   trajectories written to one directory each stay within
//!   `MAX_TRAJECTORY_BYTES`, and `write_atomic` refuses an oversize
//!   trajectory with the typed `TooLarge` marker — nothing reaches disk.
//! - `v204_*` (204) concurrent batch writers to DIFFERENT files are
//!   isolated: two threads running two batches into two directories leave
//!   only whole, valid, non-cross-contaminated trajectories.
//! - `v205_*` (205) cancellation keeps partial results: completed items
//!   stay `Done` with their usage, in-flight items become `Cancelled`,
//!   never-started items stay `Queued`, and the partial state is a usable
//!   resume base.
//! - `v206_*` (206) redaction happens BEFORE the checkpoint is written:
//!   with `redact_secrets()` between build and `write_atomic`, a planted
//!   canary never appears in the on-disk file (an unredacted control write
//!   proves the assertion can actually detect a leak).
//! - `v207_*` (207) retention: a std-only filter (`std::fs::metadata`
//!   modified time — the `filetime` crate is deliberately NOT used and no
//!   mtime is ever rewritten) selects exactly the trajectories older than a
//!   cutoff; deleting the selection leaves only the fresh file.
//! - `v208_*` (208) the batch state schema is stable: `RunReport`'s Debug
//!   field set and order, plus the serde shape of `ItemResult`, `JobState`
//!   and `Usage` (the serialized surface), are pinned.
//! - `v209_*` (209) fixture-driven replay: the shipped
//!   `tests/fixtures/sample_batch.jsonl` runs through `run_batch` with a
//!   canned executor — no live caller — and a second replay is identical.
//! - `v210_*` (210) the durability limits, exercised end to end: run with
//!   a failure → redacted checkpoints → corrupt one on disk → typed error →
//!   resume → only the failure re-executes → every checkpoint valid again.
//!
//! Durability limits documented (task 210):
//!
//! - Resume is caller-driven: `resume_completed` ids are marked `Done`
//!   without executing and carry no usage in the new report — their real
//!   results live in the checkpoint files written by the earlier run.
//! - The storage cap is PER FILE: `MAX_TRAJECTORY_BYTES` bounds one
//!   serialized trajectory. There is no aggregate directory quota in the
//!   crate, so retention/expiry stays a caller-side policy (task 207's
//!   filter shows the std-only pattern).
//! - Concurrent writers to DIFFERENT paths are fully isolated; concurrent
//!   writers to the SAME path are last-writer-wins (temp file + rename,
//!   no cross-process locking in this crate).
//! - Redaction is the caller's responsibility BEFORE `write_atomic`; the
//!   crate writes exactly what it is given.
//! - Cancellation is cooperative: executors must poll `CancelToken`;
//!   in-flight items become `Cancelled`, completed work is kept.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use hermes_batch::trajectories::ItemOutcome;
use hermes_batch::{
    run_batch, Batch, BatchItem, CancelToken, ItemExecutor, JobId, JobState, RunConfig, RunReport,
    RunnerError, Trajectory, TrajectoryError, TrajectoryEvent, Usage, MAX_TRAJECTORY_BYTES,
    TRAJECTORY_FORMAT_VERSION,
};

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

const FOUR_ITEMS_JSONL: &str = r#"{"id":"j0","prompt":"summarize alpha"}
{"id":"j1","prompt":"summarize beta"}
{"id":"j2","prompt":"summarize gamma"}
{"id":"j3","prompt":"summarize delta"}
"#;

/// One item that succeeds, one that always fails (task 208).
const TWO_ITEMS_JSONL: &str = r#"{"id":"j0","prompt":"compute alpha"}
{"id":"j1","prompt":"compute beta"}
"#;

/// Two independent batches for the concurrent-writer test (task 204).
const BATCH_A_JSONL: &str = r#"{"id":"a-0","prompt":"batch a item 0"}
{"id":"a-1","prompt":"batch a item 1"}
"#;
const BATCH_B_JSONL: &str = r#"{"id":"b-0","prompt":"batch b item 0"}
{"id":"b-1","prompt":"batch b item 1"}
"#;

/// Planted canary for the redaction-before-checkpoint test (task 206). A
/// fake, single-purpose value; never a real credential.
const CANARY: &str = "canary-live-secret-9f2"; // secret-scan: allow (planted fake secret in test fixture)

// ---------------------------------------------------------------------------
// Test double: scripted executor with optional real checkpoint writes
// ---------------------------------------------------------------------------

/// Scripted per-item behavior for `run_batch`. The runner, the batch
/// validation and the trajectory store under it are all the real crate; this
/// struct only scripts what a production executor would do, including the
/// production checkpoint order: redact first, then `write_atomic`.
struct ScriptedExecutor {
    /// Ids whose execution always fails with `RunnerError::Failed`.
    always_fail: HashSet<String>,
    /// Ids that fail on their first attempt only, then succeed (transient).
    fail_once: Mutex<HashSet<String>>,
    /// Ids whose execution parks until `cancel` is set (bounded by a
    /// deadline so a broken run cannot hang the suite).
    park_until_cancel: HashSet<String>,
    /// Ids that flip the cancel token while executing (stand-in for a user
    /// Ctrl-C arriving mid-item).
    cancel_on: HashSet<String>,
    /// Executed ids in execution order; resumed ids never appear here.
    executed: Mutex<Vec<String>>,
    /// Canned usage per id (deterministic replay); fallback when absent.
    usage_per_id: HashMap<String, Usage>,
    /// When set, every executed item writes a redacted trajectory
    /// checkpoint into this directory via the real `write_atomic`.
    checkpoint_dir: Option<PathBuf>,
}

impl ScriptedExecutor {
    fn new(checkpoint_dir: Option<PathBuf>) -> Self {
        Self {
            always_fail: HashSet::new(),
            fail_once: Mutex::new(HashSet::new()),
            park_until_cancel: HashSet::new(),
            cancel_on: HashSet::new(),
            executed: Mutex::new(Vec::new()),
            usage_per_id: HashMap::new(),
            checkpoint_dir,
        }
    }

    fn usage_for(&self, id: &str) -> Usage {
        self.usage_per_id.get(id).copied().unwrap_or(Usage {
            input_tokens: 1,
            output_tokens: 1,
        })
    }

    fn checkpoint_path(&self, id: &str) -> Option<PathBuf> {
        self.checkpoint_dir
            .as_ref()
            .map(|dir| dir.join(format!("{id}.json")))
    }

    /// Record the outcome through the REAL checkpoint path: redact first,
    /// then `write_atomic` — the order production must use (task 206).
    fn write_checkpoint(&self, item: &BatchItem, outcome: ItemOutcome, usage: Option<Usage>) {
        let Some(path) = self.checkpoint_path(item.id.as_str()) else {
            return;
        };
        let mut trajectory = Trajectory {
            format_version: TRAJECTORY_FORMAT_VERSION,
            id: item.id.to_string(),
            prompt: item.prompt.clone(),
            events: vec![TrajectoryEvent::Message {
                role: "user".into(),
                content: item.prompt.clone(),
            }],
            outcome,
            usage,
        };
        trajectory.redact_secrets();
        trajectory
            .write_atomic(&path)
            .expect("checkpoint write must succeed");
    }
}

impl ItemExecutor for ScriptedExecutor {
    fn execute(
        &self,
        item: &BatchItem,
        cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        self.executed.lock().unwrap().push(item.id.to_string());
        if self.cancel_on.contains(item.id.as_str()) {
            cancel.cancel();
        }
        let failure = if self.always_fail.contains(item.id.as_str()) {
            Some("permanent failure".to_string())
        } else if self.fail_once.lock().unwrap().remove(item.id.as_str()) {
            Some("transient failure".to_string())
        } else {
            None
        };
        if let Some(message) = failure {
            self.write_checkpoint(item, ItemOutcome::Failed(message.clone()), None);
            return Err(RunnerError::Failed {
                id: item.id.to_string(),
                message,
            });
        }
        if self.park_until_cancel.contains(item.id.as_str()) {
            // Park until cancelled; the late result is discarded by the
            // runner, which is exactly the contract under test here.
            let deadline = Instant::now() + Duration::from_secs(5);
            while !cancel.is_cancelled() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(5));
            }
            self.write_checkpoint(item, ItemOutcome::Cancelled, None);
            return Ok(None);
        }
        let usage = self.usage_for(item.id.as_str());
        self.write_checkpoint(item, ItemOutcome::Done, Some(usage));
        Ok(Some(usage))
    }
}

// ---------------------------------------------------------------------------
// Helpers (thin convenience only — all real behavior is the crate's)
// ---------------------------------------------------------------------------

fn batch_from_jsonl(fixture: &str) -> Batch {
    Batch::from_jsonl(fixture).expect("static fixture must be valid JSONL")
}

/// The ids a resume must carry: exactly the items the run completed.
fn done_ids(report: &RunReport) -> Vec<JobId> {
    report
        .results
        .iter()
        .filter(|r| r.state == JobState::Done)
        .map(|r| r.id.clone())
        .collect()
}

fn trajectory(id: &str, prompt: &str, usage: Option<Usage>) -> Trajectory {
    Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: id.to_string(),
        prompt: prompt.to_string(),
        events: vec![TrajectoryEvent::Message {
            role: "user".into(),
            content: prompt.to_string(),
        }],
        outcome: ItemOutcome::Done,
        usage,
    }
}

/// A trajectory whose real serialization is exactly `target_len` bytes.
fn oversized_trajectory(target_len: usize) -> Trajectory {
    let mut t = trajectory("oversize", "x", None);
    let base = t.to_json().len();
    assert!(
        target_len >= base,
        "requested size {target_len} is below the base serialization of {base} bytes"
    );
    t.prompt = format!("x{}", "x".repeat(target_len - base));
    assert_eq!(
        t.to_json().len(),
        target_len,
        "padding arithmetic must hit the requested size exactly"
    );
    t
}

/// `write_atomic`'s `<path>.tmp` staging file for `path`.
fn tmp_sibling(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.tmp", path.display()))
}

/// Sorted file names directly inside `dir`.
fn file_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("directory must be readable")
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

// ---------------------------------------------------------------------------
// V20 task 201 — resume an interrupted batch; only failures re-execute
// ---------------------------------------------------------------------------

/// vibe.md V20 task 201: run 1 is interrupted mid-trajectory (j0 `Done`, j1
/// `Failed`, the rest never finished). The resume passes exactly the
/// completed ids as `resume_completed`: of the already-attempted items only
/// the failure re-executes, the completed item's checkpoint is untouched,
/// and the never-started items run for the first time and complete.
#[test]
fn v201_interrupted_batch_resumes_via_resume_completed_only_failures_rerun() {
    let dir = tempfile::tempdir().expect("tempdir");
    let checkpoints = dir.path().join("checkpoints");
    std::fs::create_dir(&checkpoints).expect("checkpoint dir");

    let batch = batch_from_jsonl(FOUR_ITEMS_JSONL);
    let usage = HashMap::from([
        (
            "j0".to_string(),
            Usage {
                input_tokens: 10,
                output_tokens: 2,
            },
        ),
        (
            "j1".to_string(),
            Usage {
                input_tokens: 20,
                output_tokens: 4,
            },
        ),
        (
            "j2".to_string(),
            Usage {
                input_tokens: 30,
                output_tokens: 6,
            },
        ),
        (
            "j3".to_string(),
            Usage {
                input_tokens: 40,
                output_tokens: 8,
            },
        ),
    ]);

    // Run 1: j0 completes, j1 fails, then the run is interrupted before
    // j2/j3 finish — the trajectory store is left mid-flight.
    let mut run1_executor = ScriptedExecutor::new(Some(checkpoints.clone()));
    run1_executor.fail_once = Mutex::new(HashSet::from(["j1".to_string()]));
    run1_executor.park_until_cancel = HashSet::from(["j2".to_string(), "j3".to_string()]);
    run1_executor.usage_per_id = usage.clone();

    let cancel1 = CancelToken::new();
    let cancel_for_progress = cancel1.clone();
    let progress = move |resolved: usize, _total: usize| {
        if resolved == 2 {
            // j0 Done + j1 Failed: interrupt here.
            cancel_for_progress.cancel();
        }
    };
    let run1 = run_batch(
        &batch,
        &run1_executor,
        &RunConfig::default(),
        &cancel1,
        &[],
        Some(&progress),
    );

    assert!(run1.cancelled, "run 1 must record the interruption");
    assert_eq!(run1.results[0].state, JobState::Done);
    assert_eq!(
        run1.results[0].usage,
        Some(Usage {
            input_tokens: 10,
            output_tokens: 2,
        })
    );
    assert_eq!(run1.results[1].state, JobState::Failed);
    assert_eq!(run1.results[1].error.as_deref(), Some("transient failure"));
    for r in &run1.results[2..] {
        assert!(
            matches!(r.state, JobState::Queued | JobState::Cancelled),
            "interrupted items must be Queued or Cancelled, got {:?}",
            r.state
        );
    }
    let ran1 = run1_executor.executed.lock().unwrap().clone();
    assert!(
        ran1.len() >= 2,
        "at least j0 and j1 must have been attempted"
    );
    assert_eq!(ran1[0], "j0");
    assert_eq!(ran1[1], "j1");

    // The completed item's checkpoint holds its real result...
    let j0_path = checkpoints.join("j0.json");
    let j0_checkpoint = Trajectory::read(&j0_path).expect("completed checkpoint must be valid");
    assert_eq!(j0_checkpoint.outcome, ItemOutcome::Done);
    assert_eq!(
        j0_checkpoint.usage,
        Some(Usage {
            input_tokens: 10,
            output_tokens: 2,
        })
    );
    let j0_before = fs::read(&j0_path).expect("read checkpoint bytes");
    // ...and the failed item's checkpoint records the failure.
    let j1_checkpoint =
        Trajectory::read(&checkpoints.join("j1.json")).expect("failed checkpoint must be valid");
    assert!(matches!(j1_checkpoint.outcome, ItemOutcome::Failed(_)));

    // Run 2: resume with exactly the completed ids.
    let resume = done_ids(&run1);
    assert_eq!(resume.len(), 1, "only j0 completed before the interruption");
    assert_eq!(resume[0].as_str(), "j0");

    let mut run2_executor = ScriptedExecutor::new(Some(checkpoints.clone()));
    run2_executor.usage_per_id = usage;
    let run2 = run_batch(
        &batch,
        &run2_executor,
        &RunConfig::default(),
        &CancelToken::new(),
        &resume,
        None,
    );

    assert_eq!(
        *run2_executor.executed.lock().unwrap(),
        vec!["j1".to_string(), "j2".to_string(), "j3".to_string()],
        "resume must re-execute the failure and run the never-started items, not the completed one"
    );
    assert!(run2.results.iter().all(|r| r.state == JobState::Done));
    assert!(!run2.cancelled && run2.fatal.is_none() && !run2.budget_exhausted);
    assert_eq!(
        run2.results[0].usage,
        None,
        "resumed items carry no usage in the new report; their result lives in the earlier checkpoint"
    );
    assert_eq!(
        run2.results[1].usage,
        Some(Usage {
            input_tokens: 20,
            output_tokens: 4,
        }),
        "the retried failure really executed"
    );

    // The completed item's checkpoint was not touched by the resume...
    assert_eq!(
        fs::read(&j0_path).expect("read back"),
        j0_before,
        "resume must not rewrite completed checkpoints"
    );
    // ...and the failed item's checkpoint now records the healed outcome.
    let j1_after =
        Trajectory::read(&checkpoints.join("j1.json")).expect("retried checkpoint must be valid");
    assert_eq!(j1_after.outcome, ItemOutcome::Done);
}

// ---------------------------------------------------------------------------
// V20 task 202 — corrupt checkpoints give typed errors, never panics
// ---------------------------------------------------------------------------

/// vibe.md V20 task 202: a corrupt checkpoint file read back is a typed
/// `TrajectoryError` — `Corrupt` for bytes that are not JSON, `InvalidFormat`
/// for JSON that is not a v1 trajectory — never a panic, never a silent
/// repair. Invalid UTF-8 surfaces as the typed `Io` variant (documented
/// edge). A well-formed control file still reads back fine.
#[test]
fn v202_corrupt_checkpoint_read_gives_typed_error_never_panics() {
    let dir = tempfile::tempdir().expect("tempdir");
    let good = trajectory("job-ok", "the quick brown fox", None);
    let full = good.to_json();

    // (a) Not JSON at all: garbage, empty, and a real checkpoint cut in half.
    let corrupt_cases: Vec<(&str, &str)> = vec![
        ("garbage", "}}}{{{ not json at all {{{"),
        ("empty", ""),
        ("truncated", &full[..full.len() / 2]),
    ];
    for (name, contents) in &corrupt_cases {
        let path = dir.path().join(format!("corrupt-{name}.json"));
        fs::write(&path, contents).expect("write corrupt bytes");
        match Trajectory::read(&path) {
            Err(TrajectoryError::Corrupt(_)) => {}
            other => panic!("corrupt-{name} must be TrajectoryError::Corrupt, got {other:?}"),
        }
    }

    // (b) JSON, but not a valid v1 trajectory.
    let shape_cases: Vec<(&str, &str)> = vec![
        ("missing-fields", r#"{"format_version":1,"id":"x"}"#),
        (
            "wrong-version",
            r#"{"format_version":99,"id":"x","prompt":"p","events":[],"outcome":"done"}"#,
        ),
        ("not-an-object", "[1, 2, 3]"),
    ];
    for (name, contents) in &shape_cases {
        let path = dir.path().join(format!("shape-{name}.json"));
        fs::write(&path, contents).expect("write shape-broken bytes");
        match Trajectory::read(&path) {
            Err(TrajectoryError::InvalidFormat(_)) => {}
            other => panic!("shape-{name} must be TrajectoryError::InvalidFormat, got {other:?}"),
        }
    }

    // (c) Invalid UTF-8: still a TYPED error (the Io variant), never a panic.
    let path = dir.path().join("not-utf8.json");
    fs::write(&path, [0xFF, 0xFE, b'{', 0x00]).expect("write binary bytes");
    assert!(
        matches!(Trajectory::read(&path), Err(TrajectoryError::Io(_))),
        "invalid UTF-8 must surface as the typed Io variant"
    );

    // Positive control: a well-formed checkpoint reads back fine, so the
    // rejections above come from the corruption, not from the read path.
    let ok_path = dir.path().join("ok.json");
    good.write_atomic(&ok_path).expect("control write");
    assert_eq!(Trajectory::read(&ok_path).expect("control read"), good);
}

// ---------------------------------------------------------------------------
// V20 task 203 — per-batch trajectory storage stays under the cap
// ---------------------------------------------------------------------------

/// vibe.md V20 task 203: N trajectories written to one directory each stay
/// within `MAX_TRAJECTORY_BYTES` (the per-file cap bounds the directory's
/// total), and `write_atomic` refuses an oversize trajectory with the typed
/// `TooLarge` marker — nothing reaches disk and no temp file is left.
#[test]
fn v203_trajectory_storage_cap_bounds_every_file_written_per_batch() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = dir.path().join("trajectories");
    std::fs::create_dir(&store).expect("trajectory store");

    for i in 0..4 {
        let t = trajectory(
            &format!("job-{i:03}"),
            &format!("prompt number {i}"),
            Some(Usage {
                input_tokens: 3,
                output_tokens: 5,
            }),
        );
        t.write_atomic(&store.join(format!("job-{i:03}.json")))
            .expect("a within-cap write must succeed");
    }

    let max = MAX_TRAJECTORY_BYTES;
    let names = file_names(&store);
    assert_eq!(
        names.len(),
        4,
        "exactly the four trajectories, no artifacts"
    );
    for name in &names {
        let path = store.join(name);
        let len = fs::metadata(&path).expect("metadata").len() as usize;
        assert!(
            len <= max,
            "per-file cap violated: {name} is {len} bytes > {max}"
        );
        assert!(
            Trajectory::read(&path).is_ok(),
            "{name} must be a whole, valid trajectory"
        );
    }
    let total: usize = names
        .iter()
        .map(|n| fs::metadata(store.join(n)).unwrap().len() as usize)
        .sum();
    assert!(
        total <= 4 * max,
        "the directory total is bounded by the per-file cap"
    );

    // write_atomic refuses an oversize trajectory outright.
    let oversize = oversized_trajectory(max + 1);
    match oversize.to_json_capped() {
        Err(TrajectoryError::TooLarge {
            size,
            max: reported,
        }) => {
            assert_eq!(reported, max, "the marker carries the cap");
            assert_eq!(
                size,
                oversize.to_json().len(),
                "the marker carries the size"
            );
            assert!(size > max);
        }
        other => panic!("expected TooLarge for an oversize trajectory, got {other:?}"),
    }
    let rejected_path = store.join("oversize.json");
    match oversize.write_atomic(&rejected_path) {
        Err(TrajectoryError::TooLarge { .. }) => {}
        other => panic!("write_atomic must refuse an oversize trajectory, got {other:?}"),
    }
    assert!(
        !rejected_path.exists(),
        "an oversize trajectory must never reach disk"
    );
    assert!(
        !tmp_sibling(&rejected_path).exists(),
        "a refused write leaves no temp file behind"
    );
    assert_eq!(
        file_names(&store).len(),
        4,
        "the refused write left the store unchanged"
    );
}

// ---------------------------------------------------------------------------
// V20 task 204 — concurrent writers to different files are isolated
// ---------------------------------------------------------------------------

/// vibe.md V20 task 204: two threads run two batches concurrently, each
/// checkpointing into its own directory. Both runs complete, every
/// checkpoint is a whole valid trajectory, and no file carries the other
/// batch's ids — writers to different files are fully isolated.
#[test]
fn v204_concurrent_batch_writers_to_different_files_are_isolated() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dir_a = dir.path().join("run-a");
    let dir_b = dir.path().join("run-b");
    std::fs::create_dir(&dir_a).expect("dir a");
    std::fs::create_dir(&dir_b).expect("dir b");

    thread::scope(|scope| {
        for (batch_src, store) in [(BATCH_A_JSONL, &dir_a), (BATCH_B_JSONL, &dir_b)] {
            scope.spawn(move || {
                let batch = batch_from_jsonl(batch_src);
                let executor = ScriptedExecutor::new(Some(store.to_path_buf()));
                let report = run_batch(
                    &batch,
                    &executor,
                    &RunConfig::default(),
                    &CancelToken::new(),
                    &[],
                    None,
                );
                assert!(
                    report.results.iter().all(|r| r.state == JobState::Done),
                    "the concurrent run must complete: {report:?}"
                );
            });
        }
    });

    for (store, own_prefix, other_prefix) in [(&dir_a, "a-", "b-"), (&dir_b, "b-", "a-")] {
        let names = file_names(store);
        assert_eq!(
            names.len(),
            2,
            "each writer leaves exactly its own two checkpoints"
        );
        for name in &names {
            let path = store.join(name);
            let raw = fs::read_to_string(&path).expect("checkpoint must be readable");
            assert!(raw.contains(own_prefix), "{name} must belong to this batch");
            assert!(
                !raw.contains(other_prefix),
                "isolation violated: {name} contains the other batch's ids"
            );
            let t = Trajectory::read(&path)
                .expect("each concurrent checkpoint must be a whole valid trajectory");
            assert!(t.id.starts_with(own_prefix));
            assert_eq!(t.outcome, ItemOutcome::Done);
            assert!(
                !tmp_sibling(&path).exists(),
                "no temp file may be left behind"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// V20 task 205 — cancellation keeps partial results
// ---------------------------------------------------------------------------

/// vibe.md V20 task 205: cancel mid-run. The completed item keeps `Done`
/// AND its usage; in-flight items become `Cancelled`; never-started items
/// stay `Queued`; nothing unstarted pretends to be finished. The partial
/// results are then a usable resume base: a fresh run finishes exactly the
/// unfinished work and never re-executes the completed item.
#[test]
fn v205_cancel_mid_run_keeps_partial_results_unstarted_stay_queued() {
    let batch = batch_from_jsonl(FOUR_ITEMS_JSONL);

    // j0 completes and pulls the emergency cord mid-run; j1..j3 park until
    // the cancel reaches them (parallelism 1: at most one of them can even
    // start, and only by winning the race for the freed permit).
    let mut executor = ScriptedExecutor::new(None);
    executor.cancel_on = HashSet::from(["j0".to_string()]);
    executor.park_until_cancel =
        HashSet::from(["j1".to_string(), "j2".to_string(), "j3".to_string()]);
    executor.usage_per_id = HashMap::from([(
        "j0".to_string(),
        Usage {
            input_tokens: 5,
            output_tokens: 7,
        },
    )]);

    let run1 = run_batch(
        &batch,
        &executor,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );

    assert!(run1.cancelled, "the run must record the cancellation");
    // Completed work keeps its state AND its usage:
    assert_eq!(run1.results[0].state, JobState::Done);
    assert_eq!(
        run1.results[0].usage,
        Some(Usage {
            input_tokens: 5,
            output_tokens: 7,
        })
    );
    // Nothing unstarted may pretend to be finished:
    for r in &run1.results[1..] {
        assert!(
            matches!(r.state, JobState::Queued | JobState::Cancelled),
            "unstarted/in-flight items must be Queued or Cancelled, got {:?}",
            r.state
        );
        assert!(r.usage.is_none(), "an unstarted item must not carry usage");
    }

    // The partial results are a usable resume base.
    let resume = done_ids(&run1);
    assert_eq!(resume.len(), 1);
    assert_eq!(resume[0].as_str(), "j0");

    let executor2 = ScriptedExecutor::new(None);
    let run2 = run_batch(
        &batch,
        &executor2,
        &RunConfig::default(),
        &CancelToken::new(),
        &resume,
        None,
    );
    assert_eq!(
        *executor2.executed.lock().unwrap(),
        vec!["j1".to_string(), "j2".to_string(), "j3".to_string()],
        "the follow-up run executes exactly the unfinished work, in input order"
    );
    assert!(run2.results.iter().all(|r| r.state == JobState::Done));
    assert_eq!(
        run2.results[0].usage, None,
        "the resumed item is marked Done without re-execution"
    );
    assert!(
        run2.results[1].usage.is_some(),
        "newly executed items report usage"
    );
    assert!(!run2.cancelled && run2.fatal.is_none() && !run2.budget_exhausted);
}

// ---------------------------------------------------------------------------
// V20 task 206 — redact before the checkpoint is written
// ---------------------------------------------------------------------------

/// vibe.md V20 task 206 (canary test): with `redact_secrets()` between
/// building the trajectory and `write_atomic`, the planted canary never
/// appears in the on-disk file. An unredacted control write first proves the
/// assertion can actually detect a leak.
#[test]
fn v206_redact_secrets_before_checkpoint_keeps_planted_canary_off_disk() {
    let dir = tempfile::tempdir().expect("tempdir");
    let control = dir.path().join("unredacted-control.json");
    let checkpoint = dir.path().join("checkpoint.json");

    let mut record = Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: "job-canary".to_string(),
        prompt: format!("deploy with api_key={CANARY} now"),
        events: vec![
            TrajectoryEvent::ToolCall {
                name: "http".into(),
                args_json: format!(
                    r#"{{"url":"https://api.example.dev/v1","api_key":"{CANARY}"}}"#
                ),
            },
            TrajectoryEvent::ToolResult {
                name: "http".into(),
                output_json: format!(r#"{{"token":"{CANARY}","ok":true}}"#),
            },
            TrajectoryEvent::Message {
                role: "assistant".into(),
                content: format!("Authorization: Bearer {CANARY} accepted"),
            },
        ],
        outcome: ItemOutcome::Done,
        usage: Some(Usage {
            input_tokens: 3,
            output_tokens: 4,
        }),
    };

    // Control: WITHOUT redaction the canary reaches disk.
    record
        .clone()
        .write_atomic(&control)
        .expect("control write");
    assert!(
        fs::read_to_string(&control)
            .expect("read control")
            .contains(CANARY),
        "control must show the canary lands on disk unredacted"
    );

    // The checkpoint path: redact FIRST, then write.
    let redactions = record.redact_secrets();
    assert!(
        redactions >= 4,
        "every planted occurrence must be caught, got {redactions}"
    );
    record.write_atomic(&checkpoint).expect("checkpoint write");

    // The on-disk file never contains the secret:
    let raw = fs::read_to_string(&checkpoint).expect("read checkpoint raw");
    assert!(!raw.contains(CANARY), "canary leaked to disk: {raw}");
    assert!(
        raw.contains("[REDACTED]"),
        "the scrub marker must be on disk"
    );
    // And the file still reads back as the redacted trajectory:
    let read_back = Trajectory::read(&checkpoint).expect("redacted checkpoint must parse");
    assert_eq!(read_back, record);
    assert!(!read_back.to_json().contains(CANARY));
}

// ---------------------------------------------------------------------------
// V20 task 207 — retention: expiry by modified time, std-only
// ---------------------------------------------------------------------------

/// Retention predicate under test (task 207): a file is expirable when its
/// modified time is strictly before `cutoff`. Deliberately std-only — the
/// `filetime` crate is NOT used and no mtime is ever rewritten; the test
/// derives the cutoff from the filesystem's own clock AFTER the old files
/// are written, so they are older than the cutoff by construction.
fn older_than_cutoff(path: &Path, cutoff: SystemTime) -> bool {
    fs::metadata(path)
        .expect("retention candidate must exist")
        .modified()
        .expect("modified time must be readable")
        < cutoff
}

/// vibe.md V20 task 207: a retention filter over `std::fs::metadata`
/// modified times selects exactly the trajectories older than the cutoff;
/// deleting the selection leaves only the fresh file, which still parses.
#[test]
fn v207_retention_filter_selects_only_trajectories_older_than_cutoff() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = dir.path().join("trajectories");
    std::fs::create_dir(&store).expect("trajectory store");

    // The "old" generation: written now, aged by the wait below — no mtime
    // is ever rewritten by hand.
    for i in 0..3 {
        let t = trajectory(&format!("old-{i}"), "older than the cutoff", None);
        t.write_atomic(&store.join(format!("old-{i}.json")))
            .expect("write old trajectory");
    }
    // Wait long enough that the old files and the marker below land in
    // different seconds even on a filesystem with 1-second mtime granularity.
    thread::sleep(Duration::from_millis(1100));

    // The cutoff is read from the FILESYSTEM's own clock (a marker file's
    // mtime, placed outside the store), so timestamp flooring can never put
    // the cutoff at or below the old files: they are strictly older.
    let marker = dir.path().join(".retention-marker");
    fs::write(&marker, b"marker").expect("write marker");
    let cutoff = fs::metadata(&marker)
        .expect("marker metadata")
        .modified()
        .expect("marker mtime");

    // The fresh generation: written after the cutoff was taken.
    let fresh = trajectory("fresh-0", "written after the cutoff", None);
    fresh
        .write_atomic(&store.join("fresh-0.json"))
        .expect("write fresh trajectory");

    // The filter selects exactly the old generation.
    for i in 0..3 {
        let path = store.join(format!("old-{i}.json"));
        assert!(
            older_than_cutoff(&path, cutoff),
            "old-{i} must be selected for expiry"
        );
    }
    assert!(
        !older_than_cutoff(&store.join("fresh-0.json"), cutoff),
        "the fresh trajectory must survive the cutoff"
    );

    // Acting on the selection: delete exactly what the filter selected.
    for entry in fs::read_dir(&store).expect("read store").flatten() {
        let path = entry.path();
        if older_than_cutoff(&path, cutoff) {
            fs::remove_file(&path).expect("expire old trajectory");
        }
    }
    assert_eq!(
        file_names(&store),
        vec!["fresh-0.json".to_string()],
        "only the fresh trajectory survives retention"
    );
    assert_eq!(
        Trajectory::read(&store.join("fresh-0.json"))
            .expect("the survivor must parse")
            .id,
        "fresh-0"
    );
}

// ---------------------------------------------------------------------------
// V20 task 208 — snapshot the batch state schema
// ---------------------------------------------------------------------------

/// vibe.md V20 task 208: the report schema is stable. `RunReport`'s Debug
/// output carries its four public fields in declaration order; the serde
/// surface (`ItemResult` / `JobState` / `Usage` — `RunReport` itself is
/// Debug-only in this crate version) has exactly the pinned key sets, the
/// snake_case state vocabulary, and a pinned exact serialization.
#[test]
fn v208_run_report_schema_snapshot_debug_and_serde_fields_stable() {
    let batch = batch_from_jsonl(TWO_ITEMS_JSONL);
    let mut executor = ScriptedExecutor::new(None);
    executor.always_fail = HashSet::from(["j1".to_string()]);
    executor.usage_per_id = HashMap::from([(
        "j0".to_string(),
        Usage {
            input_tokens: 3,
            output_tokens: 5,
        },
    )]);

    let report = run_batch(
        &batch,
        &executor,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );

    // Debug shape: the four public fields, in declaration order.
    let debug = format!("{report:?}");
    assert!(
        debug.starts_with("RunReport {"),
        "unexpected Debug prefix: {debug}"
    );
    let pos = |needle: &str| {
        debug
            .find(needle)
            .unwrap_or_else(|| panic!("field {needle} missing from Debug output: {debug}"))
    };
    let (p_results, p_cancelled, p_budget, p_fatal) = (
        pos("results:"),
        pos("cancelled:"),
        pos("budget_exhausted:"),
        pos("fatal:"),
    );
    assert!(p_results < p_cancelled && p_cancelled < p_budget && p_budget < p_fatal);
    assert!(debug.contains("cancelled: false"));
    assert!(debug.contains("budget_exhausted: false"));
    assert!(debug.contains("fatal: None"));

    // Serde shape of the per-item results.
    let value = serde_json::to_value(&report.results).expect("results must serialize");
    let entries = value
        .as_array()
        .expect("results must serialize as an array");
    assert_eq!(entries.len(), 2);
    for entry in entries {
        let obj = entry
            .as_object()
            .expect("ItemResult must serialize as an object");
        let mut keys: Vec<String> = obj.keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, vec!["error", "id", "state", "usage"]);
    }
    assert_eq!(entries[0]["id"], "j0");
    assert_eq!(entries[0]["state"], "done");
    assert!(entries[0]["error"].is_null());
    let usage = entries[0]["usage"]
        .as_object()
        .expect("usage must be an object");
    let mut usage_keys: Vec<String> = usage.keys().cloned().collect();
    usage_keys.sort();
    assert_eq!(usage_keys, vec!["input_tokens", "output_tokens"]);
    assert_eq!(entries[0]["usage"]["input_tokens"].as_u64(), Some(3));
    assert_eq!(entries[0]["usage"]["output_tokens"].as_u64(), Some(5));
    assert_eq!(entries[1]["state"], "failed");
    assert_eq!(entries[1]["error"], "permanent failure");
    assert!(entries[1]["usage"].is_null());

    // Exact serialized snapshot of one result — field ORDER is pinned too
    // (the workspace pins serde_json's preserve_order feature).
    assert_eq!(
        serde_json::to_string(&report.results[0]).expect("serialize"),
        r#"{"id":"j0","state":"done","error":null,"usage":{"input_tokens":3,"output_tokens":5}}"#
    );

    // The state vocabulary itself is part of the schema (snake_case).
    let mut names: Vec<String> = [
        JobState::Queued,
        JobState::Running,
        JobState::Done,
        JobState::Failed,
        JobState::Cancelled,
    ]
    .iter()
    .map(|s| serde_json::to_string(s).expect("state must serialize"))
    .collect();
    names.sort();
    assert_eq!(
        names,
        vec![
            "\"cancelled\"",
            "\"done\"",
            "\"failed\"",
            "\"queued\"",
            "\"running\"",
        ]
    );
}

// ---------------------------------------------------------------------------
// V20 task 209 — fixture-driven replay without a live caller
// ---------------------------------------------------------------------------

/// The canned replay executor for task 209: deterministic per-id usage, no
/// network, no live caller.
fn replay_executor() -> ScriptedExecutor {
    let mut executor = ScriptedExecutor::new(None);
    executor.usage_per_id = HashMap::from([
        (
            "job-001".to_string(),
            Usage {
                input_tokens: 11,
                output_tokens: 3,
            },
        ),
        (
            "job-002".to_string(),
            Usage {
                input_tokens: 7,
                output_tokens: 2,
            },
        ),
        (
            "job-003".to_string(),
            Usage {
                input_tokens: 5,
                output_tokens: 9,
            },
        ),
    ]);
    executor
}

/// vibe.md V20 task 209: the shipped fixture loads through the real
/// `Batch::load`, runs through the real `run_batch` with a canned executor,
/// and the report matches the fixture exactly; a second replay with a fresh
/// executor is identical — no live caller on either pass.
#[test]
fn v209_fixture_driven_replay_runs_without_a_live_caller() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample_batch.jsonl");
    assert!(
        fixture.exists(),
        "shipped fixture must exist: {}",
        fixture.display()
    );

    let batch = Batch::load(&fixture).expect("the shipped fixture must parse");
    let ids: Vec<&str> = batch.items().iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, vec!["job-001", "job-002", "job-003"]);

    let config = RunConfig {
        parallelism: 2,
        ..Default::default()
    };
    let executor = replay_executor();
    let run1 = run_batch(&batch, &executor, &config, &CancelToken::new(), &[], None);

    assert_eq!(
        run1.results
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        ids,
        "one result per fixture item, in input order"
    );
    assert!(run1.results.iter().all(|r| r.state == JobState::Done));
    for r in &run1.results {
        assert_eq!(
            r.usage,
            Some(executor.usage_for(r.id.as_str())),
            "usage must match the canned replay values"
        );
    }
    assert!(!run1.cancelled && !run1.budget_exhausted && run1.fatal.is_none());

    // Replaying the same fixture with a fresh executor is deterministic.
    let run2 = run_batch(
        &batch,
        &replay_executor(),
        &config,
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(run1.results, run2.results, "replay must be deterministic");
}

// ---------------------------------------------------------------------------
// V20 task 210 — durability limits, documented and exercised end to end
// ---------------------------------------------------------------------------

/// vibe.md V20 task 210: the durability limits the module header documents,
/// exercised in one pass — run with a failure → redacted checkpoints →
/// corrupt one on disk → typed error, never a panic → resume → only the
/// failure re-executes → every checkpoint valid again.
#[test]
fn v210_durability_limits_documented_by_this_suite() {
    let dir = tempfile::tempdir().expect("tempdir");
    let checkpoints = dir.path().join("checkpoints");
    std::fs::create_dir(&checkpoints).expect("checkpoint dir");

    let batch = batch_from_jsonl(FOUR_ITEMS_JSONL);
    let usage = HashMap::from([
        (
            "j0".to_string(),
            Usage {
                input_tokens: 10,
                output_tokens: 2,
            },
        ),
        (
            "j1".to_string(),
            Usage {
                input_tokens: 20,
                output_tokens: 4,
            },
        ),
        (
            "j2".to_string(),
            Usage {
                input_tokens: 30,
                output_tokens: 6,
            },
        ),
        (
            "j3".to_string(),
            Usage {
                input_tokens: 40,
                output_tokens: 8,
            },
        ),
    ]);

    let mut first_run = ScriptedExecutor::new(Some(checkpoints.clone()));
    first_run.fail_once = Mutex::new(HashSet::from(["j1".to_string()]));
    first_run.usage_per_id = usage.clone();
    let run1 = run_batch(
        &batch,
        &first_run,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(run1.results[1].state, JobState::Failed);
    assert_eq!(
        run1.results
            .iter()
            .filter(|r| r.state == JobState::Done)
            .count(),
        3,
        "the other three items complete"
    );

    // Every checkpoint written so far is whole and records success.
    for name in ["j0", "j2", "j3"] {
        let t = Trajectory::read(&checkpoints.join(format!("{name}.json")))
            .expect("checkpoint must parse");
        assert_eq!(t.outcome, ItemOutcome::Done);
    }

    // Corrupt one checkpoint on disk (the durability edge): reading it back
    // is a typed error, never a panic, never a silent repair.
    let corrupted = checkpoints.join("j1.json");
    fs::write(&corrupted, "{{{ not json").expect("corrupt the checkpoint");
    assert!(matches!(
        Trajectory::read(&corrupted),
        Err(TrajectoryError::Corrupt(_))
    ));

    // Resume with the completed ids: only the failure re-executes, and its
    // corrupted checkpoint is rewritten whole.
    let resume = done_ids(&run1);
    assert_eq!(
        resume.iter().map(|j| j.as_str()).collect::<Vec<_>>(),
        vec!["j0", "j2", "j3"]
    );
    let mut second_run = ScriptedExecutor::new(Some(checkpoints.clone()));
    second_run.usage_per_id = usage;
    let run2 = run_batch(
        &batch,
        &second_run,
        &RunConfig::default(),
        &CancelToken::new(),
        &resume,
        None,
    );
    assert_eq!(
        *second_run.executed.lock().unwrap(),
        vec!["j1".to_string()],
        "only the failed item is re-executed"
    );
    assert!(run2.results.iter().all(|r| r.state == JobState::Done));
    assert_eq!(
        run2.results[0].usage, None,
        "resumed items carry no usage in the new report"
    );

    // Every checkpoint is valid again, and the rewritten one is Done.
    for name in ["j0", "j1", "j2", "j3"] {
        let t = Trajectory::read(&checkpoints.join(format!("{name}.json")))
            .expect("checkpoint must parse after the resume");
        if name == "j1" {
            assert_eq!(t.outcome, ItemOutcome::Done);
        }
    }
}
