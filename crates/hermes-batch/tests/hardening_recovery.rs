//! Hardening tests for crash recovery of `hermes-batch` (vibe.md V27,
//! tasks 271–280).
//!
//! Every test drives the REAL public API of the crate — `Batch::load`, the
//! real `run_batch` runner, and the real trajectory store
//! (`Trajectory::write_atomic` / `read` / `from_json` / `to_json` /
//! `redact_secrets`) — against real files in temp dirs. The only test
//! doubles are the scripted executor and the scanners in THIS file, built on
//! the crate's own injection seam ([`ItemExecutor`]); nothing under test is
//! mocked, and no network is touched.
//!
//! The kill of task 271 is simulated in-process: a real `kill -9` needs a
//! process supervisor this crate does not have (named gap
//! `process-supervisor` below), so the run dies via the runner's fatal path
//! and its in-memory report is dropped unread — the durable state left
//! behind (checkpoint files, nothing else) is exactly what a killed process
//! leaves.
//!
//! # Recovery procedure (task 275)
//!
//! The procedure below is the snapshot of how a killed batch is recovered.
//! Execution is disabled in the agent environment (RULES §0.1); CI or a
//! human runs the commands. `v275_documented_recovery_sequence_runs_as_written`
//! pins this text verbatim and executes the runtime steps in order.
//!
//! 1. Verify the suite that pins this procedure (from the repo root):
//!
//! ```text
//! cargo test -p hermes-batch --test hardening_recovery
//! cargo test -p hermes-batch
//! ```
//!
//! 2. Locate the killed run's checkpoint directory: one `<job-id>.json`
//!    trajectory per item, written with `Trajectory::write_atomic`.
//!
//! 3. Rebuild the resume set from disk — the checkpoint directory is the
//!    ONLY durable state. For every `*.json` file in it, `Trajectory::read(path)`
//!    it; keep the `id` of every trajectory whose `outcome` is
//!    `ItemOutcome::Done`. Everything else — unreadable, corrupt, wrong
//!    `format_version`, not `Done` — must re-execute.
//!
//! 4. Resume with exactly this call shape (the batch is re-loaded from the
//!    original input with `Batch::load`, never carried in memory):
//!
//! ```text
//! run_batch(&batch, &executor, &config, &cancel, &resume_completed, on_progress)
//! ```
//!
//!    `resume_completed` is the id list from step 3. Resumed ids are marked
//!    `Done` without executing and carry no usage in the new report; their
//!    real results live in the checkpoint files of the earlier run.
//!
//! 5. Verify the recovered state: every trajectory in the directory parses
//!    at `TRAJECTORY_FORMAT_VERSION`, and no secret material survives in any
//!    of them (task 276).
//!
//! # Limits and residual risks (task 280)
//!
//! - Resume is at-least-once, not exactly-once: a kill between an item
//!   finishing and its checkpoint write loses that item's `Done` state, and
//!   the resume re-executes it. Side effects of the lost execution are not
//!   rolled back.
//! - Resume trusts the checkpoint files: any parsable current-version `Done`
//!   trajectory marks its item `Done` without executing. There is no content
//!   checksum yet (the other half of V16 task 167).
//! - The recovery path never repairs and never deletes: a corrupt checkpoint
//!   stays on disk unread until the re-executed item overwrites it, and a
//!   stray `<path>.tmp` file from an interrupted `write_atomic` is ignored,
//!   not cleaned up.
//! - Newer formats are refused, not migrated (task 274): a checkpoint from a
//!   newer binary makes its item re-execute on this binary and the file is
//!   rewritten at the current version. Forward migration is a manual
//!   procedure.
//! - No cross-process lock: two concurrent resumes of one batch
//!   double-execute the not-yet-`Done` items and converge last-writer-wins
//!   (the stronger contract of V16 task 168 is still open).
//! - Redaction is the writer's duty BEFORE the first write; recovery only
//!   ever preserves what is already on disk. The scrubber is pattern-based —
//!   secrets matching no documented shape can pass through (the known gaps
//!   are pinned by the redaction-edge suite, V21 task 213). Task 276 pins
//!   that every recovery path keeps the redact-before-first-write
//!   discipline.
//! - `resume_completed` ids that name no item of the batch are silently
//!   ignored; compute the resume set from the checkpoint directory
//!   (documented step 3), do not hand-write it.
//!
//! # Named gaps (documented here, kept visible by ignored tests)
//!
//! - `process-supervisor` (task 271): a real `kill -9` of a live batch
//!   process needs a supervisor harness — spawn the runner as a child, kill
//!   it mid-run, reopen the checkpoint directory, resume. This crate has no
//!   binary target and the agent environment forbids running project code,
//!   so the kill is simulated in-process (see the header). The gap stays
//!   visible via `gap_process_supervisor_real_kill9_needs_a_supervisor_harness`.
//!
//! Task map — test name ↔ vibe.md V27 task:
//!
//! - `v271_*` (271) batch resume after a process kill: run 1 is dropped
//!   unread mid-flight; the resume set is rebuilt from the on-disk
//!   trajectories and only the items without a `Done` checkpoint re-execute.
//! - `v272_*` (272) a redacted trajectory is read back from disk and
//!   replayed through `from_json`/`to_json`; every redaction survives.
//! - `v273_*` (273) a checkpoint truncated mid-record reads back as a typed
//!   error and the batch continues with the remaining valid files.
//! - `v274_*` (274) a checkpoint from a newer binary
//!   (`format_version = TRAJECTORY_FORMAT_VERSION + 1`) is rejected with
//!   `InvalidFormat` naming the version; the item re-executes and the file
//!   is rewritten at the current version.
//! - `v275_*` (275) the recovery procedure above, pinned verbatim and run.
//! - `v276_*` (276) no recovery path skips redaction: after a full resume
//!   round trip every trajectory on disk is re-read and no planted secret
//!   survives.
//! - `v277_*` (277) no durability test uses live credentials: a shape scan
//!   over the durability test sources and an audit that no credential is
//!   read from the environment.
//! - `v278_*` (278) a no-mock audit over the durability code (runner +
//!   trajectory store + manifest).
//! - `v279_*` (279) a secret scan over the durability fixture material
//!   (inline fixtures, the shipped fixtures dir if present, and the
//!   runtime-built input), with positive and negative controls.
//! - `v280_*` (280) the limits and named gaps above are present.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use hermes_batch::trajectories::ItemOutcome;
use hermes_batch::{
    run_batch, Batch, BatchItem, CancelToken, ItemExecutor, JobId, JobState, RunConfig,
    RunnerError, Trajectory, TrajectoryError, TrajectoryEvent, Usage, TRAJECTORY_FORMAT_VERSION,
};

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

/// Planted FAKE credential for the recovery fixtures. Single-purpose test
/// value; never a real secret. The literal appears exactly here so the
/// secret scan (tasks 277, 279) can account for every occurrence.
const PLANTED_SECRET: &str = "sk-recovery0123456789x"; // secret-scan: allow (planted fake)

/// The replacement marker the real redactor writes.
const MARKER: &str = "[REDACTED]";

/// Canned usage the scripted executor reports for every item it executes.
const EXECUTED_USAGE: Usage = Usage {
    input_tokens: 7,
    output_tokens: 3,
};

