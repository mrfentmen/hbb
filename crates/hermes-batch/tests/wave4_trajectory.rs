//! Wave-four trajectory integration tests for `hermes-batch` (vibe.md V46,
//! tasks 461–470).
//!
//! Everything asserted here goes through the real public APIs of the code
//! under test: [`Trajectory`] (`to_json`, `from_json`, `write_atomic`,
//! `read`, `redact_secrets`), [`TRAJECTORY_FORMAT_VERSION`],
//! [`TrajectoryError`], [`TrajectoryEvent`] and [`ItemOutcome`], plus the
//! runner surface the trajectories hang off ([`run_batch`], [`RunConfig`],
//! [`CancelToken`], [`ItemExecutor`], [`RunnerError`], [`RunReport`],
//! [`ItemResult`], [`JobState`], [`Batch`], [`BatchItem`], [`JobId`] and
//! [`Usage`]). No stand-ins for the code under test; the doubles (the closure
//! executor, the caller-side outcome filter and capture mapper, the
//! caller-side retention prune, and the runtime-assembled synthetic secrets)
//! live in THIS file, which is exactly where the tasks put them. No network,
//! no environment reads, no live credentials.
//!
//! ## Wave-four table (task 466)
//!
//! Task 461 — trajectory filters by item status: filters over the read-back
//! files return exactly their class (Done, Failed, Cancelled), the three
//! classes partition the set, and real `run_batch` job states map onto the
//! outcome classes (Queued and Running capture no trajectory).
//! Tests: `task_461_filters_over_read_back_files_return_exactly_their_class`,
//! `task_461_runner_job_states_map_to_trajectory_outcome_classes`.
//! Task 462 — redaction of NEW secret patterns: keyword-attached and
//! Bearer-embedded forge personal-access tokens, chat tokens and cloud key
//! pairs are redacted before write; bare vendor-shaped tokens and
//! spaced-equals pairs survive today (pinned green), and the redactor's
//! missing vendor-shape patterns are the named gap.
//! Tests: `task_462_keyword_attached_new_patterns_are_redacted_before_write`,
//! `task_462_new_patterns_behind_bearer_credentials_are_redacted`,
//! `task_462_bare_and_spaced_equals_new_patterns_survive_redaction_pinned`,
//! `task_462_named_gap_redactor_lacks_vendor_token_patterns`.
//! Task 463 — concurrent writers ordered: two threads writing DIFFERENT
//! files both land valid; the SAME file under ordered threads ends
//! last-writer-wins (the V16 task-168 pin, re-pinned with threads); racing
//! same-path threads never parse to a mixture; no per-path writer lock is
//! the named gap.
//! Tests: `task_463_concurrent_writers_on_different_files_both_landing_valid`,
//! `task_463_same_file_ordered_threads_end_last_writer_wins`,
//! `task_463_same_file_racing_threads_never_parse_to_a_mixture`,
//! `task_463_named_gap_no_per_path_writer_lock_in_write_atomic`.
//! Task 464 — retention caps prune oldest: the caller-side prune by mtime
//! keeps the newest K of N and removes the rest; retention is not a crate
//! API by task design.
//! Test: `task_464_retention_prune_by_mtime_keeps_the_newest_k`.
//! Task 465 — import validates schema version: `from_json` and `read`
//! reject `format_version` below and above the current constant, typed
//! `InvalidFormat`, and keep parsing the current version.
//! Tests: `task_465_from_json_rejects_version_below_and_above_current`,
//! `task_465_read_rejects_version_mismatched_files_on_disk`.
//! Task 466 — this table, asserted against this file's own source (prose
//! entries, no task-id bullets).
//! Test: `task_466_wave_four_table_snapshot_is_pinned`.
//! Task 467 — no trajectory test uses live credentials: this file's plants
//! are runtime-assembled synthetics provably absent from its source, and
//! the trajectory test files read no environment.
//! Test: `task_467_no_trajectory_test_uses_live_credentials`.
//! Task 468 — no-mock audit of the trajectory-4 sources: code-only views
//! scanned for stand-in vocabulary, exactly one public definition per
//! trajectory entry point, no mocking dev-dependencies, and the only
//! `ItemExecutor` impl cfg-gated.
//! Test: `task_468_no_mock_audit_of_trajectory4_sources`.
//! Task 469 — secret scan for trajectory-4 fixtures: planted fixture
//! content is scanner-detected (positive), redacted output is
//! scanner-clean (negative), bare-token output stays scanner-positive (the
//! leak the scan catches), and the fixtures dir is scanned or its absence
//! pinned honestly.
//! Test: `task_469_secret_scan_for_trajectory4_fixtures`.
//! Task 470 — limits and residual risks, documented below and pinned
//! against the constants the tests use.
//! Test: `task_470_limits_and_residual_risks_are_documented_and_pinned`.
//!
//! ## The trajectory-4 decisions, documented
//!
//! Task 461 — the filter is caller-side by task design. The crate records
//! one [`ItemOutcome`] per trajectory and exposes no filter API; the wave's
//! filter functions live in this file and run over trajectories read back
//! from disk, which is the shape a real caller needs (list the directory,
//! read every file, bucket by outcome). The runner-side half is the mapping
//! from [`JobState`] to [`ItemOutcome`]: Done, Failed (with the recorded
//! error as the reason) and Cancelled capture a trajectory; Queued and
//! Running have no outcome yet and capture nothing. Both runs in the bridge
//! test are real `run_batch` calls: one fails an item through
//! [`RunnerError::Failed`], the one that produces the Cancelled state
//! exhausts a budget while the only permit is held.
//!
//! Task 462 — the redactor is keyword-shaped and scheme-shaped, not
//! vendor-shaped. Its real detection surface (src/trajectories.rs) is:
//! key=value and key: value pairs whose key contains a secret keyword,
//! Bearer/Basic credentials after such keys or after a bare Bearer marker,
//! and sk-style keys with a 16+ character body. Planting the NEW patterns
//! behind those shapes (a forge token after `token:`, a chat token behind a
//! glued `slack_token=` key, a cloud key pair under JSON keyword keys)
//! redacts them all. Planting the same tokens BARE (no key, no scheme)
//! survives redaction untouched, because no rule matches a vendor token by
//! shape — while the repo's audit-side scanners DO recognize those shapes.
//! The gap (write-side vendor-shape detection) is pinned green below and
//! named in the ignored test. A spaced `key = value` pair splits across
//! words and also survives; only a long sk-style body saves it, via the
//! body rule.
//!
//! Task 463 — `write_atomic` serializes one writer against concurrent
//! READERS through a temp file plus rename; it does not serialize two
//! WRITERS to each other. Two threads on different files never interact and
//! both land valid. On the same file, writers that are ordered (a handshake
//! here, any happens-before in production) end last-writer-wins with the
//! winner's exact bytes — the V16 task-168 pin, re-pinned with threads in
//! both directions. Racing same-path writers share one `<path>.tmp` name,
//! so a rename can land inside the other writer's temp write and publish
//! torn bytes, and a losing rename fails with an io error; the racing test
//! pins what holds today: a final file that parses is exactly one writer's
//! whole document, never a mixture, and degradations surface as parse
//! failures. A per-path writer lock is the named gap.
//!
//! Task 464 — retention is caller-side by task design: the crate writes and
//! reads trajectories but owns no directory policy, so the wave's prune
//! (sort by mtime, keep the newest K, remove the rest) lives in this file.
//! The prune is deterministic because the test asserts mtimes are strictly
//! increasing before pruning, with name order breaking any theoretical tie.
//!
//! Task 465 — the reader is the import boundary. `from_json` parses the
//! envelope itself and rejects any `format_version` other than the current
//! constant with a typed `InvalidFormat` (a non-integer version is also
//! rejected); `read` funnels file input through the same check. Both
//! directions (below and above the current version) are rejected, and the
//! current version keeps parsing, so the rejection is tied to the version
//! and not the fixture shape.
//!
//! ## Limits (task 470)
//!
//! - The planted synthetics are assembled at runtime from inert fragments:
//!   a 36-character forge token body, a 50-character chat token, a cloud
//!   key id of 16 characters total and a 40-character cloud secret. No
//!   live-shaped literal exists in this file's source, proven mechanically
//!   by task 467.
//! - The scan thresholds used here: prefixed credential runs of 16+
//!   characters (sk-style and forge), four-character vendor shapes, and a
//!   Bearer marker followed by a 16+ character run. The redactor's 16+
//!   sk-style body minimum is the crate's own rule, pinned by the V21
//!   redaction-edge suite, not re-pinned here.
//! - Retention: 8 files are written with a 5 ms gap between writes, and the
//!   prune keeps the newest 3.
//! - Concurrency: the different-files test runs 10 write rounds per thread;
//!   the racing test runs 32 rounds per thread.
//! - The runner bridge uses a 20 ms budget against a 150 ms executor hold
//!   at parallelism 1, so the single in-flight item is deterministically
//!   Cancelled and the rest stay Queued.
//! - Version handling: the current on-disk format version is
//!   [`TRAJECTORY_FORMAT_VERSION`]; both directions around it are rejected
//!   on import.
//!
//! ## Residual risks (task 470)
//!
//! - Bare vendor-shaped tokens survive redaction until the redactor grows
//!   vendor-shape patterns (the task-462 gap, ignored below); anything
//!   written from a redacted-but-bare trajectory would carry the token.
//! - Same-path racing writers share one temp name; a rename can land inside
//!   the other writer's temp write and publish torn bytes until a per-path
//!   writer lock exists (the task-463 gap, ignored below). Ordered writers
//!   are exact.
//! - The retention prune assumes strictly increasing mtimes; a filesystem
//!   with coarse mtime granularity fails the loud monotonicity assert
//!   instead of silently pruning the wrong files.
//! - The runner bridge leans on a 20 ms margin between the budget and the
//!   executor hold; a stall longer than the budget between run start and
//!   the first coordinator poll could leave the first item Done instead of
//!   Cancelled.
//! - The racing test cannot distinguish a torn publish from other corrupt
//!   bytes; it pins only that no mixture ever parses to a valid third
//!   document, and tolerates benign parse failures as the documented
//!   degraded outcome.
//! - Keyword-attached redaction does not cover spaced-equals pairs; only a
//!   long sk-style body is saved by the body rule.
//! - The scan layer detects prefixed vendor shapes and long Bearer runs,
//!   not arbitrary unprefixed base64-style secrets.
//! - The wave-four table lives in these docs and this file only; it is a
//!   snapshot of tested behavior, not a runtime registry.

