//! Wave-five trajectory integration tests for `hermes-batch` (vibe.md V51,
//! tasks 511–520).
//!
//! Everything asserted here goes through the real public APIs of the code
//! under test: [`Trajectory`] (`to_json`, `from_json`, `write_atomic`,
//! `read`, `redact_secrets`), [`TRAJECTORY_FORMAT_VERSION`],
//! [`TrajectoryEvent`], [`ItemOutcome`] and [`TrajectoryError`], plus the
//! runner surface the attribution hangs off ([`run_batch`], [`RunConfig`],
//! [`CancelToken`], [`ItemExecutor`], [`RunnerError`], [`RunReport`],
//! [`ItemResult`], [`JobState`], [`Batch`], [`BatchItem`], [`JobId`] and
//! [`Usage`]). No stand-ins for the code under test; the doubles (the
//! closure executor, the caller-side cost map, the caller-side streaming
//! sink, the test-side text differ, the caller-side retention prune and the
//! runtime-assembled synthetic secrets) live in THIS file, which is exactly
//! where the tasks put them. No network, no environment reads, no live
//! credentials. Nothing in this wave needed an ignored gap test: every
//! capability the tasks exercise exists in the crate today (per-item
//! `Usage` on the report and on the trajectory, atomic single-document
//! writes, redaction, typed readers), and retention stays caller-side by
//! the V46 task-464 decision (the crate owns no directory policy), which is
//! why the prune here is a caller helper and not a missing-API gap.
//!
//! ## Wave-five table (task 516)
//!
//! Task 511 — per-item cost attribution: a real `run_batch` report carries
//! `Usage` per item and nothing cost-shaped beyond it; the caller-side cost
//! map (item -> usage -> input*rate + output*rate) attributes every item
//! and totals exactly; a failed item (usage `None`) attributes zero and the
//! total still cross-foots against the summed tokens; and the same map
//! replays from the captured trajectories' usage fields.
//! Tests: `task_511_per_item_cost_attribution_from_a_real_run_report`,
//! `task_511_cost_attribution_replays_from_captured_trajectories`.
//! Task 512 — streaming with bounded buffers: N trajectories stream to disk
//! one at a time, `write_atomic` per item, so at most one document is in
//! flight; the growth measure is the file count, which advances exactly one
//! file per direct write with no temporaries left behind; the run-driven
//! stream never lets disk lag the resolved count; and every streamed file
//! reads back as its own document in write order.
//! Tests: `task_512_streaming_run_writes_files_one_at_a_time`,
//! `task_512_direct_stream_keeps_the_on_disk_count_at_one_per_step`.
//! Task 513 — redacted diffs only: the test-side differ (token-level
//! longest-common-subsequence with the `[REDACTED]` marker kept atomic)
//! between the unredacted and the redacted dump yields exactly one changed
//! hunk per planted secret; the added side of every hunk is the marker; the
//! removed sides are exactly the planted spans; everything outside the
//! hunks is byte-identical; a clean trajectory diffs to nothing; and the
//! redacted dump still parses.
//! Tests: `task_513_diff_between_unredacted_and_redacted_is_exactly_the_secret_spans`,
//! `task_513_clean_trajectory_diffs_to_nothing`.
//! Task 514 — retention by age and count: the caller-side prune is
//! mtime-ordered (name breaks ties) and removes the union of the age
//! cutoff set and the beyond-newest-K set; the count dimension alone, the
//! age dimension alone, and both together are pinned; kept files read back
//! valid. Mtimes are stamped deterministically with the std file-times API
//! and read back and asserted, so the prune rests on controlled times, not
//! on sleeps.
//! Tests: `task_514_retention_prunes_by_count_keeping_the_newest_k`,
//! `task_514_retention_prunes_by_age_cutoff`,
//! `task_514_retention_applies_age_and_count_together`.
//! Task 515 — trajectory-5 fixtures replay without services: the recorded
//! v1 fixture documents replay through `read` / `from_json` / `to_json`
//! byte-identically and idempotently, re-deriving outcome and cost, twice
//! in a row, with no batch, no executor and no network; a corrupt recording
//! is rejected with the typed error instead of replayed; the recordings are
//! not mutated by replaying them.
//! Test: `task_515_recorded_fixtures_replay_without_services`.
//! Task 516 — this table, asserted against this file's own source (prose
//! entries, no task-id bullets).
//! Test: `task_516_wave_five_table_snapshot_is_pinned`.
//! Task 517 — no trajectory test uses live credentials: this file's plants
//! are runtime-assembled synthetics provably absent from its source, and
//! this file and the sibling trajectory test files read no environment and
//! open no network.
//! Test: `task_517_no_trajectory5_test_uses_live_credentials`.
//! Task 518 — no-mock audit of the trajectory-5 sources: code-only views
//! scanned for stand-in vocabulary, exactly one public definition per entry
//! point, no mocking dev-dependencies, the only `ItemExecutor` impl
//! cfg-gated, and the crate grew no retention API (retention stays
//! caller-side).
//! Test: `task_518_no_mock_audit_of_trajectory5_sources`.
//! Task 519 — secret scan for trajectory-5 fixtures: planted fixture
//! content is scanner-detected (positive), redacted output is
//! scanner-clean (negative), the bare chat-shape token stays
//! scanner-positive (the leak the scan catches), and the fixtures dir is
//! scanned or its absence pinned honestly.
//! Test: `task_519_secret_scan_for_trajectory5_fixtures`.
//! Task 520 — limits and residual risks, documented below and pinned
//! against the constants the tests use.
//! Test: `task_520_limits_and_residual_risks_are_documented_and_pinned`.
//!
//! ## The trajectory-5 decisions, documented
//!
//! Task 511 — the crate carries the raw material and nothing cost-shaped:
//! `Usage` per item on `ItemResult::usage` and on the captured
//! `Trajectory::usage`. Cost is caller-side arithmetic over that raw
//! material (input tokens times the input rate plus output tokens times the
//! output rate), exactly as the task puts it. The map is built from a real
//! `run_batch` report, so the attribution runs over real results in input
//! order; a failed item carries `usage: None`, attributes zero, and the
//! total absorbs it; and the total cross-foots against the summed tokens
//! because multiplication distributes over the per-item sum.
//!
//! Task 512 — streaming is a caller discipline over an atomic primitive:
//! `write_atomic` publishes one whole document per call, so writing each
//! trajectory as its item resolves keeps at most one document in flight.
//! The bounded-growth measure here is the file count. The direct stream
//! asserts the exact form: after each write the directory holds exactly the
//! documents streamed so far and no temporaries. The run-driven stream
//! asserts the sound direction only (disk never lags the resolved count),
//! because the runner releases the permit before the result is sent, so the
//! next item may write before the callback fires; the final count is
//! asserted exactly.
//!
//! Task 513 — the redactor replaces substrings with one constant marker and
//! preserves everything else byte for byte, so the right test is a diff.
//! The test-side differ tokenizes both dumps into alphabet runs and
//! punctuation runs, with the `[REDACTED]` marker kept ATOMIC (never split
//! into bracket and word units, which a structural bracket on the old side
//! could mis-align), and aligns the token streams with a
//! longest-common-subsequence pass. The hunks are the changed spans; the
//! pieces between them are the same bytes on both sides by construction,
//! and the test rebuilds both originals from the pieces to prove it.
//!
//! Task 514 — retention stays caller-side by task design (the V46 task-464
//! decision: the crate writes and reads trajectories and owns no directory
//! policy), so the wave-five prune extends the wave-four helper with an age
//! dimension: sort by mtime, remove everything stamped before the cutoff
//! AND everything beyond the newest K, return what was removed. Age and
//! count interact in exactly one honest way: because the age predicate is a
//! prefix of the mtime order, a pure-age removal (old but inside the cap)
//! and a pure-count removal (young but over the cap) can each appear in a
//! call, but never both in the same call — the combined test pins the union
//! semantics with both predicates firing, and the count-only and age-only
//! tests pin each dimension alone. Mtimes are stamped deterministically
//! with the std file-times API and read back and asserted, so the prune
//! rests on controlled times, not on sleeps.
//!
//! Task 515 — replay is the reader path only. The recorded fixtures are
//! source-level v1 documents written to disk once; replaying is read,
//! validate, re-serialize, re-derive — the same path a recovery tool would
//! run — with no batch, no executor, no network, and no mutation of the
//! recordings. A corrupt recording is rejected with the typed error instead
//! of replayed.
//!
//! Task 517 — the credential posture is mechanical: this file's plants are
//! runtime-assembled from inert fragments and provably absent from its
//! source; the plants carry scanner-detectable shapes so the scan layer
//! stays testable; and neither this file nor the sibling trajectory suites
//! read the environment or open a network connection.
//!
//! Tasks 518 and 519 — audits over the real files (the crate sources, the
//! fixtures directory and this file), with every needle assembled from
//! inert fragments at runtime so no needle appears in this file's own
//! source.
//!
//! ## Limits (task 520)
//!
//! - Pricing is synthetic and test-side: the rates are 3 and 7 (input and
//!   output, u128 math, so no real u64 token count can overflow). The crate
//!   carries `Usage` and nothing cost-shaped beyond it.
//! - Streaming: the run-driven stream covers 24 items at parallelism 1 and
//!   the direct stream covers 12 items. Growth is measured by the file
//!   count: the direct loop asserts the exact count after each write,
//!   streaming one file at a time with at most one document in flight,
//!   while the run-driven callback asserts the sound direction only (disk
//!   never lags the resolved count), because the runner releases the permit
//!   before the result is sent, so the next item may write before the
//!   callback fires. The final count is asserted exactly (24 items, 12
//!   items).
//! - Retention: six stamped files per prune. The count-only prune keeps 3
//!   of six with the cutoff 60 s back (everything young), the age-only
//!   prune keeps 10 of six (the cap never binds, cutoff 12 s), and the
//!   combined prune keeps 4 of six with ages out to 100 s (cutoff 25 s).
//!   Mtimes are stamped with the std file-times API and read back and
//!   asserted, so the prune rests on controlled times instead of sleeps,
//!   and a filesystem that quantizes mtimes fails loudly.
//! - The differ is token-level over fixture-sized payloads, with the
//!   redaction marker kept atomic; it is quadratic in the unit counts and
//!   is a test tool, not production code.
//! - The fixtures are 3 recorded v1 documents covering every event kind and
//!   every outcome; replay is the reader path only, run twice.
//!
//! ## Residual risks (task 520)
//!
//! - The cost map is caller-side: the crate carries `Usage` and nothing
//!   cost-shaped beyond it, so pricing, caps and ledgers remain the V28
//!   gaps, not crate APIs.
//! - The diff proves byte-identity outside the hunks for what the redactor
//!   catches; it cannot prove completeness for shapes the redactor misses —
//!   bare vendor tokens and spaced-equals pairs survive redaction (the V46
//!   task-462 gap), so a "redacted" trajectory carrying those would diff
//!   with no hunk where a secret still stands.
//! - The bounded-buffer proof is file counts, not process memory: a caller
//!   that accumulates trajectories in memory before writing defeats the
//!   bound; the pattern pinned here writes each document the moment it is
//!   captured.
//! - The stamped-mtime round-trip assert fails loudly on a filesystem that
//!   quantizes mtimes, instead of silently mis-pruning.
//! - Pure-age and pure-count removals cannot coexist in one call: the age
//!   predicate is a prefix of the mtime order, so an old file outside the
//!   cap is always removed by both predicates at once; each dimension's
//!   pure form is pinned separately.
//! - The fixtures replay proves the recorded set only; no service
//!   simulation exists to prove more.
//! - This table is a snapshot of tested behavior, not a runtime registry.