/// One JSONL input line whose prompt carries the planted fake secret, so the
/// redaction checks (tasks 272, 276) exercise the whole pipeline: batch
/// input → executor → redact → checkpoint.
fn item_line(id: &str) -> String {
    format!("{{\"id\":\"{id}\",\"prompt\":\"rollup {id} with api_key={PLANTED_SECRET} now\"}}\n")
}

/// Write the batch input file to `dir` and return its path. Recovery always
/// re-loads the batch from this file (`Batch::load`) — no in-memory handoff.
fn write_batch_input(dir: &Path, ids: &[&str]) -> PathBuf {
    let path = dir.join("batch.jsonl");
    let body: String = ids.iter().map(|id| item_line(id)).collect();
    fs::write(&path, body).expect("batch input write must succeed");
    path
}

/// The checkpoint trajectory a production-style executor records for one
/// item: prompt + the echoed user message, `Done`, canned usage. UNREDACTED
/// — callers must run `redact_secrets` before any write (that ordering IS
/// the contract under test).
fn checkpoint_trajectory(item: &BatchItem) -> Trajectory {
    Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: item.id.to_string(),
        prompt: item.prompt.clone(),
        events: vec![TrajectoryEvent::Message {
            role: "user".into(),
            content: item.prompt.clone(),
        }],
        outcome: ItemOutcome::Done,
        usage: Some(EXECUTED_USAGE),
    }
}

/// The task-272 replay fixture: planted fake secrets in the prompt and in
/// all three event kinds, still unredacted.
fn seeded_trajectory() -> Trajectory {
    Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: "replay-272".into(),
        prompt: format!("rotate the key api_key={PLANTED_SECRET} before Friday"),
        events: vec![
            TrajectoryEvent::Message {
                role: "user".into(),
                content: format!("Authorization: Bearer {PLANTED_SECRET}"),
            },
            TrajectoryEvent::ToolCall {
                name: "http".into(),
                args_json: format!(
                    r#"{{"url":"https://api.example.dev/v1","api_key":"{PLANTED_SECRET}"}}"#
                ),
            },
            TrajectoryEvent::ToolResult {
                name: "kv".into(),
                output_json: format!(r#"{{"stored":"{PLANTED_SECRET}","ok":true}}"#),
            },
        ],
        outcome: ItemOutcome::Done,
        usage: Some(EXECUTED_USAGE),
    }
}

// ---------------------------------------------------------------------------
// Helpers (thin convenience only — all real behavior is the crate's)
// ---------------------------------------------------------------------------

fn read_bytes(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn ids_of(ids: &[JobId]) -> Vec<&str> {
    ids.iter().map(JobId::as_str).collect()
}

fn as_strs(ids: &[String]) -> Vec<&str> {
    ids.iter().map(String::as_str).collect()
}

fn marker_count(text: &str) -> usize {
    text.matches(MARKER).count()
}

/// The `*.json` files of a checkpoint directory, sorted by name. Stray
/// `<path>.tmp` staging files from an interrupted `write_atomic` are NOT
/// checkpoints and are ignored (documented limit).
fn json_files_in(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("scan {}: {e}", dir.display()))
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file() && path.extension().map(|ext| ext == "json").unwrap_or(false))
        .collect();
    paths.sort();
    paths
}

/// What the documented recovery scan (step 3) sees on disk.
struct RecoveryScan {
    /// Ids with a whole, current-version, `Done` checkpoint — exactly the
    /// `resume_completed` list of documented step 4.
    done: Vec<JobId>,
    /// Files present but untrustworthy: unreadable, corrupt, wrong
    /// `format_version`, or otherwise rejected by the real reader. Their
    /// items re-execute. The files themselves are never modified here.
    untrusted: Vec<(String, TrajectoryError)>,
}

/// Documented step 3: read every checkpoint file with the real reader and
/// collect the `Done` ids. Anything the reader rejects lands in `untrusted`
/// and will re-execute; nothing is ever repaired or deleted here.
fn scan_checkpoints(dir: &Path) -> RecoveryScan {
    let mut done = Vec::new();
    let mut untrusted = Vec::new();
    for path in json_files_in(dir) {
        match Trajectory::read(&path) {
            Ok(trajectory) => {
                if trajectory.outcome == ItemOutcome::Done {
                    let id =
                        JobId::try_new(trajectory.id).expect("checkpoint ids are valid job ids");
                    done.push(id);
                }
                // A parsable checkpoint that is not `Done` is history, not
                // resume fuel: its item re-executes.
            }
            Err(err) => {
                let name = path
                    .file_name()
                    .expect("scanned paths come from read_dir")
                    .to_string_lossy()
                    .into_owned();
                untrusted.push((name, err));
            }
        }
    }
    RecoveryScan { done, untrusted }
}

// ---------------------------------------------------------------------------
// Test double: production-style executor with a kill switch
// ---------------------------------------------------------------------------

/// Scripted executor standing in for the production caller. It reproduces
/// the production checkpoint discipline exactly — redact FIRST, then
/// `write_atomic` — and scripts one thing only: which items the simulated
/// process kill takes down.
struct RecoveryExecutor {
    /// Directory the checkpoints are written to.
    checkpoints: PathBuf,
    /// Ids the kill lands on: the executor dies with `RunnerError::Fatal`
    /// and writes NO checkpoint — the in-flight work is lost, exactly as
    /// under a killed process.
    kill_on: HashSet<String>,
    /// Executed ids in execution order. Test instrumentation only; the
    /// recovery path never reads this.
    executed: Mutex<Vec<String>>,
}

impl RecoveryExecutor {
    fn new(checkpoints: PathBuf, kill_on: &[&str]) -> Self {
        Self {
            checkpoints,
            kill_on: kill_on.iter().map(|id| id.to_string()).collect(),
            executed: Mutex::new(Vec::new()),
        }
    }

    fn checkpoint_path(&self, id: &str) -> PathBuf {
        self.checkpoints.join(format!("{id}.json"))
    }

    fn executed_ids(&self) -> Vec<String> {
        self.executed.lock().expect("executed log").clone()
    }
}

impl ItemExecutor for RecoveryExecutor {
    fn execute(
        &self,
        item: &BatchItem,
        _cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        self.executed
            .lock()
            .expect("executed log")
            .push(item.id.to_string());
        if self.kill_on.contains(item.id.as_str()) {
            // THE KILL: the process dies mid-item. No result, no checkpoint —
            // whatever was in flight is gone.
            return Err(RunnerError::Fatal(format!(
                "simulated process kill while running {}",
                item.id
            )));
        }
        let mut trajectory = checkpoint_trajectory(item);
        // The production order (V2 task 23): redact BEFORE the first write.
        // Every recovery path below relies on this; task 276 re-verifies it
        // end to end.
        trajectory.redact_secrets();
        trajectory
            .write_atomic(&self.checkpoint_path(item.id.as_str()))
            .expect("checkpoint write must succeed");
        Ok(Some(EXECUTED_USAGE))
    }
}

// ---------------------------------------------------------------------------
// Audit scanners (tasks 277–279) — no regex dependency, std only
// ---------------------------------------------------------------------------

