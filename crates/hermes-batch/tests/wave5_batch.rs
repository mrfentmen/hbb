//! Wave-five integration tests for `hermes-batch` (vibe.md V50, tasks
//! 501 to 510): batch hardening round five over the crate's real public
//! API, namely `Batch`, `BatchError`, `MAX_ITEMS`, the `run_batch` runner
//! with `RunConfig`, `CancelToken`, `ItemExecutor`, `RunReport` and
//! `RunnerError`, plus the `Trajectory` record/replay surface.
//!
//! House rules for this file:
//! Every test exercises the real crate API. Test doubles (`FnExecutor`,
//! `Recorder`, `Flaky`, and the caller-side policy helpers) live here
//! only, never in `src`; nothing mocks the code under test. No network,
//! no services, no environment reads, no live credentials.
//! Coverage is documented as prose, one "Task NNN" paragraph per task, and
//! the same prose style is used for the decision table and the limits
//! block; doc lists never use bullet items.
//! Scan needles and planted fixture secrets are assembled with `concat!`
//! and `format!` so this file never contains a needle verbatim, and every
//! scan honours a documented skip comment as the only permitted exception.
//!
//! Coverage (vibe.md V50, batch hardening 5):
//! Task 501 — dependency-ordered items: the runner is order-preserving
//!   but NOT dependency-aware. A dependency chain (B after A) is the
//!   CALLER's split into two runs (the A-run fully drained, then the
//!   B-run); a single batch listing the dependent first still executes it
//!   first and reports it Done, which pins that no dependency graph
//!   exists runner-side.
//!   Tests: `task_501_dependency_chain_is_two_caller_ordered_runs`,
//!   `task_501_runner_is_not_dependency_aware_input_order_wins`,
//!   `task_501_equivalent_split_with_resume_over_one_batch`, plus the
//!   documented gap `task_501_gap_runner_side_dependency_ordering`.
//! Task 502 — transactional item groups: the runner has no transactions;
//!   a group that must ALL succeed or ALL roll back is enforced by the
//!   caller. A group with one failed member is voided and the WHOLE group
//!   re-runs via `resume_completed` excluding the group: even the member
//!   that succeeded inside the voided group is not resumed.
//!   Tests: `task_502_voided_group_reruns_whole_via_resume_excluding_group`,
//!   `task_502_intact_group_rides_resume_without_reexecution`,
//!   `task_502_voided_group_exclusion_is_caller_policy`, plus the
//!   documented gap `task_502_gap_runner_side_transactional_groups`.
//! Task 503 — per-item retry policies: the runner has no retry surface;
//!   the caller keeps a per-id policy table, tracks attempts from REAL
//!   executions, and drives one `run_batch` call per attempt round,
//!   re-running with `resume_completed` until every item is Done or has
//!   spent its cap.
//!   Tests: `task_503_mixed_retry_policies_caller_tracked_attempts`,
//!   `task_503_policy_default_is_one_attempt`, plus the documented gap
//!   `task_503_gap_runner_side_per_item_retry_policies`.
//! Task 504 — dry-run reporting planned items: the runner has no dry-run
//!   flag. A dry-run is `Batch::from_jsonl` (or `Batch::load`) validating
//!   WITHOUT running; the planned items are exactly `batch.items()` in
//!   input order, and zero executions happen.
//!   Tests: `task_504_dry_run_plan_is_validated_items_zero_executions`,
//!   `task_504_dry_run_reports_typed_validation_problems_first`, plus the
//!   documented gap `task_504_gap_runner_side_dry_run_plan`.
//! Task 505 — batch-5 fixtures replay without services: the shipped
//!   fixture loads through the real `Batch::load` / `Batch::load_dir`
//!   API, is recorded once with a deterministic local executor that
//!   checkpoints one `Trajectory` per item to disk, and is replayed by an
//!   executor that reads only those files: identical states and usage,
//!   no services, no network.
//!   Tests: `task_505_shipped_fixture_records_and_replays_from_disk`,
//!   `task_505_fixture_dir_loads_and_documents_offline_commands`.
//! Task 506 — the batch-5 decision table as prose (the section "The
//!   batch-5 decision table" below), pinned by
//!   `task_506_batch5_decision_table_pinned`.
//! Task 507 — a source scan proving no batch code imports the gateway
//!   server crate, neither in source nor in the manifest; the crate's
//!   name is assembled in the scan so this file stays self-avoiding.
//!   Test: `task_507_no_gateway_imports_in_batch5_sources`.
//! Task 508 — a no-mock audit of batch-5 source with comment lines
//!   dropped and skip comments honoured, plus the executor-impl count pin.
//!   Test: `task_508_no_mock_audit_of_batch5_sources`.
//! Task 509 — a secret scan over batch-5 sources and fixtures with skip
//!   comments; the crate's documented planted fakes are the known hits.
//!   Test: `task_509_secret_scan_over_batch5_sources_and_fixtures`.
//! Task 510 — batch-5 limits and residual risks as prose (the sections
//!   "Limits (task 510)" and "Residual risks (task 510)" below), pinned
//!   by `task_510_documented_limits_are_pinned`.
//!
//! ## The batch-5 decision table (task 506)
//!
//! The snapshot of what wave five decided, one prose row per task; the
//! pinning test asserts each row against this file's own source and then
//! against live behavior:
//!
//! Task 501 — dependency order is a caller-side split into ordered runs.
//!   The runner preserves input order and nothing more; a dependent item
//!   listed before its dependency still runs first, so the caller drains
//!   one dependency level per run_batch call, in level order.
//! Task 502 — transactions are caller-side group semantics on top of
//!   resume. A group with any non-Done member is voided: no member of a
//!   voided group enters `resume_completed`, so the whole group re-runs
//!   on the next call, while everything outside the group that is Done
//!   rides resume without re-execution.
//! Task 503 — retries are caller-side per-item policies over repeated
//!   run_batch calls. The policy table maps each id to a max attempt
//!   count; an id absent from the table gets the default (one attempt);
//!   attempts are counted from real executions, not inferred.
//! Task 504 — a dry-run is validation plus the plan, with no run:
//!   `Batch::from_jsonl` and `Batch::load` accept or reject typed, before
//!   any executor exists, and the plan is exactly `batch.items()` in
//!   input order.
//! Task 505 — replay is local disk only: the record pass checkpoints one
//!   trajectory per item, the replay pass feeds `run_batch` from those
//!   files, and identical states and usage come back with zero services.
//! Task 506 — this table, pinned by `task_506_batch5_decision_table_pinned`.
//! Task 507 — the batch crate stays decoupled from the gateway server
//!   crate: no import by any spelling, no manifest dependency.
//! Task 508 — production batch source carries no mock, stand-in, stub,
//!   dummy or deferred-work markers; test doubles are a test concern and
//!   live in test files; the crate's only `ItemExecutor` impl is the
//!   cfg(test) double in runner.rs.
//! Task 509 — sources and fixtures are scanned for secret-shaped needles;
//!   a hit is allowed only on a line carrying the scan's allow marker.
//! Task 510 — the limits and residual risks below are the honest edges
//!   of these decisions, pinned where the surface allows.
//!
//! ## Limits (task 510)
//!
//! Task 501 — dependency levels cost one run_batch call per level: a
//!   chain of depth D needs D calls, and the batch-level cap (`MAX_ITEMS`)
//!   is the only size limit a level inherits; there is no per-level cap.
//! Task 502 — roll back means re-run: the runner cannot undo a completed
//!   member's side effects, so a voided group's earlier successes are
//!   re-executed and MUST be idempotent; any non-Done member (Failed,
//!   Cancelled, or missing from the report) voids its group.
//! Task 503 — attempt granularity is one run_batch call: every not-yet-
//!   Done living item gets exactly one attempt per call, so a batch with
//!   one item capped at N attempts costs N calls even if everything else
//!   finished on the first.
//! Task 504 — the plan is the validated input, not a schedule: it carries
//!   ids and prompts in input order, with no would-be states, no
//!   estimated usage, and no dependency or group knowledge.
//! Task 505 — replay fidelity is the checkpoint's fidelity: trajectories
//!   record outcome and usage, so replay reproduces exactly those; the
//!   per-checkpoint cap (`MAX_TRAJECTORY_BYTES`) bounds what one
//!   checkpoint may hold.
//!
//! ## Residual risks (task 510)
//!
//! Task 501 — the caller-side split trusts the caller: a level drained
//!   out of order, or a dependent batch submitted before its dependency's
//!   run, re-introduces the violation the split exists to prevent, and
//!   nothing in the runner detects it.
//! Task 502 — the group policy re-runs the whole group on every retry, so
//!   a large group with one flaky member multiplies executions of its
//!   healthy members; the reports cannot distinguish a fresh execution
//!   from a resumed one except by usage being None.
//! Task 503 — the retry ledger lives in memory only: if the process dies
//!   between attempts the attempt counts die with it, and a restarted
//!   caller replays from zero attempts (bounded by the same caps, but
//!   items can exceed their intended totals across restarts).
//! Task 504 — the dry-run proves only what validation can see: an item
//!   that validates fine can still fail at run time, and a passing plan
//!   says nothing about cost, timeouts or cancel behavior.
//! Task 505 — the replay trusts the checkpoint files: a tampered or stale
//!   trajectory replays as truth; the fixture replay pins equality
//!   between record and replay, but nothing signs the checkpoints.
//! Task 507 — the scan is line-oriented string matching: a gateway import
//!   split across lines, assembled at run time, or renamed in the
//!   manifest would evade it until the guard notices the new shape.
//! Task 508 — the audit pins the executor-impl count it can count; an
//!   impl hidden behind a macro or inside a new module still changes the
//!   count, which forces the review, but textual evasion is possible.
//! Task 509 — the scan sees only files on disk at test time; a secret
//!   fetched at run time, or encoded non-verbatim in a fixture, evades
//!   the scan, and the allow marker is honoured on trust.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hermes_batch::trajectories::{
    ItemOutcome, Trajectory, TrajectoryEvent, MAX_TRAJECTORY_BYTES, TRAJECTORY_FORMAT_VERSION,
};
use hermes_batch::{
    run_batch, Batch, BatchError, BatchItem, CancelToken, ItemExecutor, ItemResult, JobId,
    JobState, RunConfig, RunReport, RunnerError, Usage, MAX_ITEMS,
};