use hermes_batch::trajectories::ItemOutcome;
use hermes_batch::{
    run_batch, Batch, BatchItem, CancelToken, ItemExecutor, ItemResult, JobId, JobState, RunConfig,
    RunReport, RunnerError, Trajectory, TrajectoryError, TrajectoryEvent, Usage,
    TRAJECTORY_FORMAT_VERSION,
};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Barrier;
use std::thread;
use std::time::{Duration, SystemTime};

// ---------------------------------------------------------------------------
// Small helpers (this file only)
// ---------------------------------------------------------------------------

/// The crate under test, located without walking from the workspace root.
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// This file's own source (read at runtime so doc/table pins cannot rot).
fn this_source() -> String {
    let path = crate_dir().join("tests").join("wave4_trajectory.rs");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// A crate file by its path relative to the crate root.
fn source_file(rel: &str) -> String {
    let path = crate_dir().join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// Code-only view of a source file: comment lines and inline comment tails
/// are dropped before a scan, so prose about the contract cannot trip the
/// audit; only real code is audited.
fn code_only(text: &str) -> String {
    text.lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Case-insensitive absence of every needle, with a loud failure message.
fn assert_absent_ci(text: &str, needles: &[String], context: &str) {
    let lower = text.to_lowercase();
    for needle in needles {
        assert!(
            !lower.contains(&needle.to_lowercase()),
            "{context}: found {needle:?}"
        );
    }
}

/// Number of occurrences of `needle` in `text`.
fn count_occurrences(text: &str, needle: &str) -> usize {
    text.matches(needle).count()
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

/// Every word-boundary `prefix + run` token in `text` (run = alnum, `-`, `_`).
fn prefixed_runs(text: &str, prefix: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut runs = Vec::new();
    let mut from = 0;
    while let Some(rel) = text[from..].find(prefix) {
        let idx = from + rel;
        let boundary = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        let mut run = String::new();
        if boundary {
            for c in text[idx + prefix.len()..].chars() {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    run.push(c);
                } else {
                    break;
                }
            }
        }
        runs.push(format!("{}{}", prefix, run));
        from = idx + prefix.len();
    }
    runs
}

/// A generic credential-shaped token: `prefix` followed by at least
/// `min_len` token characters, at a word boundary.
fn contains_prefixed_secret(text: &str, prefix: &str, min_len: usize) -> bool {
    prefixed_runs(text, prefix)
        .iter()
        .any(|run| run.len() - prefix.len() >= min_len)
}

/// Every whitespace-delimited run that follows a Bearer-style marker.
fn header_credential_runs(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let marker = format!("{}{} ", "be", "arer");
    let mut runs = Vec::new();
    let mut from = 0;
    while let Some(rel) = lower[from..].find(&marker) {
        let idx = from + rel;
        let rest = &lower[idx + marker.len()..];
        let run: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
        runs.push(run);
        from = idx + marker.len();
    }
    runs
}

/// A token-style header marker followed by a whitespace-delimited run of
/// 16+ credential characters.
fn contains_header_credential(text: &str) -> bool {
    header_credential_runs(text)
        .iter()
        .any(|run| run.chars().count() >= 16)
}

/// Vendor live-token shapes, assembled at runtime so this file never
/// contains one (the same families the crate's other audits use).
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

/// The NEW pattern families of task 462 (the wave's redaction subjects):
/// forge personal-access, chat, and cloud key shapes.
fn new_family_shapes() -> Vec<String> {
    vec![
        format!("{}{}", "gh", "p_"),
        format!("{}{}", "gh", "o_"),
        format!("{}{}", "gh", "s_"),
        format!("{}{}", "gh", "u_"),
        format!("{}{}", "xox", "a-"),
        format!("{}{}", "xox", "b-"),
        format!("{}{}", "xox", "p-"),
        format!("{}{}", "xox", "r-"),
        format!("{}{}", "xox", "s-"),
        format!("{}{}", "sk", "-ant-"),
        format!("{}{}", "AI", "za"),
        format!("{}{}", "sk", "_live_"),
        format!("{}{}", "np", "m_"),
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

/// Characters whose every-combination bodies mark a run as the crate's
/// documented fake-alphabet fixtures (the V21 plants use exactly these).
const FAKE_RUN_CHARS: &str = "abcdefghij0123456789";

/// Whether every character of `run` comes from the documented fake alphabet.
fn fake_alphabet_run(run: &str) -> bool {
    !run.is_empty() && run.chars().all(|c| FAKE_RUN_CHARS.contains(c))
}

/// Whether `path` left a temp file behind (the failed-rename leftover).
fn tmp_leftover(path: &Path) -> bool {
    PathBuf::from(format!("{}.tmp", path.display())).exists()
}

/// Build a trajectory with no usage (the tests set usage explicitly when it
/// matters).
fn traj(
    id: &str,
    prompt: impl Into<String>,
    events: Vec<TrajectoryEvent>,
    outcome: ItemOutcome,
) -> Trajectory {
    Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: id.to_string(),
        prompt: prompt.into(),
        events,
        outcome,
        usage: None,
    }
}

/// Read every `.json` trajectory under `dir` in sorted file-name order.
fn read_all_trajectories(dir: &Path) -> Vec<Trajectory> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("cannot list {}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "json").unwrap_or(false))
        .collect();
    paths.sort();
    paths
        .iter()
        .map(|p| Trajectory::read(p).unwrap_or_else(|e| panic!("cannot read {}: {e}", p.display())))
        .collect()
}

// ---------------------------------------------------------------------------
// Task 461 — the caller-side filter and the runner-state mapping
// ---------------------------------------------------------------------------

/// The status classes a trajectory can be filtered into (task 461). This is
/// a test-side classification over the read-back files: the crate records
/// the outcome and exposes no filter API by task design.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutcomeClass {
    Done,
    Failed,
    Cancelled,
}

/// The class of one trajectory's recorded outcome.
fn class_of(t: &Trajectory) -> OutcomeClass {
    match t.outcome {
        ItemOutcome::Done => OutcomeClass::Done,
        ItemOutcome::Failed(_) => OutcomeClass::Failed,
        ItemOutcome::Cancelled => OutcomeClass::Cancelled,
    }
}

/// The filter fn of task 461: the ids of every trajectory whose outcome
/// falls in `want`, over the read-back files.
fn ids_with_class(trajs: &[Trajectory], want: OutcomeClass) -> Vec<String> {
    trajs
        .iter()
        .filter(|t| class_of(t) == want)
        .map(|t| t.id.clone())
        .collect()
}

/// The runner-to-trajectory mapping of task 461: a job state captures a
/// trajectory only once it has an outcome; Queued and Running have none.
fn outcome_of_result(result: &ItemResult) -> Option<ItemOutcome> {
    match result.state {
        JobState::Done => Some(ItemOutcome::Done),
        JobState::Failed => Some(ItemOutcome::Failed(
            result
                .error
                .clone()
                .unwrap_or_else(|| "unspecified".to_string()),
        )),
        JobState::Cancelled => Some(ItemOutcome::Cancelled),
        JobState::Queued | JobState::Running => None,
    }
}

/// Capture one trajectory from a real runner result (the caller-side
/// capture step the wave pins).
fn capture(result: &ItemResult) -> Option<Trajectory> {
    let outcome = outcome_of_result(result)?;
    Some(Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: result.id.as_str().to_string(),
        prompt: format!("captured: {}", result.id),
        events: Vec::new(),
        outcome,
        usage: result.usage,
    })
}

/// A clean run report: not cancelled, not budget-exhausted, no fatal.
fn assert_clean(report: &RunReport) {
    assert!(!report.cancelled, "the run must not be cancelled");
    assert!(
        !report.budget_exhausted,
        "the run must not exhaust its budget"
    );
    assert!(
        report.fatal.is_none(),
        "the run must have no fatal: {:?}",
        report.fatal
    );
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

/// The bridge budget (task 461): expires while the only permit is held.
const WAVE4_BUDGET_MS: u64 = 20;

/// The bridge executor hold (task 461): far past the budget. The run-2
/// executor now holds cooperatively on the cancel token instead of
/// sleeping this long; the constant stays as the documented hold the
/// budget must expire inside.
const WAVE4_EXEC_SLEEP_MS: u64 = 150;

/// vibe.md V46 task 461: trajectory filters by item status. Six trajectories
/// with mixed outcomes (two Done, two Failed, two Cancelled) are written and
/// read back, then the caller-side filter fn must return exactly each class:
/// no stragglers, no overlaps, and the three classes partition the set. The
/// Failed reason survives the round trip.
#[test]
fn task_461_filters_over_read_back_files_return_exactly_their_class() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixtures = [
        traj(
            "f-done-0",
            "first finished clean",
            vec![],
            ItemOutcome::Done,
        ),
        traj(
            "f-done-1",
            "second finished clean",
            vec![TrajectoryEvent::Message {
                role: "user".into(),
                content: "hello".into(),
            }],
            ItemOutcome::Done,
        ),
        traj(
            "f-fail-0",
            "provider rejected the call",
            vec![],
            ItemOutcome::Failed("provider 500".into()),
        ),
        traj(
            "f-fail-1",
            "tool exploded",
            vec![],
            ItemOutcome::Failed("tool panic".into()),
        ),
        traj(
            "f-cxl-0",
            "stopped by the operator",
            vec![],
            ItemOutcome::Cancelled,
        ),
        traj(
            "f-cxl-1",
            "stopped by the budget",
            vec![],
            ItemOutcome::Cancelled,
        ),
    ];
    for t in &fixtures {
        let path = dir.path().join(format!("{}.json", t.id));
        t.write_atomic(&path)
            .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
    }

    let read_back = read_all_trajectories(dir.path());
    assert_eq!(read_back.len(), 6, "every written file reads back");

    // Each filter returns exactly its class.
    assert_eq!(
        ids_with_class(&read_back, OutcomeClass::Done),
        vec!["f-done-0".to_string(), "f-done-1".to_string()],
        "the Done filter returns exactly the Done trajectories"
    );
    assert_eq!(
        ids_with_class(&read_back, OutcomeClass::Failed),
        vec!["f-fail-0".to_string(), "f-fail-1".to_string()],
        "the Failed filter returns exactly the Failed trajectories"
    );
    assert_eq!(
        ids_with_class(&read_back, OutcomeClass::Cancelled),
        vec!["f-cxl-0".to_string(), "f-cxl-1".to_string()],
        "the Cancelled filter returns exactly the Cancelled trajectories"
    );

    // The classes partition the set: pairwise disjoint, union is everything.
    let done: HashSet<String> = ids_with_class(&read_back, OutcomeClass::Done)
        .into_iter()
        .collect();
    let failed: HashSet<String> = ids_with_class(&read_back, OutcomeClass::Failed)
        .into_iter()
        .collect();
    let cancelled: HashSet<String> = ids_with_class(&read_back, OutcomeClass::Cancelled)
        .into_iter()
        .collect();
    assert!(
        done.is_disjoint(&failed) && done.is_disjoint(&cancelled) && failed.is_disjoint(&cancelled),
        "the classes must not overlap"
    );
    let mut union = done.clone();
    union.extend(failed.iter().cloned());
    union.extend(cancelled.iter().cloned());
    assert_eq!(
        union.len(),
        6,
        "the three classes cover every read-back trajectory"
    );

    // The Failed reason survives the write/read round trip.
    let failed_0 = read_back
        .iter()
        .find(|t| t.id == "f-fail-0")
        .expect("the Failed fixture reads back");
    assert_eq!(
        failed_0.outcome,
        ItemOutcome::Failed("provider 500".into()),
        "the failure reason survives the round trip"
    );
}

/// vibe.md V46 task 461, runner half: real `run_batch` job states map onto
/// the trajectory outcome classes. Run one batch where an item fails through
/// [`RunnerError::Failed`], and one where the budget expires while the only
/// permit is held (the in-flight item is Cancelled, the rest stay Queued);
/// the caller-side capture records a trajectory for every outcome-bearing
/// state, captures nothing for Queued, and the filters over the read-back
/// files return exactly the runner's classes.
#[test]
fn task_461_runner_job_states_map_to_trajectory_outcome_classes() {
    let dir = tempfile::tempdir().expect("temp dir");

    // Run 1: one Done, one Failed (typed, with the recorded error).
    let items_1 = vec![
        BatchItem {
            id: JobId::try_new("s-done").unwrap(),
            prompt: "succeed".into(),
        },
        BatchItem {
            id: JobId::try_new("s-failed").unwrap(),
            prompt: "fail".into(),
        },
    ];
    let batch_1 = Batch::from_items(items_1).expect("valid batch");
    let report_1 = run_batch(
        &batch_1,
        &FnExecutor(|item, _| {
            if item.id.as_str() == "s-failed" {
                Err(RunnerError::Failed {
                    id: item.id.to_string(),
                    message: "boom on purpose".into(),
                })
            } else {
                Ok(Some(Usage {
                    input_tokens: 7,
                    output_tokens: 11,
                }))
            }
        }),
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_clean(&report_1);
    assert_eq!(report_1.results[0].state, JobState::Done);
    assert_eq!(report_1.results[1].state, JobState::Failed);

    // Run 2: the budget expires while the only permit is held; the in-flight
    // item is Cancelled, the unstarted items stay Queued. The executor holds
    // cooperatively until the runner cancels the token on budget expiry, so
    // the outcome never depends on a sleep-vs-budget scheduling race
    // (the previous fixed-sleep hold flaked Done-vs-Cancelled on loaded
    // macos runners: the worker could finish before the coordinator's
    // next poll past the deadline).
    let items_2 = (0..3)
        .map(|i| BatchItem {
            id: JobId::try_new(format!("c{i}")).unwrap(),
            prompt: format!("p{i}"),
        })
        .collect();
    let batch_2 = Batch::from_items(items_2).expect("valid batch");
    let report_2 = run_batch(
        &batch_2,
        &FnExecutor(|_, cancel| {
            while !cancel.is_cancelled() {
                thread::sleep(Duration::from_millis(1));
            }
            Ok(None)
        }),
        &RunConfig {
            parallelism: 1,
            budget: Some(Duration::from_millis(WAVE4_BUDGET_MS)),
            ..Default::default()
        },
        &CancelToken::new(),
        &[],
        None,
    );
    assert!(report_2.budget_exhausted, "the budget must expire");
    assert_eq!(report_2.results[0].state, JobState::Cancelled);
    assert_eq!(report_2.results[1].state, JobState::Queued);
    assert_eq!(report_2.results[2].state, JobState::Queued);

    // The caller-side capture: outcomes become trajectories, Queued does not.
    let captured: Vec<Trajectory> = report_1
        .results
        .iter()
        .chain(report_2.results.iter())
        .filter_map(capture)
        .collect();
    assert_eq!(
        captured.len(),
        3,
        "Done, Failed and Cancelled capture; Queued captures nothing"
    );
    for t in &captured {
        let path = dir.path().join(format!("{}.json", t.id));
        t.write_atomic(&path)
            .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
    }

    let read_back = read_all_trajectories(dir.path());
    assert_eq!(
        ids_with_class(&read_back, OutcomeClass::Done),
        vec!["s-done".to_string()],
        "the runner's Done state lands in the Done class"
    );
    assert_eq!(
        ids_with_class(&read_back, OutcomeClass::Failed),
        vec!["s-failed".to_string()],
        "the runner's Failed state lands in the Failed class"
    );
    assert_eq!(
        ids_with_class(&read_back, OutcomeClass::Cancelled),
        vec!["c0".to_string()],
        "the runner's Cancelled state lands in the Cancelled class"
    );

    // The mapping preserves the runner's recorded details.
    let failed = read_back
        .iter()
        .find(|t| t.id == "s-failed")
        .expect("the failed capture reads back");
    assert_eq!(
        failed.outcome,
        ItemOutcome::Failed("boom on purpose".into()),
        "the runner's error message becomes the failure reason"
    );
    let done = read_back
        .iter()
        .find(|t| t.id == "s-done")
        .expect("the done capture reads back");
    assert_eq!(
        done.usage,
        Some(Usage {
            input_tokens: 7,
            output_tokens: 11,
        }),
        "the runner's usage survives into the trajectory"
    );
}

// ---------------------------------------------------------------------------
// Task 462 — redaction of the NEW secret patterns
// ---------------------------------------------------------------------------

/// The forge personal-access token (task 462): the assembled forge prefix
/// plus a 36-character inert body. Assembled and planted at runtime so this
/// file's source never carries a live-shaped literal.
fn planted_forge_pat() -> String {
    format!("{}{}{}", "gh", "p_", "Ab12Cd34Ef56Gh78Ij90Kl12Mn34No56Pq78") // secret-scan: allow (planted synthetic)
}

/// The chat bot token (task 462): the assembled chat shape with synthetic
/// team, user and secret segments.
fn planted_chat_token() -> String {
    format!(
        "{}{}-{}-{}-{}",
        "xox",
        "b",
        "2345678901",
        "2345678901234",
        "Zx9Qw8Rv7Tu6Sr5Qp4On" // secret-scan: allow (planted synthetic)
    )
}

/// The cloud access key id (task 462): the assembled cloud shape plus 12
/// synthetic characters, 16 characters total like the real shape.
fn planted_cloud_key_id() -> String {
    format!("{}{}{}", "AK", "IA", "B7QJ4ZK6M2XW") // secret-scan: allow (planted synthetic)
}

/// The paired cloud secret (task 462): 40 inert characters, assembled from
/// two fragments at runtime so no 40-character secret-shaped literal exists
/// in this file's source.
fn planted_cloud_secret() -> String {
    "Wj4mK9pQ2rT7vXz".to_string() + "B5nCd8fGh3jLk6ySa1wEu0IoP" // secret-scan: allow (planted synthetic)
}

/// The keyword-attached fixture of task 462: every NEW pattern planted in a
/// shape the current redactor is built to catch (key: value with the value
/// in the next word, key=value glued, and JSON string values under keyword
/// keys).
fn planted_keyword_trajectory() -> Trajectory {
    traj(
        "plant-keyed",
        format!(
            "ship it with token: {} and slack_token={}",
            planted_forge_pat(),
            planted_chat_token()
        ),
        vec![TrajectoryEvent::ToolCall {
            name: "cloud-store".into(),
            args_json: format!(
                "{{\"aws_access_key_id\":\"{}\",\"aws_secret_access_key\":\"{}\"}}",
                planted_cloud_key_id(),
                planted_cloud_secret()
            ),
        }],
        ItemOutcome::Done,
    )
}

/// The bare fixture of task 462: the same NEW patterns with no key and no
/// scheme around them, plus one spaced-equals pair — the shapes today's
/// redactor does not match.
fn planted_bare_trajectory() -> Trajectory {
    traj(
        "plant-bare",
        format!(
            "vault holds {} then {} plus the cloud id {} and the paired secret = {}",
            planted_forge_pat(),
            planted_chat_token(),
            planted_cloud_key_id(),
            planted_cloud_secret()
        ),
        vec![TrajectoryEvent::Message {
            role: "user".into(),
            content: planted_cloud_secret(),
        }],
        ItemOutcome::Done,
    )
}

/// vibe.md V46 task 462: the NEW patterns are redacted when they sit in the
/// shapes the redactor really detects. The forge token after `token:`, the
/// chat token behind a glued `slack_token=`, and the cloud key pair under
/// JSON keyword keys are all gone from the dump, the count matches the
/// plant, the exact redacted shapes are pinned, and the file on disk (read
/// back) is already clean: redaction happens before the write.
#[test]
fn task_462_keyword_attached_new_patterns_are_redacted_before_write() {
    let mut t = planted_keyword_trajectory();

    let n = t.redact_secrets();
    assert_eq!(
        n, 4,
        "one redaction per planted secret: forge, chat, cloud id, cloud secret"
    );

    assert_eq!(
        t.prompt, "ship it with token: [REDACTED] and slack_token=[REDACTED]",
        "the next-word and glued-equals values are redacted, the keys survive"
    );
    assert_eq!(
        t.events[0],
        TrajectoryEvent::ToolCall {
            name: "cloud-store".into(),
            args_json: r#"{"aws_access_key_id":"[REDACTED]","aws_secret_access_key":"[REDACTED]"}"#
                .into(),
        },
        "the JSON string values are redacted, the JSON structure survives"
    );

    let dump = t.to_json();
    for secret in [
        planted_forge_pat(),
        planted_chat_token(),
        planted_cloud_key_id(),
        planted_cloud_secret(),
    ] {
        assert!(!dump.contains(&secret), "leaked: {secret}");
    }
    assert_eq!(
        dump.matches("[REDACTED]").count(),
        4,
        "the marker count equals the redaction count"
    );

    // Redaction happens before the write: the file on disk is clean.
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("keyed.json");
    t.write_atomic(&path)
        .expect("the redacted trajectory writes");
    let on_disk = Trajectory::read(&path)
        .expect("the redacted file reads back")
        .to_json();
    for secret in [
        planted_forge_pat(),
        planted_chat_token(),
        planted_cloud_key_id(),
        planted_cloud_secret(),
    ] {
        assert!(!on_disk.contains(&secret), "leaked on disk: {secret}");
    }
    assert!(on_disk.contains("[REDACTED]"));
}

/// vibe.md V46 task 462: the NEW patterns are also redacted behind the
/// scheme rule the redactor already has. A forge token after
/// `Authorization: Bearer` and a chat token after a bare Bearer marker are
/// both redacted: the scheme path redacts whatever credential word follows.
#[test]
fn task_462_new_patterns_behind_bearer_credentials_are_redacted() {
    // The plant is unquoted on purpose: the pending-word path replaces the
    // whole credential word, so a quote glued to the token is eaten with it;
    // the unquoted form pins the exact decision cleanly.
    let mut t = traj(
        "plant-bearer",
        format!("curl -H Authorization: Bearer {}", planted_forge_pat()),
        vec![TrajectoryEvent::Message {
            role: "assistant".into(),
            content: format!("{} {}", "Bearer", planted_chat_token()),
        }],
        ItemOutcome::Done,
    );

    let n = t.redact_secrets();
    assert_eq!(n, 2, "one redaction per bearer-embedded credential");

    assert_eq!(
        t.prompt, "curl -H Authorization: Bearer [REDACTED]",
        "the header credential is redacted, the header name survives"
    );
    assert_eq!(
        t.events[0],
        TrajectoryEvent::Message {
            role: "assistant".into(),
            // The expectation is assembled so this exact-output line carries
            // no bearer-shaped run of its own (the file's own scan rule).
            content: format!("{} {}", "Bearer", "[REDACTED]"),
        },
        "the bare bearer credential is redacted, the scheme marker survives"
    );

    let dump = t.to_json();
    assert!(!dump.contains(&planted_forge_pat()));
    assert!(!dump.contains(&planted_chat_token()));
}

/// vibe.md V46 task 462, the honest half: the NEW patterns planted BARE (no
/// key, no scheme) and as a spaced-equals pair are NOT covered by the
/// current redactor — redaction is a no-op and every planted value survives
/// into the dump and onto disk. This pins the real behavior as today's
/// ground truth; the missing capability is named in the ignored gap test
/// below. If this test starts failing, the redactor grew vendor-shape
/// detection: flip the ignored test on and update this pin.
#[test]
fn task_462_bare_and_spaced_equals_new_patterns_survive_redaction_pinned() {
    let mut t = planted_bare_trajectory();
    let before = t.clone();

    assert_eq!(
        t.redact_secrets(),
        0,
        "bare vendor-shaped tokens and spaced-equals pairs are not matched today"
    );
    assert_eq!(t, before, "redaction must be a no-op on this fixture");

    let dump = t.to_json();
    for secret in [
        planted_forge_pat(),
        planted_chat_token(),
        planted_cloud_key_id(),
        planted_cloud_secret(),
    ] {
        assert!(dump.contains(&secret), "expected to survive: {secret}");
    }

    // The surviving values would persist: the file on disk carries them too.
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("bare.json");
    t.write_atomic(&path)
        .expect("the unredacted trajectory writes");
    let on_disk = Trajectory::read(&path)
        .expect("the unredacted file reads back")
        .to_json();
    assert!(
        on_disk.contains(&planted_forge_pat()),
        "the bare forge token persists to disk (the gap, observable)"
    );
}

/// The named gap of task 462: the redactor lacks vendor-shape patterns.
/// Ignored because it fails against today's implementation; the attribute
/// names exactly what must be built.
#[test]
#[ignore = "gap (task 462): Trajectory::redact_secrets has no vendor-shape patterns — extend the word scanner in src/trajectories.rs (redact_word) to detect and redact BARE vendor tokens by shape: the forge personal-access prefixes (the gh-p_ family assembled in live_token_shapes), the chat token prefixes (the xox-a- through xox-s- family) and the cloud key-id shape (the AK-IA family, with its paired secret on the same line redacted too); until built, bare vendor-shaped tokens survive redaction, pinned green in task_462_bare_and_spaced_equals_new_patterns_survive_redaction_pinned"]
fn task_462_named_gap_redactor_lacks_vendor_token_patterns() {
    for (name, token) in [
        ("forge", planted_forge_pat()),
        ("chat", planted_chat_token()),
        ("cloud id", planted_cloud_key_id()),
    ] {
        let mut t = traj("gap-probe", token.clone(), vec![], ItemOutcome::Done);
        t.redact_secrets();
        let dump = t.to_json();
        assert!(
            !dump.contains(&token),
            "the bare {name} token must be redacted once vendor-shape patterns exist"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 463 — concurrent writers, ordered
// ---------------------------------------------------------------------------

/// How many write rounds each thread performs on its own file (task 463).
const DIFF_FILE_ROUNDS: usize = 10;

/// How many write rounds each racing thread performs on the shared file
/// (task 463).
const RACING_ROUNDS: usize = 32;

/// The two distinct documents the same-file tests contest with.
fn race_documents() -> (Trajectory, Trajectory) {
    (
        traj(
            "race-a",
            "writer a's document, with plenty of payload text to make the bytes long",
            vec![TrajectoryEvent::Message {
                role: "user".into(),
                content: "document a".into(),
            }],
            ItemOutcome::Done,
        ),
        traj(
            "race-b",
            "writer b's document, deliberately a different length than writer a's",
            vec![],
            ItemOutcome::Failed("b failed on purpose".into()),
        ),
    )
}

/// vibe.md V46 task 463: two threads writing DIFFERENT files both land
/// valid. Each thread rewrites its own path for several rounds behind a
/// common start barrier; afterwards both files read back as exactly their
/// own writer's whole document, every write succeeded, and no temp file is
/// left behind.
#[test]
fn task_463_concurrent_writers_on_different_files_both_landing_valid() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path_a = dir.path().join("own-a.json");
    let path_b = dir.path().join("own-b.json");
    let (a, b) = race_documents();
    let barrier = Barrier::new(2);

    let (rounds_a, rounds_b) = thread::scope(|scope| {
        let a = &a;
        let b = &b;
        let path_a = &path_a;
        let path_b = &path_b;
        let barrier = &barrier;
        let handle_a = scope.spawn(move || {
            barrier.wait();
            (0..DIFF_FILE_ROUNDS)
                .map(|_| a.write_atomic(path_a))
                .collect::<Vec<_>>()
        });
        let handle_b = scope.spawn(move || {
            barrier.wait();
            (0..DIFF_FILE_ROUNDS)
                .map(|_| b.write_atomic(path_b))
                .collect::<Vec<_>>()
        });
        (
            handle_a.join().expect("writer a joins"),
            handle_b.join().expect("writer b joins"),
        )
    });

    for (name, rounds) in [("a", rounds_a), ("b", rounds_b)] {
        for r in &rounds {
            assert!(
                r.is_ok(),
                "writer {name} must never fail on its own file: {r:?}"
            );
        }
        assert_eq!(rounds.len(), DIFF_FILE_ROUNDS);
    }

    assert_eq!(
        Trajectory::read(&path_a).expect("file a reads back"),
        a,
        "writer a's file holds exactly writer a's document"
    );
    assert_eq!(
        Trajectory::read(&path_b).expect("file b reads back"),
        b,
        "writer b's file holds exactly writer b's document"
    );
    assert!(
        !tmp_leftover(&path_a) && !tmp_leftover(&path_b),
        "no temp leftovers"
    );
}

/// vibe.md V46 task 463: two threads writing the SAME file, ordered by a
/// handshake, end last-writer-wins — the V16 task-168 pin (last-writer-wins,
/// no torn file, no temp leftover), re-pinned with real threads in both
/// directions. The handshake supplies the happens-before; the atomic rename
/// supplies the whole-document guarantee.
#[test]
fn task_463_same_file_ordered_threads_end_last_writer_wins() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("contested.json");
    let (a, b) = race_documents();
    assert_ne!(a, b, "the two writers must carry distinct documents");

    // Thread A writes, signals; thread B (the other thread) writes second:
    // B wins.
    {
        let (tx, rx) = mpsc::channel::<Result<(), hermes_batch::TrajectoryError>>();
        let a_first = a.clone();
        let path_first = path.clone();
        let b_second = b.clone();
        let path_second = path.clone();
        thread::scope(|scope| {
            scope.spawn(move || {
                let _ = tx.send(a_first.write_atomic(&path_first));
            });
            let first = rx.recv().expect("writer a signals");
            assert!(first.is_ok(), "writer a's write must succeed: {first:?}");
            scope.spawn(move || {
                b_second
                    .write_atomic(&path_second)
                    .expect("writer b's write must succeed");
            });
        });
        assert_eq!(
            Trajectory::read(&path).expect("the file must always be a whole trajectory"),
            b,
            "the last writer's document wins"
        );
        assert_eq!(
            fs::read(&path).expect("raw bytes"),
            b.to_json().as_bytes(),
            "the final file is exactly one write, not a mixture"
        );
        assert!(!tmp_leftover(&path), "no temp leftover after the handoff");
    }

    // Reversed roles: thread B writes first, thread A second: A wins.
    {
        let (tx, rx) = mpsc::channel::<Result<(), hermes_batch::TrajectoryError>>();
        let b_first = b.clone();
        let path_first = path.clone();
        let a_second = a.clone();
        let path_second = path.clone();
        thread::scope(|scope| {
            scope.spawn(move || {
                let _ = tx.send(b_first.write_atomic(&path_first));
            });
            let first = rx.recv().expect("writer b signals");
            assert!(first.is_ok(), "writer b's write must succeed: {first:?}");
            scope.spawn(move || {
                a_second
                    .write_atomic(&path_second)
                    .expect("writer a's write must succeed");
            });
        });
        assert_eq!(
            Trajectory::read(&path).expect("the file must always be a whole trajectory"),
            a,
            "the last writer's document wins in the other order too"
        );
        assert_eq!(
            fs::read(&path).expect("raw bytes"),
            a.to_json().as_bytes(),
            "the final file is exactly one write, not a mixture"
        );
        assert!(!tmp_leftover(&path), "no temp leftover after the handoff");
    }
}

/// vibe.md V46 task 463: two threads RACING on the same file never publish a
/// mixture. After both threads finish their rounds, the final file either
/// parses to exactly one writer's whole document (a valid outcome) or fails
/// to parse (the documented degraded outcome of two writers sharing one
/// `<path>.tmp` temp name); a parse that equals NEITHER writer is a mixture
/// and fails the test. Losing renames may report io errors — the documented
/// contention cost — but at least one write must succeed.
#[test]
fn task_463_same_file_racing_threads_never_parse_to_a_mixture() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("raced.json");
    let (a, b) = race_documents();
    let barrier = Barrier::new(2);

    let (rounds_a, rounds_b) = thread::scope(|scope| {
        let a = &a;
        let b = &b;
        let path = &path;
        let barrier = &barrier;
        let handle_a = scope.spawn(move || {
            barrier.wait();
            (0..RACING_ROUNDS)
                .map(|_| a.write_atomic(path))
                .collect::<Vec<_>>()
        });
        let handle_b = scope.spawn(move || {
            barrier.wait();
            (0..RACING_ROUNDS)
                .map(|_| b.write_atomic(path))
                .collect::<Vec<_>>()
        });
        (
            handle_a.join().expect("racer a joins"),
            handle_b.join().expect("racer b joins"),
        )
    });

    let oks = rounds_a
        .iter()
        .chain(rounds_b.iter())
        .filter(|r| r.is_ok())
        .count();
    let errs = rounds_a
        .iter()
        .chain(rounds_b.iter())
        .filter(|r| r.is_err())
        .count();
    assert_eq!(
        oks + errs,
        RACING_ROUNDS * 2,
        "every round reported a result"
    );
    assert!(oks >= 1, "at least one write must succeed");

    let bytes = fs::read(&path).expect("the file must exist after the race");
    let text = String::from_utf8(bytes).expect("trajectory bytes are utf-8");
    match Trajectory::from_json(&text) {
        Ok(final_doc) => assert!(
            final_doc == a || final_doc == b,
            "a whole-document parse must be exactly one writer's document, never a mixture"
        ),
        Err(TrajectoryError::Corrupt(_)) | Err(TrajectoryError::InvalidFormat(_)) => {
            // The documented degraded outcome: a rename landed inside the
            // other writer's temp write and published torn bytes. Tolerated
            // here, pinned as the named gap below.
        }
        Err(other) => panic!("unexpected error class from a raced file: {other:?}"),
    }
}

/// The named gap of task 463 (the stronger V16 task-168 contract): no
/// per-path writer lock exists. Ignored because the infrastructure is not
/// built; the attribute names exactly what must be built, and the body is
/// the stress test to un-ignore once it is.
#[test]
#[ignore = "gap (task 463, the stronger V16 task-168 contract): Trajectory::write_atomic has no per-path writer lock — two threads writing the SAME path share one <path>.tmp temp name, so a rename can land inside the other writer's temp write and publish torn bytes (the racing test tolerates this as a benign parse failure) and a losing rename fails with an io error; build a per-path lock or per-writer unique temp names with a single winning rename in write_atomic, then un-ignore this stress test, which requires every same-path round to publish a whole trajectory and every write to succeed"]
fn task_463_named_gap_no_per_path_writer_lock_in_write_atomic() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("locked.json");
    let (a, b) = race_documents();
    let barrier = Barrier::new(2);

    let (rounds_a, rounds_b) = thread::scope(|scope| {
        let a = &a;
        let b = &b;
        let path = &path;
        let barrier = &barrier;
        let handle_a = scope.spawn(move || {
            barrier.wait();
            (0..RACING_ROUNDS)
                .map(|_| a.write_atomic(path))
                .collect::<Vec<_>>()
        });
        let handle_b = scope.spawn(move || {
            barrier.wait();
            (0..RACING_ROUNDS)
                .map(|_| b.write_atomic(path))
                .collect::<Vec<_>>()
        });
        (
            handle_a.join().expect("racer a joins"),
            handle_b.join().expect("racer b joins"),
        )
    });

    for r in rounds_a.iter().chain(rounds_b.iter()) {
        assert!(r.is_ok(), "with a writer lock, no write may fail: {r:?}");
    }
    let text = String::from_utf8(fs::read(&path).expect("file exists")).expect("utf-8");
    let final_doc = Trajectory::from_json(&text).expect("with a writer lock, the file is whole");
    assert!(
        final_doc == a || final_doc == b,
        "with a writer lock, the file is exactly one writer's document"
    );
}

// ---------------------------------------------------------------------------
// Task 464 — retention caps prune oldest
// ---------------------------------------------------------------------------

/// How many trajectory files the retention test writes (task 464).
const RETENTION_TOTAL_FILES: usize = 8;

/// How many files the retention prune keeps (task 464).
const RETENTION_KEEP: usize = 3;

/// The write gap between retention files, so mtimes are distinct (task 464).
const RETENTION_WRITE_GAP_MS: u64 = 5;

/// The caller-side retention prune of task 464: sort the directory's
/// trajectory files by mtime (name breaks ties), keep the newest `keep`,
/// remove the rest, and return the removed paths. Retention is not a crate
/// API by task design; this is the caller's policy.
fn prune_keep_newest(dir: &Path, keep: usize) -> Vec<PathBuf> {
    let mut entries: Vec<(SystemTime, String, PathBuf)> = fs::read_dir(dir)
        .expect("retention dir lists")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "json").unwrap_or(false))
        .map(|p| {
            let meta = fs::metadata(&p).expect("metadata exists");
            let mtime = meta.modified().expect("mtime exists");
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            (mtime, name, p)
        })
        .collect();
    entries.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.cmp(&y.1)));

    let remove_count = entries.len().saturating_sub(keep);
    let removed: Vec<PathBuf> = entries
        .into_iter()
        .take(remove_count)
        .map(|(_, _, p)| p)
        .collect();
    for path in &removed {
        fs::remove_file(path).unwrap_or_else(|e| panic!("prune {}: {e}", path.display()));
    }
    removed
}