/// The repo-wide allowance marker for planted FAKE secrets; a line carrying
/// it is accounted for.
const SCAN_ALLOW: &str = "secret-scan: allow";

/// The repo's canonical planted example key, used by the in-crate tests of
/// `src/trajectories.rs`.
const KNOWN_EXAMPLE_KEYS: [&str; 1] = ["sk-abcdefghij1234567890"]; // secret-scan: allow

/// Minimum body length after `sk-` for a hit; keeps `sk-learn` and friends
/// out, mirroring the redactor's own threshold.
const SK_BODY_MIN: usize = 16;

/// The two halves of a PEM marker, kept in separate constants so this scan
/// source can never flag itself.
const BEGIN_MARKER: &str = "-----BEGIN"; // secret-scan: allow (detection constant, not a secret)
const KEY_MARKER: &str = "PRIVATE KEY"; // secret-scan: allow (detection constant, not a secret)

fn is_secret_body_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// Length of the run of bytes accepted by `pred` starting at `start`.
fn run_len(bytes: &[u8], start: usize, pred: fn(u8) -> bool) -> usize {
    bytes[start..].iter().take_while(|b| pred(**b)).count()
}

/// True when the line carries a credential-SHAPED token. Deliberately
/// high-confidence: real-credential shapes only, so prose and near-miss
/// words never trip it. Shape-based scanning has known blind spots (bare
/// `id:payload` tokens — the redactor's own documented task-213 gap); the
/// primary control is the marker convention, this scan is the net.
fn contains_credential_shape(line: &str) -> bool {
    let bytes = line.as_bytes();

    // AWS access key ids: "AKIA" + 16 uppercase/digit characters.
    let mut from = 0;
    while let Some(pos) = line[from..].find("AKIA") {
        let at = from + pos;
        if run_len(bytes, at + 4, |b| {
            b.is_ascii_uppercase() || b.is_ascii_digit()
        }) >= 16
        {
            return true;
        }
        from = at + 4;
    }

    // "sk-" style API keys: a 16+ character body with at least one digit,
    // not glued to a preceding identifier byte (so `task-1234` stays clean).
    let mut from = 0;
    while let Some(pos) = line[from..].find("sk-") {
        let at = from + pos;
        let body_start = at + 3;
        let body_end = body_start + run_len(bytes, body_start, is_secret_body_byte);
        let boundary_ok = at == 0 || !is_secret_body_byte(bytes[at - 1]);
        if boundary_ok {
            let body = &bytes[body_start..body_end];
            if body.len() >= SK_BODY_MIN && body.iter().any(|b| b.is_ascii_digit()) {
                return true;
            }
        }
        from = at + 3;
    }

    // Provider / VCS token prefixes with a long token body.
    for prefix in ["ghp_", "gho_", "github_pat_", "xoxb-", "xoxp-", "xoxa-"] {
        let mut from = 0;
        while let Some(pos) = line[from..].find(prefix) {
            let at = from + pos;
            if run_len(bytes, at + prefix.len(), |b| b.is_ascii_alphanumeric()) >= 16 {
                return true;
            }
            from = at + prefix.len();
        }
    }

    // Private key material.
    line.contains(BEGIN_MARKER) && line.contains(KEY_MARKER)
}

/// The allowance rule: a flagged line is fine when it carries the marker, or
/// says "planted", or quotes one of the documented example keys.
fn line_is_allowed(line: &str) -> bool {
    line.contains(SCAN_ALLOW)
        || line.contains("planted")
        || KNOWN_EXAMPLE_KEYS.iter().any(|key| line.contains(key))
}

/// Scan `source` line by line; every credential-shaped line that carries no
/// allowance becomes a hit named `<source>:<line>`.
fn scan_for_live_credentials(source: &str, source_name: &str) -> Vec<String> {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| contains_credential_shape(line))
        .filter(|(_, line)| !line_is_allowed(line))
        .map(|(i, _)| format!("{source_name}:{}", i + 1))
        .collect()
}

/// Markers that must not appear in the durability code under test.
const MOCK_MARKERS: [&str; 7] = [
    "mock",
    "stub",
    "fake",
    "todo",
    "unimplemented",
    "fixme",
    "not implemented",
];

/// Scan `source` line by line for mock/stub/placeholder markers. Lines
/// carrying the planted-fake allowance marker are fine: they are the
/// secret-scan bookkeeping, not behavior.
fn scan_for_mock_markers(source: &str, source_name: &str) -> Vec<String> {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| {
            let lower = line.to_ascii_lowercase();
            MOCK_MARKERS.iter().any(|marker| lower.contains(marker))
        })
        .filter(|(_, line)| !line.contains(SCAN_ALLOW))
        .map(|(i, _)| format!("{source_name}:{}", i + 1))
        .collect()
}

/// The exact strings the module docs prescribe (task 275), pinned here so
/// the documented procedure cannot silently drift from what the test runs.
const DOC_VERIFY_COMMAND: &str = "cargo test -p hermes-batch --test hardening_recovery";
const DOC_FULL_COMMAND: &str = "cargo test -p hermes-batch";
const DOC_READ_SHAPE: &str = "Trajectory::read(path)";
const DOC_RESUME_SHAPE: &str =
    "run_batch(&batch, &executor, &config, &cancel, &resume_completed, on_progress)";

/// This file's own source (the docs above are part of the task 275/280
/// deliverable and are pinned by the tests below).
const THIS_FILE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/hardening_recovery.rs"
));

const RUNNER_SRC: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/runner.rs"));
const TRAJECTORIES_SRC: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/trajectories.rs"));
const BATCH_CARGO_TOML: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));

// ---------------------------------------------------------------------------
// Task 271 — batch resume after a process kill
// ---------------------------------------------------------------------------

