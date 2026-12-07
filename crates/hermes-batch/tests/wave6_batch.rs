//! Batch hardening 6 — `hermes-batch` (vibe.md V55, tasks 551 to 560):
//! triggers, gates, deadlines and the batch-6 audits, over the crate's
//! real public API, namely `Batch`, `BatchItem`, `JobId`, `JobState`,
//! `Usage`, `MAX_ITEMS`, the `run_batch` runner with `RunConfig`,
//! `CancelToken`, `ItemExecutor`, `RunReport` and `RunnerError`, plus the
//! `Trajectory` record/replay surface.
//!
//! House rules for this file:
//! Every test exercises the real crate API. Test doubles (`Recorder`,
//! `FnExecutor`, `Oblivious`, `Clocking`, `Gated`, and the caller-side
//! schedule, delivery and gate helpers) live here only, never in `src`;
//! nothing replaces the code under test. No network, no services, no
//! environment reads, no live credentials. Coverage is documented as
//! prose, one "Task NNN" paragraph per task, and the same prose style is
//! used for the decision table and the limits block; doc lists never use
//! bullet items. Scan needles are assembled with `concat!` and `format!`
//! so this file never contains a needle verbatim.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets
//! one of these or documents why it cannot):
//!
//! `src/lib.rs` — `Batch` (`from_items`, `from_jsonl`, `load`,
//! `load_dir`, `items`, `len`, `is_empty`), `BatchItem`, `JobId`,
//! `JobState`, `Usage`, `ItemResult`, `BatchError`, `MAX_ITEMS`.
//!
//! `src/runner.rs` — `run_batch` (six positional parameters, no trigger
//! parameter), `RunConfig` (exactly `parallelism`, `item_timeout`,
//! `budget`), `CancelToken` (`cancel`, `is_cancelled`), `ItemExecutor`,
//! `RunReport` (exactly `results`, `cancelled`, `budget_exhausted`,
//! `fatal`), `RunnerError` (`Failed`, `Fatal`). The runner enforces the
//! two deadlines itself: budget expiry flips the shared token and marks
//! in-flight items `Cancelled`; the per-item sweep marks the item
//! `Failed` with the reason "timed out" and leaves the token alone.
//!
//! `src/trajectories.rs` — `Trajectory` (`write_atomic`, `read`),
//! `TrajectoryEvent`, `ItemOutcome`, `TRAJECTORY_FORMAT_VERSION`,
//! `MAX_TRAJECTORY_BYTES`.
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into the tests)
//!
//! 1. The batch crate has NO cron, webhook or approval trigger surface:
//!    a workspace `hermes-cron` crate owns the cron scheduling core
//!    (`CronExpr`, `compute_next_run`, tickers), but the batch crate
//!    neither depends on it nor re-exports any trigger type, and
//!    `RunConfig` carries exactly three fields — parallelism, a per-item
//!    timeout, a run budget. Tasks 551 to 553 pin that absence with
//!    source scans and exhaustive struct literals, and cover the real
//!    composition that exists today: the caller's clock, payload
//!    parsing and gate decision, meeting `run_batch` at its plain call
//!    boundary.
//! 2. There is no alerting API: `RunReport` carries exactly four fields
//!    and `on_progress` carries only the (resolved, total) counts. Task
//!    554 pins that absence and derives alerts caller-side from the
//!    report, which is the only honest form available.
//! 3. The executor-visible deadline surface is the `CancelToken` only
//!    (V45 task 454's finding, re-verified in the source): a caller-side
//!    SLA alert therefore keys on the report after the run, never on a
//!    mid-run deadline event.
//!
//! ## The batch-6 decision table (task 556)
//!
//! The snapshot of what wave six decided, one prose row per task; the
//! pinning test asserts each row against this file's own source and
//! then against live behavior.
//!
//! Task 551 — cron schedules are caller-side fire times: the caller's
//!   schedule is a list of fire instants; each fire waits until its
//!   instant and submits its batch through the plain `run_batch` call.
//!   The crate carries no cron type, no schedule field and no
//!   `hermes-cron` dependency.
//! Task 552 — webhook deliveries are caller-side batch submissions: one
//!   delivered JSON document parses into one batch through the crate's
//!   own serde dependency, one delivery is one run, and the crate
//!   carries no HTTP server dependency and no webhook type.
//! Task 553 — manual approval gates are pause-then-resume over the
//!   runner's own primitives: the gate pauses with the progress
//!   callback cancelling at the gate position; the approved set is
//!   exactly the paused run's Done prefix, passed back through
//!   `resume_completed`; a denied gate produces no resume list and no
//!   second run. The crate carries no approval field or callback.
//! Task 554 — deadlines are runner-enforced, alerts are caller-side:
//!   the budget is the batch SLA and the per-item timeout is the item
//!   SLA, both enforced inside `run_batch`; alerts are derived after
//!   the run from `RunReport` fields only (budget_exhausted, the
//!   timed-out failure reason), and a healthy run raises nothing.
//! Task 555 — replay is local disk only: the wave-six fixture loads
//!   through the real `Batch::load` and `Batch::load_dir`, is recorded
//!   once with a deterministic local executor, checkpoints one
//!   trajectory per item with the real atomic writer, and replays from
//!   those files alone, twice, identically, with no services.
//! Task 556 — this table, pinned by `task_556_batch6_decision_table_pinned`.
//! Task 557 — the batch crate stays decoupled from the gateway and ACP
//!   crates: no import by any spelling in source, no manifest
//!   dependency, no path dependencies at all, and neither server crate
//!   depends back on the batch crate.
//! Task 558 — production batch source carries no placeholder, dummy or
//!   deferred-work markers, and the crate's only `ItemExecutor` impl is
//!   the cfg(test) double in runner.rs.
//! Task 559 — sources, tests and fixtures are scanned for secret-shaped
//!   needles; a hit is allowed only on a line carrying the scan's allow
//!   marker, and the scanner is proven live on a runtime-assembled
//!   synthetic.
//! Task 560 — the limits and residual risks below are the honest edges
//!   of these decisions, pinned where the surface allows.
//!
//! ## GAP LEDGER (tasks 551 to 554)
//!
//! The trigger and alert infrastructure is genuinely missing from the
//! crate, pinned here rather than invented: cron-triggered scheduling
//! (a schedule type or a `hermes-cron` edge), webhook-triggered runs (a
//! delivery receiver or an HTTP dependency), manual approval gates (an
//! approval field or callback), and SLA alerting (a notification
//! channel or an alert callback). Each is pinned absent by the source
//! scans and exhaustive struct literals inside Tasks 551 to 554; the
//! caller-side compositions those tasks cover are the real paths that
//! exist today, and the day any of the four surfaces lands, the scan
//! assertions fail and force this ledger and the covering tests to be
//! re-pinned.
//!
//! ## Limits (task 560)
//!
//! Task 551 — the schedule lives entirely in the caller: the crate has
//!   no schedule type and no missed-fire or catch-up semantics, so a
//!   caller that skips its fire times gets no batch, and a caller that
//!   fires twice gets two independent runs.
//! Task 552 — delivery semantics are caller-side end to end: there is
//!   no retry, no acknowledgment and no dedup, so a redelivered payload
//!   is a second batch that re-runs every job.
//! Task 553 — the gate is trust-based: `resume_completed` marks ids
//!   Done without checking them against the earlier run, so the
//!   approved set must be taken from the paused run's actual report,
//!   exactly as the gate helper does.
//! Task 554 — the runner's only deadline knobs are the run budget and
//!   the per-item timeout, and the executor sees neither: alerts are
//!   therefore post-run derivations from `RunReport`, and a stuck
//!   executor delays the report itself (bounded only by its own
//!   cooperation with the token).
//! Task 555 — replay is the reader path only: fidelity is the
//!   checkpoint's fidelity, bounded by `MAX_TRAJECTORY_BYTES` per
//!   checkpoint, and nothing signs the checkpoint files.
//! Task 556 — the only size limit is the batch-level cap (`MAX_ITEMS`);
//!   no per-item cap exists, the V45 task-453 finding, still true.
//!
//! ## Residual risks (task 560)
//!
//! Task 551 — a fire time in the past submits immediately (the wait
//!   helper returns at once), so a late schedule cannot be
//!   distinguished from an on-time one after the fact.
//! Task 552 — the delivery parse trusts the payload: an id or prompt
//!   that is absent or not a string fails the delivery loudly in the
//!   mapping closure, by design, and a hostile payload is the caller's
//!   problem to validate first.
//! Task 553 — the pause abandons the boundary item: the item at or just
//!   past the gate may have started, and its partial work is lost to
//!   the resume (the runner records it Cancelled, the resume re-runs it
//!   from scratch).
//! Task 554 — the sweeps tick with the coordinator's poll interval
//!   (about 100 ms), so breach detection granularity is coarse, and the
//!   ledger is memory-only: nothing persists an alert beyond the
//!   process.
//! Task 557 — the scans are line-oriented string matching: an import
//!   split across lines, assembled at run time, or renamed in the
//!   manifest would evade them until the blanket `hermes` needle or the
//!   scan guard notices the new shape.
//! Task 559 — the scan sees only files on disk at test time; a secret
//!   fetched at run time, or encoded non-verbatim in a fixture, evades
//!   the scan, and the allow marker is honoured on trust.
//!
//! Task map: Task 551 — one test. Task 552 — one test. Task 553 — one
//! test. Task 554 — one test. Task 555 — one test. Task 556 — one test.
//! Task 557 — one test. Task 558 — one test. Task 559 — one test. Task
//! 560 — one test.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hermes_batch::trajectories::{
    ItemOutcome, Trajectory, TrajectoryEvent, MAX_TRAJECTORY_BYTES, TRAJECTORY_FORMAT_VERSION,
};
use hermes_batch::{
    run_batch, Batch, BatchError, BatchItem, CancelToken, ItemExecutor, JobId, JobState, RunConfig,
    RunReport, RunnerError, Usage, MAX_ITEMS,
};