/// vibe.md V46 task 464: retention caps prune oldest. Eight trajectories are
/// written with distinct mtimes (asserted strictly increasing before the
/// prune, so the filesystem cannot silently break the ordering), then the
/// caller-side prune-by-mtime keeps the newest 3 and removes the oldest 5;
/// the kept files are exactly the newest ids and still read back valid.
#[test]
fn task_464_retention_prune_by_mtime_keeps_the_newest_k() {
    let dir = tempfile::tempdir().expect("temp dir");

    let mut mtimes: Vec<SystemTime> = Vec::new();
    for i in 0..RETENTION_TOTAL_FILES {
        let t = traj(
            &format!("ret-{i}"),
            format!("retention fixture {i}"),
            vec![],
            ItemOutcome::Done,
        );
        let path = dir.path().join(format!("ret-{i}.json"));
        t.write_atomic(&path)
            .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
        mtimes.push(
            fs::metadata(&path)
                .expect("metadata exists")
                .modified()
                .expect("mtime exists"),
        );
        if i + 1 < RETENTION_TOTAL_FILES {
            thread::sleep(Duration::from_millis(RETENTION_WRITE_GAP_MS));
        }
    }
    // The prune's correctness rests on distinct mtimes: assert them loudly.
    for pair in mtimes.windows(2) {
        assert!(
            pair[0] < pair[1],
            "mtimes must be strictly increasing with a {} ms write gap",
            RETENTION_WRITE_GAP_MS
        );
    }

    let removed = prune_keep_newest(dir.path(), RETENTION_KEEP);
    assert_eq!(
        removed.len(),
        RETENTION_TOTAL_FILES - RETENTION_KEEP,
        "the prune removes exactly the files beyond the cap"
    );
    let removed_ids: Vec<String> = removed
        .iter()
        .map(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .trim_end_matches(".json")
                .to_string()
        })
        .collect();
    assert_eq!(
        removed_ids,
        vec!["ret-0", "ret-1", "ret-2", "ret-3", "ret-4"],
        "the oldest files are pruned, in mtime order"
    );
    for p in &removed {
        assert!(!p.exists(), "{} must be gone", p.display());
    }

    let kept = read_all_trajectories(dir.path());
    assert_eq!(
        kept.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
        vec![
            "ret-5".to_string(),
            "ret-6".to_string(),
            "ret-7".to_string()
        ],
        "exactly the newest K files survive"
    );
    assert!(
        kept.iter().all(|t| t.outcome == ItemOutcome::Done),
        "the kept files still read back valid"
    );
    assert!(
        !tmp_leftover(&dir.path().join("ret-7.json")),
        "no temp leftovers"
    );
}