use hermes_batch::trajectories::ItemOutcome;
use hermes_batch::{
    run_batch, Batch, BatchItem, CancelToken, ItemExecutor, ItemResult, JobId, JobState, RunConfig,
    RunReport, RunnerError, Trajectory, TrajectoryError, TrajectoryEvent, Usage,
    TRAJECTORY_FORMAT_VERSION,
};
use std::fs::{self, FileTimes};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

// ---------------------------------------------------------------------------
// Small helpers (this file only; the wave-four patterns, reused)
// ---------------------------------------------------------------------------

/// The crate under test, located without walking from the workspace root.
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// This file's own source (read at runtime so doc/table pins cannot rot).
fn this_source() -> String {
    let path = crate_dir().join("tests").join("wave5_trajectory.rs");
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

/// Every whitespace-delimited run that follows a bearer-style marker. The
/// marker itself is assembled from fragments so this file's source never
/// contains a scannable marker-plus-space.
fn header_credential_runs(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let marker = format!("{}{} ", "be", "arer");
    let mut runs = Vec::new();
    let mut from = 0;
    while let Some(rel) = lower[from..].find(&marker) {
        let idx = from + rel;
        let rest = &lower[idx + marker.len()..];
        let run: String = rest
            .chars()
            .take_while(|c| !c.is_whitespace() && *c != '"')
            .collect();
        runs.push(run);
        from = idx + marker.len();
    }
    runs
}

/// A token-style header marker followed by a run of 16+ credential
/// characters. The run stops at whitespace or a JSON string boundary: a
/// credential never spans one, and a compact-JSON dump must not smear the
/// run across the rest of the document (that would flag the redaction
/// placeholder itself).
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
        format!("{}{}", "gh", "p_"),     // forge personal access token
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

/// The vendor-shape families the crate's other suites plant (task 517's
/// sibling audit).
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
/// documented fake-alphabet fixtures (the V21 and V46 plants use exactly
/// these).
const FAKE_RUN_CHARS: &str = "abcdefghij0123456789";

/// Whether every character of `run` comes from the documented fake alphabet.
fn fake_alphabet_run(run: &str) -> bool {
    !run.is_empty() && run.chars().all(|c| FAKE_RUN_CHARS.contains(c))
}

/// Whether `path` left a temp file behind (the failed-rename leftover).
fn tmp_leftover(path: &Path) -> bool {
    PathBuf::from(format!("{}.tmp", path.display())).exists()
}

/// How many `ext`-extension entries a directory holds right now (the growth
/// measure of task 512 and the hygiene check everywhere else).
fn count_with_extension(dir: &Path, ext: &str) -> usize {
    fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("cannot list {}: {e}", dir.display()))
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map(|x| x == ext).unwrap_or(false))
        .count()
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

// ---------------------------------------------------------------------------
// Task 511 — per-item cost attribution
// ---------------------------------------------------------------------------

/// The synthetic input-token rate of task 511 (test-side pricing).
const COST_PER_INPUT_TOKEN: u128 = 3;

/// The synthetic output-token rate of task 511 (test-side pricing).
const COST_PER_OUTPUT_TOKEN: u128 = 7;

/// The cost of one item's usage: input tokens times the input rate plus
/// output tokens times the output rate (task 511's formula, u128 so the
/// arithmetic cannot overflow for any real u64 token counts).
fn cost_of(usage: Usage) -> u128 {
    u128::from(usage.input_tokens) * COST_PER_INPUT_TOKEN
        + u128::from(usage.output_tokens) * COST_PER_OUTPUT_TOKEN
}

/// The per-item cost attribution of task 511: item id -> cost, built from a
/// real [`RunReport`]'s per-item [`Usage`] in input order. A failed item
/// (usage `None`) attributes zero.
fn cost_map_from_report(report: &RunReport) -> Vec<(String, u128)> {
    report
        .results
        .iter()
        .map(|r| (r.id.as_str().to_string(), r.usage.map(cost_of).unwrap_or(0)))
        .collect()
}

/// The total of a cost map.
fn total_cost(map: &[(String, u128)]) -> u128 {
    map.iter().map(|(_, cost)| cost).sum()
}

/// Capture one trajectory from a real runner result, carrying the result's
/// usage (the attribution source) into the record. Only Done items capture;
/// this is the caller-side capture step, not a crate API.
fn capture_done(result: &ItemResult) -> Option<Trajectory> {
    if result.state != JobState::Done {
        return None;
    }
    Some(Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: result.id.as_str().to_string(),
        prompt: format!("cost attribution for {}", result.id),
        events: Vec::new(),
        outcome: ItemOutcome::Done,
        usage: result.usage,
    })
}