// ---------------------------------------------------------------------------
// Paths and the source collector (the fs channel)
// ---------------------------------------------------------------------------

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixtures_dir() -> PathBuf {
    crate_dir().join("tests").join("fixtures")
}

/// The wave-six fixtures live in their own subdirectory so the crate's
/// top-level `load_dir` fixtures (and the tests that pin them) stay
/// untouched; `Batch::load_dir` reads a directory non-recursively, so a
/// subdirectory cannot leak into the older pins.
fn wave6_fixtures_dir() -> PathBuf {
    fixtures_dir().join("wave6")
}

/// This file's own source (read at runtime so doc/table pins cannot rot).
fn this_source() -> String {
    let path = crate_dir().join("tests").join("wave6_batch.rs");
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

/// The batch crate's PRODUCTION sources as (path, code-only text), each cut
/// at its first `#[cfg(test)]` gate so the scans judge the shipped code and
/// not the crate's own test module.
fn production_sources() -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    rs_files_under(&crate_dir().join("src"), &mut files);
    assert!(
        !files.is_empty(),
        "scan guard: the source directory must not be empty"
    );
    files
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
            let code = code_only(&text);
            let production = match code.find("#[cfg(test)]") {
                Some(cut) => code[..cut].to_string(),
                None => code,
            };
            (path, production)
        })
        .collect()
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

/// The body of the `[dependencies]` or `[dev-dependencies]` section of a
/// Cargo.toml (up to the next section header).
fn toml_section<'a>(manifest: &'a str, header: &str) -> &'a str {
    let start = manifest
        .find(header)
        .unwrap_or_else(|| panic!("manifest section {header} missing"));
    let after = &manifest[start..];
    let body_end = after[header.len()..]
        .find("\n[")
        .map_or(after.len(), |rel| header.len() + rel);
    &after[..body_end]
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