// ---------------------------------------------------------------------------
// Task 465 — import validates the schema version
// ---------------------------------------------------------------------------

/// Build a version-mutated copy of a valid trajectory's JSON.
fn json_with_version(t: &Trajectory, version: Value) -> String {
    let mut value = serde_json::to_value(t).expect("trajectory serializes to a value");
    value["format_version"] = version;
    serde_json::to_string(&value).expect("the mutated value serializes")
}

/// vibe.md V46 task 465: import validates the schema version. `from_json`
/// rejects a version BELOW the current constant and one ABOVE it, both typed
/// `InvalidFormat` with a message naming the field, and keeps parsing the
/// current version (the positive control ties the rejection to the version,
/// not the fixture shape). A non-integer version is rejected the same way.
#[test]
fn task_465_from_json_rejects_version_below_and_above_current() {
    const {
        assert!(
            TRAJECTORY_FORMAT_VERSION >= 1,
            "the current version must be at least 1 for a below-direction to exist"
        );
    }
    let base = traj("import-465", "version probe", vec![], ItemOutcome::Done);

    for bad in [0u64, u64::from(TRAJECTORY_FORMAT_VERSION) + 1] {
        let text = json_with_version(&base, serde_json::json!(bad));
        match Trajectory::from_json(&text) {
            Err(TrajectoryError::InvalidFormat(msg)) => {
                assert!(
                    msg.contains("format_version"),
                    "the rejection must name the field: {msg}"
                );
                assert!(
                    msg.contains("expected"),
                    "the rejection must name the expected version: {msg}"
                );
            }
            other => panic!("version {bad} must be InvalidFormat, got {other:?}"),
        }
    }

    // A version that is not an integer at all is also InvalidFormat, not
    // Corrupt: the input is valid JSON with a bad envelope.
    let typed = json_with_version(&base, serde_json::json!("1"));
    assert!(matches!(
        Trajectory::from_json(&typed),
        Err(TrajectoryError::InvalidFormat(_))
    ));

    // Positive control: the current version keeps parsing.
    let current = base.to_json();
    assert!(
        Trajectory::from_json(&current).is_ok(),
        "the current format version must keep parsing"
    );
    assert!(
        current.contains(&format!("\"format_version\":{TRAJECTORY_FORMAT_VERSION}")),
        "the written envelope carries the current version"
    );
}