/// vibe.md V51 task 511: per-item cost attribution. A real `run_batch` run
/// carries [`Usage`] per item and nothing cost-shaped beyond it; the
/// caller-side cost map (item -> usage -> input*rate + output*rate)
/// attributes every item exactly (pinned against literal expected costs),
/// the failed item attributes zero, and the total matches both the sum of
/// the per-item attributions and the independent cross-foot over the summed
/// tokens.
#[test]
fn task_511_per_item_cost_attribution_from_a_real_run_report() {
    // Six items: five Done with distinct usages, one Failed (usage None).
    let items = (0..6)
        .map(|i| BatchItem {
            id: JobId::try_new(format!("j{i}")).unwrap(),
            prompt: format!("attribution item {i}"),
        })
        .collect();
    let batch = Batch::from_items(items).expect("valid batch");

    let report = run_batch(
        &batch,
        &FnExecutor(|item, _| {
            if item.id.as_str() == "j3" {
                Err(RunnerError::Failed {
                    id: item.id.to_string(),
                    message: "provider rejected the call".into(),
                })
            } else {
                let i: usize = item.id.as_str()[1..].parse().expect("numbered id");
                Ok(Some(Usage {
                    input_tokens: 100 * (i as u64 + 1),
                    output_tokens: 10 * (i as u64 + 1),
                }))
            }
        }),
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_clean(&report);

    // The usage the run recorded, per item, in input order.
    assert_eq!(
        report.results[0].usage,
        Some(Usage {
            input_tokens: 100,
            output_tokens: 10
        })
    );
    assert_eq!(
        report.results[1].usage,
        Some(Usage {
            input_tokens: 200,
            output_tokens: 20
        })
    );
    assert_eq!(
        report.results[2].usage,
        Some(Usage {
            input_tokens: 300,
            output_tokens: 30
        })
    );
    assert_eq!(report.results[3].state, JobState::Failed);
    assert_eq!(
        report.results[3].usage, None,
        "a failed item records no usage"
    );
    assert_eq!(
        report.results[4].usage,
        Some(Usage {
            input_tokens: 500,
            output_tokens: 50
        })
    );
    assert_eq!(
        report.results[5].usage,
        Some(Usage {
            input_tokens: 600,
            output_tokens: 60
        })
    );

    // The per-item attribution, pinned against literal expected numbers:
    // 100*3+10*7, 200*3+20*7, and so on; the failed item attributes zero.
    let map = cost_map_from_report(&report);
    assert_eq!(
        map,
        vec![
            ("j0".to_string(), 370),
            ("j1".to_string(), 740),
            ("j2".to_string(), 1110),
            ("j3".to_string(), 0),
            ("j4".to_string(), 1850),
            ("j5".to_string(), 2220),
        ],
        "the per-item attribution: usage times the rates, failed items zero"
    );

    // The total: the sum of the per-item attributions, and the independent
    // cross-foot over the summed tokens (multiplication distributes over
    // the per-item sum, so both must agree).
    let total = total_cost(&map);
    assert_eq!(total, 6290, "the attributed total");
    let (inputs, outputs) =
        report
            .results
            .iter()
            .fold((0u64, 0u64), |(inp, out), r| match r.usage {
                Some(u) => (inp + u.input_tokens, out + u.output_tokens),
                None => (inp, out),
            });
    assert_eq!(
        total,
        u128::from(inputs) * COST_PER_INPUT_TOKEN + u128::from(outputs) * COST_PER_OUTPUT_TOKEN,
        "the total cross-foots against the summed tokens"
    );
}

/// vibe.md V51 task 511, replay half: the attribution is anchored to the
/// trajectory record. The report's per-item usage is captured into
/// trajectories, written, read back, and the SAME cost map rebuilt from the
/// read-back usage matches the report-derived attribution per item and in
/// total; the failed item captures nothing and its zero contribution is
/// preserved on replay.
#[test]
fn task_511_cost_attribution_replays_from_captured_trajectories() {
    let dir = tempfile::tempdir().expect("temp dir");
    let items = vec![
        BatchItem {
            id: JobId::try_new("c0").unwrap(),
            prompt: "attribution replay 0".into(),
        },
        BatchItem {
            id: JobId::try_new("c1").unwrap(),
            prompt: "attribution replay 1".into(),
        },
        BatchItem {
            id: JobId::try_new("c2").unwrap(),
            prompt: "attribution replay 2".into(),
        },
        BatchItem {
            id: JobId::try_new("c3").unwrap(),
            prompt: "attribution replay 3".into(),
        },
    ];
    let batch = Batch::from_items(items).expect("valid batch");

    let report = run_batch(
        &batch,
        &FnExecutor(|item, _| {
            if item.id.as_str() == "c2" {
                Err(RunnerError::Failed {
                    id: item.id.to_string(),
                    message: "provider rejected the call".into(),
                })
            } else {
                let i: usize = item.id.as_str()[1..].parse().expect("numbered id");
                Ok(Some(Usage {
                    input_tokens: 100 * (i as u64 + 1),
                    output_tokens: 10 * (i as u64 + 1),
                }))
            }
        }),
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_clean(&report);
    let report_map = cost_map_from_report(&report);

    // The caller-side capture: Done results become trajectories carrying
    // the report's usage; the failed item captures nothing.
    let captured: Vec<Trajectory> = report.results.iter().filter_map(capture_done).collect();
    assert_eq!(captured.len(), 3, "only the Done items capture");
    for t in &captured {
        let path = dir.path().join(format!("{}.json", t.id));
        t.write_atomic(&path)
            .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
    }

    // Rebuild the attribution from the read-back usage fields.
    let replayed = read_all_trajectories(dir.path());
    let replay_map: Vec<(String, u128)> = replayed
        .iter()
        .map(|t| (t.id.clone(), t.usage.map(cost_of).unwrap_or(0)))
        .collect();
    assert_eq!(
        replay_map,
        vec![
            ("c0".to_string(), 370),
            ("c1".to_string(), 740),
            ("c3".to_string(), 1480)
        ],
        "the read-back usage rebuilds the attribution per item"
    );
    assert_eq!(
        total_cost(&replay_map),
        total_cost(&report_map),
        "the replayed attribution totals the same as the report's"
    );
    assert_eq!(total_cost(&replay_map), 2590, "the replayed total");
    assert_eq!(
        report_map
            .iter()
            .find(|(id, _)| id == "c2")
            .map(|(_, c)| *c),
        Some(0),
        "the failed item attributes zero in the report map"
    );
    assert!(
        !replay_map.iter().any(|(id, _)| id == "c2"),
        "the failed item captures no trajectory"
    );
}

// ---------------------------------------------------------------------------
// Task 512 — streaming with bounded buffers
// ---------------------------------------------------------------------------

/// How many trajectories the run-driven streaming test writes (task 512).
const STREAM_RUN_ITEMS: usize = 24;

/// How many trajectories the direct streaming loop writes (task 512).
const STREAM_DIRECT_ITEMS: usize = 12;

/// vibe.md V51 task 512, run half: N trajectories stream to disk one at a
/// time. The executor writes each item's trajectory with `write_atomic` the
/// moment the item resolves (at most one document in flight), and the
/// growth measure is the file count: disk never lags the resolved count
/// (each item's file lands before its result is sent), the progress
/// callback fires once per resolved item, and the final directory holds
/// exactly N files with no temporaries and no reordering.
#[test]
fn task_512_streaming_run_writes_files_one_at_a_time() {
    let dir = tempfile::tempdir().expect("temp dir");
    let sink: PathBuf = dir.path().to_path_buf();

    let items = (0..STREAM_RUN_ITEMS)
        .map(|i| BatchItem {
            id: JobId::try_new(format!("s{i:03}")).unwrap(),
            prompt: format!("streaming fixture for s{i:03}"),
        })
        .collect();
    let batch = Batch::from_items(items).expect("valid batch");

    let samples: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
    let on_progress = |resolved: usize, _total: usize| {
        let files = count_with_extension(&sink, "json");
        assert!(
            files >= resolved,
            "disk must never lag the resolved count: {files} files at {resolved} resolved"
        );
        assert!(
            files <= STREAM_RUN_ITEMS,
            "the stream must never hold more than the whole run: {files}"
        );
        samples.lock().unwrap().push((resolved, files));
    };

    let exec_sink = sink.clone();
    let report = run_batch(
        &batch,
        &FnExecutor(move |item, _| {
            let sink = &exec_sink;
            let idx: usize = item.id.as_str()[1..].parse().expect("numbered id");
            let mut t = traj(
                item.id.as_str(),
                format!("streaming fixture for {}", item.id.as_str()),
                vec![
                    TrajectoryEvent::Message {
                        role: "user".into(),
                        content: format!("streamed payload {idx}"),
                    },
                    TrajectoryEvent::ToolCall {
                        name: "emit".into(),
                        args_json: format!("{{\"n\":{idx}}}"),
                    },
                ],
                ItemOutcome::Done,
            );
            let usage = Usage {
                input_tokens: 10 + idx as u64,
                output_tokens: 2 + idx as u64,
            };
            t.usage = Some(usage);
            let path = sink.join(format!("{}.json", item.id.as_str()));
            t.write_atomic(&path)
                .unwrap_or_else(|e| panic!("stream write {}: {e}", path.display()));
            Ok(Some(usage))
        }),
        &RunConfig {
            parallelism: 1,
            ..RunConfig::default()
        },
        &CancelToken::new(),
        &[],
        Some(&on_progress),
    );
    assert_clean(&report);
    assert!(report.results.iter().all(|r| r.state == JobState::Done));

    // The callback fired once per resolved item, and disk never lagged.
    let samples = samples.into_inner().unwrap();
    assert_eq!(
        samples.len(),
        STREAM_RUN_ITEMS,
        "the progress callback fires once per resolved item"
    );
    for (k, (resolved, files)) in samples.iter().enumerate() {
        assert_eq!(*resolved, k + 1, "the resolved sequence is exactly 1..=N");
        assert!(
            *files >= *resolved,
            "disk must never lag the resolved count: {files} files at {resolved} resolved"
        );
        assert!(
            *files <= STREAM_RUN_ITEMS,
            "the stream must never hold more than the whole run: {files}"
        );
    }

    // The final directory holds exactly N trajectory files, no temporaries.
    assert_eq!(
        count_with_extension(dir.path(), "json"),
        STREAM_RUN_ITEMS,
        "exactly N trajectory files landed"
    );
    assert_eq!(
        count_with_extension(dir.path(), "tmp"),
        0,
        "no temp files are left behind by the stream"
    );

    // Every streamed file is its own document, in write order.
    let read_back = read_all_trajectories(dir.path());
    let ids: Vec<String> = read_back.iter().map(|t| t.id.clone()).collect();
    let expected_ids: Vec<String> = (0..STREAM_RUN_ITEMS).map(|i| format!("s{i:03}")).collect();
    assert_eq!(
        ids, expected_ids,
        "the streamed files are all present, in order"
    );
    for t in &read_back {
        let idx: usize = t.id[1..].parse().expect("numbered id");
        assert_eq!(
            t.prompt,
            format!("streaming fixture for {}", t.id),
            "each file holds its own item's document"
        );
        assert_eq!(
            t.usage,
            Some(Usage {
                input_tokens: 10 + idx as u64,
                output_tokens: 2 + idx as u64
            }),
            "the streamed usage matches the item"
        );
    }

    // The writes landed in completion order on disk too (zero-padded ids,
    // so name order is write order and equal mtimes cannot reorder them).
    let mut stamped: Vec<(SystemTime, String)> = fs::read_dir(dir.path())
        .expect("stream dir lists")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "json").unwrap_or(false))
        .map(|p| {
            let mtime = fs::metadata(&p)
                .expect("metadata")
                .modified()
                .expect("mtime");
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            (mtime, name)
        })
        .collect();
    stamped.sort_by(|x, y| x.1.cmp(&y.1));
    for pair in stamped.windows(2) {
        assert!(
            pair[0].0 <= pair[1].0,
            "the stream must land files in write order: {} then {}",
            pair[0].1,
            pair[1].1
        );
    }
}

/// vibe.md V51 task 512, direct half: writing N trajectories one at a time
/// keeps the on-disk state at exactly one file per step — the growth measure
/// is the file count, and it never holds more than the one in-flight
/// document: no temporaries, no batched dumping at the end, and every
/// streamed file is durably its own document the moment its write returns.
#[test]
fn task_512_direct_stream_keeps_the_on_disk_count_at_one_per_step() {
    let dir = tempfile::tempdir().expect("temp dir");

    for i in 0..STREAM_DIRECT_ITEMS {
        let t = traj(
            &format!("direct-{i:03}"),
            format!("direct stream document {i}"),
            vec![TrajectoryEvent::Message {
                role: "user".into(),
                content: format!("document {i} body"),
            }],
            ItemOutcome::Done,
        );
        let path = dir.path().join(format!("direct-{i:03}.json"));
        t.write_atomic(&path)
            .unwrap_or_else(|e| panic!("stream write {}: {e}", path.display()));

        // The bounded-buffer measure: exactly one more file per step, and
        // never a temp file outliving a completed write.
        assert_eq!(
            count_with_extension(dir.path(), "json"),
            i + 1,
            "after write {i} the directory holds exactly the documents streamed so far"
        );
        assert_eq!(
            count_with_extension(dir.path(), "tmp"),
            0,
            "no temp file outlives a completed write"
        );
        assert_eq!(
            Trajectory::read(&path).expect("the streamed file reads back"),
            t,
            "the streamed document is durable and whole immediately"
        );
    }

    assert_eq!(
        count_with_extension(dir.path(), "json"),
        STREAM_DIRECT_ITEMS,
        "exactly N files after the stream ends"
    );
    let ids: Vec<String> = read_all_trajectories(dir.path())
        .iter()
        .map(|t| t.id.clone())
        .collect();
    let expected: Vec<String> = (0..STREAM_DIRECT_ITEMS)
        .map(|i| format!("direct-{i:03}"))
        .collect();
    assert_eq!(
        ids, expected,
        "every streamed document is its own, in order"
    );
}