/// Sleep until `deadline` (the caller's fire-time primitive; a deadline in
/// the past returns immediately, the residual-risk note in the docs).
fn wait_until(deadline: Instant) {
    loop {
        let now = Instant::now();
        if now >= deadline {
            return;
        }
        std::thread::sleep((deadline - now).min(Duration::from_millis(10)));
    }
}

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
/// is what makes the deadline enforcement runner-internal (V45 task 454).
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

/// Records each execution's start instant: the clock probe for the
/// fire-time schedule (Task 551), proving execution begins at or after the
/// caller's fire time.
#[derive(Default)]
struct Clocking {
    log: Arc<Mutex<Vec<(String, Instant)>>>,
}

impl ItemExecutor for Clocking {
    fn execute(
        &self,
        item: &BatchItem,
        _cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        self.log
            .lock()
            .unwrap()
            .push((item.id.to_string(), Instant::now()));
        Ok(Some(Usage {
            input_tokens: 3,
            output_tokens: 4,
        }))
    }
}

/// An executor whose first `fast.len()` input-order items complete at once
/// and whose remaining items park until cancelled: the gate body for Task
/// 553 (parallelism 1 makes input order and start order agree).
struct Gated {
    log: Arc<Mutex<Vec<String>>>,
    fast: Vec<String>,
}

impl ItemExecutor for Gated {
    fn execute(
        &self,
        item: &BatchItem,
        cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        self.log.lock().unwrap().push(item.id.to_string());
        if self.fast.iter().any(|id| id == item.id.as_str()) {
            return Ok(Some(Usage {
                input_tokens: 1,
                output_tokens: 2,
            }));
        }
        let give_up = Instant::now() + Duration::from_secs(2);
        while !cancel.is_cancelled() && Instant::now() < give_up {
            std::thread::sleep(Duration::from_millis(2));
        }
        Err(RunnerError::Failed {
            id: item.id.to_string(),
            message: "saw cancel".into(),
        })
    }
}

// ---------------------------------------------------------------------------
// Task 551 — cron-triggered schedules.
// ---------------------------------------------------------------------------

#[test]
fn task_551_cron_schedules_are_caller_side_fire_times() {
    // Sentinel half: the crate pins no cron surface. The production sources
    // carry no cron identifier, the manifest carries no hermes-cron edge,
    // and the exhaustive RunConfig literal pins the config field set: no
    // schedule field, no trigger field, only the three deadline knobs.
    let sources = production_sources();
    assert!(
        sources.iter().any(|(p, _)| p.ends_with("runner.rs")),
        "scan guard: runner.rs must be covered so the scan cannot pass vacuously"
    );
    let cron_needle = concat!("cr", "on");
    for (path, code) in &sources {
        assert!(
            !code.contains(cron_needle),
            "a cron surface appeared in batch production source at {}: the task-551 \
             gap test must be re-pinned",
            path.display()
        );
    }
    let manifest = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("manifest");
    let cron_crate = concat!("hermes", "-cron");
    assert!(
        !manifest.contains(cron_crate),
        "the batch manifest must not depend on the cron scheduling crate"
    );
    let config = RunConfig {
        parallelism: 1,
        item_timeout: None,
        budget: None,
    };
    assert_eq!(config.parallelism, 1);
    assert_eq!(config.item_timeout, None);
    assert_eq!(config.budget, None);

    // Live half: the caller's schedule is a list of fire instants; each
    // fire waits until its instant and submits its batch through the plain
    // run_batch call — no trigger parameter, no schedule type, the only
    // composition that exists. Two fires, two independent runs, each
    // starting at or after its fire time.
    let schedule = [Duration::from_millis(30), Duration::from_millis(90)];
    let start = Instant::now();
    let clock = Clocking::default();
    let mut fired_at = Vec::new();
    let mut reports = Vec::new();
    for (round, offset) in schedule.iter().enumerate() {
        let fire_at = start + *offset;
        wait_until(fire_at);
        let submitted = Instant::now();
        assert!(
            submitted >= fire_at,
            "the fire time is the earliest submission instant"
        );
        fired_at.push(submitted);
        let id = format!("cron-w6-{round}");
        let batch = Batch::from_items(vec![item(&id, "scheduled work")]).expect("valid batch");
        let report = run_batch(
            &batch,
            &clock,
            &RunConfig::default(),
            &CancelToken::new(),
            &[],
            None,
        );
        assert!(
            report.results.iter().all(|r| r.state == JobState::Done),
            "each scheduled fire runs its batch to completion"
        );
        assert!(!report.cancelled && !report.budget_exhausted && report.fatal.is_none());
        reports.push(report);
    }

    // The executions started at or after their fire times, in fire order,
    // one execution per fire, each in its own run.
    let log = clock.log.lock().unwrap().clone();
    assert_eq!(log.len(), 2, "one execution per scheduled fire");
    for (round, (_, started)) in log.iter().enumerate() {
        assert!(
            *started >= fired_at[round],
            "execution must start at or after its fire time"
        );
    }
    assert!(log[0].1 <= log[1].1, "fire order is execution order");
    assert_eq!(log[0].0, "cron-w6-0");
    assert_eq!(log[1].0, "cron-w6-1");
    assert_eq!(reports[0].results[0].id.as_str(), "cron-w6-0");
    assert_eq!(reports[1].results[0].id.as_str(), "cron-w6-1");
}

// ---------------------------------------------------------------------------
// Task 552 — webhook-triggered runs.
// ---------------------------------------------------------------------------