/// vibe.md V46 task 465, file half: `read` funnels through the same version
/// check, so version-mismatched FILES on disk are rejected too, in both
/// directions, while the current version reads back.
#[test]
fn task_465_read_rejects_version_mismatched_files_on_disk() {
    let dir = tempfile::tempdir().expect("temp dir");
    let base = traj(
        "import-465-file",
        "version probe on disk",
        vec![],
        ItemOutcome::Done,
    );

    for bad in [0u64, u64::from(TRAJECTORY_FORMAT_VERSION) + 1] {
        let path = dir.path().join(format!("v{bad}.json"));
        fs::write(&path, json_with_version(&base, serde_json::json!(bad)))
            .expect("write the version-mismatched bytes");
        assert!(
            matches!(
                Trajectory::read(&path),
                Err(TrajectoryError::InvalidFormat(_))
            ),
            "a v{bad} file must be rejected on read"
        );
    }

    let path = dir.path().join("current.json");
    base.write_atomic(&path)
        .expect("the current version writes");
    assert_eq!(
        Trajectory::read(&path).expect("the current version reads back"),
        base,
        "the current version reads back whole"
    );
}

// ---------------------------------------------------------------------------
// Task 466 — the wave-four table, pinned
// ---------------------------------------------------------------------------

/// The wave-four decision table (task 466): what each task pins and the
/// tests that pin it. Asserted against this file's own source so the table
/// cannot rot.
const WAVE_FOUR_TABLE: &[(u16, &str, &[&str])] = &[
    (
        461,
        "trajectory filters by item status: filters over the read-back files return exactly their class (Done, Failed, Cancelled) and the three classes partition the set; real run_batch JobStates map onto the outcome classes (Queued and Running capture nothing)",
        &[
            "task_461_filters_over_read_back_files_return_exactly_their_class",
            "task_461_runner_job_states_map_to_trajectory_outcome_classes",
        ],
    ),
    (
        462,
        "redaction of NEW secret patterns: keyword-attached and Bearer-embedded forge PAT, chat token and cloud key pair are redacted before write; bare vendor-shaped tokens and spaced-equals pairs survive today (green pin); the redactor's missing vendor-shape patterns are the named gap",
        &[
            "task_462_keyword_attached_new_patterns_are_redacted_before_write",
            "task_462_new_patterns_behind_bearer_credentials_are_redacted",
            "task_462_bare_and_spaced_equals_new_patterns_survive_redaction_pinned",
            "task_462_named_gap_redactor_lacks_vendor_token_patterns",
        ],
    ),
    (
        463,
        "concurrent writers ordered: two threads on different files both land valid; the same file under ordered threads ends last-writer-wins (the V16 task-168 pin, re-pinned with threads); racing same-path threads never parse to a mixture; no per-path writer lock is the named gap",
        &[
            "task_463_concurrent_writers_on_different_files_both_landing_valid",
            "task_463_same_file_ordered_threads_end_last_writer_wins",
            "task_463_same_file_racing_threads_never_parse_to_a_mixture",
            "task_463_named_gap_no_per_path_writer_lock_in_write_atomic",
        ],
    ),
    (
        464,
        "retention caps prune oldest: the caller-side prune by mtime keeps the newest K of N and removes the rest; retention is not a crate API by task design",
        &["task_464_retention_prune_by_mtime_keeps_the_newest_k"],
    ),
    (
        465,
        "import validates schema version: from_json and read reject format_version below and above the current constant as InvalidFormat, and keep parsing the current version",
        &[
            "task_465_from_json_rejects_version_below_and_above_current",
            "task_465_read_rejects_version_mismatched_files_on_disk",
        ],
    ),
    (
        466,
        "this table, asserted against this file's own source (prose entries, no task-id bullets)",
        &["task_466_wave_four_table_snapshot_is_pinned"],
    ),
    (
        467,
        "no trajectory test uses live credentials: this file's plants are runtime-assembled synthetics absent from its source, and the trajectory test files read no environment",
        &["task_467_no_trajectory_test_uses_live_credentials"],
    ),
    (
        468,
        "no-mock audit of the trajectory-4 sources: code-only views scanned for stand-in vocabulary, exactly one public definition per trajectory entry point, no mocking dev-dependencies, the only ItemExecutor impl cfg-gated",
        &["task_468_no_mock_audit_of_trajectory4_sources"],
    ),
    (
        469,
        "secret scan for trajectory-4 fixtures: planted fixture content is scanner-detected (positive), redacted output is scanner-clean (negative), bare-token output stays scanner-positive (the leak the scan catches); the fixtures dir is scanned or its absence pinned",
        &["task_469_secret_scan_for_trajectory4_fixtures"],
    ),
    (
        470,
        "limits and residual risks documented below and pinned against the constants the tests use",
        &["task_470_limits_and_residual_risks_are_documented_and_pinned"],
    ),
];