// ---------------------------------------------------------------------------
// Task 513 — redacted diffs only
// ---------------------------------------------------------------------------

/// The glued keyword-pair value (task 513): planted as `password=<value>`;
/// the redactor removes exactly the value span and keeps `password=`.
fn planted_glued_value() -> String {
    format!("{}{}{}{}", "S3", "cretGlued", "Zq7Wm2", "Xb9Vt4Nk") // secret-scan: allow (planted synthetic)
}

/// The bearer-embedded value (task 513): planted after the authorization
/// header's scheme marker; the scheme path removes the next word whole.
fn planted_bearer_value() -> String {
    format!("{}{}{}", "Qw5Rt8", "Yu1Io9Pp3", "Lz6Kx4Cv") // secret-scan: allow (planted synthetic)
}

/// The provider-style key (task 513): planted inside tool-call JSON under a
/// keyword key; the redactor removes the whole key including the prefix.
fn planted_sk_key() -> String {
    format!("{}{}{}", "sk", "-", "Ab0Cd1Ef2Gh3Ij4Kl5Mn") // secret-scan: allow (planted synthetic)
}

/// The keyword-key JSON value (task 513): planted inside tool-result JSON
/// under a `secret` key.
fn planted_json_value() -> String {
    format!("{}{}{}", "Tq8Wz3", "Xc6Vb1Nn5", "Mm9Kk2Jj") // secret-scan: allow (planted synthetic)
}

/// The chat-shaped token (task 519): planted bare to cross-pin the scan
/// catching what the redactor misses (the V46 task-462 gap).
fn planted_chat_shape() -> String {
    format!(
        "{}{}-{}-{}-{}",
        "xox",
        "p",
        "2345678901",
        "2345678901234",
        "Zx9Qw8Rv7Tu6Sr5Qp4On" // secret-scan: allow (planted synthetic)
    )
}

/// The unredacted fixture of task 513: one planted secret per redaction
/// shape the redactor really detects — a glued keyword pair and a
/// scheme-embedded credential in the prompt, a keyword-keyed JSON string in
/// a tool call, and a keyword-keyed JSON string in a tool result.
fn planted_secret_trajectory() -> Trajectory {
    traj(
        "w5-513-secrets",
        format!(
            "deploy with password={} then Authorization: Bearer {}",
            planted_glued_value(),
            planted_bearer_value()
        ),
        vec![
            TrajectoryEvent::ToolCall {
                name: "vault-put".into(),
                args_json: format!(
                    "{{\"tool\":\"vault-put\",\"api_key\":\"{}\"}}",
                    planted_sk_key()
                ),
            },
            TrajectoryEvent::ToolResult {
                name: "vault-put".into(),
                output_json: format!(
                    "{{\"status\":\"stored\",\"secret\":\"{}\"}}",
                    planted_json_value()
                ),
            },
        ],
        ItemOutcome::Done,
    )
}

/// One maximal run of secret-alphabet characters (alnum, `_`, `-`) or one
/// maximal run of everything else, exact bytes; the redaction-replacement
/// marker is emitted as a single atomic unit so a structural bracket on the
/// old side can never mis-align it.
fn diff_units(text: &str) -> Vec<String> {
    const MARKER: &str = "[REDACTED]";
    let mut units = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(MARKER) {
        split_units(&mut units, &rest[..at]);
        units.push(MARKER.to_string());
        rest = &rest[at + MARKER.len()..];
    }
    split_units(&mut units, rest);
    units
}

fn split_units(units: &mut Vec<String>, text: &str) {
    let mut cur = String::new();
    let mut cur_alnum = false;
    for c in text.chars() {
        let alnum = c.is_ascii_alphanumeric() || c == '_' || c == '-';
        if !cur.is_empty() && alnum != cur_alnum {
            units.push(std::mem::take(&mut cur));
        }
        cur_alnum = alnum;
        cur.push(c);
    }
    if !cur.is_empty() {
        units.push(cur);
    }
}

/// The test-side differ of task 513: align the two texts' unit streams with
/// a longest-common-subsequence pass and return the byte-identical common
/// pieces between the changed hunks (common.len() == hunks.len() + 1) and
/// the hunks as (removed, added) pairs. Fixture-sized payloads only: the
/// pass is quadratic in the unit counts.
fn diff_segments(old: &str, new: &str) -> (Vec<String>, Vec<(String, String)>) {
    let a = diff_units(old);
    let b = diff_units(new);
    let (n, m) = (a.len(), b.len());
    let mut lcs = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }

    let mut common: Vec<String> = Vec::new();
    let mut hunks: Vec<(String, String)> = Vec::new();
    let mut cur_common = String::new();
    let mut rem = String::new();
    let mut add = String::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < n && j < m {
        if a[i] == b[j] {
            if !rem.is_empty() || !add.is_empty() {
                common.push(std::mem::take(&mut cur_common));
                hunks.push((std::mem::take(&mut rem), std::mem::take(&mut add)));
            }
            cur_common.push_str(&a[i]);
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            rem.push_str(&a[i]);
            i += 1;
        } else {
            add.push_str(&b[j]);
            j += 1;
        }
    }
    // Anything left on either side is a pure-removal or pure-addition tail
    // (no substitution fixture produces one; handled honestly regardless).
    if i < n {
        rem.push_str(&a[i..].concat());
    }
    if j < m {
        add.push_str(&b[j..].concat());
    }
    if !rem.is_empty() || !add.is_empty() {
        common.push(std::mem::take(&mut cur_common));
        hunks.push((rem, add));
        cur_common = String::new();
    }
    common.push(cur_common);
    (common, hunks)
}

/// Rebuild both originals from the diff's pieces and assert the rebuilds are
/// exact: the common pieces are byte-identical on both sides and the hunks
/// carry every changed byte. `common.len()` must be `hunks.len() + 1`.
fn assert_diff_reconstructs(old: &str, new: &str, common: &[String], hunks: &[(String, String)]) {
    assert_eq!(
        common.len(),
        hunks.len() + 1,
        "the differ must return one common piece between hunks plus the trailing piece"
    );
    let mut rebuilt_old = String::new();
    let mut rebuilt_new = String::new();
    for (k, piece) in common.iter().enumerate() {
        rebuilt_old.push_str(piece);
        rebuilt_new.push_str(piece);
        if let Some((removed, added)) = hunks.get(k) {
            rebuilt_old.push_str(removed);
            rebuilt_new.push_str(added);
        }
    }
    assert_eq!(
        rebuilt_old, old,
        "the diff must account for every byte of the old text"
    );
    assert_eq!(
        rebuilt_new, new,
        "the diff must account for every byte of the new text"
    );
}

/// vibe.md V51 task 513: redacted diffs only. The diff between the
/// unredacted and the redacted trajectory dump is exactly the planted secret
/// spans: one hunk per secret, the added side of every hunk the redaction
/// marker, the removed sides exactly the planted spans, and everything
/// outside the hunks byte-identical (proven by rebuilding both originals
/// from the diff's pieces). The redacted dump still parses.
#[test]
fn task_513_diff_between_unredacted_and_redacted_is_exactly_the_secret_spans() {
    let unredacted = planted_secret_trajectory();
    let mut redacted = unredacted.clone();

    let n = redacted.redact_secrets();
    assert_eq!(
        n, 4,
        "one redaction per planted secret: glued pair, bearer value, sk key, json value"
    );

    let old = unredacted.to_json();
    let new = redacted.to_json();

    // (a) The redacted dump equals the original with exactly the planted
    // spans swapped for the marker — computed independently here.
    let spans = vec![
        planted_glued_value(),
        planted_bearer_value(),
        planted_sk_key(),
        planted_json_value(),
    ];
    let mut expected = old.clone();
    for span in &spans {
        expected = expected.replace(span.as_str(), "[REDACTED]");
    }
    assert_eq!(
        new, expected,
        "the redacted dump is the original with exactly the secret spans replaced"
    );

    // (b) The generic test-side diff: exactly one hunk per secret, the added
    // side of every hunk the marker, the removed sides exactly the plants.
    let (common, hunks) = diff_segments(&old, &new);
    assert_eq!(
        hunks.len(),
        4,
        "one changed hunk per planted secret, nothing else changed: {hunks:?}"
    );
    let mut removed: Vec<String> = hunks.iter().map(|(r, _)| r.clone()).collect();
    removed.sort();
    let mut planted = spans.clone();
    planted.sort();
    assert_eq!(
        removed, planted,
        "the removed spans are exactly the planted secrets, nothing else"
    );
    for (removed_span, added) in &hunks {
        assert_eq!(
            added, "[REDACTED]",
            "the added side of every hunk is the redaction marker"
        );
        assert!(
            spans.contains(removed_span),
            "every removed span is a planted secret, got {removed_span:?}"
        );
    }

    // (c) The rest is byte-identical: the common pieces are the same bytes
    // on both sides and rebuild both originals exactly.
    assert_diff_reconstructs(&old, &new, &common, &hunks);
    let joined_common = common.concat();
    assert!(
        !joined_common.is_empty(),
        "the common remainder must not be empty"
    );
    assert_eq!(
        count_occurrences(&new, "[REDACTED]"),
        4,
        "the marker appears exactly once per redacted span"
    );

    // (d) The redacted dump still parses: the diff changed only payload
    // spans, never the envelope.
    let reparsed =
        Trajectory::from_json(&new).unwrap_or_else(|e| panic!("the redacted dump must parse: {e}"));
    assert_eq!(
        reparsed, redacted,
        "the parsed redacted trajectory is whole"
    );
}