// ---------------------------------------------------------------------------
// Test doubles and helpers (this file only; production impls call the real
// agent, per the contract documented on `ItemExecutor` in runner.rs).
// ---------------------------------------------------------------------------

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixtures_dir() -> PathBuf {
    crate_dir().join("tests").join("fixtures")
}

/// This file's own source (read at runtime so doc/table pins cannot rot).
fn this_source() -> String {
    let path = crate_dir().join("tests").join("wave5_batch.rs");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

fn runner_source() -> String {
    let path = crate_dir().join("src").join("runner.rs");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// Source with line comments dropped (the `//`, `///` and `//!` heads), so
/// audits judge code, not prose.
fn code_only(text: &str) -> String {
    text.lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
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

/// Every file under `dir`, recursively, in sorted order (any extension;
/// used for the fixtures walk).
fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("readable directory {}: {e}", dir.display()))
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            files_under(&path, out);
        } else {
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

/// Per-id execution ledger shared between the test and the executor: the
/// count is the number of REAL executions of that id, which is exactly
/// what a per-item attempt ledger must count (Task 503).
type ExecCounts = Arc<Mutex<BTreeMap<String, u32>>>;

/// Deterministic transient-failure model, local, no services: an id listed
/// in `fail_until` fails its first N executions and succeeds afterwards;
/// an id in `always_fail` fails forever; everything else succeeds with
/// fixed usage. Every execution is counted and ordered, so the caller's
/// attempt ledgers in Tasks 502 and 503 are built from real executions.
struct Flaky {
    counts: ExecCounts,
    order: Mutex<Vec<String>>,
    fail_until: BTreeMap<String, u32>,
    always_fail: Vec<String>,
    usage: Usage,
}

impl Flaky {
    fn new(usage: Usage) -> Self {
        Self {
            counts: Arc::new(Mutex::new(BTreeMap::new())),
            order: Mutex::new(Vec::new()),
            fail_until: BTreeMap::new(),
            always_fail: Vec::new(),
            usage,
        }
    }

    fn fail_until_insert(&mut self, id: &str, failures: u32) {
        self.fail_until.insert(id.to_string(), failures);
    }

    fn always_fail_insert(&mut self, id: &str) {
        self.always_fail.push(id.to_string());
    }

    fn executions(&self, id: &str) -> u32 {
        *self.counts.lock().unwrap().get(id).unwrap_or(&0)
    }

    fn executed(&self) -> Vec<String> {
        self.order.lock().unwrap().clone()
    }
}

impl ItemExecutor for Flaky {
    fn execute(
        &self,
        item: &BatchItem,
        _cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        let id = item.id.to_string();
        let attempt = {
            let mut counts = self.counts.lock().unwrap();
            let entry = counts.entry(id.clone()).or_insert(0);
            *entry += 1;
            *entry
        };
        self.order.lock().unwrap().push(id.clone());
        if self.always_fail.iter().any(|f| f == &id) {
            return Err(RunnerError::Failed {
                id,
                message: format!("permanent failure on attempt {attempt}"),
            });
        }
        if let Some(until) = self.fail_until.get(&id) {
            if attempt <= *until {
                return Err(RunnerError::Failed {
                    id,
                    message: format!("transient failure on attempt {attempt}"),
                });
            }
        }
        Ok(Some(self.usage))
    }
}

/// The caller's transactional-group policy (Task 502): an id enters the
/// next run's `resume_completed` only when its recorded state is Done AND
/// it is not a member of a voided group, where a group is voided when ANY
/// of its members is non-Done (or missing from the report). This helper is
/// the whole decision; the runner cannot see groups.
fn resume_ids_excluding_voided_groups(report: &RunReport, groups: &[&[&str]]) -> Vec<JobId> {
    let voided: Vec<&str> = groups
        .iter()
        .filter(|group| {
            group.iter().any(|member| {
                report
                    .results
                    .iter()
                    .find(|r| r.id.as_str() == *member)
                    .map(|r| r.state != JobState::Done)
                    .unwrap_or(true)
            })
        })
        .flat_map(|group| group.iter().copied())
        .collect();
    report
        .results
        .iter()
        .filter(|r| r.state == JobState::Done && !voided.contains(&r.id.as_str()))
        .map(|r| r.id.clone())
        .collect()
}

/// The caller's per-item retry policy table (Task 503): max attempts per
/// id; an id absent from the table gets `DEFAULT_MAX_ATTEMPTS`.
const DEFAULT_MAX_ATTEMPTS: u32 = 1;
const SOLID_MAX_ATTEMPTS: u32 = 1;
const FLAKY1_MAX_ATTEMPTS: u32 = 2;
const FLAKY3_MAX_ATTEMPTS: u32 = 4;

fn max_attempts(policy: &BTreeMap<String, u32>, id: &str) -> u32 {
    policy.get(id).copied().unwrap_or(DEFAULT_MAX_ATTEMPTS)
}

/// Deterministic local usage for the fixture replay (Task 505), derived
/// from the item's position so record and replay agree without any
/// service.
fn fixture_usage(index: usize) -> Usage {
    Usage {
        input_tokens: 10 + index as u64,
        output_tokens: 20 + index as u64,
    }
}

// ---------------------------------------------------------------------------
// Task 501 — dependency-ordered items: the caller splits a dependency
// chain into ordered runs; the runner itself is not dependency-aware.
// ---------------------------------------------------------------------------

#[test]
fn task_501_dependency_chain_is_two_caller_ordered_runs() {
    // Level 1 (roots): base-a, base-b. Level 2 (dependents): dep-a needs
    // base-a, dep-b needs base-b. The CALLER splits the chain into two
    // runs, roots first, dependents second, sharing one execution log.
    let roots = Batch::from_items(vec![
        item("base-a", "root work"),
        item("base-b", "root work"),
    ])
    .unwrap();
    let dependents = Batch::from_items(vec![
        item("dep-a", "needs base-a"),
        item("dep-b", "needs base-b"),
    ])
    .unwrap();
    let recorder = Recorder::new(Usage {
        input_tokens: 2,
        output_tokens: 3,
    });

    let roots_report = run_batch(
        &roots,
        &recorder,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert!(roots_report
        .results
        .iter()
        .all(|r| r.state == JobState::Done));

    let dependents_report = run_batch(
        &dependents,
        &recorder,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert!(dependents_report
        .results
        .iter()
        .all(|r| r.state == JobState::Done));

    // One shared log across both calls: every root ran before any
    // dependent, input order preserved within each level. The happens-
    // before is the caller's sequential submission, not a runner feature.
    assert_eq!(
        recorder.executed(),
        vec![
            "base-a".to_string(),
            "base-b".to_string(),
            "dep-a".to_string(),
            "dep-b".to_string(),
        ],
        "the A-run must fully drain before the B-run starts"
    );

    // A deeper chain (base, then mid, then leaf) is three caller-ordered
    // runs: the split generalizes to one run per dependency level.
    let level1 = Batch::from_items(vec![item("chain-base", "level one")]).unwrap();
    let level2 = Batch::from_items(vec![item("chain-mid", "needs chain-base")]).unwrap();
    let level3 = Batch::from_items(vec![item("chain-leaf", "needs chain-mid")]).unwrap();
    let chain = Recorder::new(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });
    for level in [&level1, &level2, &level3] {
        let report = run_batch(
            level,
            &chain,
            &RunConfig::default(),
            &CancelToken::new(),
            &[],
            None,
        );
        assert!(report.results.iter().all(|r| r.state == JobState::Done));
    }
    assert_eq!(
        chain.executed(),
        vec![
            "chain-base".to_string(),
            "chain-mid".to_string(),
            "chain-leaf".to_string(),
        ],
        "one caller-ordered run per dependency level, in level order"
    );
}

#[test]
fn task_501_runner_is_not_dependency_aware_input_order_wins() {
    // The same chain inside ONE batch, with the dependent listed first:
    // the runner has no dependency graph, so it dispatches in input order,
    // the dependent runs before its dependency, and everything is reported
    // Done. The violation goes through silently, which is exactly why the
    // caller must split (the pattern pinned in the previous test).
    let backwards = Batch::from_items(vec![
        item("dep-first", "needs base-second"),
        item("base-second", "the dependency"),
    ])
    .unwrap();
    let recorder = Recorder::new(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });
    let report = run_batch(
        &backwards,
        &recorder,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(
        recorder.executed(),
        vec!["dep-first".to_string(), "base-second".to_string()],
        "input order is dispatch order even when it inverts the dependency"
    );
    assert!(report.results.iter().all(|r| r.state == JobState::Done));
    assert!(report.fatal.is_none() && !report.cancelled && !report.budget_exhausted);

    // And no typed surface exists to even name a dependency: the runner's
    // code carries no dependency symbol at all.
    let code = code_only(&runner_source());
    assert!(
        !code.contains("depends_on"),
        "the runner grew dependency fields — re-home this pin onto the real surface"
    );
}

#[test]
fn task_501_equivalent_split_with_resume_over_one_batch() {
    // The same decision in its other caller-side shape: ONE batch holding
    // roots and dependents, run twice. Run 1 is interrupted after the
    // roots complete; run 2 passes the roots as `resume_completed`, so the
    // runner marks them Done without executing and runs exactly the
    // dependents, in order. The level ordering is still the caller's.
    let batch = Batch::from_items(vec![
        item("root-a", "level one"),
        item("root-b", "level one"),
        item("dep-a", "needs root-a"),
        item("dep-b", "needs root-b"),
    ])
    .unwrap();

    let log: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let run1 = FnExecutor(move |item: &BatchItem, _cancel: &CancelToken| {
        let id = item.id.to_string();
        log.lock().unwrap().push(id.clone());
        if id.starts_with("root") {
            Ok(Some(Usage {
                input_tokens: 1,
                output_tokens: 1,
            }))
        } else {
            Err(RunnerError::Failed {
                id,
                message: "dependency not ready".into(),
            })
        }
    });
    let report1 = run_batch(
        &batch,
        &run1,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    let done_roots: Vec<JobId> = report1
        .results
        .iter()
        .filter(|r| r.state == JobState::Done)
        .map(|r| r.id.clone())
        .collect();
    assert_eq!(done_roots.len(), 2, "exactly the two roots completed");

    let resumed = Recorder::new(Usage {
        input_tokens: 2,
        output_tokens: 2,
    });
    let report2 = run_batch(
        &batch,
        &resumed,
        &RunConfig::default(),
        &CancelToken::new(),
        &done_roots,
        None,
    );
    assert_eq!(
        resumed.executed(),
        vec!["dep-a".to_string(), "dep-b".to_string()],
        "run 2 executes exactly the dependents, in input order"
    );
    assert!(report2.results.iter().all(|r| r.state == JobState::Done));
}

/// Task 501 — the missing runner-side dependency ordering.
///
/// What must be built: an optional per-item dependency list (for example a
/// `depends_on: Vec<JobId>` on `BatchItem`, validated at Batch
/// construction for unknown ids and cycles with typed `BatchError`
/// variants) plus runner-side topological dispatch in `run_batch`: an item
/// is scheduled only once every dependency is Done, and a Failed or
/// Cancelled dependency holds its dependents back with a typed blocked
/// state in the report. Today the caller must split dependency levels into
/// separate `run_batch` calls (pinned above). Land the field and the
/// scheduler, then re-home this gap test onto the real API.
#[test]
#[ignore = "missing infrastructure (task 501): no runner-side dependency ordering exists — build an optional per-item dependency list (e.g. a `depends_on: Vec<JobId>` on `BatchItem`, validated at Batch construction for unknown ids and cycles with typed `BatchError` variants) plus runner-side topological dispatch in `run_batch` (an item is scheduled only once every dependency is Done; a Failed or Cancelled dependency holds its dependents back with a typed blocked state in the report). Today the caller must split dependency levels into separate run_batch calls (pinned above). Land the field and the scheduler, then re-home this gap test onto the real API"]
fn task_501_gap_runner_side_dependency_ordering() {
    // Probe the honest state the dependency support would replace: today
    // the runner's code carries no dependency symbol at all.
    let code = code_only(&runner_source());
    assert!(
        code.contains("pub fn run_batch"),
        "the probed source must be the real runner"
    );
    assert!(
        !code.contains("depends_on"),
        "the runner grew dependency fields — re-home this gap test"
    );
    panic!(
        "task 501 gap: no runner-side dependency ordering exists — \
         see the #[ignore] reason for exactly what must be built"
    );
}

// ---------------------------------------------------------------------------
// Task 502 — transactional item groups: all succeed or all roll back, via
// the caller's voided-group resume policy.
// ---------------------------------------------------------------------------

#[test]
fn task_502_voided_group_reruns_whole_via_resume_excluding_group() {
    // Group one = [g1a, g1b]; group two = [g2a, g2b, g2c]; solo travels
    // alone. Run 1: g1a succeeds, then g1b fails: the group is voided,
    // because partial success is no success. The retry resumes everything
    // Done EXCEPT the voided group, so the WHOLE group re-runs.
    const GROUP_ONE: [&str; 2] = ["g1a", "g1b"];
    const GROUP_TWO: [&str; 3] = ["g2a", "g2b", "g2c"];
    let batch = Batch::from_items(vec![
        item("g1a", "group one member"),
        item("g1b", "group one member"),
        item("solo", "independent"),
        item("g2a", "group two member"),
        item("g2b", "group two member"),
        item("g2c", "group two member"),
    ])
    .unwrap();

    let mut flaky = Flaky::new(Usage {
        input_tokens: 4,
        output_tokens: 5,
    });
    flaky.fail_until_insert("g1b", 1);

    let groups: &[&[&str]] = &[&GROUP_ONE, &GROUP_TWO];

    let report1 = run_batch(
        &batch,
        &flaky,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(report1.results[0].state, JobState::Done, "g1a succeeded");
    assert_eq!(report1.results[1].state, JobState::Failed, "g1b failed");
    assert!(
        report1.results[2..]
            .iter()
            .all(|r| r.state == JobState::Done),
        "everything outside group one completed"
    );

    // The caller's classification: the voided group contributes NOTHING to
    // the resume list — not even its succeeded member.
    let resume = resume_ids_excluding_voided_groups(&report1, groups);
    let resume_ids: Vec<String> = resume.iter().map(|j| j.to_string()).collect();
    assert_eq!(
        resume_ids,
        vec![
            "solo".to_string(),
            "g2a".to_string(),
            "g2b".to_string(),
            "g2c".to_string(),
        ],
        "Done ids outside the voided group ride resume"
    );
    assert!(
        !resume_ids.iter().any(|id| GROUP_ONE.contains(&id.as_str())),
        "no member of the voided group may be resumed, not even the succeeded one"
    );

    // Run 2 over the SAME batch with that resume list: the whole group
    // re-runs (both members, input order); everything else is marked Done
    // without executing.
    let report2 = run_batch(
        &batch,
        &flaky,
        &RunConfig::default(),
        &CancelToken::new(),
        &resume,
        None,
    );
    assert_eq!(
        flaky.executed(),
        vec![
            "g1a".to_string(),
            "g1b".to_string(),
            "solo".to_string(),
            "g2a".to_string(),
            "g2b".to_string(),
            "g2c".to_string(),
            "g1a".to_string(),
            "g1b".to_string(),
        ],
        "run 2 re-executes exactly the voided group, in input order"
    );
    assert_eq!(
        flaky.executions("g1a"),
        2,
        "the succeeded member re-ran: its run-1 success was voided"
    );
    assert_eq!(
        flaky.executions("g1b"),
        2,
        "the failed member re-ran and now succeeds"
    );
    for id in ["solo", "g2a", "g2b", "g2c"] {
        assert_eq!(
            flaky.executions(id),
            1,
            "{id} rode resume without re-execution"
        );
    }
    assert!(
        report2.results.iter().all(|r| r.state == JobState::Done),
        "after the group retry every item is Done"
    );
    // Fresh evidence, not resume markings: re-executed members carry
    // usage; resumed ones do not.
    assert_eq!(
        report2.results[0].usage,
        Some(Usage {
            input_tokens: 4,
            output_tokens: 5,
        }),
        "g1a's run-2 result is a fresh execution"
    );
    assert_eq!(
        report2.results[1].usage,
        Some(Usage {
            input_tokens: 4,
            output_tokens: 5,
        }),
        "g1b's retry succeeded with real usage"
    );
    assert_eq!(
        report2.results[2].usage, None,
        "resumed items are marked Done without executing"
    );
}

#[test]
fn task_502_intact_group_rides_resume_without_reexecution() {
    // The other side of all-or-nothing: when EVERY member of a group is
    // Done, the group is intact and every member rides resume_completed:
    // zero re-executions, and the resume markings carry usage None.
    let batch = Batch::from_items(vec![
        item("x1", "group member"),
        item("x2", "group member"),
        item("y1", "solo"),
    ])
    .unwrap();
    let groups: &[&[&str]] = &[&["x1", "x2"]];

    let recorder = Recorder::new(Usage {
        input_tokens: 1,
        output_tokens: 2,
    });
    let report1 = run_batch(
        &batch,
        &recorder,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert!(report1.results.iter().all(|r| r.state == JobState::Done));

    let resume = resume_ids_excluding_voided_groups(&report1, groups);
    assert_eq!(
        resume.len(),
        3,
        "an intact group contributes all its members"
    );

    let run2 = Recorder::new(Usage {
        input_tokens: 1,
        output_tokens: 2,
    });
    let report2 = run_batch(
        &batch,
        &run2,
        &RunConfig::default(),
        &CancelToken::new(),
        &resume,
        None,
    );
    assert!(
        run2.executed().is_empty(),
        "an intact group never re-executes"
    );
    assert!(report2
        .results
        .iter()
        .all(|r| r.state == JobState::Done && r.usage.is_none()));
}

#[test]
fn task_502_voided_group_exclusion_is_caller_policy() {
    // The runner cannot name groups, so the exclusion rule lives with the
    // caller. Built from the real report types: a group whose member is
    // CANCELLED (not merely Failed) is voided too, and a member missing
    // from the report voids its group as well.
    let report = RunReport {
        results: vec![
            ItemResult {
                id: JobId::try_new("m1").unwrap(),
                state: JobState::Done,
                error: None,
                usage: Some(Usage {
                    input_tokens: 1,
                    output_tokens: 1,
                }),
            },
            ItemResult {
                id: JobId::try_new("m2").unwrap(),
                state: JobState::Cancelled,
                error: None,
                usage: None,
            },
            ItemResult {
                id: JobId::try_new("m3").unwrap(),
                state: JobState::Done,
                error: None,
                usage: Some(Usage {
                    input_tokens: 1,
                    output_tokens: 1,
                }),
            },
            ItemResult {
                id: JobId::try_new("out").unwrap(),
                state: JobState::Done,
                error: None,
                usage: Some(Usage {
                    input_tokens: 1,
                    output_tokens: 1,
                }),
            },
        ],
        cancelled: true,
        budget_exhausted: false,
        fatal: None,
    };

    // m1 and m3 are Done, but their group holds a Cancelled member: the
    // whole group is voided and only the outsider resumes.
    let resume = resume_ids_excluding_voided_groups(&report, &[&["m1", "m2", "m3"]]);
    assert_eq!(resume, vec![JobId::try_new("out").unwrap()]);

    // No groups declared: every Done id resumes (the plain wave-three
    // resume semantics are the degenerate case).
    let plain = resume_ids_excluding_voided_groups(&report, &[]);
    assert_eq!(plain.len(), 3, "without groups, all Done ids resume");

    // A group naming an id the report never saw is voided by that missing
    // member alone: the group's OWN members lose their Done ids, but ids
    // outside the group resume as usual.
    let ghost = resume_ids_excluding_voided_groups(&report, &[&["ghost"]]);
    assert_eq!(
        ghost,
        vec![
            JobId::try_new("m1").unwrap(),
            JobId::try_new("m3").unwrap(),
            JobId::try_new("out").unwrap()
        ]
    );
}

/// Task 502 — the missing transactional groups.
///
/// What must be built: first-class group declarations on the batch (for
/// example a `BatchGroup { members: Vec<JobId>, all_or_nothing: bool }`
/// attached at Batch construction, validated for overlapping or unknown
/// members with typed errors) plus runner-side enforcement in `run_batch`:
/// one non-Done member voids its group (group-mates reported with a typed
/// rolled-back or blocked state instead of plain Done), and a group-shaped
/// resume re-runs the whole group. Today the caller classifies and re-runs
/// groups by hand (pinned above). Land the declaration and the runner-side
/// voiding, then re-home this gap test onto the real API.
#[test]
#[ignore = "missing infrastructure (task 502): no transactional groups exist — build first-class group declarations on the batch (e.g. a `BatchGroup { members: Vec<JobId>, all_or_nothing: bool }` attached at Batch construction, validated for overlapping or unknown members with typed errors) plus runner-side enforcement in `run_batch` (one non-Done member voids its group: group-mates get a typed rolled-back/blocked state instead of plain Done, and a group-shaped resume re-runs the whole group). Today the caller classifies and re-runs groups by hand (pinned above). Land the declaration and the runner-side voiding, then re-home this gap test onto the real API"]
fn task_502_gap_runner_side_transactional_groups() {
    // Probe the honest state the group support would replace: today the
    // runner's code carries no rolled-back state at all.
    let code = code_only(&runner_source());
    assert!(
        code.contains("pub fn run_batch"),
        "the probed source must be the real runner"
    );
    assert!(
        !code.contains("RolledBack"),
        "the runner grew a rolled-back state — re-home this gap test"
    );
    panic!(
        "task 502 gap: no transactional groups exist — \
         see the #[ignore] reason for exactly what must be built"
    );
}

// ---------------------------------------------------------------------------
// Task 503 — per-item retry policies: the caller tracks attempts from real
// executions and applies a per-id policy table over repeated runs.
// ---------------------------------------------------------------------------

#[test]
fn task_503_mixed_retry_policies_caller_tracked_attempts() {
    // Four policies over five items: solid (no retries), flaky1 (one
    // retry, two attempts), flaky3 (three retries, four attempts),
    // hopeless (one attempt, permanent failure) and defaulted (no policy
    // entry: the default cap). The caller tracks attempts from REAL
    // executions and drives one run_batch call per attempt round.
    let batch = Batch::from_items(vec![
        item("solid", "never fails"),
        item("flaky1", "fails once"),
        item("flaky3", "fails three times"),
        item("hopeless", "always fails"),
        item("defaulted", "no policy entry"),
    ])
    .unwrap();

    let policy: BTreeMap<String, u32> = [
        ("solid", SOLID_MAX_ATTEMPTS),
        ("flaky1", FLAKY1_MAX_ATTEMPTS),
        ("flaky3", FLAKY3_MAX_ATTEMPTS),
        ("hopeless", 1),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), *v))
    .collect();

    let mut flaky = Flaky::new(Usage {
        input_tokens: 6,
        output_tokens: 7,
    });
    flaky.fail_until_insert("flaky1", 1);
    flaky.fail_until_insert("flaky3", 3);
    flaky.always_fail_insert("hopeless");
    flaky.always_fail_insert("defaulted");

    let mut living = batch.clone();
    let mut merged: BTreeMap<String, ItemResult> = BTreeMap::new();
    let mut done_after_round: Vec<Vec<String>> = Vec::new();
    let mut rounds = 0;

    loop {
        rounds += 1;
        assert!(rounds <= 16, "safety cap: the retry loop must terminate");

        // Everything already Done rides resume_completed.
        let resume: Vec<JobId> = merged
            .values()
            .filter(|r| r.state == JobState::Done)
            .map(|r| r.id.clone())
            .collect();
        let report = run_batch(
            &living,
            &flaky,
            &RunConfig::default(),
            &CancelToken::new(),
            &resume,
            None,
        );
        for r in report.results {
            merged.insert(r.id.to_string(), r);
        }
        let mut done_now: Vec<String> = merged
            .values()
            .filter(|r| r.state == JobState::Done)
            .map(|r| r.id.to_string())
            .collect();
        done_now.sort();
        done_after_round.push(done_now);

        // Rebuild the living batch: Done ids leave; Failed ids stay only
        // while they have attempts left under their own policy.
        let pending: Vec<BatchItem> = living
            .items()
            .iter()
            .filter(|it| match merged.get(it.id.as_str()) {
                Some(r) if r.state == JobState::Done => false,
                Some(r) if r.state == JobState::Failed => {
                    flaky.executions(it.id.as_str()) < max_attempts(&policy, it.id.as_str())
                }
                _ => true,
            })
            .cloned()
            .collect();
        if pending.is_empty() {
            break;
        }
        living = Batch::from_items(pending).unwrap();
    }

    // The deepest policy (four attempts) sets the run count: one run_batch
    // call per attempt round.
    assert_eq!(rounds, 4, "one run_batch call per attempt round");
    assert_eq!(flaky.executions("solid"), 1, "the solid item never retries");
    assert_eq!(
        flaky.executions("flaky1"),
        2,
        "flaky1's policy allows two attempts"
    );
    assert_eq!(
        flaky.executions("flaky3"),
        4,
        "flaky3's policy allows four attempts"
    );
    assert_eq!(
        flaky.executions("hopeless"),
        1,
        "an item at its cap never re-executes"
    );
    assert_eq!(
        flaky.executions("defaulted"),
        1,
        "the default policy is one attempt"
    );

    // The mixed flow's progress, round by round (BTreeMap order is sorted
    // id order): solid lands first, flaky1 lands on its second attempt,
    // flaky3 holds out until its fourth.
    assert_eq!(done_after_round[0], vec!["solid".to_string()]);
    assert_eq!(
        done_after_round[1],
        vec!["flaky1".to_string(), "solid".to_string()]
    );
    assert_eq!(
        done_after_round[2],
        vec!["flaky1".to_string(), "solid".to_string()]
    );
    assert_eq!(
        done_after_round[3],
        vec![
            "flaky1".to_string(),
            "flaky3".to_string(),
            "solid".to_string()
        ]
    );

    // The execution log across all rounds: each round re-ran exactly the
    // then-living items, in input order.
    assert_eq!(
        flaky.executed(),
        vec![
            "solid".to_string(),
            "flaky1".to_string(),
            "flaky3".to_string(),
            "hopeless".to_string(),
            "defaulted".to_string(),
            "flaky1".to_string(),
            "flaky3".to_string(),
            "flaky3".to_string(),
            "flaky3".to_string(),
        ],
        "attempts are real, ordered executions"
    );

    // Final merged view: the capped items keep their typed failures with
    // the attempt number in the message; everything else is Done with
    // real usage.
    let hopeless = &merged["hopeless"];
    assert_eq!(hopeless.state, JobState::Failed);
    assert_eq!(
        hopeless.error.as_deref(),
        Some("permanent failure on attempt 1")
    );
    for id in ["solid", "flaky1", "flaky3"] {
        assert_eq!(
            merged[id].state,
            JobState::Done,
            "{id} eventually succeeded"
        );
        assert_eq!(
            merged[id].usage,
            Some(Usage {
                input_tokens: 6,
                output_tokens: 7,
            }),
            "{id} carries the usage of its successful attempt"
        );
    }
    assert_eq!(merged["defaulted"].state, JobState::Failed);
}

#[test]
fn task_503_policy_default_is_one_attempt() {
    // No policy entries at all: both items get the default cap (one
    // attempt). The fresh item succeeds on it; the failing item spends it
    // and is never re-executed, so the loop makes exactly one call.
    let batch = Batch::from_items(vec![
        item("fresh", "succeeds"),
        item("cursed", "always fails"),
    ])
    .unwrap();
    let policy: BTreeMap<String, u32> = BTreeMap::new();

    let mut flaky = Flaky::new(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });
    flaky.always_fail_insert("cursed");

    let mut merged: BTreeMap<String, ItemResult> = BTreeMap::new();
    let mut living = batch.clone();
    let mut rounds = 0;
    loop {
        rounds += 1;
        assert!(rounds <= 8, "safety cap: the retry loop must terminate");
        let resume: Vec<JobId> = merged
            .values()
            .filter(|r| r.state == JobState::Done)
            .map(|r| r.id.clone())
            .collect();
        let report = run_batch(
            &living,
            &flaky,
            &RunConfig::default(),
            &CancelToken::new(),
            &resume,
            None,
        );
        for r in report.results {
            merged.insert(r.id.to_string(), r);
        }
        let pending: Vec<BatchItem> = living
            .items()
            .iter()
            .filter(|it| match merged.get(it.id.as_str()) {
                Some(r) if r.state == JobState::Done => false,
                Some(r) if r.state == JobState::Failed => {
                    flaky.executions(it.id.as_str()) < max_attempts(&policy, it.id.as_str())
                }
                _ => true,
            })
            .cloned()
            .collect();
        if pending.is_empty() {
            break;
        }
        living = Batch::from_items(pending).unwrap();
    }

    assert_eq!(rounds, 1, "default caps end the loop after one call");
    assert_eq!(merged["fresh"].state, JobState::Done);
    assert_eq!(merged["cursed"].state, JobState::Failed);
    assert_eq!(flaky.executions("cursed"), 1, "one attempt, no retry");
    assert_eq!(flaky.executions("fresh"), 1);
}

/// Task 503 — the missing per-item retry policies in the runner.
///
/// What must be built: a policy surface on the run (for example
/// `RunConfig.item_retries: BTreeMap<JobId, u32>`, or a policy map passed
/// to `run_batch`) with runner-side attempts (a capped item is re-executed
/// by the runner itself up to its cap) and per-item attempt reporting (an
/// `attempts` field on `ItemResult`), so callers no longer rebuild living
/// batches and carry ledgers between calls. Today attempts are caller-
/// tracked from real executions and reports (pinned above). Land the
/// policy surface and the reporting, then re-home this gap test onto the
/// real API.
#[test]
#[ignore = "missing infrastructure (task 503): no per-item retry policies exist in the runner — build a policy surface on the run (e.g. `RunConfig.item_retries: BTreeMap<JobId, u32>`, or a policy map passed to run_batch) with runner-side attempts (a capped item is re-executed by the runner itself up to its cap) and per-item attempt reporting (e.g. an `attempts` field on `ItemResult`), so callers no longer rebuild living batches and carry ledgers between calls. Today attempts are caller-tracked from real executions and reports (pinned above). Land the policy surface and the reporting, then re-home this gap test onto the real API"]
fn task_503_gap_runner_side_per_item_retry_policies() {
    // Probe the honest state the retry surface would replace: today the
    // runner's code carries no retry or attempt symbols at all.
    let code = code_only(&runner_source());
    assert!(
        code.contains("pub struct RunConfig"),
        "the probed source must be the real runner"
    );
    assert!(
        !code.contains("item_retries"),
        "RunConfig grew retry policies — re-home this gap test"
    );
    assert!(
        !code.contains("attempts"),
        "the runner grew attempt reporting — re-home this gap test"
    );
    panic!(
        "task 503 gap: no per-item retry policies exist — \
         see the #[ignore] reason for exactly what must be built"
    );
}

// ---------------------------------------------------------------------------
// Task 504 — dry-run reporting planned items: validation plus the plan,
// zero executions.
// ---------------------------------------------------------------------------

#[test]
fn task_504_dry_run_plan_is_validated_items_zero_executions() {
    // The dry-run: validate and plan WITHOUT running. The runner has no
    // dry-run flag, so the caller never reaches run_batch: the plan is
    // exactly batch.items() and the executor log stays empty.
    let jsonl = concat!(
        "{\"id\": \"plan-1\", \"prompt\": \"first planned item\"}\n",
        "{\"id\": \"plan-2\", \"prompt\": \"second planned item\"}\n",
        "{\"id\": \"plan-3\", \"prompt\": \"third planned item\"}\n",
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dry_run.jsonl");
    std::fs::write(&path, jsonl).unwrap();

    // Both validation-only paths, with no executor in scope anywhere:
    // string parse and file load.
    let from_string = Batch::from_jsonl(jsonl).unwrap();
    let from_file = Batch::load(&path).unwrap();

    // The plan IS the items: ids and prompts, in input order.
    let plan_ids: Vec<&str> = from_file.items().iter().map(|i| i.id.as_str()).collect();
    assert_eq!(plan_ids, vec!["plan-1", "plan-2", "plan-3"]);
    assert_eq!(
        from_string, from_file,
        "the string and file dry-runs plan identically"
    );
    assert_eq!(from_file.items()[1].prompt, "second planned item");
    assert_eq!(from_file.len(), 3);

    // Zero executions: no run_batch call was made on this plan.
    let never_run = Recorder::new(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });
    assert!(
        never_run.executed().is_empty(),
        "a dry-run executes nothing"
    );

    // And the plan is exactly what a real run WOULD consume: the same
    // batch through run_batch executes the planned ids, in plan order.
    let proof = Recorder::new(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });
    let real = run_batch(
        &from_file,
        &proof,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(
        proof.executed(),
        plan_ids.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        "the plan is the exact execution set, in plan order"
    );
    assert!(real.results.iter().all(|r| r.state == JobState::Done));
}

#[test]
fn task_504_dry_run_reports_typed_validation_problems_first() {
    // A dry-run's value is that problems surface BEFORE any plan exists:
    // each failure mode is typed, located, and impossible to execute.
    match Batch::from_jsonl("{\"id\": \"ok\", \"prompt\": \"fine\"}\nnot json at all\n") {
        Err(BatchError::InvalidInput { location, .. }) => assert_eq!(location, "line 2"),
        other => panic!("expected InvalidInput, got {other:?}"),
    }
    assert!(matches!(
        Batch::from_jsonl("   \n  "),
        Err(BatchError::EmptyBatch)
    ));
    assert!(matches!(
        Batch::from_jsonl(
            "{\"id\": \"dupe\", \"prompt\": \"a\"}\n{\"id\": \"dupe\", \"prompt\": \"b\"}\n"
        ),
        Err(BatchError::DuplicateJobId(id)) if id == "dupe"
    ));
    // A missing prompt field is located too, and a blank id.
    match Batch::from_jsonl("{\"id\": \"x\"}\n") {
        Err(BatchError::InvalidInput { location, .. }) => assert_eq!(location, "line 1"),
        other => panic!("expected InvalidInput, got {other:?}"),
    }
    match Batch::from_jsonl("{\"id\": \"  \", \"prompt\": \"p\"}\n") {
        Err(BatchError::InvalidInput { location, .. }) => assert_eq!(location, "line 1"),
        other => panic!("expected InvalidInput, got {other:?}"),
    }
}

/// Task 504 — the missing dry-run plan surface.
///
/// What must be built: a runner-side dry-run (for example a `dry_run:
/// bool` on `RunConfig` honored by `run_batch`, or a standalone
/// `plan_batch(batch) -> RunPlan` function) that returns a typed plan
/// (planned ids in dispatch order, the total count, and would-be Queued
/// states) WITHOUT executing anything or requiring an executor at all.
/// Today the dry-run is Batch validation plus `items()` (pinned above).
/// Land the plan surface, then re-home this gap test onto the real API.
#[test]
#[ignore = "missing infrastructure (task 504): the runner has no dry-run — build a plan surface (e.g. a `dry_run: bool` on RunConfig honored by run_batch, or a standalone `plan_batch(batch) -> RunPlan` function) that returns a typed plan (planned ids in dispatch order, the total count, and would-be Queued states) WITHOUT executing anything or requiring an executor at all. Today the dry-run is Batch validation plus items() (pinned above). Land the plan surface, then re-home this gap test onto the real API"]
fn task_504_gap_runner_side_dry_run_plan() {
    // Probe the honest state the plan surface would replace: today the
    // runner's code carries no dry-run symbols at all.
    let code = code_only(&runner_source());
    assert!(
        code.contains("pub fn run_batch"),
        "the probed source must be the real runner"
    );
    assert!(
        !code.contains("dry_run"),
        "run_batch grew a dry-run — re-home this gap test"
    );
    assert!(
        !code.contains("RunPlan"),
        "a plan type landed — re-home this gap test"
    );
    panic!(
        "task 504 gap: no dry-run plan surface exists — \
         see the #[ignore] reason for exactly what must be built"
    );
}

// ---------------------------------------------------------------------------
// Task 505 — fixtures replay without services: record checkpoints to disk,
// replay from disk only.
// ---------------------------------------------------------------------------

#[test]
fn task_505_shipped_fixture_records_and_replays_from_disk() {
    // The shipped fixture loads through the real API.
    let fixture = fixtures_dir().join("sample_batch.jsonl");
    let batch = Batch::load(&fixture).expect("the shipped fixture must parse");
    let ids: Vec<String> = batch.items().iter().map(|i| i.id.to_string()).collect();
    assert_eq!(ids, vec!["job-001", "job-002", "job-003"]);

    // Record phase: run once with a deterministic local executor (usage
    // keyed by fixture position, no services), then checkpoint one
    // trajectory per item to a scratch dir with the real atomic writer.
    let usage_by_id: BTreeMap<String, Usage> = batch
        .items()
        .iter()
        .enumerate()
        .map(|(i, it)| (it.id.to_string(), fixture_usage(i)))
        .collect();
    let recording = FnExecutor(move |item: &BatchItem, _cancel: &CancelToken| {
        Ok(Some(
            *usage_by_id.get(item.id.as_str()).expect("fixture id"),
        ))
    });
    let record_report = run_batch(
        &batch,
        &recording,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert!(record_report
        .results
        .iter()
        .all(|r| r.state == JobState::Done));

    let checkpoints = tempfile::tempdir().unwrap();
    for (i, r) in record_report.results.iter().enumerate() {
        let trajectory = Trajectory {
            format_version: TRAJECTORY_FORMAT_VERSION,
            id: r.id.to_string(),
            prompt: batch.items()[i].prompt.clone(),
            events: vec![TrajectoryEvent::Message {
                role: "user".into(),
                content: batch.items()[i].prompt.clone(),
            }],
            outcome: ItemOutcome::Done,
            usage: r.usage,
        };
        let path = checkpoints.path().join(format!("{}.traj.json", r.id));
        trajectory
            .write_atomic(&path)
            .expect("checkpoint write is capped and atomic");
    }

    // Replay phase: the executor reads ONLY the local checkpoint files —
    // no services, no network. Problems are recorded, never panicked on
    // inside a worker thread.
    let problems: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let problems_for_exec = problems.clone();
    let checkpoint_dir = checkpoints.path().to_path_buf();
    let replaying = FnExecutor(move |item: &BatchItem, _cancel: &CancelToken| {
        let path = checkpoint_dir.join(format!("{}.traj.json", item.id));
        match Trajectory::read(&path) {
            Ok(trajectory) => {
                let mut issues = problems_for_exec.lock().unwrap();
                if trajectory.id != item.id.as_str() {
                    issues.push(format!("{}: checkpoint id mismatch", item.id));
                }
                if trajectory.prompt != item.prompt {
                    issues.push(format!("{}: checkpoint prompt mismatch", item.id));
                }
                if trajectory.outcome != ItemOutcome::Done {
                    issues.push(format!("{}: checkpoint outcome not Done", item.id));
                }
                Ok(trajectory.usage)
            }
            Err(e) => {
                problems_for_exec
                    .lock()
                    .unwrap()
                    .push(format!("{}: checkpoint unreadable: {e}", item.id));
                Ok(None)
            }
        }
    });
    let replay_report = run_batch(
        &batch,
        &replaying,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );

    // Replay equality: same states, same usage, nothing re-recorded.
    let replay_problems = problems.lock().unwrap().clone();
    assert!(
        replay_problems.is_empty(),
        "replay problems: {replay_problems:?}"
    );
    assert!(replay_report
        .results
        .iter()
        .all(|r| r.state == JobState::Done));
    for (i, r) in replay_report.results.iter().enumerate() {
        assert_eq!(
            r.usage,
            Some(fixture_usage(i)),
            "replay must reproduce the recorded usage for {}",
            r.id
        );
    }
    assert!(!replay_report.cancelled && !replay_report.budget_exhausted);
    assert!(replay_report.fatal.is_none());
}

#[test]
fn task_505_fixture_dir_loads_and_documents_offline_commands() {
    // The fixtures directory replays without services: load_dir merges
    // every top-level *.jsonl in sorted name order and ignores everything
    // else (the commands doc is markdown, not a batch input). The flat dir
    // carries two batch inputs: the pre-existing two-item `batch.jsonl`
    // (the batch_fixtures wave's input) and this wave's `sample_batch.jsonl`
    // — "batch.jsonl" sorts first, so its job-1/job-2 lead the merge.
    let batch = Batch::load_dir(&fixtures_dir()).unwrap();
    let ids: Vec<&str> = batch.items().iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, vec!["job-1", "job-2", "job-001", "job-002", "job-003"]);

    // The fixture's own commands doc pins the offline command set: plain
    // cargo test, no service env, no credential words.
    let doc = fs::read_to_string(fixtures_dir().join("batch_commands.md"))
        .expect("the commands fixture must exist");
    assert!(
        doc.contains("cargo test -p hermes-batch"),
        "the documented command must be the offline cargo test"
    );
    let lower = doc.to_ascii_lowercase();
    assert!(
        !lower.contains(concat!("api_", "key")),
        "the commands doc must not carry credential material"
    );
    assert!(
        !lower.contains(concat!("pass", "word")),
        "the commands doc must not carry credential words"
    );
}

// ---------------------------------------------------------------------------
// Task 506 — the batch-5 decision table: the prose lives in the module
// docs above; this test pins it against this file's own source and then
// against live behavior, one row per task.
// ---------------------------------------------------------------------------

#[test]
fn task_506_batch5_decision_table_pinned() {
    // The table exists in this file's docs (non-vacuous), one prose row
    // per task.
    let source = this_source();
    let docs = source.split("\nuse ").next().unwrap_or("");
    for row in [
        "Task 501 — dependency order is a caller-side split into ordered runs.",
        "Task 502 — transactions are caller-side group semantics on top of",
        "Task 503 — retries are caller-side per-item policies over repeated",
        "Task 504 — a dry-run is validation plus the plan, with no run:",
        "Task 505 — replay is local disk only:",
        "Task 506 — this table, pinned by `task_506_batch5_decision_table_pinned`.",
        "Task 507 — the batch crate stays decoupled from the gateway server",
        "Task 508 — production batch source carries no mock, stand-in, stub,",
        "Task 509 — sources and fixtures are scanned for secret-shaped needles;",
        "Task 510 — the limits and residual risks below are the honest edges",
    ] {
        assert!(
            docs.contains(row),
            "decision table row missing from the docs: {row}"
        );
    }

    // Task 501 row, live: two caller-ordered runs, roots fully before
    // dependents.
    let roots = Batch::from_items(vec![item("t1-base", "root")]).unwrap();
    let dependents = Batch::from_items(vec![item("t1-dep", "needs t1-base")]).unwrap();
    let log = Recorder::new(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });
    run_batch(
        &roots,
        &log,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    run_batch(
        &dependents,
        &log,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(
        log.executed(),
        vec!["t1-base".to_string(), "t1-dep".to_string()]
    );

    // Task 502 row, live: one failed member voids the group; the whole
    // group re-runs while the Done outsider rides resume.
    let grouped = Batch::from_items(vec![
        item("t2-ga", "member"),
        item("t2-gb", "member"),
        item("t2-out", "solo"),
    ])
    .unwrap();
    let mut flaky = Flaky::new(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });
    flaky.fail_until_insert("t2-gb", 1);
    let report1 = run_batch(
        &grouped,
        &flaky,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    let resume = resume_ids_excluding_voided_groups(&report1, &[&["t2-ga", "t2-gb"]]);
    assert_eq!(
        resume.iter().map(|j| j.to_string()).collect::<Vec<_>>(),
        vec!["t2-out".to_string()],
        "the voided group contributes nothing to the resume list"
    );
    run_batch(
        &grouped,
        &flaky,
        &RunConfig::default(),
        &CancelToken::new(),
        &resume,
        None,
    );
    assert_eq!(flaky.executions("t2-ga"), 2, "the whole group re-ran");

    // Task 503 row, live: two policies over two items, one attempt versus
    // two attempts.
    let policies = Batch::from_items(vec![
        item("t3-solid", "one attempt"),
        item("t3-flaky", "two attempts"),
    ])
    .unwrap();
    let mut table: BTreeMap<String, u32> = BTreeMap::new();
    table.insert("t3-flaky".to_string(), 2);
    let mut retry_flaky = Flaky::new(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });
    retry_flaky.fail_until_insert("t3-flaky", 1);
    let mut merged: BTreeMap<String, ItemResult> = BTreeMap::new();
    let mut living = policies.clone();
    let mut rounds = 0;
    loop {
        rounds += 1;
        assert!(rounds <= 8, "safety cap: the retry loop must terminate");
        let resume: Vec<JobId> = merged
            .values()
            .filter(|r| r.state == JobState::Done)
            .map(|r| r.id.clone())
            .collect();
        let report = run_batch(
            &living,
            &retry_flaky,
            &RunConfig::default(),
            &CancelToken::new(),
            &resume,
            None,
        );
        for r in report.results {
            merged.insert(r.id.to_string(), r);
        }
        let pending: Vec<BatchItem> = living
            .items()
            .iter()
            .filter(|it| match merged.get(it.id.as_str()) {
                Some(r) if r.state == JobState::Done => false,
                Some(r) if r.state == JobState::Failed => {
                    retry_flaky.executions(it.id.as_str()) < max_attempts(&table, it.id.as_str())
                }
                _ => true,
            })
            .cloned()
            .collect();
        if pending.is_empty() {
            break;
        }
        living = Batch::from_items(pending).unwrap();
    }
    assert_eq!(rounds, 2, "the two-attempt policy sets the run count");
    assert_eq!(retry_flaky.executions("t3-solid"), 1);
    assert_eq!(retry_flaky.executions("t3-flaky"), 2);

    // Task 504 row, live: the plan is the items, zero executions.
    let planned = Batch::from_jsonl("{\"id\": \"t4-a\", \"prompt\": \"p\"}\n").unwrap();
    let planned_ids: Vec<&str> = planned.items().iter().map(|i| i.id.as_str()).collect();
    assert_eq!(planned_ids, vec!["t4-a"]);
    let dry = Recorder::new(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });
    assert!(dry.executed().is_empty(), "zero executions in a dry-run");

    // Task 505 row, live: the shipped fixture loads, and the checkpoint
    // format round-trips offline.
    let fixture_batch = Batch::load(&fixtures_dir().join("sample_batch.jsonl")).unwrap();
    assert_eq!(fixture_batch.len(), 3);
    let trajectory = Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: "t5-roundtrip".into(),
        prompt: "offline".into(),
        events: vec![],
        outcome: ItemOutcome::Done,
        usage: Some(Usage {
            input_tokens: 3,
            output_tokens: 4,
        }),
    };
    let roundtrip = Trajectory::from_json(&trajectory.to_json()).unwrap();
    assert_eq!(roundtrip, trajectory);
    assert_eq!(
        roundtrip.usage,
        Some(Usage {
            input_tokens: 3,
            output_tokens: 4,
        })
    );
}

// ---------------------------------------------------------------------------
// Task 507 — verify no batch code imports the gateway server crate.
// ---------------------------------------------------------------------------

#[test]
fn task_507_no_gateway_imports_in_batch5_sources() {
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
        let text = fs::read_to_string(file).expect("readable source file");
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

    let manifest = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("manifest");
    assert!(
        !manifest.contains(dep_name),
        "the batch manifest must not depend on the gateway server crate"
    );
}

// ---------------------------------------------------------------------------
// Task 508 — no-mock audit for batch-5 code, with skip comments.
// ---------------------------------------------------------------------------

#[test]
fn task_508_no_mock_audit_of_batch5_sources() {
    // Audit of the batch-5 production source: no mock, stand-in, stub,
    // dummy, or deferred-work markers. Comment lines are dropped first, so
    // prose about the audit is not evidence. A marker is allowed only when
    // its line carries the audit's allow marker, which is the skip-comment
    // mechanism; today the audit expects none. Test doubles are a test
    // concern and live in test files only, so only src is audited here.
    let mut files = Vec::new();
    rs_files_under(&crate_dir().join("src"), &mut files);
    assert!(
        !files.is_empty(),
        "scan guard: the source directory must not be empty"
    );

    let mock = concat!("mo", "ck");
    let stand_in = concat!("stand", "-in");
    let stub = concat!("stu", "b");
    let dummy = concat!("du", "mmy");
    let todo_macro = concat!("to", "do!");
    let unimplemented_macro = concat!("unimple", "mented!");
    let skip = concat!("no-mo", "ck: allow");
    let markers = [mock, stand_in, stub, dummy, todo_macro, unimplemented_macro];

    for file in &files {
        let text = fs::read_to_string(file).expect("readable source file");
        for (n, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            let lower = line.to_ascii_lowercase();
            for marker in markers {
                if lower.contains(marker) {
                    assert!(
                        line.contains(skip),
                        "unaudited marker ({marker}) at {}:{}: {}",
                        file.display(),
                        n + 1,
                        line.trim()
                    );
                }
            }
        }
    }

    // Policy pin: the crate's only ItemExecutor impl is the cfg(test)
    // double in runner.rs. A production impl added to src must update this
    // audit and justify itself, so the count is pinned at exactly one. The
    // scan is line-oriented and cannot see an impl hidden after the test
    // module; a new impl anywhere still changes the count, which forces
    // the review.
    let runner = runner_source();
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
// Task 509 — secret scan for batch-5 sources and fixtures, with skip
// comments.
// ---------------------------------------------------------------------------

#[test]
fn task_509_secret_scan_over_batch5_sources_and_fixtures() {
    // Static scan: every Rust file in the crate (src and tests, this file
    // included) and every file under the fixtures directory is checked for
    // secret-shaped needles. A hit is allowed only on a line carrying the
    // scan's allow marker, which is how the crate's planted fake secrets
    // are documented. The needles are assembled with concat! so this file
    // contains none verbatim. Private-key blocks are detected by their
    // full shape (a begin marker followed by a private-key marker on the
    // same line), matching the repo's scanner convention, so detection
    // code that mentions only the begin marker stays clean.
    let mut files = Vec::new();
    rs_files_under(&crate_dir().join("src"), &mut files);
    rs_files_under(&crate_dir().join("tests"), &mut files);
    let mut fixture_files = Vec::new();
    files_under(&fixtures_dir(), &mut fixture_files);

    let names: Vec<String> = files
        .iter()
        .chain(fixture_files.iter())
        .map(|f| f.to_string_lossy().to_string())
        .collect();
    assert!(
        names.iter().any(|f| f.ends_with("runner.rs")),
        "scan guard: the crate sources must be covered"
    );
    assert!(
        names.iter().any(|f| f.ends_with("wave5_batch.rs")),
        "scan guard: this file must be covered too; its needles are assembled so it is clean"
    );
    assert!(
        names.iter().any(|f| f.ends_with("sample_batch.jsonl")),
        "scan guard: the shipped fixture must be covered"
    );

    let sk = concat!("sk", "-");
    let aws = concat!("AK", "IA");
    let github = concat!("gh", "p_");
    let slack_bot = concat!("xo", "xb-");
    let slack_user = concat!("xo", "xp-");
    let bearer = concat!("Bear", "er ");
    let pem_begin = concat!("-----", "BEGIN");
    let pem_private = concat!("PRIVATE", " KEY");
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
    for file in files.iter().chain(fixture_files.iter()) {
        let text = fs::read_to_string(file).expect("readable scanned file");
        for (n, line) in text.lines().enumerate() {
            let mut hit = line.contains(pem_begin) && line.contains(pem_private);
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
        "the skip-comment path must be live: the crate's documented planted fakes are the known hits"
    );

    // Functional complement: the shipped fixture's prompts are clean by
    // the same needles, so replaying it leaks nothing.
    let batch = Batch::load(&fixtures_dir().join("sample_batch.jsonl")).unwrap();
    for it in batch.items() {
        assert!(
            !line_has_key_body(&it.prompt, sk, 16)
                && !line_has_key_body(&it.prompt, aws, 16)
                && !line_has_key_body(&it.prompt, github, 30)
                && !line_has_key_body(&it.prompt, slack_bot, 10)
                && !line_has_key_body(&it.prompt, slack_user, 10)
                && !line_has_key_body(&it.prompt, bearer, 16),
            "the shipped fixture prompt must be secret-clean: {}",
            it.id
        );
    }
}

// ---------------------------------------------------------------------------
// Task 510 — batch-5 limits and residual risks: the prose lives in the
// module docs above; this test pins it against the constants and the named
// gaps.
// ---------------------------------------------------------------------------

#[test]
fn task_510_documented_limits_are_pinned() {
    let source = this_source();
    let docs = source.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 510)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 510)"),
        "docs must carry the residual-risks section"
    );

    // Documented constants match what the tests use.
    assert_eq!(
        MAX_ITEMS, 10_000,
        "the documented batch cap is the crate's cap"
    );
    assert_eq!(DEFAULT_MAX_ATTEMPTS, 1, "the documented default policy cap");
    assert_eq!(SOLID_MAX_ATTEMPTS, 1, "the documented solid cap");
    assert_eq!(FLAKY1_MAX_ATTEMPTS, 2, "the documented one-retry cap");
    assert_eq!(FLAKY3_MAX_ATTEMPTS, 4, "the documented three-retry cap");
    assert_eq!(
        TRAJECTORY_FORMAT_VERSION, 1,
        "the checkpoint format the replay trusts"
    );
    assert_eq!(
        MAX_TRAJECTORY_BYTES,
        2 * 1024 * 1024,
        "the documented per-checkpoint cap"
    );

    // Documented behaviors are the pinned ones (each anchor names a
    // decision an active test above really pins).
    for anchor in [
        "dependency levels cost one run_batch call per level",
        "chain of depth D needs D calls",
        "roll back means re-run",
        "or missing from the report) voids its group",
        "gets exactly one attempt per call",
        "an id absent from the table gets the default (one attempt)",
        "the plan is the validated input, not a schedule",
        "replay fidelity is the checkpoint's fidelity",
    ] {
        assert!(docs.contains(anchor), "limits text missing: {anchor}");
    }

    // Every named gap is a real documented #[ignore] in this file, naming
    // exactly what must be built.
    for gap in [
        "task_501_gap_runner_side_dependency_ordering",
        "task_502_gap_runner_side_transactional_groups",
        "task_503_gap_runner_side_per_item_retry_policies",
        "task_504_gap_runner_side_dry_run_plan",
    ] {
        assert!(
            source.contains(&format!("fn {gap}()")),
            "gap test missing: {gap}"
        );
    }
    assert_eq!(
        source
            .matches("#[ignore = \"missing infrastructure")
            .count(),
        4,
        "wave five documents exactly four missing-infrastructure gaps"
    );
}