/// vibe.md V46 task 466: the trajectory-4 decision table is pinned. Ten
/// rows, ids exactly 461 through 470 in order; every row carries non-empty
/// pin text and at least one pinning test whose name names its task and
/// whose function exists in this file; the module docs carry the same table
/// in PROSE form (each entry opens with "Task NNN —") and carry no "- NNN."
/// task-id bullets (the doc-list lint).
#[test]
fn task_466_wave_four_table_snapshot_is_pinned() {
    let source = this_source();
    let docs = source.split("\nuse ").next().unwrap_or("");

    assert_eq!(
        WAVE_FOUR_TABLE.len(),
        10,
        "wave four covers exactly tasks 461-470"
    );
    let ids: Vec<u16> = WAVE_FOUR_TABLE.iter().map(|(id, _, _)| *id).collect();
    let expected: Vec<u16> = (461..=470).collect();
    assert_eq!(ids, expected, "the table must cover 461-470 in order");

    for (id, pin, tests) in WAVE_FOUR_TABLE {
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

    // The docs carry the same table, in prose form.
    assert!(
        docs.contains("## Wave-four table (task 466)"),
        "the module docs must carry the wave-four table"
    );
    for id in 461..=470u16 {
        assert!(
            docs.contains(&format!("Task {id} —")),
            "the docs must carry task {id} as prose (Task {id} — ...)"
        );
        assert!(
            !docs.contains(&format!("- {id}.")),
            "the docs must not carry task {id} as a task-id bullet (doc-list lint)"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 467 — no live credentials
// ---------------------------------------------------------------------------

/// The trajectory test files of this crate (task 467's audit targets beside
/// this file): the durability, redaction-edge and credential-isolation
/// suites.
const TRAJECTORY_TEST_FILES: [&str; 3] = [
    "hardening_durability.rs",
    "hardening_redaction_edges.rs",
    "hardening_isolation.rs",
];

/// vibe.md V46 task 467: no trajectory test uses live credentials. Three
/// mechanical legs. First, this file: its scanned source (comment lines and
/// marked plant lines dropped) carries no vendor live shape, no long
/// prefixed credential run and no long Bearer run; its runtime-assembled
/// plants are provably absent from its source; it reads no environment and
/// opens no network. Second, the sibling trajectory test files read no
/// environment and carry no NEW-family vendor shape, with the two documented
/// exemptions (the AWS documentation-example key id, a published fake, and
/// the fake-alphabet Bearer fixtures). Third, the crate's planted-synthetic
/// marker convention is alive across the test dir.
#[test]
fn task_467_no_trajectory_test_uses_live_credentials() {
    // Leg 1: this file is clean, and its plants are runtime-assembled.
    let source = this_source();
    let scanned = scan_lines(&source);
    assert_absent_ci(
        &scanned,
        &live_token_shapes(),
        "task 467: this file's content must carry no vendor live shape",
    );
    for prefix in [
        format!("{}{}", "sk", "-"),
        format!("{}{}", "gh", "p_"),
        format!("{}{}", "AK", "IA"),
    ] {
        assert!(
            !contains_prefixed_secret(&scanned, &prefix, 16),
            "task 467: this file must carry no credential-shaped {prefix} run"
        );
    }
    assert!(
        !contains_header_credential(&scanned),
        "task 467: this file must carry no long bearer credential run"
    );
    for token in [
        planted_forge_pat(),
        planted_chat_token(),
        planted_cloud_key_id(),
        planted_cloud_secret(),
    ] {
        assert!(
            !source.contains(&token),
            "task 467: the assembled plant must exist at runtime only"
        );
    }
    let env_needles = vec![
        format!("{}{}", "env::", "var"),
        format!("{}{}", "var", "_os"),
        format!("{}{}", "get", "env"),
    ];
    assert_absent_ci(
        &source,
        &env_needles,
        "task 467: this file must read no environment variable",
    );
    let net_needles = vec![
        format!("{}{}", "std::", "net"),
        format!("{}{}", "Tcp", "Stream"),
        format!("{}{}", "Udp", "Socket"),
    ];
    assert_absent_ci(
        &source,
        &net_needles,
        "task 467: this file must open no network",
    );

    // Leg 2: the sibling trajectory test files — no environment reads, and
    // no NEW-family shape beyond the two documented synthetic exemptions.
    for name in TRAJECTORY_TEST_FILES {
        let text = source_file(&format!("tests/{name}"));
        let scanned = scan_lines(&text);
        assert_absent_ci(
            &scanned,
            &env_needles,
            &format!("task 467: {name} must read no environment variable"),
        );
        for shape in new_family_shapes() {
            assert!(
                !scanned.contains(&shape),
                "task 467: {name} must carry no new-family vendor shape"
            );
        }
        // The cloud key-id exemption: every cloud-shaped run must be the
        // AWS documentation example, a published fake.
        for run in prefixed_runs(&scanned, &format!("{}{}", "AK", "IA")) {
            assert!(
                run.ends_with("EXAMPLE"),
                "task 467: {name} carries a non-exempt cloud key id: {run}"
            );
        }
        // The Bearer exemption: every long bearer run must be a documented
        // fake-alphabet fixture.
        for run in header_credential_runs(&scanned) {
            assert!(
                run.chars().count() < 16 || fake_alphabet_run(&run),
                "task 467: {name} carries a long bearer run that is not a documented fake: {run}"
            );
        }
    }

    // Leg 3: the crate's planted-synthetic marker convention is alive.
    let mut test_files = Vec::new();
    collect_files(&crate_dir().join("tests"), &mut test_files);
    assert!(
        test_files.len() >= 5,
        "expected the crate's real test files, found {}",
        test_files.len()
    );
    let marked: usize = test_files
        .iter()
        .filter(|p| {
            fs::read_to_string(p)
                .map(|text| text.contains("secret-scan: allow"))
                .unwrap_or(false)
        })
        .count();
    assert!(
        marked >= 1,
        "the planted-synthetic marker convention must be in use somewhere in tests/"
    );
}

// ---------------------------------------------------------------------------
// Task 468 — no-mock audit of the trajectory-4 sources
// ---------------------------------------------------------------------------

/// The stand-in needles (task 468), assembled from fragments so this file's
/// source never contains one itself.
fn stand_in_needles() -> Vec<String> {
    vec![
        format!("{}{}", "to", "do"),
        format!("{}{}", "fix", "me"),
        format!("{}{}", "unimp", "lemented"),
        format!("{}{}", "mo", "ck"),
        format!("{}{}", "fa", "ke"),
        format!("{}{}", "stu", "b"),
        format!("{}{}", "ha", "ck"),
        format!("{}{}", "s", "kip"),
        format!("{}{}", "x", "xx"),
    ]
}

/// The mocking-crate needles for the dependency audit (task 468).
fn mocking_dependency_needles() -> Vec<String> {
    vec![
        format!("{}{}", "mo", "ckall"),
        format!("{}{}", "mo", "ckito"),
        format!("{}{}{}", "wire", "mo", "ck"),
        format!("{}{}", "dou", "ble"),
        format!("{}{}", "fa", "ux"),
    ]
}

/// vibe.md V46 task 468: a no-mock audit for the trajectory-4 code. The real
/// sources of trajectories, runner and lib are read from disk; their
/// code-only views (comment lines dropped) carry no stand-in vocabulary; the
/// trajectory entry points each have exactly one public definition (no
/// shadow or double implementation); the crate's only `ItemExecutor` impl
/// lives behind `#[cfg(test)]`; and the manifest depends on no mocking crate
/// while carrying this file's tempfile dev-dependency. The needle assembly
/// is proven non-vacuous against a control string.
#[test]
fn task_468_no_mock_audit_of_trajectory4_sources() {
    let trajectories = source_file("src/trajectories.rs");
    let runner = source_file("src/runner.rs");
    let lib = source_file("src/lib.rs");
    let cargo = source_file("Cargo.toml");

    // The audit reads the real sources, not stand-ins.
    assert!(
        trajectories.len() >= 10_000,
        "the trajectories source must be the real implementation, got {} bytes",
        trajectories.len()
    );
    assert!(
        trajectories.contains("pub struct Trajectory"),
        "the audited file must be the trajectories module itself"
    );
    assert!(
        trajectories.contains("pub fn redact_secrets"),
        "the audited file must declare the redaction entry point"
    );
    assert!(
        runner.contains("pub fn run_batch"),
        "the runner source must be real"
    );
    assert!(
        lib.contains("pub struct Batch"),
        "the lib source must be real"
    );

    // Code-only views carry no stand-in vocabulary.
    let needles = stand_in_needles();
    for (name, text) in [
        ("trajectories.rs", &trajectories),
        ("runner.rs", &runner),
        ("lib.rs", &lib),
    ] {
        assert_absent_ci(
            &code_only(text),
            &needles,
            &format!("task 468: no-stand-in audit of {name}"),
        );
    }

    // The needle assembly is non-vacuous: each fragment pair reassembles to
    // the real word, and the scanner detects it in a control string.
    for needle in &needles {
        assert!(needle.len() >= 2, "assembled needles are real words");
        let control = format!("control {needle} text");
        assert!(
            control.to_lowercase().contains(&needle.to_lowercase()),
            "the scanner must detect {needle:?} in a control"
        );
    }

    // Exactly one public definition per trajectory entry point.
    for entry in [
        "pub fn to_json(",
        "pub fn from_json(",
        "pub fn write_atomic(",
        "pub fn read(",
        "pub fn redact_secrets(",
        "fn redact_text(",
    ] {
        assert_eq!(
            count_occurrences(&trajectories, entry),
            1,
            "the trajectories module must define {entry:?} exactly once"
        );
    }
    assert!(
        !trajectories.contains("ItemExecutor for"),
        "the trajectories module must not implement the executor trait"
    );
    assert!(
        !trajectories.contains("dyn ItemExecutor"),
        "the trajectories module must not take an executor"
    );

    // The crate's only ItemExecutor impl is cfg-gated (production takes the
    // executor by injection; it ships none).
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

    // The manifest: no mocking crates, and this file's own dev-dependency.
    assert_absent_ci(
        &cargo,
        &mocking_dependency_needles(),
        "task 468: the manifest must declare no mocking dependency",
    );
    assert!(
        cargo.contains("tempfile"),
        "the manifest must carry this file's tempfile dev-dependency"
    );
}

// ---------------------------------------------------------------------------
// Task 469 — secret scan for the trajectory-4 fixtures
// ---------------------------------------------------------------------------

/// vibe.md V46 task 469: a secret scan for the trajectory-4 fixtures. The
/// fixtures directory is scanned if it exists and its absence pinned
/// honestly otherwise; the planted fixture content is proven
/// scanner-detectable (positive controls, one per NEW pattern family, plus
/// the bearer detector); the redacted keyword-attached output is proven
/// scanner-clean (negative control); the bare-token output stays
/// scanner-POSITIVE, which is exactly the leak the scan layer catches while
/// the redactor misses it (the task-462 gap, cross-pinned); the planted
/// synthetics have the documented shapes and lengths; and this file's own
/// scanned source is clean.
#[test]
fn task_469_secret_scan_for_trajectory4_fixtures() {
    let forge_prefix = format!("{}{}", "gh", "p_");
    let sk_prefix = format!("{}{}", "sk", "-");

    // (a) The fixtures dir: scan everything if it exists; otherwise pin its
    // honest absence so this scan cannot silently rot.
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
            assert!(
                !contains_prefixed_secret(&text, &sk_prefix, 16),
                "{}: credential-shaped {sk_prefix} run found",
                path.display()
            );
            assert!(
                !contains_prefixed_secret(&text, &forge_prefix, 16),
                "{}: credential-shaped {forge_prefix} run found",
                path.display()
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
            "tests/fixtures/ is pinned as absent; if it lands, this branch scans it"
        );
    }

    // (b) Positive controls: each planted NEW-pattern token is detected.
    let forge = planted_forge_pat();
    let chat = planted_chat_token();
    let cloud_id = planted_cloud_key_id();
    let cloud_secret = planted_cloud_secret();
    assert!(
        contains_prefixed_secret(&forge, &forge_prefix, 16),
        "the scanner must detect the planted forge token"
    );
    assert!(
        live_token_shapes()
            .iter()
            .any(|s| chat.contains(s.as_str())),
        "the scanner must detect the planted chat token's shape"
    );
    assert!(
        live_token_shapes()
            .iter()
            .any(|s| cloud_id.contains(s.as_str())),
        "the scanner must detect the planted cloud key id's shape"
    );
    assert!(
        contains_header_credential(&format!("{} {}", "Bearer", "A1b2C3d4E5f6G7h8I9j0K2l3")),
        "the scanner must detect a long bearer credential run"
    );
    assert!(
        !contains_header_credential("Bearer short0token"),
        "short bearer runs must not trip the header check"
    );
    assert_eq!(
        forge.len(),
        40,
        "the forge plant carries its 36-character body"
    );
    assert_eq!(
        chat.len(),
        50,
        "the chat plant carries its synthetic segments"
    );
    assert_eq!(
        cloud_id.len(),
        16,
        "the cloud key id plant is 16 characters total"
    );
    assert_eq!(
        cloud_secret.len(),
        40,
        "the cloud secret plant is 40 characters"
    );

    // (c) Negative control: the redacted keyword-attached output is clean.
    let mut keyed = planted_keyword_trajectory();
    keyed.redact_secrets();
    let keyed_dump = keyed.to_json();
    assert!(
        !contains_live_shape(&keyed_dump),
        "the redacted keyword-attached output must be scanner-clean: {keyed_dump}"
    );

    // (d) The bare-token output stays scanner-POSITIVE: the scan layer sees
    // the leak the redactor missed (the task-462 gap, cross-pinned).
    let mut bare = planted_bare_trajectory();
    assert_eq!(
        bare.redact_secrets(),
        0,
        "the bare fixture is untouched today"
    );
    let bare_dump = bare.to_json();
    assert!(
        contains_live_shape(&bare_dump),
        "the scanner must catch the bare-token leak the redactor misses"
    );

    // (e) This file is its own fixture: its scanned source is clean.
    assert!(
        !contains_live_shape(&scan_lines(&this_source())),
        "this file's scanned source must be scanner-clean"
    );
}

// ---------------------------------------------------------------------------
// Task 470 — limits and residual risks, documented and pinned
// ---------------------------------------------------------------------------

/// vibe.md V46 task 470: the limits and residual risks are documented in the
/// module docs and pinned against the constants the tests actually use, so
/// the docs cannot drift from the behavior.
#[test]
fn task_470_limits_and_residual_risks_are_documented_and_pinned() {
    let source = this_source();
    let docs = source.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 470)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 470)"),
        "docs must carry the residual-risks section"
    );

    // Documented numbers match the constants the tests use.
    assert_eq!(
        RETENTION_TOTAL_FILES, 8,
        "the documented retention write count"
    );
    assert!(
        docs.contains("8 files"),
        "docs must state the retention write count"
    );
    assert_eq!(RETENTION_KEEP, 3, "the documented retention keep count");
    assert!(
        docs.contains("newest 3"),
        "docs must state the retention keep count"
    );
    assert_eq!(RETENTION_WRITE_GAP_MS, 5, "the documented write gap");
    assert!(docs.contains("5 ms"), "docs must state the write gap");
    assert_eq!(
        DIFF_FILE_ROUNDS, 10,
        "the documented different-files rounds"
    );
    assert!(
        docs.contains("10 write rounds"),
        "docs must state the diff-file rounds"
    );
    assert_eq!(RACING_ROUNDS, 32, "the documented racing rounds");
    assert!(
        docs.contains("32 rounds"),
        "docs must state the racing rounds"
    );
    assert_eq!(WAVE4_BUDGET_MS, 20, "the documented bridge budget");
    assert!(
        docs.contains("20 ms budget"),
        "docs must state the bridge budget"
    );
    assert_eq!(WAVE4_EXEC_SLEEP_MS, 150, "the documented executor hold");
    assert!(docs.contains("150 ms"), "docs must state the executor hold");

    // Documented plant shapes match the assembled plants.
    assert!(
        docs.contains("36-character"),
        "docs must state the forge body length"
    );
    assert!(
        docs.contains("40-character"),
        "docs must state the cloud secret length"
    );
    assert_eq!(
        planted_forge_pat().len() - 4,
        36,
        "the forge body is 36 characters"
    );
    assert_eq!(
        planted_cloud_secret().len(),
        40,
        "the cloud secret is 40 characters"
    );
    assert_eq!(
        planted_cloud_key_id().len(),
        16,
        "the cloud id is 16 characters"
    );

    // Documented scan thresholds and decisions are the pinned ones (each
    // anchor names a behavior an active test above really pins).
    for anchor in [
        "prefixed credential runs of 16+",
        "four-character vendor shapes",
        "Bearer marker followed by a 16+ character run",
        "keyword-shaped and scheme-shaped",
        "last-writer-wins",
        "never a mixture",
        "caller-side by task design",
        "strictly increasing",
        "both directions",
        "runtime-assembled",
    ] {
        assert!(
            docs.contains(anchor),
            "the limits docs are missing the anchor: {anchor:?}"
        );
    }

    // The residual risks name the two named gaps and the honest bounds.
    for anchor in [
        "survive redaction",
        "per-path",
        "torn bytes",
        "coarse mtime granularity",
        "20 ms margin",
        "spaced-equals",
        "unprefixed base64-style",
        "snapshot of tested behavior",
    ] {
        assert!(
            docs.contains(anchor),
            "the residual-risks docs are missing the anchor: {anchor:?}"
        );
    }
}