#[test]
fn task_552_webhook_deliveries_are_caller_side_batch_submissions() {
    // Sentinel half: no webhook surface in the crate — no webhook
    // identifier in production source, and no HTTP server dependency in
    // the manifest (the [dependencies] section is exactly the serde stack).
    let sources = production_sources();
    assert!(
        sources.iter().any(|(p, _)| p.ends_with("runner.rs")),
        "scan guard: runner.rs must be covered so the scan cannot pass vacuously"
    );
    let webhook_needle = concat!("web", "hook");
    for (path, code) in &sources {
        assert!(
            !code.contains(webhook_needle),
            "a webhook surface appeared in batch production source at {}: the task-552 \
             gap test must be re-pinned",
            path.display()
        );
    }
    let manifest = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("manifest");
    let deps = toml_section(&manifest, "[dependencies]");
    assert!(
        deps.contains("serde"),
        "parse guard: the scanned section must be the real [dependencies] table"
    );
    for server_dep in [
        concat!("ax", "um"),
        concat!("hy", "per"),
        concat!("ht", "tp"),
        concat!("to", "kio"),
    ] {
        assert!(
            !manifest.contains(server_dep),
            "the batch manifest must not grow an HTTP server dependency ({server_dep})"
        );
    }

    // Live half: one delivered JSON document per delivery, parsed with the
    // crate's own serde_json dependency, mapped into one batch, one
    // delivery is one run_batch call. No receiver exists crate-side; the
    // delivery boundary is the caller's parse-and-submit.
    let delivery_one = r#"{"event": "jobs.received", "delivery": "hook-w6-1", "jobs": [
        {"id": "hook-w6-a", "prompt": "first delivered job"},
        {"id": "hook-w6-b", "prompt": "second delivered job"}]}"#;
    let delivery_two = r#"{"event": "jobs.received", "delivery": "hook-w6-2", "jobs": [
        {"id": "hook-w6-c", "prompt": "third delivered job"}]}"#;

    let executed: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let log_for_exec = executed.clone();
    let executor = FnExecutor(move |item: &BatchItem, _cancel: &CancelToken| {
        log_for_exec.lock().unwrap().push(item.id.to_string());
        Ok(Some(Usage {
            input_tokens: 5,
            output_tokens: 6,
        }))
    });

    for delivery in [delivery_one, delivery_two] {
        let payload: serde_json::Value =
            serde_json::from_str(delivery).expect("a delivery is one JSON object");
        let jobs = payload
            .get("jobs")
            .and_then(|j| j.as_array())
            .expect("the delivery carries its jobs array");
        let items: Vec<BatchItem> = jobs
            .iter()
            .map(|job| {
                let id = job
                    .get("id")
                    .and_then(|v| v.as_str())
                    .expect("a delivered job id");
                let prompt = job
                    .get("prompt")
                    .and_then(|v| v.as_str())
                    .expect("a delivered job prompt");
                item(id, prompt)
            })
            .collect();
        let expected: Vec<String> = items.iter().map(|i| i.id.to_string()).collect();
        let batch = Batch::from_items(items).expect("a delivery parses into a valid batch");
        let report = run_batch(
            &batch,
            &executor,
            &RunConfig::default(),
            &CancelToken::new(),
            &[],
            None,
        );
        assert!(report.results.iter().all(|r| r.state == JobState::Done));
        assert_eq!(
            report
                .results
                .iter()
                .map(|r| r.id.to_string())
                .collect::<Vec<_>>(),
            expected,
            "one delivery is one run: its report carries exactly that delivery's jobs"
        );
    }
    assert_eq!(
        *executed.lock().unwrap(),
        vec!["hook-w6-a", "hook-w6-b", "hook-w6-c"],
        "deliveries submit in arrival order and stay separate runs"
    );
}

// ---------------------------------------------------------------------------
// Task 553 — manual approval gates.
// ---------------------------------------------------------------------------

/// The caller-side gate decision: the approved set is exactly the paused
/// run's Done prefix (taken from the report, never guessed); a denied gate
/// produces no resume list, hence no second run.
fn approval_decision(approved: bool, report: &RunReport) -> Option<Vec<JobId>> {
    if !approved {
        return None;
    }
    Some(
        report
            .results
            .iter()
            .filter(|r| r.state == JobState::Done)
            .map(|r| r.id.clone())
            .collect(),
    )
}