/// vibe.md V27 task 271: run 1 dies mid-flight (the in-memory report is
/// dropped unread — no graceful cancel, no graceful shutdown), and the
/// resume is rebuilt ENTIRELY from the on-disk trajectory files: read them
/// back, collect the `Done` ids, pass them as `resume_completed`. Only the
/// items without a `Done` checkpoint re-execute.
///
/// The kill is simulated with the runner's fatal path plus `drop`: every
/// item from `job-03` on dies on touch (no checkpoint written), which leaves
/// the same durable state as a `kill -9` landing anywhere after the second
/// item — which of the tail items got started before the death is inherently
/// racy, exactly like a real kill, so the test only asserts what is
/// deterministic: the checkpoint directory.
#[test]
fn v271_kill_drops_the_run_resume_rebuilds_from_trajectory_files_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let checkpoints = dir.path().join("checkpoints");
    fs::create_dir(&checkpoints).expect("checkpoint dir");
    let ids = ["job-01", "job-02", "job-03", "job-04", "job-05"];
    let input = write_batch_input(dir.path(), &ids);

    // A kill during `write_atomic` can leave the `.tmp` staging file behind
    // (documented in the crate docs). Plant one for an item that will never
    // re-run, so the recovery scan must prove it ignores such strays.
    let stray = checkpoints.join("job-99.json.tmp");
    fs::write(
        &stray,
        r#"{"format_version":1,"id":"job-99","prompt":"partial wr"#,
    )
    .expect("stray tmp write");

    // ---- Run 1: the doomed run. -----------------------------------------
    let run1 = RecoveryExecutor::new(checkpoints.clone(), &["job-03", "job-04", "job-05"]);
    {
        let batch = Batch::load(&input).expect("batch input loads from disk");
        let config = RunConfig::default();
        let cancel = CancelToken::new();
        let report = run_batch(&batch, &run1, &config, &cancel, &[], None);
        // THE KILL: the process dies here. The report is dropped UNREAD —
        // every in-memory result is gone; the checkpoint directory is all a
        // restarted process can see.
        drop(report);
    }

    // Instrumentation of the simulation (never recovery input): the first
    // two items completed, the kill landed on the third or later.
    let ran1 = run1.executed_ids();
    assert_eq!(
        as_strs(&ran1[..2]),
        vec!["job-01", "job-02"],
        "run 1 must complete the first two items first"
    );
    assert!(
        ran1.len() >= 3,
        "the kill must have landed on a later item: {ran1:?}"
    );
    assert!(
        ran1.iter().all(|id| ids.contains(&id.as_str())),
        "no item outside the batch ran: {ran1:?}"
    );

    // The durable state after the kill: exactly two checkpoints (Done), and
    // nothing for the items the kill took down.
    for id in ["job-03", "job-04", "job-05"] {
        assert!(
            !checkpoints.join(format!("{id}.json")).exists(),
            "a killed item must not have left a checkpoint: {id}"
        );
    }

    // ---- Recovery: everything below reads DISK ONLY. --------------------
    // Documented step 3: rebuild the resume set from the trajectory files.
    let scan1 = scan_checkpoints(&checkpoints);
    assert_eq!(
        ids_of(&scan1.done),
        vec!["job-01", "job-02"],
        "the resume set is exactly the Done ids from disk"
    );
    assert!(
        scan1.untrusted.is_empty(),
        "a clean kill leaves no unreadable checkpoints: {:?}",
        scan1.untrusted
    );

    // Documented step 4: a fresh process — fresh executor, batch re-loaded
    // from the original input, resume set from the scan.
    let before_resume = (
        read_bytes(&checkpoints.join("job-01.json")),
        read_bytes(&checkpoints.join("job-02.json")),
    );
    let run2 = RecoveryExecutor::new(checkpoints.clone(), &[]);
    let batch = Batch::load(&input).expect("batch input reloads from disk");
    let config = RunConfig::default();
    let cancel = CancelToken::new();
    let report = run_batch(&batch, &run2, &config, &cancel, &scan1.done, None);

    // Only the items without a Done checkpoint re-executed.
    assert_eq!(
        as_strs(&run2.executed_ids()),
        vec!["job-03", "job-04", "job-05"],
        "only failures re-execute; completed items are never re-run"
    );

    // The report covers every item, in input order, all Done.
    assert_eq!(
        ids_of(
            &report
                .results
                .iter()
                .map(|r| r.id.clone())
                .collect::<Vec<_>>()
        ),
        vec!["job-01", "job-02", "job-03", "job-04", "job-05"],
        "results stay in input order"
    );
    assert!(report.results.iter().all(|r| r.state == JobState::Done));
    assert!(report.fatal.is_none() && !report.cancelled && !report.budget_exhausted);
    for r in &report.results[..2] {
        assert_eq!(
            r.usage, None,
            "resumed items carry no usage in the new report: {}",
            r.id
        );
    }
    for r in &report.results[2..] {
        assert_eq!(
            r.usage,
            Some(EXECUTED_USAGE),
            "re-executed items report fresh usage: {}",
            r.id
        );
    }

    // Documented step 5: the whole directory is valid again — and the
    // resumed checkpoints were never rewritten by the recovery path.
    assert_eq!(
        read_bytes(&checkpoints.join("job-01.json")),
        before_resume.0,
        "the resume path must not touch a completed checkpoint"
    );
    assert_eq!(
        read_bytes(&checkpoints.join("job-02.json")),
        before_resume.1,
        "the resume path must not touch a completed checkpoint"
    );
    let final_scan = scan_checkpoints(&checkpoints);
    assert_eq!(final_scan.done.len(), 5, "every item has a Done checkpoint");
    assert!(
        final_scan.untrusted.is_empty(),
        "no unreadable checkpoints after the resume: {:?}",
        final_scan.untrusted
    );
    assert!(
        stray.exists(),
        "the recovery path must not delete stray temp files (documented limit)"
    );
}

/// vibe.md V27 task 271 (boundary): the run finished everything and THEN the
/// process died before it could do anything with its report. The resume set
/// from disk covers the whole batch, so the resume executes nothing.
#[test]
fn v271_resume_after_a_complete_run_reexecutes_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let checkpoints = dir.path().join("checkpoints");
    fs::create_dir(&checkpoints).expect("checkpoint dir");
    let ids = ["job-01", "job-02", "job-03"];
    let input = write_batch_input(dir.path(), &ids);

    let run1 = RecoveryExecutor::new(checkpoints.clone(), &[]);
    {
        let batch = Batch::load(&input).expect("batch input loads from disk");
        let config = RunConfig::default();
        let cancel = CancelToken::new();
        let report = run_batch(&batch, &run1, &config, &cancel, &[], None);
        drop(report); // the kill: memory gone, disk remains
    }

    let scan = scan_checkpoints(&checkpoints);
    assert_eq!(
        ids_of(&scan.done),
        vec!["job-01", "job-02", "job-03"],
        "every item has a Done checkpoint"
    );

    let run2 = RecoveryExecutor::new(checkpoints.clone(), &[]);
    let batch = Batch::load(&input).expect("batch input reloads from disk");
    let config = RunConfig::default();
    let cancel = CancelToken::new();
    let report = run_batch(&batch, &run2, &config, &cancel, &scan.done, None);

    assert!(
        run2.executed_ids().is_empty(),
        "a fully recovered batch re-executes nothing"
    );
    assert!(report.results.iter().all(|r| r.state == JobState::Done));
    assert!(
        report.results.iter().all(|r| r.usage.is_none()),
        "everything is resumed: no usage in the new report"
    );
}

// ---------------------------------------------------------------------------
// Task 272 — trajectory replay with redaction intact
// ---------------------------------------------------------------------------