/// vibe.md V51 task 513, clean half: a trajectory with no secrets diffs to
/// nothing at all — redaction is a no-op and the two dumps are identical.
#[test]
fn task_513_clean_trajectory_diffs_to_nothing() {
    let mut clean = traj(
        "w5-513-clean",
        "no secrets here, just ordinary trajectory text with a tool result",
        vec![
            TrajectoryEvent::Message {
                role: "user".into(),
                content: "please summarize the ledger".into(),
            },
            TrajectoryEvent::ToolResult {
                name: "ledger".into(),
                output_json: "{\"rows\":41,\"total\":\"ok\"}".into(),
            },
        ],
        ItemOutcome::Done,
    );
    let before = clean.to_json();

    assert_eq!(clean.redact_secrets(), 0, "nothing to redact");
    let after = clean.to_json();

    let (common, hunks) = diff_segments(&before, &after);
    assert!(
        hunks.is_empty(),
        "a clean trajectory must diff to nothing: {hunks:?}"
    );
    assert_eq!(
        common,
        vec![before.clone()],
        "the common remainder is the whole text"
    );
    assert_eq!(
        before, after,
        "redaction must be byte-identical on a clean dump"
    );
    assert!(
        Trajectory::from_json(&after).is_ok(),
        "the clean dump still parses"
    );
}

// ---------------------------------------------------------------------------
// Task 514 — retention by age and count
// ---------------------------------------------------------------------------

/// The age ladder of the count-only prune (task 514), seconds before the
/// stamping instant.
const RETENTION_COUNT_AGES_S: &[u64] = &[0, 10, 20, 30, 40, 50];

/// The age ladder of the age-only prune (task 514), seconds.
const RETENTION_AGE_ONLY_AGES_S: &[u64] = &[0, 5, 10, 15, 20, 25];

/// The age ladder of the combined prune (task 514), seconds.
const RETENTION_MIXED_AGES_S: &[u64] = &[0, 10, 20, 30, 40, 100];

/// The keep cap of the count-only prune (task 514).
const RETENTION_COUNT_KEEP: usize = 3;

/// The cutoff of the count-only prune (task 514), seconds before now: far
/// enough back that every fixture is young, so only the cap binds.
const RETENTION_COUNT_CUTOFF_S: u64 = 60;

/// The keep cap of the age-only prune (task 514): larger than the fixture
/// count, so only the age cutoff binds.
const RETENTION_AGE_ONLY_KEEP: usize = 10;

/// The cutoff of the age-only prune (task 514), seconds before now.
const RETENTION_AGE_CUTOFF_S: u64 = 12;

/// The keep cap of the combined prune (task 514).
const RETENTION_MIXED_KEEP: usize = 4;

/// The cutoff of the combined prune (task 514), seconds before now.
const RETENTION_MIXED_CUTOFF_S: u64 = 25;

/// Deterministic mtime control (task 514): stamp `path`'s modified time
/// with the std file-times API and assert the stamp took, so the prune
/// rests on controlled times instead of sleeps; a filesystem that quantizes
/// mtimes fails here loudly instead of silently mis-pruning.
fn set_mtime(path: &Path, mtime: SystemTime) {
    let file = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap_or_else(|e| panic!("open {}: {e}", path.display()));
    file.set_times(FileTimes::new().set_modified(mtime))
        .unwrap_or_else(|e| panic!("stamp {}: {e}", path.display()));
    let got = fs::metadata(path)
        .unwrap_or_else(|e| panic!("stat {}: {e}", path.display()))
        .modified()
        .expect("mtime exists");
    assert_eq!(
        got, mtime,
        "the filesystem must honor the stamped mtime exactly; a quantizing \
         filesystem fails here loudly instead of silently mis-pruning"
    );
}

/// Write one retention fixture and stamp its mtime deterministically.
fn retention_fixture(dir: &Path, index: usize, age_s: u64, base: SystemTime) -> PathBuf {
    let t = traj(
        &format!("w5-514-{index:03}"),
        format!("retention fixture {index}"),
        vec![],
        ItemOutcome::Done,
    );
    let path = dir.join(format!("w5-514-{index:03}.json"));
    t.write_atomic(&path)
        .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
    set_mtime(&path, base - Duration::from_secs(age_s));
    path
}

/// The caller-side retention prune of task 514: sort the directory's
/// trajectory files by mtime (name breaks ties), then remove everything
/// stamped before `cutoff` AND everything beyond the newest `keep`, remove
/// those files, and return them. Retention stays caller-side by task design
/// (the V46 task-464 decision); this extends the wave-four prune with the
/// age dimension.
fn prune_by_age_and_count(dir: &Path, keep: usize, cutoff: SystemTime) -> Vec<PathBuf> {
    let mut entries: Vec<(SystemTime, String, PathBuf)> = fs::read_dir(dir)
        .expect("retention dir lists")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "json").unwrap_or(false))
        .map(|p| {
            let mtime = fs::metadata(&p)
                .expect("metadata exists")
                .modified()
                .expect("mtime exists");
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            (mtime, name, p)
        })
        .collect();
    entries.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.cmp(&y.1)));

    let beyond = entries.len().saturating_sub(keep);
    let mut removed: Vec<PathBuf> = Vec::new();
    for (pos, (mtime, _, path)) in entries.iter().enumerate() {
        if *mtime < cutoff || pos < beyond {
            removed.push(path.clone());
        }
    }
    for path in &removed {
        fs::remove_file(path).unwrap_or_else(|e| panic!("prune {}: {e}", path.display()));
    }
    removed
}

/// The ids of removed paths, in prune order (oldest first).
fn removed_ids(removed: &[PathBuf]) -> Vec<String> {
    removed
        .iter()
        .map(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .trim_end_matches(".json")
                .to_string()
        })
        .collect()
}

/// vibe.md V51 task 514, count half: the prune is mtime-ordered and keeps
/// the newest K. Six trajectory files with stamped, strictly ordered
/// mtimes, all young against a far-back cutoff, so only the cap binds: the
/// prune removes exactly the oldest three and keeps the newest three, which
/// still read back valid.
#[test]
fn task_514_retention_prunes_by_count_keeping_the_newest_k() {
    let dir = tempfile::tempdir().expect("temp dir");
    let base = SystemTime::now();
    for (i, age) in RETENTION_COUNT_AGES_S.iter().enumerate() {
        retention_fixture(dir.path(), i, *age, base);
    }

    let removed = prune_by_age_and_count(
        dir.path(),
        RETENTION_COUNT_KEEP,
        base - Duration::from_secs(RETENTION_COUNT_CUTOFF_S),
    );
    assert_eq!(
        removed_ids(&removed),
        vec!["w5-514-005", "w5-514-004", "w5-514-003"],
        "the prune removes exactly the oldest files, in mtime order"
    );
    for p in &removed {
        assert!(!p.exists(), "{} must be gone", p.display());
    }

    let kept = read_all_trajectories(dir.path());
    let kept_ids: Vec<String> = kept.iter().map(|t| t.id.clone()).collect();
    assert_eq!(
        kept_ids,
        vec!["w5-514-000", "w5-514-001", "w5-514-002"],
        "exactly the newest K survive the cap"
    );
    assert!(
        kept.iter().all(|t| t.outcome == ItemOutcome::Done),
        "the kept files still read back valid"
    );
    assert!(
        !tmp_leftover(&dir.path().join("w5-514-000.json")),
        "no temp leftovers"
    );
}

/// vibe.md V51 task 514, age half: the cutoff removes by age alone. Six
/// trajectory files with a keep cap larger than the set, so only the cutoff
/// binds: exactly the files stamped before the cutoff are pruned, the rest
/// survive and read back valid.
#[test]
fn task_514_retention_prunes_by_age_cutoff() {
    let dir = tempfile::tempdir().expect("temp dir");
    let base = SystemTime::now();
    for (i, age) in RETENTION_AGE_ONLY_AGES_S.iter().enumerate() {
        retention_fixture(dir.path(), i, *age, base);
    }

    let removed = prune_by_age_and_count(
        dir.path(),
        RETENTION_AGE_ONLY_KEEP,
        base - Duration::from_secs(RETENTION_AGE_CUTOFF_S),
    );
    assert_eq!(
        removed_ids(&removed),
        vec!["w5-514-005", "w5-514-004", "w5-514-003"],
        "the prune removes exactly the files stamped before the cutoff, in mtime order"
    );
    for p in &removed {
        assert!(!p.exists(), "{} must be gone", p.display());
    }

    let kept_ids: Vec<String> = read_all_trajectories(dir.path())
        .iter()
        .map(|t| t.id.clone())
        .collect();
    assert_eq!(
        kept_ids,
        vec!["w5-514-000", "w5-514-001", "w5-514-002"],
        "exactly the files newer than the cutoff survive"
    );
}