#[test]
fn task_553_manual_approval_gate_is_pause_then_resume() {
    // Sentinel half: no approval surface — no approval identifier in
    // production source, and the exhaustive RunConfig literal pins that
    // the config carries no approval field (the gate cannot be a runner
    // feature today).
    let sources = production_sources();
    let approval_needle = concat!("appr", "oval");
    for (path, code) in &sources {
        assert!(
            !code.contains(approval_needle),
            "an approval surface appeared in batch production source at {}: the task-553 \
             gap test must be re-pinned",
            path.display()
        );
    }
    let config = RunConfig {
        parallelism: 1,
        item_timeout: None,
        budget: None,
    };
    assert_eq!(config.parallelism, 1);

    const GATE: usize = 2;

    // Denied session: the gate pauses the run after GATE completions (the
    // progress callback cancels there — the runner's only mid-run pause
    // primitive), the decision is DENIED, and nothing further runs.
    let denied_batch = Batch::from_items(
        (0..4)
            .map(|i| item(&format!("gate-w6-{i}"), "gated work"))
            .collect(),
    )
    .unwrap();
    let denied_log = Arc::new(Mutex::new(Vec::new()));
    let fast: Vec<String> = (0..GATE).map(|i| format!("gate-w6-{i}")).collect();
    let denied_executor = Gated {
        log: denied_log.clone(),
        fast: fast.clone(),
    };
    let cancel = CancelToken::new();
    let arm = cancel.clone();
    let denied_report = run_batch(
        &denied_batch,
        &denied_executor,
        &RunConfig::default(),
        &cancel,
        &[],
        Some(
            &(move |resolved, _total: usize| {
                if resolved == GATE {
                    arm.cancel();
                }
            }),
        ),
    );
    assert!(
        denied_report.cancelled,
        "the gate pause is the caller's cancel, not a runner feature"
    );
    assert!(
        denied_report.results[..GATE]
            .iter()
            .all(|r| r.state == JobState::Done),
        "the pre-gate prefix completed"
    );
    assert!(
        denied_report.results[GATE..]
            .iter()
            .all(|r| matches!(r.state, JobState::Queued | JobState::Cancelled)),
        "nothing past the gate may be Done while the gate is pending"
    );
    let denied = approval_decision(false, &denied_report);
    assert!(
        denied.is_none(),
        "a denied gate produces no resume list and no second run"
    );
    let denied_executed = denied_log.lock().unwrap().clone();
    assert!(
        denied_executed.starts_with(&fast),
        "the gate ran the prefix in input order, got {denied_executed:?}"
    );
    assert!(
        denied_executed.len() <= GATE + 1,
        "at most the boundary item may have started before the pause landed, \
         got {denied_executed:?}"
    );

    // Approved session: the same pause, then the gate APPROVES. The resume
    // list is the paused run's actual Done prefix, and the second run
    // executes exactly the post-gate suffix, in order, without re-running
    // the prefix.
    let gated_batch = Batch::from_items(
        (0..4)
            .map(|i| item(&format!("gate2-w6-{i}"), "gated work"))
            .collect(),
    )
    .unwrap();
    let gate_log = Arc::new(Mutex::new(Vec::new()));
    let fast_ids: Vec<String> = (0..GATE).map(|i| format!("gate2-w6-{i}")).collect();
    let gated_executor = Gated {
        log: gate_log.clone(),
        fast: fast_ids.clone(),
    };
    let cancel2 = CancelToken::new();
    let arm2 = cancel2.clone();
    let paused = run_batch(
        &gated_batch,
        &gated_executor,
        &RunConfig::default(),
        &cancel2,
        &[],
        Some(
            &(move |resolved, _total: usize| {
                if resolved == GATE {
                    arm2.cancel();
                }
            }),
        ),
    );
    assert_eq!(
        paused.results[..GATE]
            .iter()
            .filter(|r| r.state == JobState::Done)
            .count(),
        GATE,
        "the pre-gate prefix completed before the pause"
    );

    let approved = approval_decision(true, &paused).expect("an approved gate produces the list");
    assert_eq!(
        approved.iter().map(|j| j.to_string()).collect::<Vec<_>>(),
        fast_ids,
        "the approved set is exactly the paused run's Done prefix"
    );
    let resume_executor = Recorder::new(Usage {
        input_tokens: 2,
        output_tokens: 3,
    });
    let resumed = run_batch(
        &gated_batch,
        &resume_executor,
        &RunConfig::default(),
        &CancelToken::new(),
        &approved,
        None,
    );
    let suffix: Vec<String> = (GATE..4).map(|i| format!("gate2-w6-{i}")).collect();
    assert_eq!(
        resume_executor.executed(),
        suffix,
        "the resumed run executes exactly the post-gate suffix, in order"
    );
    assert!(resumed.results.iter().all(|r| r.state == JobState::Done));
    assert_eq!(
        resumed.results[0].usage, None,
        "the approved prefix is marked Done without re-execution"
    );
    assert_eq!(
        resumed.results[GATE].usage,
        Some(Usage {
            input_tokens: 2,
            output_tokens: 3,
        }),
        "the first post-gate item really executed in the resumed run"
    );
    assert!(!resumed.cancelled && !resumed.budget_exhausted && resumed.fatal.is_none());
}

// ---------------------------------------------------------------------------
// Task 554 — SLA deadlines and alerts.
// ---------------------------------------------------------------------------