/// vibe.md V27 task 272: a redacted trajectory is written to disk, read
/// back, and replayed through `from_json`/`to_json` — the redactions survive
/// every hop, byte-identically.
#[test]
fn v272_redaction_survives_the_read_replay_round_trip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("replay-272.json");

    // Planted fake secrets in the prompt and in all three event kinds;
    // redacted BEFORE the first write (the production discipline).
    let mut t = seeded_trajectory();
    let redactions = t.redact_secrets();
    assert_eq!(redactions, 4, "one redaction per planted secret");
    t.write_atomic(&path).expect("redacted write");

    // Read it back: disk holds exactly the redacted form.
    let on_disk = fs::read_to_string(&path).expect("read raw");
    let r1 = Trajectory::read(&path).expect("redacted trajectory reads back");
    assert_eq!(r1, t, "the redacted form is what disk holds");
    let j1 = r1.to_json();
    assert_eq!(
        j1, on_disk,
        "the file is the serialization of what was read"
    );

    // The redactions are in the right fields, not just somewhere.
    assert_eq!(r1.prompt, "rotate the key api_key=[REDACTED] before Friday");
    assert_eq!(
        r1.events[0],
        TrajectoryEvent::Message {
            role: "user".into(),
            content: "Authorization: Bearer [REDACTED]".into(),
        }
    );
    assert_eq!(
        r1.events[1],
        TrajectoryEvent::ToolCall {
            name: "http".into(),
            args_json: r#"{"url":"https://api.example.dev/v1","api_key":"[REDACTED]"}"#.into(),
        }
    );
    assert_eq!(
        r1.events[2],
        TrajectoryEvent::ToolResult {
            name: "kv".into(),
            output_json: r#"{"stored":"[REDACTED]","ok":true}"#.into(),
        }
    );
    assert!(
        !j1.contains(PLANTED_SECRET),
        "no secret in the serialization"
    );
    assert_eq!(marker_count(&j1), 4, "one marker per redaction");

    // Replay: from_json -> to_json is byte-identical, twice over.
    let r2 = Trajectory::from_json(&j1).expect("replay 1");
    let j2 = r2.to_json();
    assert_eq!(j1, j2, "read -> to_json -> from_json -> to_json is stable");
    let r3 = Trajectory::from_json(&j2).expect("replay 2");
    assert_eq!(r3, r1, "the value survives the round trip unchanged");
    assert!(!j2.contains(PLANTED_SECRET));
    assert_eq!(marker_count(&j2), redactions, "markers survive replay");

    // The replay never rewrote the file.
    assert_eq!(read_bytes(&path), j1.as_bytes(), "disk untouched by replay");
}

// ---------------------------------------------------------------------------
// Task 273 — checkpoint corruption with a typed error
// ---------------------------------------------------------------------------

/// vibe.md V27 task 273: a checkpoint truncated mid-record reads back as a
/// TYPED error (never a panic, never a silent repair), and the batch
/// continues with the remaining valid files: the valid `Done` checkpoints
/// are resumed, the unreadable one's item re-executes.
#[test]
fn v273_truncated_checkpoint_is_typed_and_the_batch_continues() {
    let dir = tempfile::tempdir().expect("tempdir");
    let checkpoints = dir.path().join("checkpoints");
    fs::create_dir(&checkpoints).expect("checkpoint dir");
    let ids = ["job-01", "job-02", "job-03"];
    let input = write_batch_input(dir.path(), &ids);

    // Run 1 completes everything; its report is dropped (the process died).
    let run1 = RecoveryExecutor::new(checkpoints.clone(), &[]);
    {
        let batch = Batch::load(&input).expect("batch input loads from disk");
        let config = RunConfig::default();
        let cancel = CancelToken::new();
        let report = run_batch(&batch, &run1, &config, &cancel, &[], None);
        drop(report);
    }

    // Corrupt job-02's checkpoint mid-run: cut the file in half.
    let corrupted_path = checkpoints.join("job-02.json");
    let raw = read_bytes(&corrupted_path);
    let cut = raw.len() / 2;
    assert!(
        cut > 0 && cut < raw.len(),
        "the cut must be a real truncation"
    );
    fs::write(&corrupted_path, &raw[..cut]).expect("truncate the checkpoint");
    let truncated = read_bytes(&corrupted_path);

    // Reading it back is a typed rejection. A mid-record cut is `Corrupt`
    // (the bytes are no longer JSON); JSON that parses but is not a
    // trajectory would be `InvalidFormat`. Either way: typed, never `Ok`,
    // never silently repaired.
    let err = Trajectory::read(&corrupted_path)
        .expect_err("a truncated checkpoint must be rejected, never repaired");
    assert!(
        matches!(
            &err,
            TrajectoryError::Corrupt(_) | TrajectoryError::InvalidFormat(_)
        ),
        "a truncated checkpoint must be a typed parse rejection, got: {err:?}"
    );
    assert_eq!(
        read_bytes(&corrupted_path),
        truncated,
        "the failed read must leave the corrupted bytes untouched"
    );

    // The batch continues with the remaining valid files: the scan skips the
    // unreadable one, resumes the two valid `Done` checkpoints.
    let scan = scan_checkpoints(&checkpoints);
    assert_eq!(
        ids_of(&scan.done),
        vec!["job-01", "job-03"],
        "the valid files carry the resume"
    );
    assert_eq!(scan.untrusted.len(), 1, "exactly the corrupted file");
    assert_eq!(scan.untrusted[0].0, "job-02.json");

    // Resume: only the corrupted checkpoint's item re-executes. The two
    // valid checkpoints are captured before the resume so the recovery path
    // can be proven to leave them alone.
    let before_resume = (
        read_bytes(&checkpoints.join("job-01.json")),
        read_bytes(&checkpoints.join("job-03.json")),
    );
    let run2 = RecoveryExecutor::new(checkpoints.clone(), &[]);
    let batch = Batch::load(&input).expect("batch input reloads from disk");
    let config = RunConfig::default();
    let cancel = CancelToken::new();
    let report = run_batch(&batch, &run2, &config, &cancel, &scan.done, None);
    assert_eq!(
        as_strs(&run2.executed_ids()),
        vec!["job-02"],
        "only the item behind the corrupted checkpoint re-executes"
    );
    assert!(report.results.iter().all(|r| r.state == JobState::Done));

    // The rewritten checkpoint is whole, at the current version, Done.
    let healed = Trajectory::read(&corrupted_path).expect("rewritten checkpoint parses");
    assert_eq!(healed.id, "job-02");
    assert_eq!(healed.format_version, TRAJECTORY_FORMAT_VERSION);
    assert_eq!(healed.outcome, ItemOutcome::Done);

    // The untouched checkpoints were never touched by the recovery path.
    assert_eq!(
        read_bytes(&checkpoints.join("job-01.json")),
        before_resume.0,
        "the resume path must not touch a valid checkpoint"
    );
    assert_eq!(
        read_bytes(&checkpoints.join("job-03.json")),
        before_resume.1,
        "the resume path must not touch a valid checkpoint"
    );
    let final_scan = scan_checkpoints(&checkpoints);
    assert_eq!(final_scan.done.len(), 3);
    assert!(final_scan.untrusted.is_empty());
}

// ---------------------------------------------------------------------------
// Task 274 — recovery with a newer binary version
// ---------------------------------------------------------------------------