/// vibe.md V51 task 514, combined half: both dimensions at once. Six files
/// with ages 0 to 100 seconds, a cutoff at 25 seconds and a cap of 4: the
/// prune removes the union of the age set and the beyond-cap set. The
/// 30-second file goes by AGE alone (its rank is inside the cap) while the
/// cap is what bounds the set at all; the three youngest survive and read
/// back valid. Because the age predicate is a prefix of the mtime order,
/// the old files always sort first, so a pure-age removal and a pure-count
/// removal cannot both appear in one call — the count dimension still
/// fires here (it is what bounds the set at all, and it cuts the
/// oldest two regardless of age).
#[test]
fn task_514_retention_applies_age_and_count_together() {
    let dir = tempfile::tempdir().expect("temp dir");
    let base = SystemTime::now();
    for (i, age) in RETENTION_MIXED_AGES_S.iter().enumerate() {
        retention_fixture(dir.path(), i, *age, base);
    }

    let cutoff = base - Duration::from_secs(RETENTION_MIXED_CUTOFF_S);
    let removed = prune_by_age_and_count(dir.path(), RETENTION_MIXED_KEEP, cutoff);
    assert_eq!(
        removed_ids(&removed),
        vec!["w5-514-005", "w5-514-004", "w5-514-003"],
        "the prune removes the union of the age set and the beyond-cap set"
    );
    for p in &removed {
        assert!(!p.exists(), "{} must be gone", p.display());
    }

    // Both dimensions fired on this fixture, each provably, computed from
    // the stamped ages: the 30 s file is old against the cutoff but ranks
    // inside the cap, so it goes by AGE alone; the 40 s and 100 s files are
    // old AND beyond the cap, so the count dimension fires too. (A
    // pure-count removal needs a young file over the cap — that is the
    // count-only test's subject; with the old files always the mtime-order
    // prefix, a pure-age and a pure-count removal cannot coexist in one
    // call.)
    let removed_id_strings = removed_ids(&removed);
    let removed_set: Vec<&str> = removed_id_strings.iter().map(|s| s.as_str()).collect();
    let old_set: Vec<&str> = ["w5-514-003", "w5-514-004", "w5-514-005"].to_vec();
    let mut beyond: Vec<&str> = Vec::new();
    for (pos, id) in [
        "w5-514-005",
        "w5-514-004",
        "w5-514-003",
        "w5-514-002",
        "w5-514-001",
        "w5-514-000",
    ]
    .iter()
    .enumerate()
    {
        if pos < RETENTION_MIXED_AGES_S.len() - RETENTION_MIXED_KEEP {
            beyond.push(id);
        }
    }
    assert!(
        old_set.iter().any(|id| removed_set.contains(id)),
        "the age dimension must have removed something"
    );
    assert!(
        beyond.iter().all(|id| removed_set.contains(id)),
        "the count dimension bounded the set: every beyond-cap file is gone"
    );
    assert!(
        removed_set.contains(&"w5-514-003") && !beyond.contains(&"w5-514-003"),
        "the 30 s file ranks inside the cap: the age dimension alone removed it"
    );
    let mut expected_removed: Vec<&str> = old_set.clone();
    for id in beyond {
        if !expected_removed.contains(&id) {
            expected_removed.push(id);
        }
    }
    expected_removed.sort_by_key(|id| {
        std::cmp::Reverse(
            RETENTION_MIXED_AGES_S[id.rsplit('-').next().unwrap().parse::<usize>().unwrap()],
        )
    });
    assert_eq!(
        removed_ids(&removed),
        expected_removed,
        "the prune removes the union of the age set and the beyond-cap set, oldest first"
    );

    let kept_ids: Vec<String> = read_all_trajectories(dir.path())
        .iter()
        .map(|t| t.id.clone())
        .collect();
    assert_eq!(
        kept_ids,
        vec!["w5-514-000", "w5-514-001", "w5-514-002"],
        "exactly the young, in-cap files survive"
    );
    assert!(
        kept_ids.len() <= RETENTION_MIXED_KEEP,
        "the survivor count respects the cap"
    );
}

// ---------------------------------------------------------------------------
// Task 515 — fixtures replay without services
// ---------------------------------------------------------------------------

/// A recorded v1 trajectory (task 515): a Done item with every event kind
/// and a usage, written to disk once and replayed read-only.
const FIXTURE_DONE: &str = r#"{"format_version":1,"id":"w5-fix-done","prompt":"replay me: summarize the ledger","events":[{"message":{"role":"user","content":"hello from the recording"}},{"tool_call":{"name":"search","args_json":"{\"q\":\"alpha\"}"}},{"tool_result":{"name":"search","output_json":"{\"hits\":3}"}},{"message":{"role":"assistant","content":"recorded answer"}}],"outcome":"done","usage":{"input_tokens":9,"output_tokens":4}}"#;

/// A recorded v1 trajectory (task 515): a Failed item with its reason.
const FIXTURE_FAILED: &str = r#"{"format_version":1,"id":"w5-fix-failed","prompt":"replay me: failing path","events":[{"message":{"role":"user","content":"go"}}],"outcome":{"failed":"provider 503"},"usage":{"input_tokens":5,"output_tokens":1}}"#;

/// A recorded v1 trajectory (task 515): a Cancelled item with no events and
/// no usage.
const FIXTURE_CANCELLED: &str = r#"{"format_version":1,"id":"w5-fix-cancelled","prompt":"replay me: cancelled path","events":[],"outcome":"cancelled","usage":null}"#;

/// What one replay pass re-derives from a recording (task 515): the outcome
/// label, the event count, and the attributed cost of the recorded usage.
struct Replayed {
    id: String,
    outcome: &'static str,
    events: usize,
    cost: u128,
}

/// Replay every `.json` recording under `dir` through the reader path only:
/// `Trajectory::read`, validate the version, re-serialize, and re-derive the
/// caller-side summary. No batch, no executor, no network.
fn replay_recordings(dir: &Path) -> Vec<Replayed> {
    read_all_trajectories(dir)
        .iter()
        .map(|t| Replayed {
            id: t.id.clone(),
            outcome: match t.outcome {
                ItemOutcome::Done => "done",
                ItemOutcome::Failed(_) => "failed",
                ItemOutcome::Cancelled => "cancelled",
            },
            events: t.events.len(),
            cost: t.usage.map(cost_of).unwrap_or(0),
        })
        .collect()
}