#[test]
fn task_554_sla_deadlines_enforced_and_alerts_are_caller_side() {
    // Sentinel half: the exhaustive RunReport literal pins the report's
    // field set — no alert field, no breach flag beyond the two deadline
    // observables — and the production sources carry no alert identifier.
    let shape = RunReport {
        results: Vec::new(),
        cancelled: false,
        budget_exhausted: false,
        fatal: None,
    };
    assert!(shape.results.is_empty());
    assert!(!shape.cancelled && !shape.budget_exhausted && shape.fatal.is_none());
    let sources = production_sources();
    let alert_needle = concat!("al", "ert");
    for (path, code) in &sources {
        assert!(
            !code.contains(alert_needle),
            "an alerting surface appeared in batch production source at {}: the task-554 \
             gap test must be re-pinned",
            path.display()
        );
    }

    // The caller-side SLA ledger: alerts are derived AFTER the run, from
    // RunReport fields only — the budget flag for the batch SLA, the
    // timed-out failure reason for the item SLA, the fatal message for a
    // stopped run. No mid-run deadline event exists to subscribe to.
    fn audit_sla(ledger: &mut Vec<(String, String)>, report: &RunReport) {
        if report.budget_exhausted {
            ledger.push((
                "run".to_string(),
                "batch SLA: budget expired before all items ran".into(),
            ));
        }
        if let Some(reason) = &report.fatal {
            ledger.push(("run".to_string(), format!("batch stopped fatal: {reason}")));
        }
        for r in &report.results {
            match (r.state, r.error.as_deref()) {
                (JobState::Failed, Some("timed out")) => {
                    ledger.push((
                        r.id.to_string(),
                        "item SLA: per-item deadline swept the item".into(),
                    ));
                }
                (JobState::Failed, Some(other)) => {
                    ledger.push((r.id.to_string(), format!("item failed: {other}")));
                }
                _ => {}
            }
        }
    }

    // Run A: the batch SLA (the run budget) expires.
    let a_batch = Batch::from_items(vec![item("sla-w6-run", "overshoots the budget")]).unwrap();
    let a_cancel = CancelToken::new();
    let a_report = run_batch(
        &a_batch,
        &Oblivious {
            run_for: Duration::from_millis(150),
        },
        &RunConfig {
            budget: Some(Duration::from_millis(50)),
            ..Default::default()
        },
        &a_cancel,
        &[],
        None,
    );
    assert!(
        a_report.budget_exhausted,
        "the budget expiry is the observable batch-SLA breach"
    );
    assert!(
        a_cancel.is_cancelled(),
        "the runner flips the shared token at budget expiry"
    );
    assert_eq!(a_report.results[0].state, JobState::Cancelled);
    let mut ledger = Vec::new();
    audit_sla(&mut ledger, &a_report);
    assert!(
        ledger
            .iter()
            .any(|(s, r)| s == "run" && r.contains("budget expired")),
        "the ledger records the batch breach, got {ledger:?}"
    );

    // Run B: the item SLA (the per-item timeout) sweeps the item.
    let b_batch = Batch::from_items(vec![item("sla-w6-item", "overshoots its deadline")]).unwrap();
    let b_report = run_batch(
        &b_batch,
        &Oblivious {
            run_for: Duration::from_millis(150),
        },
        &RunConfig {
            item_timeout: Some(Duration::from_millis(50)),
            ..Default::default()
        },
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(b_report.results[0].state, JobState::Failed);
    assert_eq!(b_report.results[0].error.as_deref(), Some("timed out"));
    let mut ledger_b = Vec::new();
    audit_sla(&mut ledger_b, &b_report);
    assert!(
        ledger_b.iter().any(|(s, _)| s == "sla-w6-item"),
        "the ledger records the item breach, got {ledger_b:?}"
    );
    assert!(
        !b_report.cancelled && !b_report.budget_exhausted,
        "a per-item breach is not a run-wide cancellation"
    );

    // Run C: a healthy run raises nothing.
    let c_batch = Batch::from_items(vec![item("sla-w6-ok", "well inside every deadline")]).unwrap();
    let c_report = run_batch(
        &c_batch,
        &Recorder::new(Usage {
            input_tokens: 1,
            output_tokens: 1,
        }),
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    let mut ledger_c = Vec::new();
    audit_sla(&mut ledger_c, &c_report);
    assert!(
        ledger_c.is_empty(),
        "a healthy run must raise no alert, got {ledger_c:?}"
    );
    assert_eq!(c_report.results[0].state, JobState::Done);
}

// ---------------------------------------------------------------------------
// Task 555 — batch-6 fixtures replay without services.
// ---------------------------------------------------------------------------

#[test]
fn task_555_batch6_fixtures_replay_without_services() {
    // The wave-six fixture loads through the real API, by path and by dir.
    let fixture = wave6_fixtures_dir().join("batch6_jobs.jsonl");
    let batch = Batch::load(&fixture).expect("the wave-six fixture must parse");
    let ids: Vec<String> = batch.items().iter().map(|i| i.id.to_string()).collect();
    assert_eq!(
        ids,
        vec!["job-w6-01", "job-w6-02", "job-w6-03", "job-w6-04"]
    );
    let loaded_dir = Batch::load_dir(&wave6_fixtures_dir()).unwrap();
    assert_eq!(
        loaded_dir
            .items()
            .iter()
            .map(|i| i.id.to_string())
            .collect::<Vec<_>>(),
        ids,
        "load_dir over the wave-six fixtures dir merges exactly this fixture \
         (the commands doc is markdown, not batch input)"
    );

    // Record pass: a deterministic local executor (usage keyed by fixture
    // position, no services), then one checkpoint trajectory per item
    // through the real atomic writer.
    let usage_by_id: BTreeMap<String, Usage> = batch
        .items()
        .iter()
        .enumerate()
        .map(|(i, it)| {
            (
                it.id.to_string(),
                Usage {
                    input_tokens: 100 + i as u64,
                    output_tokens: 10 + i as u64,
                },
            )
        })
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
    assert_eq!(
        fs::read_dir(checkpoints.path()).unwrap().count(),
        batch.len(),
        "one checkpoint per item, no temporaries left behind"
    );

    // Replay pass, twice: the executor reads ONLY the checkpoint files —
    // no services, no network. Problems are recorded, never panicked on
    // inside a worker thread.
    let replay_once = || -> (RunReport, Vec<String>) {
        let problems: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let dir = checkpoints.path().to_path_buf();
        let problems_for_exec = problems.clone();
        let replaying = FnExecutor(move |item: &BatchItem, _cancel: &CancelToken| {
            let path = dir.join(format!("{}.traj.json", item.id));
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
        let report = run_batch(
            &batch,
            &replaying,
            &RunConfig::default(),
            &CancelToken::new(),
            &[],
            None,
        );
        let replay_problems = problems.lock().unwrap().clone();
        (report, replay_problems)
    };
    let (replay1, problems1) = replay_once();
    let (replay2, problems2) = replay_once();
    assert!(problems1.is_empty(), "replay problems: {problems1:?}");
    assert!(
        problems2.is_empty(),
        "second replay problems: {problems2:?}"
    );
    for report in [&replay1, &replay2] {
        assert!(report.results.iter().all(|r| r.state == JobState::Done));
        for (i, r) in report.results.iter().enumerate() {
            assert_eq!(
                r.usage,
                Some(Usage {
                    input_tokens: 100 + i as u64,
                    output_tokens: 10 + i as u64,
                }),
                "replay must reproduce the recorded usage for {}",
                r.id
            );
        }
        assert!(!report.cancelled && !report.budget_exhausted && report.fatal.is_none());
    }
    assert_eq!(
        replay1.results, replay2.results,
        "replaying twice is identical"
    );

    // The fixture's own commands doc pins the offline command set: plain
    // cargo test, no service env, no credential words.
    let doc =
        fs::read_to_string(wave6_fixtures_dir().join("batch6_commands.md")).expect("commands doc");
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
// Task 556 — the batch-6 decision table: the prose lives in the module
// docs above; this test pins it against this file's own source and then
// against live behavior, one row per task.
// ---------------------------------------------------------------------------

#[test]
fn task_556_batch6_decision_table_pinned() {
    // The table exists in this file's docs (non-vacuous), one prose row
    // per task.
    let source = this_source();
    let docs = source.split("\nuse ").next().unwrap_or("");
    for row in [
        "Task 551 — cron schedules are caller-side fire times: the caller's",
        "Task 552 — webhook deliveries are caller-side batch submissions: one",
        "Task 553 — manual approval gates are pause-then-resume over the",
        "Task 554 — deadlines are runner-enforced, alerts are caller-side:",
        "Task 555 — replay is local disk only: the wave-six fixture loads",
        "Task 556 — this table, pinned by `task_556_batch6_decision_table_pinned`.",
        "Task 557 — the batch crate stays decoupled from the gateway and ACP",
        "Task 558 — production batch source carries no placeholder, dummy or",
        "Task 559 — sources, tests and fixtures are scanned for secret-shaped",
        "Task 560 — the limits and residual risks below are the honest edges",
    ] {
        assert!(
            docs.contains(row),
            "decision table row missing from the docs: {row}"
        );
    }

    // The trigger and alert absence rows, live: the scans the table
    // commits to still come back clean.
    for needle in [
        concat!("cr", "on"),
        concat!("web", "hook"),
        concat!("appr", "oval"),
        concat!("al", "ert"),
    ] {
        for (path, code) in production_sources() {
            assert!(
                !code.contains(needle),
                "the decision-table snapshot rotted: {needle:?} appeared in {}",
                path.display()
            );
        }
    }

    // The runner row, live: FIFO input order over one plain call, no
    // trigger argument anywhere in the signature.
    let fifo = Batch::from_items(vec![item("t6-f1", "p"), item("t6-f2", "p")]).unwrap();
    let recorder = Recorder::new(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });
    let report = run_batch(
        &fifo,
        &recorder,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(
        recorder.executed(),
        vec!["t6-f1".to_string(), "t6-f2".to_string()]
    );
    assert!(report.results.iter().all(|r| r.state == JobState::Done));

    // The deadline row, live: budget and per-item timeout are the only
    // deadline knobs (the exhaustive literal), and neither is set by
    // default.
    let knobs = RunConfig {
        parallelism: 1,
        item_timeout: None,
        budget: None,
    };
    assert_eq!(knobs.item_timeout, None);
    assert_eq!(knobs.budget, None);
}

// ---------------------------------------------------------------------------
// Task 557 — verify no batch code imports the gateway server or ACP crates.
// ---------------------------------------------------------------------------

#[test]
fn task_557_no_gateway_or_acp_imports_in_batch_sources() {
    // Static scan of the batch crate: no source file may import the
    // workspace gateway server crate or the ACP crate, by crate path,
    // module path, or re-export, and the manifest must not depend on
    // either. The needles are assembled with concat! so this test file
    // never contains one verbatim.
    let mut files = Vec::new();
    rs_files_under(&crate_dir().join("src"), &mut files);
    for name in ["lib.rs", "runner.rs", "trajectories.rs"] {
        assert!(
            files.iter().any(|f| f.to_string_lossy().ends_with(name)),
            "scan guard: {name} must be present so the scan cannot pass vacuously"
        );
    }

    let needles = [
        concat!("hermes", "-gateway"),
        concat!("hermes", "_gateway"),
        concat!("gateway", "::"),
        concat!("use ", "gateway"),
        concat!("extern crate ", "gateway"),
        concat!("hermes", "-acp"),
        concat!("hermes", "_acp"),
        concat!("acp", "::"),
        concat!("use ", "acp"),
        concat!("extern crate ", "acp"),
    ];
    for file in &files {
        let text = fs::read_to_string(file).expect("readable source file");
        for (n, line) in text.lines().enumerate() {
            for needle in needles {
                assert!(
                    !line.contains(needle),
                    "server-crate import in batch source at {}:{}: {}",
                    file.display(),
                    n + 1,
                    line.trim()
                );
            }
        }
    }

    // Stronger direction pin: production batch code names no workspace
    // crate at all — the batch crate sits below the platform crates, and
    // every workspace edge would have to name itself with the hermes
    // prefix (the crate's own test module is behind the cfg(test) gate).
    for (path, code) in production_sources() {
        assert!(
            !code.contains("hermes"),
            "workspace-crate reference in production batch code at {}: the batch \
             crate must stay below the platform crates",
            path.display()
        );
    }

    let manifest = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("manifest");
    for banned in [concat!("hermes", "-gateway"), concat!("hermes", "-acp")] {
        assert!(
            !manifest.contains(banned),
            "the batch manifest must not depend on {banned}"
        );
    }
    let deps = toml_section(&manifest, "[dependencies]");
    assert!(
        deps.contains("serde"),
        "parse guard: the scanned section must be the real [dependencies] table"
    );
    assert!(
        !deps.contains("path "),
        "dependency direction: the batch crate has no path dependencies \
         (no workspace edges at all)"
    );

    // Reverse direction: neither server crate depends back on the batch
    // crate (no cycle, and the batch contract is not a server concern).
    let crate_root = crate_dir();
    let workspace = crate_root
        .parent()
        .expect("the crate lives under the workspace crates/ dir");
    for server in ["hermes-gateway", "hermes-acp"] {
        let manifest_path = workspace.join(server).join("Cargo.toml");
        let text = fs::read_to_string(&manifest_path)
            .unwrap_or_else(|e| panic!("readable manifest {}: {e}", manifest_path.display()));
        let batch_name = concat!("hermes", "-batch");
        assert!(
            !text.contains(batch_name),
            "dependency direction: {server} must not depend back on the batch crate"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 558 — no-marker audit for batch-6 code, with skip comments.
// ---------------------------------------------------------------------------

#[test]
fn task_558_no_marker_audit_of_batch6_sources() {
    // Audit of the batch-6 production source: no placeholder, dummy, or
    // deferred-work markers. Comment lines are dropped first, so prose
    // about the audit is not evidence. A marker is allowed only when its
    // line carries the audit's allow marker, which is the skip-comment
    // mechanism; today the audit expects none. Test doubles are a test
    // concern and live in test files only, so only src is audited here.
    let mut files = Vec::new();
    rs_files_under(&crate_dir().join("src"), &mut files);
    assert!(
        !files.is_empty(),
        "scan guard: the source directory must not be empty"
    );

    let markers = [
        concat!("mo", "ck"),
        concat!("stand", "-in"),
        concat!("stand", "in"),
        concat!("stu", "b"),
        concat!("du", "mmy"),
        concat!("to", "do!"),
        concat!("unimple", "mented!"),
    ];
    let skip = concat!("no-mo", "ck: allow");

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
        "exactly one executor impl is expected; update the audit when this surface changes"
    );
    assert!(
        impls[0] > gate,
        "the executor impl must sit behind the cfg(test) gate: no production doubles"
    );
}

// ---------------------------------------------------------------------------
// Task 559 — secret scan for batch-6 fixtures, with skip comments.
// ---------------------------------------------------------------------------

#[test]
fn task_559_secret_scan_over_batch6_fixtures_and_sources() {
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
        names.iter().any(|f| f.ends_with("wave6_batch.rs")),
        "scan guard: this file must be covered too; its needles are assembled so it is clean"
    );
    assert!(
        names.iter().any(|f| f.ends_with("batch6_jobs.jsonl")),
        "scan guard: the wave-six fixture must be covered"
    );
    assert!(
        names.iter().any(|f| f.ends_with("batch6_commands.md")),
        "scan guard: the wave-six commands doc must be covered"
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

    // The scanner is live on this file's own shapes: a runtime-assembled
    // synthetic is detected (positive control) while clean prose stays
    // clean (negative control); the assembled needle never appears in this
    // source, so the cross-file audit stays green.
    let planted = format!("{}{}", sk, "abcd1234abcd1234abcd");
    let control_line = format!("set the {planted} in the harness config");
    assert!(
        line_has_key_body(&control_line, sk, 16),
        "the scanner must detect the assembled synthetic shape"
    );
    let clean_line = "the wave-six fixtures carry prompts and ids only";
    assert!(
        !line_has_key_body(clean_line, sk, 16) && !line_has_key_body(clean_line, aws, 16),
        "the negative control must stay clean"
    );

    // Functional complement: every prompt in the wave-six fixture is
    // secret-clean by the same needles, so replaying it leaks nothing.
    let batch = Batch::load(&wave6_fixtures_dir().join("batch6_jobs.jsonl")).unwrap();
    for it in batch.items() {
        for (needle, min_body) in with_body {
            assert!(
                !line_has_key_body(&it.prompt, needle, min_body),
                "the wave-six fixture prompt must be secret-clean: {}",
                it.id
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Task 560 — batch-6 limits and residual risks: the prose lives in the
// module docs above; this test pins it against the constants and the
// named gaps.
// ---------------------------------------------------------------------------

#[test]
fn task_560_documented_limits_are_pinned() {
    let source = this_source();
    let docs = source.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 560)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 560)"),
        "docs must carry the residual-risks section"
    );

    // Documented limits are the pinned ones (each anchor names a decision
    // an active test above really pins).
    for anchor in [
        "the schedule lives entirely in the caller",
        "delivery semantics are caller-side end to end",
        "`resume_completed` marks ids",
        "the runner's only deadline knobs are the run budget and",
        "post-run derivations from `RunReport`",
        "replay is the reader path only",
        "no per-item cap exists",
    ] {
        assert!(docs.contains(anchor), "limits text missing: {anchor}");
    }

    // Documented constants match what the tests use.
    assert_eq!(
        MAX_ITEMS, 10_000,
        "the documented batch cap is the crate's cap"
    );
    assert_eq!(
        TRAJECTORY_FORMAT_VERSION, 1,
        "the checkpoint format the replay trusts"
    );
    assert_eq!(
        MAX_TRAJECTORY_BYTES,
        2 * 1024 * 1024,
        "the documented per-checkpoint cap"
    );
    let defaults = RunConfig::default();
    assert_eq!(defaults.parallelism, 1);
    assert_eq!(defaults.item_timeout, None);
    assert_eq!(defaults.budget, None);

    // The documented trigger and alert absences, re-checked live: the four
    // scans the gap ledger commits to still come back clean.
    for needle in [
        concat!("cr", "on"),
        concat!("web", "hook"),
        concat!("appr", "oval"),
        concat!("al", "ert"),
    ] {
        for (path, code) in production_sources() {
            assert!(
                !code.contains(needle),
                "documented absence rotted: {needle:?} appeared in {}",
                path.display()
            );
        }
    }

    // The documented deadline knobs exist and take the documented shapes,
    // and the documented batch-level cap is typed.
    let knobs = RunConfig {
        parallelism: 2,
        item_timeout: Some(Duration::from_millis(50)),
        budget: Some(Duration::from_millis(100)),
    };
    assert_eq!(knobs.parallelism, 2);
    assert_eq!(knobs.item_timeout, Some(Duration::from_millis(50)));
    assert_eq!(knobs.budget, Some(Duration::from_millis(100)));
    let over: Vec<BatchItem> = (0..=MAX_ITEMS)
        .map(|i| item(&format!("cap-w6-{i}"), "p"))
        .collect();
    assert!(matches!(
        Batch::from_items(over),
        Err(BatchError::TooManyItems { .. })
    ));
}