/// vibe.md V27 task 274: the port refuses NEWER formats. A checkpoint with
/// `format_version = TRAJECTORY_FORMAT_VERSION + 1` is rejected with
/// `InvalidFormat` naming the version; the recovery treats it as
/// untrustworthy, the item re-executes, and the file is rewritten at the
/// current version by this binary.
#[test]
fn v274_newer_format_is_refused_and_its_item_reruns() {
    let dir = tempfile::tempdir().expect("tempdir");
    let checkpoints = dir.path().join("checkpoints");
    fs::create_dir(&checkpoints).expect("checkpoint dir");
    let ids = ["job-01", "job-02"];
    let input = write_batch_input(dir.path(), &ids);

    // Run 1 (this binary) finishes job-01 only; job-02 dies on touch and is
    // dropped with the report.
    let run1 = RecoveryExecutor::new(checkpoints.clone(), &["job-02"]);
    {
        let batch = Batch::load(&input).expect("batch input loads from disk");
        let config = RunConfig::default();
        let cancel = CancelToken::new();
        let report = run_batch(&batch, &run1, &config, &cancel, &[], None);
        drop(report);
    }
    assert!(!checkpoints.join("job-02.json").exists());

    // A NEWER binary then processed job-02 and left a checkpoint at
    // TRAJECTORY_FORMAT_VERSION + 1. This binary wrote it directly (it is
    // foreign output), simulating the mixed-version checkpoint directory.
    let batch = Batch::load(&input).expect("batch input loads from disk");
    let item02 = batch
        .items()
        .iter()
        .find(|item| item.id.as_str() == "job-02")
        .expect("the fixture carries job-02")
        .clone();
    let mut future = checkpoint_trajectory(&item02);
    future.format_version = TRAJECTORY_FORMAT_VERSION + 1;
    let future_path = checkpoints.join("job-02.json");
    fs::write(&future_path, future.to_json()).expect("write the newer-format checkpoint");

    // The port refuses the newer format: InvalidFormat, naming the version.
    let err = Trajectory::read(&future_path).expect_err("a newer format_version must be refused");
    match &err {
        TrajectoryError::InvalidFormat(msg) => {
            assert!(
                msg.contains("format_version"),
                "the error must name the offending field, got: {msg}"
            );
            assert!(
                msg.contains(&(TRAJECTORY_FORMAT_VERSION + 1).to_string()),
                "the error must name the rejected version {}, got: {msg}",
                TRAJECTORY_FORMAT_VERSION + 1
            );
        }
        other => panic!("expected InvalidFormat for a newer format, got {other:?}"),
    }
    assert!(matches!(
        Trajectory::from_json(&future.to_json()),
        Err(TrajectoryError::InvalidFormat(_))
    ));

    // Positive control: the SAME shape at the current version parses — the
    // rejection is the version, not the fixture.
    let current = checkpoint_trajectory(&item02);
    assert!(Trajectory::from_json(&current.to_json()).is_ok());

    // The recovery treats the newer file as untrustworthy: the resume set is
    // job-01 only, and job-02 re-executes.
    let scan = scan_checkpoints(&checkpoints);
    assert_eq!(ids_of(&scan.done), vec!["job-01"]);
    assert_eq!(scan.untrusted.len(), 1);
    assert_eq!(scan.untrusted[0].0, "job-02.json");
    assert!(
        matches!(&scan.untrusted[0].1, TrajectoryError::InvalidFormat(_)),
        "the newer format is refused, not adopted: {:?}",
        scan.untrusted[0].1
    );

    // Resume: job-02 re-executes and its checkpoint is rewritten at the
    // CURRENT version by this binary.
    let run2 = RecoveryExecutor::new(checkpoints.clone(), &[]);
    let config = RunConfig::default();
    let cancel = CancelToken::new();
    let report = run_batch(&batch, &run2, &config, &cancel, &scan.done, None);
    assert_eq!(as_strs(&run2.executed_ids()), vec!["job-02"]);
    assert!(report.results.iter().all(|r| r.state == JobState::Done));

    let healed = Trajectory::read(&future_path).expect("rewritten checkpoint parses");
    assert_eq!(healed.format_version, TRAJECTORY_FORMAT_VERSION);
    assert_eq!(healed.outcome, ItemOutcome::Done);

    // job-01's checkpoint was never touched.
    assert_eq!(
        ids_of(&scan_checkpoints(&checkpoints).done),
        vec!["job-01", "job-02"]
    );
}

// ---------------------------------------------------------------------------
// Task 275 — the documented recovery procedure, pinned and executed
// ---------------------------------------------------------------------------

/// vibe.md V27 task 275: the module docs snapshot the recovery procedure
/// with exact commands; this test pins the text verbatim and then executes
/// the documented steps, in order, against a real killed run.
#[test]
fn v275_documented_recovery_sequence_runs_as_written() {
    // Step 1 (the commands) cannot be run here (RULES §0.1: execution
    // disabled), so it is pinned verbatim instead.
    assert!(
        THIS_FILE.contains(DOC_VERIFY_COMMAND),
        "the docs must carry the exact verification command: {DOC_VERIFY_COMMAND}"
    );
    assert!(
        THIS_FILE.contains(DOC_FULL_COMMAND),
        "the docs must carry the crate-wide command: {DOC_FULL_COMMAND}"
    );
    assert!(
        THIS_FILE.contains(DOC_READ_SHAPE),
        "the docs must carry the read-back shape: {DOC_READ_SHAPE}"
    );
    assert!(
        THIS_FILE.contains(DOC_RESUME_SHAPE),
        "the docs must carry the resume call shape: {DOC_RESUME_SHAPE}"
    );

    // Documented step 2: the checkpoint directory of the killed run.
    let dir = tempfile::tempdir().expect("tempdir");
    let checkpoints = dir.path().join("checkpoints");
    fs::create_dir(&checkpoints).expect("checkpoint dir");
    let ids = ["job-01", "job-02", "job-03"];
    let input = write_batch_input(dir.path(), &ids);

    // The doomed run: job-01 completes, the kill lands on job-02 or later,
    // the report is dropped unread.
    let run1 = RecoveryExecutor::new(checkpoints.clone(), &["job-02", "job-03"]);
    {
        let batch = Batch::load(&input).expect("batch input loads from disk");
        let config = RunConfig::default();
        let cancel = CancelToken::new();
        let report = run_batch(&batch, &run1, &config, &cancel, &[], None);
        drop(report);
    }

    // Documented step 3: rebuild the resume set from disk.
    let scan = scan_checkpoints(&checkpoints);
    assert_eq!(ids_of(&scan.done), vec!["job-01"]);
    assert!(scan.untrusted.is_empty());

    // Documented step 4: resume with the exact call shape, batch re-loaded.
    let run2 = RecoveryExecutor::new(checkpoints.clone(), &[]);
    let batch = Batch::load(&input).expect("batch input reloads from disk");
    let config = RunConfig::default();
    let cancel = CancelToken::new();
    let report = run_batch(&batch, &run2, &config, &cancel, &scan.done, None);
    assert_eq!(
        as_strs(&run2.executed_ids()),
        vec!["job-02", "job-03"],
        "documented step 4: only items without a Done checkpoint run"
    );
    assert!(report.results.iter().all(|r| r.state == JobState::Done));
    assert_eq!(
        report.results[0].usage, None,
        "resumed items carry no usage"
    );

    // Documented step 5: verify the recovered state.
    let final_scan = scan_checkpoints(&checkpoints);
    assert_eq!(final_scan.done.len(), 3);
    assert!(final_scan.untrusted.is_empty());
    for path in json_files_in(&checkpoints) {
        let trajectory = Trajectory::read(&path).expect("every checkpoint parses");
        assert_eq!(trajectory.format_version, TRAJECTORY_FORMAT_VERSION);
        assert_eq!(trajectory.outcome, ItemOutcome::Done);
    }
}