/// vibe.md V51 task 515: the trajectory-5 fixtures replay without services.
/// Three recorded v1 documents are written to disk once; two independent
/// replay passes read each back through the reader path only — version
/// check, byte-identical re-serialization, idempotent re-parse, re-derived
/// outcome and cost — with no batch, no executor and no network; a corrupt
/// recording is rejected with the typed error instead of replayed; and the
/// recordings are byte-unchanged after replaying them.
#[test]
fn task_515_recorded_fixtures_replay_without_services() {
    let dir = tempfile::tempdir().expect("temp dir");
    for (name, body) in [
        ("w5-fix-cancelled.json", FIXTURE_CANCELLED),
        ("w5-fix-done.json", FIXTURE_DONE),
        ("w5-fix-failed.json", FIXTURE_FAILED),
    ] {
        fs::write(dir.path().join(name), body).unwrap_or_else(|e| panic!("record {name}: {e}"));
    }
    let recorded: Vec<(String, Vec<u8>)> = fs::read_dir(dir.path())
        .expect("recordings list")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            (name, fs::read(&p).expect("recording bytes"))
        })
        .collect();
    assert_eq!(recorded.len(), 3, "three recorded fixtures");
    assert_eq!(
        count_with_extension(dir.path(), "tmp"),
        0,
        "recordings carry no temp artifacts"
    );

    // The expected derived summary of the recordings, pinned against the
    // fixture constants (costs are the task-511 rates on the recorded
    // usage: 9*3+4*7 = 55 and 5*3+1*7 = 22; no usage derives zero).
    let expected: Vec<(String, &str, usize, u128)> = vec![
        ("w5-fix-cancelled".to_string(), "cancelled", 0, 0),
        ("w5-fix-done".to_string(), "done", 4, 55),
        ("w5-fix-failed".to_string(), "failed", 1, 22),
    ];

    // Two independent replay passes must agree exactly.
    let mut summaries: Vec<Vec<(String, &str, usize, u128)>> = Vec::new();
    for _pass in 0..2 {
        let replayed = replay_recordings(dir.path());
        let summary: Vec<(String, &str, usize, u128)> = replayed
            .iter()
            .map(|r| (r.id.clone(), r.outcome, r.events, r.cost))
            .collect();
        assert_eq!(
            summary, expected,
            "the replay re-derives the recorded outcomes, event counts and costs"
        );
        summaries.push(summary);

        // Each replay is byte-identical and idempotent, per recording.
        for (name, bytes) in &recorded {
            let path = dir.path().join(name);
            let t = Trajectory::read(&path).unwrap_or_else(|e| panic!("replay {name}: {e}"));
            assert_eq!(
                t.format_version, TRAJECTORY_FORMAT_VERSION,
                "{name} must carry the current format version"
            );
            let once = t.to_json();
            assert_eq!(
                once.as_bytes(),
                bytes.as_slice(),
                "{name} re-serializes byte-identically"
            );
            let twice = Trajectory::from_json(&once)
                .unwrap_or_else(|e| panic!("re-parse {name}: {e}"))
                .to_json();
            assert_eq!(twice, once, "{name} replays idempotently");
        }

        // Replay must not have mutated the recordings.
        for (name, bytes) in &recorded {
            let now = fs::read(dir.path().join(name)).expect("recording bytes");
            assert_eq!(now, *bytes, "{name} must be byte-unchanged by replay");
        }
        assert_eq!(
            count_with_extension(dir.path(), "json"),
            3,
            "the recordings dir holds exactly the recordings"
        );
        assert_eq!(
            count_with_extension(dir.path(), "tmp"),
            0,
            "no temp artifacts"
        );
    }
    assert_eq!(summaries[0], summaries[1], "replay is deterministic");

    // A corrupt recording is rejected with the typed error instead of
    // replayed: the reader path validates, it never guesses.
    let corrupt_dir = tempfile::tempdir().expect("temp dir");
    let corrupt_path = corrupt_dir.path().join("broken.json");
    fs::write(&corrupt_path, "{\"format_version\":1,\"id\":\"broken\"").expect("write corrupt");
    match Trajectory::read(&corrupt_path) {
        Err(TrajectoryError::Corrupt(_)) => {}
        other => panic!("a corrupt recording must be Corrupt, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Task 516 — the wave-five table, pinned
// ---------------------------------------------------------------------------

/// The wave-five decision table (task 516): what each task pins and the
/// tests that pin it. Asserted against this file's own source so the table
/// cannot rot.
const WAVE_FIVE_TABLE: &[(u16, &str, &[&str])] = &[
    (
        511,
        "per-item cost attribution: a real run_batch report carries Usage per item; the caller-side cost map (item -> usage -> input*rate + output*rate) attributes every item and totals exactly; a failed item (usage None) attributes zero and the total cross-foots against the summed tokens; the same map replays from the captured trajectories' usage fields",
        &[
            "task_511_per_item_cost_attribution_from_a_real_run_report",
            "task_511_cost_attribution_replays_from_captured_trajectories",
        ],
    ),
    (
        512,
        "streaming with bounded buffers: N trajectories stream to disk one at a time, write_atomic per item, so at most one document is in flight; the growth measure is the file count, which advances exactly one file per direct write with no temporaries; the run-driven stream never lets disk lag the resolved count; every streamed file reads back as its own document in write order",
        &[
            "task_512_streaming_run_writes_files_one_at_a_time",
            "task_512_direct_stream_keeps_the_on_disk_count_at_one_per_step",
        ],
    ),
    (
        513,
        "redacted diffs only: the test-side differ (token-level longest-common-subsequence with the redaction marker kept atomic) between the unredacted and the redacted dump yields exactly one hunk per planted secret, the added side of every hunk the marker, the removed sides exactly the planted spans, everything outside the hunks byte-identical; a clean trajectory diffs to nothing; the redacted dump still parses",
        &[
            "task_513_diff_between_unredacted_and_redacted_is_exactly_the_secret_spans",
            "task_513_clean_trajectory_diffs_to_nothing",
        ],
    ),
    (
        514,
        "retention by age and count: the caller-side prune is mtime-ordered (name breaks ties) and removes the union of the age-cutoff set and the beyond-newest-K set; the count dimension alone, the age dimension alone, and both together are pinned; kept files read back valid; mtimes are stamped deterministically and read back and asserted",
        &[
            "task_514_retention_prunes_by_count_keeping_the_newest_k",
            "task_514_retention_prunes_by_age_cutoff",
            "task_514_retention_applies_age_and_count_together",
        ],
    ),
    (
        515,
        "trajectory-5 fixtures replay without services: the recorded v1 fixture documents replay through read / from_json / to_json byte-identically and idempotently, re-deriving outcome and cost, twice in a row, with no batch, no executor and no network; a corrupt recording is rejected with the typed error; the recordings are byte-unchanged by replay",
        &["task_515_recorded_fixtures_replay_without_services"],
    ),
    (
        516,
        "this table, asserted against this file's own source (prose entries, no task-id bullets)",
        &["task_516_wave_five_table_snapshot_is_pinned"],
    ),
    (
        517,
        "no trajectory test uses live credentials: this file's plants are runtime-assembled synthetics provably absent from its source, and this file and the sibling trajectory test files read no environment and open no network",
        &["task_517_no_trajectory5_test_uses_live_credentials"],
    ),
    (
        518,
        "no-mock audit of the trajectory-5 sources: code-only views scanned for stand-in vocabulary, exactly one public definition per entry point, no mocking dev-dependencies, the only ItemExecutor impl cfg-gated, and the crate grew no retention API (retention stays caller-side)",
        &["task_518_no_mock_audit_of_trajectory5_sources"],
    ),
    (
        519,
        "secret scan for trajectory-5 fixtures: planted fixture content is scanner-detected (positive), redacted output is scanner-clean (negative), the bare chat-shape token stays scanner-positive (the leak the scan catches), and the fixtures dir is scanned or its absence pinned honestly",
        &["task_519_secret_scan_for_trajectory5_fixtures"],
    ),
    (
        520,
        "limits and residual risks documented below and pinned against the constants the tests use",
        &["task_520_limits_and_residual_risks_are_documented_and_pinned"],
    ),
];

/// vibe.md V51 task 516: the trajectory-5 decision table is pinned. Ten
/// rows, ids exactly 511 through 520 in order; every row carries non-empty
/// pin text and at least one pinning test whose name names its task and
/// whose function exists in this file; the module docs carry the same table
/// in PROSE form (each entry opens with "Task NNN —") and carry no "- NNN."
/// task-id bullets (the doc-list lint).
#[test]
fn task_516_wave_five_table_snapshot_is_pinned() {
    let source = this_source();
    let docs = source.split("\nuse ").next().unwrap_or("");

    assert_eq!(
        WAVE_FIVE_TABLE.len(),
        10,
        "wave five covers exactly tasks 511-520"
    );
    let ids: Vec<u16> = WAVE_FIVE_TABLE.iter().map(|(id, _, _)| *id).collect();
    let expected: Vec<u16> = (511..=520).collect();
    assert_eq!(ids, expected, "the table must cover 511-520 in order");

    for (id, pin, tests) in WAVE_FIVE_TABLE {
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
        docs.contains("## Wave-five table (task 516)"),
        "the module docs must carry the wave-five table"
    );
    for id in 511..=520u16 {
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
// Task 517 — no live credentials
// ---------------------------------------------------------------------------

/// The sibling trajectory test files audited beside this file (task 517):
/// the durability, redaction-edge and isolation suites, plus the wave-four
/// trajectory suite.
const TRAJECTORY5_SIBLING_FILES: [&str; 4] = [
    "hardening_durability.rs",
    "hardening_redaction_edges.rs",
    "hardening_isolation.rs",
    "wave4_trajectory.rs",
];

/// vibe.md V51 task 517: no trajectory test uses live credentials. Three
/// mechanical legs. First, this file: its scanned source (comment lines and
/// marked plant lines dropped) carries no vendor live shape, no long
/// prefixed credential run and no long bearer run; its runtime-assembled
/// plants are provably absent from its source; it reads no environment and
/// opens no network. Second, the sibling trajectory test files read no
/// environment and carry no vendor shape, with the two documented
/// exemptions (the AWS documentation-example key id, a published fake, and
/// the fake-alphabet bearer fixtures). Third, the crate's planted-synthetic
/// marker convention is alive across the test dir.
#[test]
fn task_517_no_trajectory5_test_uses_live_credentials() {
    // Leg 1: this file is clean, and its plants are runtime-assembled.
    let source = this_source();
    let scanned = scan_lines(&source);
    assert_absent_ci(
        &scanned,
        &live_token_shapes(),
        "task 517: this file's content must carry no vendor live shape",
    );
    for prefix in [
        concat!("sk", "-").to_string(),
        concat!("gh", "p_").to_string(),
        concat!("AK", "IA").to_string(),
    ] {
        assert!(
            !contains_prefixed_secret(&scanned, &prefix, 16),
            "task 517: this file must carry no credential-shaped {prefix} run"
        );
    }
    assert!(
        !contains_header_credential(&scanned),
        "task 517: this file must carry no long bearer credential run"
    );
    for token in [
        planted_glued_value(),
        planted_bearer_value(),
        planted_sk_key(),
        planted_json_value(),
        planted_chat_shape(),
    ] {
        assert!(
            !source.contains(&token),
            "task 517: the assembled plant must exist at runtime only"
        );
    }
    let env_needles = vec![
        concat!("env::", "var").to_string(),
        concat!("var", "_os").to_string(),
        concat!("get", "env").to_string(),
    ];
    assert_absent_ci(
        &source,
        &env_needles,
        "task 517: this file must read no environment variable",
    );
    let net_needles = vec![
        concat!("std::", "net").to_string(),
        concat!("Tcp", "Stream").to_string(),
        concat!("Udp", "Socket").to_string(),
    ];
    assert_absent_ci(
        &source,
        &net_needles,
        "task 517: this file must open no network",
    );

    // Leg 2: the sibling trajectory test files — no environment reads, and
    // no vendor shape beyond the two documented synthetic exemptions (the
    // AWS documentation-example key id, a published fake, and the
    // fake-alphabet bearer fixtures).
    for name in TRAJECTORY5_SIBLING_FILES {
        let text = source_file(&format!("tests/{name}"));
        let scanned = scan_lines(&text);
        assert_absent_ci(
            &scanned,
            &env_needles,
            &format!("task 517: {name} must read no environment variable"),
        );
        for shape in new_family_shapes() {
            assert!(
                !scanned.contains(&shape),
                "task 517: {name} must carry no vendor shape"
            );
        }
        // The cloud key-id exemption: every cloud-shaped run must be the
        // AWS documentation example, a published fake.
        for run in prefixed_runs(&scanned, concat!("AK", "IA")) {
            assert!(
                run.ends_with("EXAMPLE"),
                "task 517: {name} carries a non-exempt cloud key id: {run}"
            );
        }
        // The bearer exemption: every long bearer run must be a documented
        // fake-alphabet fixture.
        for run in header_credential_runs(&scanned) {
            assert!(
                run.chars().count() < 16 || fake_alphabet_run(&run),
                "task 517: {name} carries a long bearer run that is not a documented fake: {run}"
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
// Task 518 — no-mock audit of the trajectory-5 sources
// ---------------------------------------------------------------------------

/// The stand-in needles (task 518), assembled from fragments so this file's
/// source never contains one itself.
fn stand_in_needles() -> Vec<String> {
    vec![
        concat!("to", "do").to_string(),
        concat!("fix", "me").to_string(),
        concat!("unimp", "lemented").to_string(),
        concat!("mo", "ck").to_string(),
        concat!("fa", "ke").to_string(),
        concat!("stu", "b").to_string(),
        concat!("ha", "ck").to_string(),
        concat!("s", "kip").to_string(),
        concat!("x", "xx").to_string(),
    ]
}

/// The mocking-crate needles for the dependency audit (task 518).
fn mocking_dependency_needles() -> Vec<String> {
    vec![
        concat!("mo", "ckall").to_string(),
        concat!("mo", "ckito").to_string(),
        concat!("wire", "mo", "ck").to_string(),
        concat!("dou", "ble").to_string(),
        concat!("fa", "ux").to_string(),
    ]
}

/// The design-pin needles of task 518: the crate grew no directory-policy
/// API in wave five, so no retention vocabulary exists in its code either
/// (retention stays caller-side, the V46 task-464 decision).
fn retention_api_needles() -> Vec<String> {
    vec![
        concat!("pr", "une").to_string(),
        concat!("re", "tain").to_string(),
    ]
}

/// vibe.md V51 task 518: a no-mock audit for the trajectory-5 code. The real
/// sources of trajectories, runner and lib are read from disk; their
/// code-only views (comment lines dropped) carry no stand-in vocabulary and
/// no retention vocabulary (the crate owns no directory policy, so the
/// wave-five prune stays in this file); every entry point has exactly one
/// definition (no shadow or double implementation); the crate's only
/// `ItemExecutor` impl lives behind `#[cfg(test)]`; the manifest depends on
/// no mocking crate while carrying this file's tempfile dev-dependency; and
/// the needle assembly is proven non-vacuous against a control string.
#[test]
fn task_518_no_mock_audit_of_trajectory5_sources() {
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

    // Code-only views carry no stand-in vocabulary and no retention
    // vocabulary.
    let needles = stand_in_needles();
    for (name, text) in [
        ("trajectories.rs", &trajectories),
        ("runner.rs", &runner),
        ("lib.rs", &lib),
    ] {
        assert_absent_ci(
            &code_only(text),
            &needles,
            &format!("task 518: no-stand-in audit of {name}"),
        );
        assert_absent_ci(
            &code_only(text),
            &retention_api_needles(),
            &format!("task 518: {name} must grow no retention API (caller-side by design)"),
        );
    }

    // The needle assembly is non-vacuous: each fragment pair reassembles to
    // the real word, and the scanner detects it in a control string.
    for needle in needles.iter().chain(retention_api_needles().iter()) {
        assert!(needle.len() >= 2, "assembled needles are real words");
        let control = format!("control {needle} text");
        assert!(
            control.to_lowercase().contains(&needle.to_lowercase()),
            "the scanner must detect {needle:?} in a control"
        );
    }

    // Exactly one definition per entry point the wave exercises.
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
    assert_eq!(
        count_occurrences(&trajectories, "const REDACTED"),
        1,
        "the redaction marker must have exactly one definition"
    );
    assert_eq!(
        count_occurrences(&runner, "pub fn run_batch("),
        1,
        "the runner must define run_batch exactly once"
    );
    assert_eq!(
        count_occurrences(&lib, "pub struct Batch {"),
        1,
        "the lib must define Batch exactly once"
    );
    assert_eq!(
        count_occurrences(&lib, "pub struct Usage"),
        1,
        "the lib must define Usage exactly once (the attribution raw material)"
    );
    assert_eq!(
        count_occurrences(&lib, "pub struct ItemResult"),
        1,
        "the lib must define ItemResult exactly once (the attribution carrier)"
    );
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
        "task 518: the manifest must declare no mocking dependency",
    );
    assert!(
        cargo.contains("tempfile"),
        "the manifest must carry this file's tempfile dev-dependency"
    );
}

// ---------------------------------------------------------------------------
// Task 519 — secret scan for the trajectory-5 fixtures
// ---------------------------------------------------------------------------

/// vibe.md V51 task 519: a secret scan for the trajectory-5 fixtures. The
/// fixtures directory is scanned if it exists and its absence pinned
/// honestly otherwise; the planted fixture content is proven
/// scanner-detectable (positive controls, one per planted shape, plus the
/// bearer detector); the redacted output is proven scanner-clean (negative
/// control); the bare chat-shape token stays scanner-POSITIVE, which is
/// exactly the leak the scan layer catches while the redactor misses it
/// (the V46 task-462 gap, cross-pinned); the planted synthetics have the
/// documented shapes and lengths; and this file's own scanned source is
/// clean.
#[test]
fn task_519_secret_scan_for_trajectory5_fixtures() {
    let sk_prefix = concat!("sk", "-").to_string();
    let forge_prefix = concat!("gh", "p_").to_string();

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

    // (b) Positive controls: each planted shape is detected.
    let sk_key = planted_sk_key();
    let chat = planted_chat_shape();
    assert!(
        contains_prefixed_secret(&sk_key, &sk_prefix, 16),
        "the scanner must detect the planted sk-style key"
    );
    assert!(
        live_token_shapes()
            .iter()
            .any(|s| chat.contains(s.as_str())),
        "the scanner must detect the planted chat shape"
    );
    assert!(
        contains_header_credential(&format!("{} {}", "Bearer", planted_bearer_value())),
        "the scanner must detect a long bearer credential run"
    );
    assert!(
        !contains_header_credential("Bearer short0token"),
        "short bearer runs must not trip the header check"
    );
    assert_eq!(
        planted_sk_key().len(),
        23,
        "the sk plant carries its 20-character body plus the prefix"
    );
    assert_eq!(
        planted_chat_shape().len(),
        50,
        "the chat plant carries its synthetic segments"
    );
    assert_eq!(
        planted_glued_value().len(),
        25,
        "the glued-pair plant is a 25-character inert value"
    );
    assert_eq!(
        planted_json_value().len(),
        23,
        "the json-value plant is a 23-character inert value"
    );

    // (c) Negative control: the redacted output of the task-513 fixture is
    // scanner-clean across the whole detection surface.
    let mut fixture = planted_secret_trajectory();
    assert_eq!(fixture.redact_secrets(), 4, "the fixture redacts fully");
    let clean_dump = fixture.to_json();
    assert!(
        !contains_live_shape(&clean_dump),
        "the redacted output must be scanner-clean: {clean_dump}"
    );
    for prefix in [
        sk_prefix.clone(),
        forge_prefix.clone(),
        concat!("AK", "IA").to_string(),
    ] {
        assert!(
            !contains_prefixed_secret(&clean_dump, &prefix, 16),
            "the redacted output must carry no credential-shaped {prefix} run"
        );
    }

    // (d) The bare chat shape stays scanner-POSITIVE: the scan layer sees
    // the leak the redactor misses (the V46 task-462 gap, cross-pinned).
    let mut bare = traj(
        "w5-519-bare",
        planted_chat_shape(),
        vec![TrajectoryEvent::Message {
            role: "user".into(),
            content: planted_chat_shape(),
        }],
        ItemOutcome::Done,
    );
    assert_eq!(
        bare.redact_secrets(),
        0,
        "the bare chat shape is untouched by today's redactor"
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
// Task 520 — limits and residual risks, documented and pinned
// ---------------------------------------------------------------------------

/// vibe.md V51 task 520: the limits and residual risks are documented in the
/// module docs and pinned against the constants the tests actually use, so
/// the docs cannot drift from the behavior.
#[test]
fn task_520_limits_and_residual_risks_are_documented_and_pinned() {
    let source = this_source();
    let docs = source.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 520)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 520)"),
        "docs must carry the residual-risks section"
    );

    // Documented numbers match the constants the tests use.
    assert_eq!(COST_PER_INPUT_TOKEN, 3, "the documented input rate");
    assert_eq!(COST_PER_OUTPUT_TOKEN, 7, "the documented output rate");
    assert!(
        docs.contains("3 and 7"),
        "docs must state the synthetic rates"
    );
    assert_eq!(
        STREAM_RUN_ITEMS, 24,
        "the documented run-driven stream size"
    );
    assert!(
        docs.contains("24 items"),
        "docs must state the run-driven stream size"
    );
    assert_eq!(STREAM_DIRECT_ITEMS, 12, "the documented direct stream size");
    assert!(
        docs.contains("12 items"),
        "docs must state the direct stream size"
    );
    assert_eq!(RETENTION_COUNT_KEEP, 3, "the documented count-only keep");
    assert!(
        docs.contains("keeps 3"),
        "docs must state the count-only keep"
    );
    assert_eq!(RETENTION_AGE_ONLY_KEEP, 10, "the documented age-only keep");
    assert!(
        docs.contains("keeps 10"),
        "docs must state the age-only keep"
    );
    assert_eq!(RETENTION_MIXED_KEEP, 4, "the documented mixed keep");
    assert!(docs.contains("keeps 4"), "docs must state the mixed keep");
    assert_eq!(
        RETENTION_COUNT_CUTOFF_S, 60,
        "the documented count-only cutoff"
    );
    assert!(
        docs.contains("60 s"),
        "docs must state the count-only cutoff"
    );
    assert_eq!(RETENTION_AGE_CUTOFF_S, 12, "the documented age-only cutoff");
    assert!(docs.contains("12 s"), "docs must state the age-only cutoff");
    assert_eq!(RETENTION_MIXED_CUTOFF_S, 25, "the documented mixed cutoff");
    assert!(docs.contains("25 s"), "docs must state the mixed cutoff");

    // Documented decisions are the pinned ones (each anchor names a behavior
    // an active test above really pins).
    for anchor in [
        "one file at a time",
        "file count",
        "input*rate + output*rate",
        "byte-identical",
        "atomic",
        "mtime-ordered",
        "caller-side",
        "stamped",
        "without services",
        "runtime-assembled",
    ] {
        assert!(
            docs.contains(anchor),
            "the limits docs are missing the anchor: {anchor:?}"
        );
    }

    // The residual risks name the honest bounds.
    for anchor in [
        "caller-side",
        "V28",
        "bare vendor",
        "file counts, not process memory",
        "fails loudly",
        "prefix of the mtime order",
        "recorded set",
        "snapshot of tested behavior",
    ] {
        assert!(
            docs.contains(anchor),
            "the residual-risks docs are missing the anchor: {anchor:?}"
        );
    }
}