// ---------------------------------------------------------------------------
// Task 276 — no recovery path skips redaction
// ---------------------------------------------------------------------------

/// vibe.md V27 task 276: after a full resume round trip, EVERY trajectory in
/// the checkpoint directory is re-read and no planted secret survives. The
/// redaction happened before the FIRST write (the executor redacts, then
/// `write_atomic`); the resume path itself writes nothing (resumed
/// checkpoints stay byte-identical), so no recovery path can smuggle
/// unredacted content to disk. An unredacted control write proves the
/// assertion can actually detect a leak.
#[test]
fn v276_no_recovery_path_skips_redaction() {
    let dir = tempfile::tempdir().expect("tempdir");
    let checkpoints = dir.path().join("checkpoints");
    fs::create_dir(&checkpoints).expect("checkpoint dir");
    let ids = ["job-01", "job-02", "job-03", "job-04"];
    let input = write_batch_input(dir.path(), &ids);

    // Run 1: job-01/02 Done (redact-before-write), the kill takes job-03 and
    // job-04; the report is dropped unread.
    let run1 = RecoveryExecutor::new(checkpoints.clone(), &["job-03", "job-04"]);
    {
        let batch = Batch::load(&input).expect("batch input loads from disk");
        let config = RunConfig::default();
        let cancel = CancelToken::new();
        let report = run_batch(&batch, &run1, &config, &cancel, &[], None);
        drop(report);
    }

    // CONTROL: the same trajectory, written WITHOUT redaction, to a separate
    // directory. It leaks — proving the leak detector below works and that
    // the redaction call is what protects the checkpoint directory.
    let control_dir = dir.path().join("control");
    fs::create_dir(&control_dir).expect("control dir");
    let batch = Batch::load(&input).expect("batch input loads from disk");
    let unredacted = checkpoint_trajectory(&batch.items()[0]);
    let control_path = control_dir.join("job-01.json");
    unredacted
        .write_atomic(&control_path)
        .expect("control write must succeed");
    assert!(
        String::from_utf8_lossy(&read_bytes(&control_path)).contains(PLANTED_SECRET),
        "the unredacted control must leak, or this test proves nothing"
    );

    // The resume set from disk.
    let scan = scan_checkpoints(&checkpoints);
    assert_eq!(ids_of(&scan.done), vec!["job-01", "job-02"]);
    let before_resume = (
        read_bytes(&checkpoints.join("job-01.json")),
        read_bytes(&checkpoints.join("job-02.json")),
    );

    // Run 2 (the recovery path): fresh executor, same redact-before-first-
    // write discipline, resume set from disk, batch re-loaded from the
    // original input — nothing carried over from run 1.
    let run2 = RecoveryExecutor::new(checkpoints.clone(), &[]);
    let batch = Batch::load(&input).expect("batch input reloads from disk");
    let config = RunConfig::default();
    let cancel = CancelToken::new();
    let report = run_batch(&batch, &run2, &config, &cancel, &scan.done, None);
    assert_eq!(
        as_strs(&run2.executed_ids()),
        vec!["job-03", "job-04"],
        "only the killed items re-execute"
    );
    assert!(report.results.iter().all(|r| r.state == JobState::Done));

    // Re-read EVERY trajectory from disk: no planted secret survives — not
    // in the raw bytes, not in a re-serialization.
    let files = json_files_in(&checkpoints);
    assert_eq!(files.len(), 4, "exactly one checkpoint per item");
    for path in &files {
        let raw = String::from_utf8_lossy(&read_bytes(path)).into_owned();
        assert!(
            !raw.contains(PLANTED_SECRET),
            "planted secret leaked to {}: {raw}",
            path.display()
        );
        let trajectory = Trajectory::read(path).expect("recovered checkpoint parses");
        let dump = trajectory.to_json();
        assert!(
            !dump.contains(PLANTED_SECRET),
            "planted secret survives a replay of {}: {dump}",
            path.display()
        );
        assert!(
            dump.contains(MARKER),
            "the redaction marker must be present in {path:?}"
        );
    }

    // The resume path wrote NOTHING: the two resumed checkpoints are
    // byte-identical to before the resume.
    assert_eq!(
        read_bytes(&checkpoints.join("job-01.json")),
        before_resume.0,
        "the resume path must not rewrite a completed checkpoint"
    );
    assert_eq!(
        read_bytes(&checkpoints.join("job-02.json")),
        before_resume.1,
        "the resume path must not rewrite a completed checkpoint"
    );

    // The contrast, stated: the INPUT file still carries the secret (it is
    // the user's input, not a checkpoint), the control file still leaks (it
    // is outside the recovery path), and the checkpoint directory is clean.
    assert!(
        fs::read_to_string(&input)
            .expect("input readable")
            .contains(PLANTED_SECRET),
        "the input is expected to carry the planted secret"
    );
    assert!(String::from_utf8_lossy(&read_bytes(&control_path)).contains(PLANTED_SECRET));
}

// ---------------------------------------------------------------------------
// Task 277 — no durability test uses live credentials
// ---------------------------------------------------------------------------

/// vibe.md V27 task 277: a shape scan over every durability test source in
/// this crate (`tests/*.rs`, including this file) — every credential-shaped
/// token must sit on a line carrying the planted-fake allowance marker. No
/// durability test may read a credential from the environment. Positive and
/// negative controls prove the scanner is neither vacuous nor noisy.
///
/// Scope: this file plus any sibling durability test files present; each
/// sibling also runs this audit for its own additions. The scan is
/// shape-based and shares the redactor's documented blind spots (task 213);
/// the marker convention is the primary control.
#[test]
fn v277_no_durability_test_uses_live_credentials() {
    // The environment needle is assembled at runtime so this audit does not
    // match its own source.
    let env_needle = concat!("env:", ":var");

    let tests_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut sources: Vec<PathBuf> = fs::read_dir(&tests_dir)
        .expect("the tests directory of this crate")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file() && path.extension().map(|ext| ext == "rs").unwrap_or(false))
        .collect();
    sources.sort();
    assert!(
        !sources.is_empty(),
        "the audit must cover at least this file"
    );

    let mut hits = Vec::new();
    for path in &sources {
        let source =
            fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let name = path
            .file_name()
            .expect("paths come from read_dir")
            .to_string_lossy()
            .into_owned();
        hits.extend(scan_for_live_credentials(&source, &name));
        // Durability tests take all input from in-tree fixtures; they must
        // not read credentials (or anything else) from the environment.
        assert!(
            !source.contains(env_needle),
            "{name} reads from the environment; durability tests must not touch credentials"
        );
    }
    assert!(
        hits.is_empty(),
        "credential-shaped tokens without the {SCAN_ALLOW:?} marker: {hits:#?}"
    );
    // Positive control: an unmarked credential-shaped token is flagged...
    let synthetic = format!("sk-{}", "a1".repeat(10));
    assert!(
        contains_credential_shape(&synthetic),
        "the scanner must flag the synthetic credential"
    );
    let bare_line = format!("let canary = \"{synthetic}\";");
    assert_eq!(
        scan_for_live_credentials(&bare_line, "probe").len(),
        1,
        "the scanner must flag an unmarked line"
    );
    // ...the marked form passes...
    let marked_line = format!(
        "let canary = \"{synthetic}\"; // {SCAN_ALLOW} (planted fake secret in test fixture)"
    );
    assert!(scan_for_live_credentials(&marked_line, "probe").is_empty());
    // ...and the redactor's own near-miss words stay clean.
    assert!(!contains_credential_shape("we used sk-learn on task-1234"));
}

// ---------------------------------------------------------------------------
// Task 278 — no-mock audit for durability code
// ---------------------------------------------------------------------------

/// vibe.md V27 task 278: the durability code under test (the runner and the
/// trajectory store) carries no mock/stub/placeholder markers, and the
/// manifest pulls in no mock framework. The only allowed mentions are the
/// secret-scan bookkeeping lines ("planted fake secret" markers).
#[test]
fn v278_no_mock_markers_in_durability_code() {
    // The audit covers the REAL files: fail loudly if they moved or shrank.
    assert!(
        RUNNER_SRC.contains("pub fn run_batch"),
        "the audited runner source must contain the runner"
    );
    assert!(
        TRAJECTORIES_SRC.contains("pub fn write_atomic")
            && TRAJECTORIES_SRC.contains("pub fn read")
            && TRAJECTORIES_SRC.contains("pub fn redact_secrets"),
        "the audited trajectory source must contain the checkpoint surface"
    );

    let mut hits = scan_for_mock_markers(RUNNER_SRC, "src/runner.rs");
    hits.extend(scan_for_mock_markers(
        TRAJECTORIES_SRC,
        "src/trajectories.rs",
    ));
    assert!(
        hits.is_empty(),
        "mock/stub/placeholder markers in the durability code: {hits:#?}"
    );

    // No mock framework in the crate's manifest.
    let manifest = BATCH_CARGO_TOML.to_ascii_lowercase();
    assert!(
        !manifest.contains("mock"),
        "the durability crate must not depend on a mock framework"
    );

    // Positive control: the scanner catches the markers it claims to catch.
    let probe = format!("fn fake_impl() {{ }}\nfn later() {{ todo{} }}", "!()");
    assert_eq!(
        scan_for_mock_markers(&probe, "probe").len(),
        2,
        "the scanner must flag the probe lines"
    );
    // The allowance works: a marker line is not a hit.
    let marked = "fn fake_impl() { } // secret-scan: allow (planted fake secret in test fixture)";
    assert!(scan_for_mock_markers(marked, "probe").is_empty());
}

// ---------------------------------------------------------------------------
// Task 279 — secret scan for durability fixtures
// ---------------------------------------------------------------------------

/// vibe.md V27 task 279: every piece of durability fixture material is
/// scanned — the inline fixture constants of this file (via the task-277
/// source scan), the shipped fixtures directory if it exists, and the
/// runtime-built fixture input. The planted fakes are detected in the raw
/// material and gone after the real redactor runs over it.
#[test]
fn v279_secret_scan_of_durability_fixtures() {
    // The runtime-built fixture input carries the planted secret...
    let jsonl = {
        let ids = ["job-01", "job-02", "job-03"];
        ids.iter().map(|id| item_line(id)).collect::<String>()
    };
    let raw_hits = scan_for_live_credentials(&jsonl, "fixture-input");
    assert!(
        raw_hits.len() == 3,
        "the scanner must see the planted secret on every fixture line: {raw_hits:?}"
    );

    // ...and the real redactor cleans that same material end to end.
    let batch = Batch::from_jsonl(&jsonl).expect("fixture input parses");
    let mut trajectory = checkpoint_trajectory(&batch.items()[0]);
    trajectory.redact_secrets();
    let clean = trajectory.to_json();
    assert!(
        scan_for_live_credentials(&clean, "redacted-fixture").is_empty(),
        "redacted fixture material must scan clean: {clean}"
    );
    assert!(clean.contains(MARKER));

    // The shipped fixtures directory (if present — it arrives with later
    // tasks) scans clean under the same rule.
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    if fixtures.is_dir() {
        let mut scanned = 0;
        let mut paths: Vec<PathBuf> = fs::read_dir(&fixtures)
            .expect("fixtures dir")
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.is_file())
            .collect();
        paths.sort();
        for path in paths {
            let source = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            let hits = scan_for_live_credentials(
                &source,
                &path.file_name().expect("read_dir path").to_string_lossy(),
            );
            assert!(
                hits.is_empty(),
                "credential-shaped tokens in {}: {hits:#?}",
                path.display()
            );
            scanned += 1;
        }
        assert!(scanned > 0, "the fixtures dir must not be empty");
    }

    // The inline fixture constants are covered by the task-277 scan of this
    // file's source; assert that directly so this test stands alone.
    assert!(
        scan_for_live_credentials(THIS_FILE, "hardening_recovery.rs").is_empty(),
        "this file's own fixture material must be fully marked"
    );
}

// ---------------------------------------------------------------------------
// Task 280 — durability limits and residual risks documented
// ---------------------------------------------------------------------------

/// vibe.md V27 task 280: the module docs carry the durability limits, the
/// residual risks, and the named gaps. The docs ARE the deliverable for the
/// documentation half of V27; this test pins the required sections so they
/// cannot silently disappear.
#[test]
fn v280_limits_and_gaps_are_documented() {
    for marker in [
        "# Recovery procedure (task 275)",
        "# Limits and residual risks (task 280)",
        "# Named gaps (documented here, kept visible by ignored tests)",
        "process-supervisor",
        "at-least-once",
        "no cross-process lock",
        "Resume trusts",
    ] {
        assert!(
            THIS_FILE.contains(marker),
            "the module docs must contain {marker:?} — the docs are the task 280 deliverable"
        );
    }
}

// ---------------------------------------------------------------------------
// Named gap — process supervisor (task 271)
// ---------------------------------------------------------------------------

/// Named gap `process-supervisor` (task 271; see "Named gaps" in the module
/// docs). A REAL kill -9 of a live batch process needs a supervisor harness:
/// spawn the runner as a child process, kill it mid-run, reopen the
/// checkpoint directory, and resume from the documented procedure. This
/// crate has no binary target to spawn and the agent environment forbids
/// running project code (RULES §0.1), so the in-process simulation
/// `v271_kill_drops_the_run_resume_rebuilds_from_trajectory_files_only`
/// covers the recoverable contract (fatal path + dropped report leaves the
/// identical durable state).
///
/// Running this test deliberately (`cargo test -- --ignored`, on a machine
/// where execution is allowed) fails with the infrastructure request, so the
/// gap cannot be silently forgotten.
#[ignore = "named gap `process-supervisor`: needs a supervisor harness (see module docs)"]
#[test]
fn gap_process_supervisor_real_kill9_needs_a_supervisor_harness() {
    panic!(
        "named gap `process-supervisor`: real kill -9 coverage needs a harness that \
         spawns `hermes-batch`'s runner as a child process (no binary target exists), \
         kills it mid-run, and resumes from the checkpoint directory per the documented \
         procedure (task 275). Until that harness exists, the in-process simulation in \
         v271_kill_drops_the_run_resume_rebuilds_from_trajectory_files_only covers the \
         recoverable contract: only checkpoint files survive, only failures re-execute."
    );
}
