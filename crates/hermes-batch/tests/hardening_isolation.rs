//! Isolation hardening tests for `hermes-batch` (vibe.md V32, tasks 321–330).
//!
//! Two batches run CONCURRENTLY — two [`run_batch`] calls on two threads,
//! synchronized by a start barrier — each with its own executor state (its
//! own [`Recorder`] double), its own credential set, and its own trajectory
//! directory. Everything asserted here goes through the real public APIs of
//! the code under test: [`run_batch`], [`Batch`], [`Trajectory`],
//! [`Trajectory::write_atomic`], [`Trajectory::read`],
//! [`Trajectory::redact_secrets`]. No mocks of the code under test, no
//! network, no environment reads.
//!
//! Credentials: `hermes-batch` does not depend on `hermes-platforms`, so the
//! `Credentials` SHAPE documented there (`token` + optional `signing_secret`,
//! loaded from a `platforms.<name>` table by `load_credentials`) is mirrored
//! here as opaque synthetic data ([`BatchCredentials`], dug out of the same
//! JSON table shape). The real loader and its typed errors are exercised by
//! `hermes-platforms`' own suite; what this file pins is what lives in THIS
//! crate: executor-scoped state, redaction at the disk boundary, and the
//! runner's outputs.
//!
//! Guarantees pinned here (all green against the current implementation):
//!
//! - Isolated credentials (task 321): two concurrent `run_batch` calls, each
//!   with its own executor state, see only their own items; each recorder
//!   embeds exactly its own batch's credential into its own trajectories,
//!   and the two credential sets stay distinct.
//! - Leaks blocked by redaction (task 322): batch A's planted secret never
//!   appears in batch B's trajectories. Separate directories keep the runs
//!   apart, and the redaction check scrubs a deliberately planted cross-batch
//!   leak out of B's payload before `write_atomic` puts a single byte on
//!   disk — B's own credential is scrubbed the same way.
//! - Quota (task 323): `MAX_ITEMS` IS the quota. A batch over it is rejected
//!   with the typed `BatchError::TooManyItems` at validation — before any
//!   executor can run — and a batch exactly at the quota is accepted and
//!   runs to completion.
//! - Isolation rules with fixtures (task 324): two temp dirs, two batches;
//!   each directory holds exactly its own batch's ids — no file crossover in
//!   either direction, no staging files left behind.
//! - Never logged (task 325): the runners' outputs — the `RunReport` and
//!   `CancelToken` `Debug` output — contain no tokens even though both
//!   recorders hold credential sets, and the runner source contains no
//!   logging calls that could emit one.
//! - Synthetic credentials only (task 326): every credential in this file is
//!   minted under the `synthetic-` prefix and the file reads no environment
//!   variables, so no live credential can enter.
//! - No-mock audit (task 327): the runner source contains no `todo!` /
//!   `unimplemented!`, no skip-style deferral comments, and no mock/fake/
//!   stub paths; its only `ItemExecutor` impl lives behind `#[cfg(test)]`.
//! - Secret scan (task 328): the isolation fixtures carry no live-token
//!   shapes (AWS, GitHub, Anthropic, Slack, Google, Stripe, npm, Bearer);
//!   the scan is proven non-vacuous with runtime-built positive controls.
//! - Failover isolation (task 329): one batch's executor failing — typed
//!   per-item errors, or a fatal that stops its own scheduling — does not
//!   affect the other batch: the healthy batch completes all-`Done` with its
//!   full trajectory set, and the failing batch's failure markers never
//!   appear in the healthy batch's outputs.
//!
//! Isolation limits and residual risks (task 330):
//!
//! - No run-scoped credential binding: nothing in the crate binds a
//!   credential set to a run or detects two runs sharing executor state;
//!   isolation holds by construction of the caller (separate recorders
//!   here). Executable spec:
//!   [`task_321_gap_run_scoped_credential_binding_must_be_built`].
//! - Redaction is caller-invoked: `write_atomic` writes whatever it is
//!   given, so a caller that forgets `redact_secrets` can persist a
//!   credential. Executable spec:
//!   [`task_322_gap_redaction_enforced_write_must_be_built`].
//! - No automatic cross-batch leak detection: nothing in the crate scans one
//!   batch's outputs for another batch's data; the crossover checks in this
//!   file are test-side.
//! - MAX_ITEMS is the only quota: there is no per-run or per-wall-clock item
//!   quota in the runner; `RunConfig` has no batch-size knob.
//! - No retry or failover policy in the runner: a failed item stays failed
//!   (retry lives with the caller), so "failover" here means only that one
//!   batch's failure cannot touch another batch's results.
//! - No live credentials: every fixture is synthetic; nothing here reads the
//!   environment or the network. Live provider token families appear only as
//!   scanner shapes, assembled from fragments at runtime so this source file
//!   never contains a scannable shape itself.
//!
//! The first two limits carry documented, ignored executable specs below
//! that name exactly what must be built; the rest are caller-side
//! responsibilities, pinned as documented limits only.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Barrier, Mutex};
use std::thread;
use std::time::Duration;

use hermes_batch::runner::{
    run_batch, CancelToken, ItemExecutor, RunConfig, RunReport, RunnerError,
};
use hermes_batch::trajectories::{
    ItemOutcome, Trajectory, TrajectoryEvent, TRAJECTORY_FORMAT_VERSION,
};
use hermes_batch::{Batch, BatchError, BatchItem, JobId, JobState, Usage, MAX_ITEMS};

// ---------------------------------------------------------------------------
// Synthetic credential fixtures (tasks 321, 322, 326, 328)
// ---------------------------------------------------------------------------

/// Every credential in this file is minted under this prefix (task 326);
/// the secret scan (task 328) asserts the file carries no live-token shapes.
const SYNTHETIC_PREFIX: &str = "synthetic-";

/// Batch A's config table — the `platforms.<name>` shape `load_credentials`
/// reads in hermes-platforms. Synthetic values only.
const CONFIG_A: &str = r#"{"platforms":{"batch-a":{"token":"synthetic-batch-a-token-0123456789aa","signing_secret":"synthetic-batch-a-sign-0123456789aa"}}}"#;

/// Batch B's config table — a DIFFERENT synthetic credential set.
const CONFIG_B: &str = r#"{"platforms":{"batch-b":{"token":"synthetic-batch-b-token-0123456789bb","signing_secret":"synthetic-batch-b-sign-0123456789bb"}}}"#;

/// Batch A's planted secret (task 322). Always handled in a redactable
/// `token=...` shape so the redaction check can block it at the disk
/// boundary.
const SECRET_A: &str = "synthetic-batch-a-secret-0123456789";

/// The isolation rules, frozen as data (task 324). Each rule has its
/// executable assertion in
/// [`task_324_isolation_rules_snapshot_with_fixtures_no_file_crossover`].
const ISOLATION_RULES: [&str; 6] = [
    "R1: one trajectory directory per batch — no shared directory",
    "R2: one executor (recorder) per batch — never shared between runs",
    "R3: one credential set per batch — never shared between runs",
    "R4: a batch's ids and data appear only in its own directory",
    "R5: no partial writes: write_atomic leaves no staging file behind",
    "R6: credentials are scrubbed before any byte reaches disk",
];

/// Opaque per-batch credentials — the shape `hermes_platforms::adapter::
/// Credentials` documents (token + optional signing secret). `hermes-batch`
/// does not depend on `hermes-platforms`, so this file treats credentials as
/// opaque synthetic data; the real loader (`load_credentials`) and its typed
/// errors are exercised by `hermes-platforms`' own suite.
#[derive(Clone, Debug, PartialEq, Eq)]
struct BatchCredentials {
    token: String,
    signing_secret: Option<String>,
}

/// Dig a batch's credentials out of its own fixture config table — the same
/// `{"platforms":{"<name>":{"token":...}}}` shape `load_credentials` reads.
/// Fixture accessor only: the loader's `None`/`Auth` behavior lives in
/// hermes-platforms and is covered there.
fn fixture_credentials(config_json: &str, platform: &str) -> BatchCredentials {
    let cfg: serde_json::Value =
        serde_json::from_str(config_json).expect("fixture config must parse");
    let table = cfg
        .get("platforms")
        .and_then(|p| p.get(platform))
        .unwrap_or_else(|| panic!("fixture config lacks platforms.{platform}"));
    let token = table
        .get("token")
        .and_then(|t| t.as_str())
        .unwrap_or_else(|| panic!("fixture config lacks platforms.{platform}.token"))
        .to_string();
    BatchCredentials {
        token,
        signing_secret: table
            .get("signing_secret")
            .and_then(|s| s.as_str())
            .map(String::from),
    }
}

// ---------------------------------------------------------------------------
// The per-batch executor double (the only test-side machinery)
// ---------------------------------------------------------------------------

/// The per-batch executor state. One Recorder per batch: it owns the batch's
/// trajectory directory and the batch's credentials, and nothing else touches
/// either. All assertions on its state happen in the test thread AFTER
/// `run_batch` returns — never inside [`Recorder::execute`], where a panic
/// would leave the runner's coordinator waiting on an item that never
/// resolves.
struct Recorder {
    run: &'static str,
    /// This batch's own trajectory directory (tasks 321, 324).
    dir: PathBuf,
    /// This batch's own credential set (task 321).
    credentials: BatchCredentials,
    /// Cross-batch leak injection for task 322: (item id, payload). The
    /// payload is planted into that item's in-memory trajectory to prove the
    /// redaction check blocks it before disk.
    inject: Option<(String, String)>,
    /// Items that fail with a typed per-item error (task 329).
    fail_items: Vec<&'static str>,
    /// The item whose failure is fatal for its own run (task 329).
    fatal_item: Option<&'static str>,
    /// Simulated per-item work in ms, so concurrent runs overlap (task 329).
    slow_ms: u64,
    /// Item ids executed, in execution order.
    seen: Mutex<Vec<String>>,
    /// Ids whose OWN credential was embedded pre-redaction — each recorder
    /// runs with exactly its own credential set (task 321).
    used_own_credential: Mutex<Vec<String>>,
    /// Ids whose PRE-redaction payload contained the injected leak (task 322).
    leak_seen_in_memory: Mutex<Vec<String>>,
    /// Ids whose POST-redaction payload still contained a known credential —
    /// must stay empty (tasks 322, 325).
    post_redaction_dirty: Mutex<Vec<String>>,
    /// (item id, redaction count) per executed item.
    redactions: Mutex<Vec<(String, usize)>>,
}

fn recorder(run: &'static str, dir: &Path, credentials: BatchCredentials) -> Recorder {
    Recorder {
        run,
        dir: dir.to_path_buf(),
        credentials,
        inject: None,
        fail_items: Vec::new(),
        fatal_item: None,
        slow_ms: 0,
        seen: Mutex::new(Vec::new()),
        used_own_credential: Mutex::new(Vec::new()),
        leak_seen_in_memory: Mutex::new(Vec::new()),
        post_redaction_dirty: Mutex::new(Vec::new()),
        redactions: Mutex::new(Vec::new()),
    }
}

impl ItemExecutor for Recorder {
    fn execute(
        &self,
        item: &BatchItem,
        _cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        self.seen.lock().unwrap().push(item.id.as_str().to_string());
        if self.slow_ms > 0 {
            thread::sleep(Duration::from_millis(self.slow_ms));
        }

        let failing = self.fail_items.iter().any(|id| *id == item.id.as_str());
        let fatal = self.fatal_item == Some(item.id.as_str());
        let outcome = if fatal {
            ItemOutcome::Failed(format!("fatal adapter fault on {}", self.run))
        } else if failing {
            ItemOutcome::Failed(format!("{}: adapter down on run {}", item.id, self.run))
        } else {
            ItemOutcome::Done
        };

        // Capture the item the way a real run would: the prompt plus the HTTP
        // call whose args embed THIS batch's own credential.
        let mut trajectory = Trajectory {
            format_version: TRAJECTORY_FORMAT_VERSION,
            id: item.id.as_str().to_string(),
            prompt: item.prompt.clone(),
            events: vec![
                TrajectoryEvent::Message {
                    role: "user".into(),
                    content: item.prompt.clone(),
                },
                TrajectoryEvent::ToolCall {
                    name: "http".into(),
                    args_json: format!(
                        r#"{{"endpoint":"https://relay.invalid/v1","api_key":"{}"}}"#,
                        self.credentials.token
                    ),
                },
            ],
            outcome,
            usage: None,
        };
        if let Some((id, payload)) = &self.inject {
            if *id == item.id.as_str() {
                trajectory.events.push(TrajectoryEvent::Message {
                    role: "assistant".into(),
                    content: format!("carry-over {payload}"),
                });
            }
        }

        // THE REDACTION CHECK (tasks 322, 325): scrub before any byte can
        // reach disk, and record what the check saw.
        let before = trajectory.to_json();
        if before.contains(self.credentials.token.as_str()) {
            self.used_own_credential
                .lock()
                .unwrap()
                .push(item.id.as_str().to_string());
        }
        if let Some((_, secret)) = &self.inject {
            if before.contains(secret.as_str()) {
                self.leak_seen_in_memory
                    .lock()
                    .unwrap()
                    .push(item.id.as_str().to_string());
            }
        }
        let redactions = trajectory.redact_secrets();
        let after = trajectory.to_json();
        let mut secrets = vec![self.credentials.token.as_str()];
        if let Some(signing) = self.credentials.signing_secret.as_deref() {
            secrets.push(signing);
        }
        if let Some((_, secret)) = &self.inject {
            secrets.push(secret.as_str());
        }
        if secrets.iter().any(|s| !s.is_empty() && after.contains(s)) {
            self.post_redaction_dirty
                .lock()
                .unwrap()
                .push(item.id.as_str().to_string());
        }
        self.redactions
            .lock()
            .unwrap()
            .push((item.id.as_str().to_string(), redactions));

        // Write atomically through the real API (task 324's whole-file rule).
        let path = self.dir.join(format!("{}.json", item.id));
        trajectory
            .write_atomic(&path)
            .map_err(|e| RunnerError::Failed {
                id: item.id.to_string(),
                message: format!("harness: trajectory write failed: {e}"),
            })?;

        if fatal {
            Err(RunnerError::Fatal(format!(
                "fatal adapter fault on {}",
                self.run
            )))
        } else if failing {
            Err(RunnerError::Failed {
                id: item.id.to_string(),
                message: format!("{}: adapter down on run {}", item.id, self.run),
            })
        } else {
            Ok(Some(Usage {
                input_tokens: 12,
                output_tokens: 7,
            }))
        }
    }
}

impl Recorder {}

/// Counts executions; used by the quota test to prove that rejection happens
/// before any execution and that the quota itself is runnable.
struct CountingExecutor {
    count: Mutex<usize>,
}

impl ItemExecutor for CountingExecutor {
    fn execute(
        &self,
        _item: &BatchItem,
        _cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        *self.count.lock().unwrap() += 1;
        Ok(None)
    }
}

// ---------------------------------------------------------------------------
// Two-batch fixture and runner (tasks 321, 322, 324, 329)
// ---------------------------------------------------------------------------

/// Two temp directories, two batches, two recorders — the isolation fixture.
struct IsolationFixture {
    dir_a: tempfile::TempDir,
    dir_b: tempfile::TempDir,
    batch_a: Batch,
    batch_b: Batch,
    rec_a: Recorder,
    rec_b: Recorder,
}

impl IsolationFixture {
    /// `plant_a` plants [`SECRET_A`] into every batch-A prompt, in the
    /// redactable `token=...` shape.
    fn with_counts(n_a: usize, n_b: usize, plant_a: bool) -> Self {
        let dir_a = tempfile::tempdir().expect("temp dir for batch a");
        let dir_b = tempfile::tempdir().expect("temp dir for batch b");
        Self {
            rec_a: recorder(
                "batch-a",
                dir_a.path(),
                fixture_credentials(CONFIG_A, "batch-a"),
            ),
            rec_b: recorder(
                "batch-b",
                dir_b.path(),
                fixture_credentials(CONFIG_B, "batch-b"),
            ),
            batch_a: batch("a", n_a, if plant_a { Some(SECRET_A) } else { None }),
            batch_b: batch("b", n_b, None),
            dir_a,
            dir_b,
        }
    }

    fn new(n: usize) -> Self {
        Self::with_counts(n, n, true)
    }

    fn dir_a(&self) -> &Path {
        self.dir_a.path()
    }

    fn dir_b(&self) -> &Path {
        self.dir_b.path()
    }
}

/// Build a validated batch of `n` items with ids `<prefix>0 .. <prefix><n-1>`.
fn batch(prefix: &str, n: usize, planted: Option<&str>) -> Batch {
    let items = (0..n)
        .map(|i| {
            let id = format!("{prefix}{i}");
            let mut prompt = format!("{prefix} job {id} for the isolation run");
            if let Some(secret) = planted {
                prompt.push_str(&format!(" with token={secret}"));
            }
            BatchItem {
                id: JobId::try_new(id).expect("fixture job id"),
                prompt,
            }
        })
        .collect();
    Batch::from_items(items).expect("fixture batch is valid")
}

/// Run both fixture batches on two threads behind a start barrier, so the
/// runs actually overlap (tasks 321, 329). Returns each run's report and the
/// ids its recorder executed, in execution order.
fn run_two_batches(
    fixture: &IsolationFixture,
) -> ((RunReport, Vec<String>), (RunReport, Vec<String>)) {
    let barrier = Barrier::new(2);
    thread::scope(|s| {
        let ha = s.spawn(|| {
            let _ = barrier.wait();
            let report = run_batch(
                &fixture.batch_a,
                &fixture.rec_a,
                &RunConfig::default(),
                &CancelToken::new(),
                &[],
                None,
            );
            (report, fixture.rec_a.seen.lock().unwrap().clone())
        });
        let hb = s.spawn(|| {
            let _ = barrier.wait();
            let report = run_batch(
                &fixture.batch_b,
                &fixture.rec_b,
                &RunConfig::default(),
                &CancelToken::new(),
                &[],
                None,
            );
            (report, fixture.rec_b.seen.lock().unwrap().clone())
        });
        (ha.join().unwrap(), hb.join().unwrap())
    })
}

// ---------------------------------------------------------------------------
// Source-reading and scanning helpers (tasks 325, 326, 327, 328)
// ---------------------------------------------------------------------------

/// The runner source under audit (tasks 325, 327).
fn runner_source() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("runner.rs");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// This file's own source, for the self-scans (tasks 326, 328, 330).
fn this_source() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("hardening_isolation.rs");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// Assert none of `needles` occurs in `text` (case-insensitive).
fn assert_absent_ci(text: &str, needles: &[&str], context: &str) {
    let lower = text.to_lowercase();
    for needle in needles {
        assert!(
            !lower.contains(&needle.to_lowercase()),
            "{context}: found {needle:?}"
        );
    }
}

/// Live provider token shapes, assembled from fragments at runtime so this
/// source file never contains a scannable shape itself (the scan covers this
/// file too).
fn live_token_shapes() -> Vec<String> {
    vec![
        format!("{}{}", "AK", "IA"),     // AWS access key id
        format!("{}{}", "gh", "p_"),     // GitHub PAT
        format!("{}{}", "gh", "o_"),     // GitHub OAuth
        format!("{}{}", "gh", "s_"),     // GitHub App
        format!("{}{}", "gh", "u_"),     // GitHub user token
        format!("{}{}", "sk", "-ant-"),  // Anthropic
        format!("{}{}", "xox", "a-"),    // Slack
        format!("{}{}", "xox", "b-"),    // Slack bot
        format!("{}{}", "xox", "p-"),    // Slack user
        format!("{}{}", "AI", "za"),     // Google
        format!("{}{}", "sk", "_live_"), // Stripe live key
        format!("{}{}", "np", "m_"),     // npm
    ]
}

/// True when `text` carries `Bearer <credential>` with a credential-shaped
/// (>= 16 non-whitespace) body after the scheme.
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

/// True when `text` carries any live provider token shape.
fn contains_live_shape(text: &str) -> bool {
    if live_token_shapes()
        .iter()
        .any(|shape| text.contains(shape.as_str()))
    {
        return true;
    }
    contains_bearer_credential(text)
}

// ---------------------------------------------------------------------------
// Small assertion helpers
// ---------------------------------------------------------------------------

/// Sorted file names in a fixture directory.
fn dir_file_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// All fixture files' contents, concatenated in file-name order.
fn dir_concatenated(dir: &Path) -> String {
    dir_file_names(dir)
        .iter()
        .map(|name| {
            fs::read_to_string(dir.join(name))
                .unwrap_or_else(|e| panic!("cannot read {}/{}: {e}", dir.display(), name))
        })
        .collect()
}

/// Number of `[REDACTED]` markers in a dump.
fn marker_count(dump: &str) -> usize {
    dump.matches("[REDACTED]").count()
}

/// The ids a batch with prefix `p` and `n` items owns.
fn ids(prefix: &str, n: usize) -> Vec<String> {
    (0..n).map(|i| format!("{prefix}{i}")).collect()
}

// ---------------------------------------------------------------------------
// Task 321 — two batches, two threads, isolated credentials, no cross-talk
// ---------------------------------------------------------------------------

/// vibe.md V32 task 321: two batches with isolated credentials. Two
/// `run_batch` calls run concurrently on two threads, each with its own
/// executor state (its own Recorder): no cross-talk — each recorder executes
/// exactly its own batch's items, in order, with exactly its own credential
/// set — and both runs complete independently.
#[test]
fn task_321_two_concurrent_batches_have_isolated_credentials_and_no_crosstalk() {
    let fixture = IsolationFixture::new(3);

    // Precondition: the two credential sets are distinct synthetic values,
    // each loaded from its own config table.
    assert_ne!(fixture.rec_a.credentials, fixture.rec_b.credentials);

    let ((report_a, seen_a), (report_b, seen_b)) = run_two_batches(&fixture);

    // No cross-talk: each recorder saw exactly its own batch's items.
    assert_eq!(seen_a, ids("a", 3));
    assert_eq!(seen_b, ids("b", 3));
    for id in ids("a", 3) {
        assert!(
            !seen_b.contains(&id),
            "batch B executed batch A's item {id}"
        );
    }
    for id in ids("b", 3) {
        assert!(
            !seen_a.contains(&id),
            "batch A executed batch B's item {id}"
        );
    }

    // Each recorder ran with ITS OWN credential, item by item — batch A's
    // trajectories embed A's token, batch B's embed B's token.
    assert_eq!(
        fixture.rec_a.used_own_credential.lock().unwrap().clone(),
        ids("a", 3)
    );
    assert_eq!(
        fixture.rec_b.used_own_credential.lock().unwrap().clone(),
        ids("b", 3)
    );

    // Both runs completed cleanly and independently.
    for (report, name) in [(&report_a, "A"), (&report_b, "B")] {
        assert!(
            !report.cancelled && !report.budget_exhausted && report.fatal.is_none(),
            "run {name} must complete cleanly"
        );
        assert!(
            report.results.iter().all(|r| r.state == JobState::Done),
            "run {name}: every item must be Done"
        );
        assert!(
            report.results.iter().all(|r| r.usage.is_some()),
            "run {name}: every item must report usage"
        );
    }

    // Each batch's trajectory directory holds whole trajectories for its own
    // ids only.
    for (dir, own) in [
        (fixture.dir_a(), ids("a", 3)),
        (fixture.dir_b(), ids("b", 3)),
    ] {
        for id in own {
            let t = Trajectory::read(&dir.join(format!("{id}.json")))
                .expect("a whole trajectory must be readable");
            assert_eq!(t.id, id, "the trajectory belongs to its own id");
        }
    }
}

// ---------------------------------------------------------------------------
// Task 322 — batch data leaking blocked by the redaction check
// ---------------------------------------------------------------------------

/// vibe.md V32 task 322: batch A's planted secret never appears in batch B's
/// trajectories. Batch B's recorder is deliberately planted with batch A's
/// secret (a cross-batch leak in B's in-memory payload); the redaction check
/// — and only it — blocks the leak at the disk boundary. Neither batch's own
/// credentials reach disk either.
#[test]
fn task_322_batch_a_secret_never_reaches_batch_b_trajectories() {
    let mut fixture = IsolationFixture::new(3);
    // The simulated leak: batch B's item b1 carries batch A's planted secret.
    fixture.rec_b.inject = Some(("b1".into(), format!("token={SECRET_A}")));

    let _ = run_two_batches(&fixture);

    // The leak WAS present in B's in-memory payload before redaction...
    assert_eq!(
        fixture.rec_b.leak_seen_in_memory.lock().unwrap().clone(),
        vec!["b1".to_string()],
        "the planted cross-batch leak must exist in memory before the check"
    );
    assert!(
        fixture.rec_a.leak_seen_in_memory.lock().unwrap().is_empty(),
        "batch A must carry no injected leak"
    );
    // ...and no recorder holds a post-redaction payload with any credential.
    assert!(
        fixture
            .rec_a
            .post_redaction_dirty
            .lock()
            .unwrap()
            .is_empty(),
        "batch A: a credential survived redaction"
    );
    assert!(
        fixture
            .rec_b
            .post_redaction_dirty
            .lock()
            .unwrap()
            .is_empty(),
        "batch B: a credential survived redaction"
    );

    // The redaction check fired for every item (each trajectory embeds its
    // own batch's credential), and the injected item carries exactly one
    // extra scrub over B's clean items.
    for (id, n) in fixture.rec_a.redactions.lock().unwrap().clone() {
        assert!(
            n >= 2,
            "batch A: at least the prompt token + embedded api_key per item ({id}: {n})"
        );
    }
    assert_eq!(
        fixture.rec_b.redactions.lock().unwrap().clone(),
        vec![("b0".into(), 1), ("b1".into(), 2), ("b2".into(), 1)],
        "batch B: embedded api_key, plus the injected leak on b1"
    );

    // Nothing of batch A reaches batch B's directory: no A secret, no
    // A credential, not even A's run marker.
    let b_disk = dir_concatenated(fixture.dir_b());
    for stolen in [
        SECRET_A,
        fixture.rec_a.credentials.token.as_str(),
        fixture.rec_a.credentials.signing_secret.as_deref().unwrap(),
        "batch-a",
    ] {
        assert!(
            !b_disk.contains(stolen),
            "batch B's trajectories leaked {stolen:?}"
        );
    }
    // The same redaction check blocks B's own credential from disk.
    for own in [
        fixture.rec_b.credentials.token.as_str(),
        fixture.rec_b.credentials.signing_secret.as_deref().unwrap(),
    ] {
        assert!(
            !b_disk.contains(own),
            "batch B's own credential reached disk: {own:?}"
        );
    }
    // Positive controls: B's directory holds B's ids and the scrub markers.
    for id in ids("b", 3) {
        assert!(b_disk.contains(&id), "batch B's own id missing: {id}");
    }
    assert_eq!(
        marker_count(&b_disk),
        4,
        "one marker per scrub: 1 + 2 + 1 across B's three items"
    );

    // And batch A's directory holds only the scrubbed form of A's own
    // planted secret — the value itself never reaches disk either.
    let a_disk = dir_concatenated(fixture.dir_a());
    assert!(
        !a_disk.contains(SECRET_A),
        "A's planted secret reached A's disk"
    );
    assert!(
        !a_disk.contains(fixture.rec_a.credentials.token.as_str()),
        "A's own credential reached A's disk"
    );
    assert!(
        a_disk.contains("token=[REDACTED]"),
        "the scrubbed form of A's planted secret must be on disk"
    );
    assert!(
        marker_count(&a_disk) >= 6,
        "at least two markers per A item (the redactor may split multi-word values): {}",
        marker_count(&a_disk)
    );
    assert!(
        a_disk.contains("for the isolation run"),
        "positive control: A's non-secret prompt text survives in A's dir"
    );
}

// ---------------------------------------------------------------------------
// Task 323 — batch quota exhaustion with a typed error
// ---------------------------------------------------------------------------

/// vibe.md V32 task 323: `MAX_ITEMS` IS the quota. A batch over it is
/// rejected with the typed `BatchError::TooManyItems` at validation — before
/// any executor can run — and a batch exactly at the quota is accepted and
/// runs to completion.
#[test]
fn task_323_batch_over_max_items_is_rejected_typed_before_execution() {
    let executor = CountingExecutor {
        count: Mutex::new(0),
    };

    // Over the quota: rejected at validation, carrying the cap and the size.
    let over: Vec<BatchItem> = (0..=MAX_ITEMS)
        .map(|i| BatchItem {
            id: JobId::try_new(format!("q{i}")).expect("fixture job id"),
            prompt: "quota probe".into(),
        })
        .collect();
    assert_eq!(over.len(), MAX_ITEMS + 1);
    match Batch::from_items(over) {
        Err(BatchError::TooManyItems { max, got }) => {
            assert_eq!(max, MAX_ITEMS, "the typed error carries the cap");
            assert_eq!(
                got,
                MAX_ITEMS + 1,
                "the typed error carries the offending size"
            );
        }
        other => panic!("expected the typed TooManyItems rejection, got {other:?}"),
    }
    // The rejection happened at validation: no executor ever ran. (An
    // over-quota batch cannot even reach `run_batch` — that API takes an
    // already-validated `&Batch`.)
    assert_eq!(
        *executor.count.lock().unwrap(),
        0,
        "rejection must happen before any execution"
    );

    // The same cap holds on the JSONL parse path.
    let mut jsonl = String::new();
    for i in 0..=MAX_ITEMS {
        jsonl.push_str(&format!("{{\"id\":\"q{i}\",\"prompt\":\"p\"}}\n"));
    }
    assert!(
        matches!(
            Batch::from_jsonl(&jsonl),
            Err(BatchError::TooManyItems { got, .. }) if got == MAX_ITEMS + 1
        ),
        "the JSONL path must carry the same typed quota rejection"
    );

    // Boundary: a batch exactly AT the quota is accepted and runs.
    let boundary: Vec<BatchItem> = (0..MAX_ITEMS)
        .map(|i| BatchItem {
            id: JobId::try_new(format!("q{i}")).expect("fixture job id"),
            prompt: "quota boundary".into(),
        })
        .collect();
    let boundary_batch =
        Batch::from_items(boundary).expect("a batch exactly at the quota is valid");
    assert_eq!(boundary_batch.len(), MAX_ITEMS);
    let report = run_batch(
        &boundary_batch,
        &executor,
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    assert_eq!(
        *executor.count.lock().unwrap(),
        MAX_ITEMS,
        "every item at the quota ran"
    );
    assert!(
        report.results.iter().all(|r| r.state == JobState::Done),
        "a batch at the quota runs to completion"
    );
    assert!(report.fatal.is_none() && !report.cancelled && !report.budget_exhausted);
}

// ---------------------------------------------------------------------------
// Task 324 — the isolation rules, snapshotted with fixtures
// ---------------------------------------------------------------------------

/// vibe.md V32 task 324: snapshot the isolation rules with fixtures. Two
/// temp dirs, two batches; every rule in [`ISOLATION_RULES`] is asserted
/// against the fixture state — no file crossover in either direction.
#[test]
fn task_324_isolation_rules_snapshot_with_fixtures_no_file_crossover() {
    // The snapshot cannot silently shrink or renumber.
    assert_eq!(ISOLATION_RULES.len(), 6);
    for (i, rule) in ISOLATION_RULES.iter().enumerate() {
        assert!(
            rule.starts_with(&format!("R{}:", i + 1)),
            "snapshot rule {i} is misnumbered: {rule:?}"
        );
    }

    let fixture = IsolationFixture::with_counts(3, 3, true);
    let _ = run_two_batches(&fixture);

    // R1: one trajectory directory per batch — two distinct directories.
    assert_ne!(
        fixture.dir_a(),
        fixture.dir_b(),
        "the two batches must not share a directory"
    );

    // R2 + R3: one executor and one credential set per batch — the fixture
    // built separate recorders holding distinct credential sets.
    assert_ne!(
        fixture.rec_a.credentials, fixture.rec_b.credentials,
        "the two batches must not share a credential set"
    );

    // R4: each directory holds exactly its own batch's ids, and no id from
    // the other batch appears anywhere in the other directory.
    assert_eq!(
        dir_file_names(fixture.dir_a()),
        vec!["a0.json", "a1.json", "a2.json"]
    );
    assert_eq!(
        dir_file_names(fixture.dir_b()),
        vec!["b0.json", "b1.json", "b2.json"]
    );
    let a_disk = dir_concatenated(fixture.dir_a());
    let b_disk = dir_concatenated(fixture.dir_b());
    for id in ids("a", 3) {
        assert!(
            a_disk.contains(&id),
            "A's own id missing from A's dir: {id}"
        );
        assert!(
            !b_disk.contains(&id),
            "batch A's id {id} crossed into batch B's directory"
        );
    }
    for id in ids("b", 3) {
        assert!(
            b_disk.contains(&id),
            "B's own id missing from B's dir: {id}"
        );
        assert!(
            !a_disk.contains(&id),
            "batch B's id {id} crossed into batch A's directory"
        );
    }
    // Every file parses whole and belongs to its own file name.
    for (dir, own) in [
        (fixture.dir_a(), ids("a", 3)),
        (fixture.dir_b(), ids("b", 3)),
    ] {
        for id in own {
            let t = Trajectory::read(&dir.join(format!("{id}.json")))
                .expect("a whole trajectory must be readable");
            assert_eq!(t.id, id, "the trajectory belongs to its own file name");
        }
    }

    // R5: no staging files survived anywhere.
    for dir in [fixture.dir_a(), fixture.dir_b()] {
        for name in dir_file_names(dir) {
            assert!(
                !name.ends_with(".tmp"),
                "write_atomic left a staging file behind: {name}"
            );
        }
    }

    // R6: no credential value on disk in either directory.
    for (dir, rec) in [
        (fixture.dir_a(), &fixture.rec_a),
        (fixture.dir_b(), &fixture.rec_b),
    ] {
        let disk = dir_concatenated(dir);
        assert!(
            !disk.contains(rec.credentials.token.as_str()),
            "a credential reached disk in {:?}",
            rec.run
        );
        assert!(
            !disk.contains(rec.credentials.signing_secret.as_deref().unwrap()),
            "a signing secret reached disk in {:?}",
            rec.run
        );
    }
}

// ---------------------------------------------------------------------------
// Task 325 — the isolation code never logs credentials
// ---------------------------------------------------------------------------

/// vibe.md V32 task 325: the runners' outputs contain no tokens. Both
/// recorders hold credential sets and one item fails, yet the `RunReport`
/// (and `CancelToken`) `Debug` output carries no token and no planted
/// secret; and the runner source contains no logging calls that could emit
/// one.
#[test]
fn task_325_run_report_debug_contains_no_tokens_and_runner_has_no_logging() {
    let mut fixture = IsolationFixture::new(3);
    // One item fails with a benign, token-free message.
    fixture.rec_b.fail_items = vec!["b1"];

    let ((report_a, _), (report_b, _)) = run_two_batches(&fixture);
    assert_eq!(report_b.results[1].state, JobState::Failed);

    let debug_a = format!("{report_a:?}");
    let debug_b = format!("{report_b:?}");
    for (debug, name) in [(&debug_a, "A"), (&debug_b, "B")] {
        for credential in [
            fixture.rec_a.credentials.token.as_str(),
            fixture.rec_a.credentials.signing_secret.as_deref().unwrap(),
            fixture.rec_b.credentials.token.as_str(),
            fixture.rec_b.credentials.signing_secret.as_deref().unwrap(),
            SECRET_A,
        ] {
            assert!(
                !debug.contains(credential),
                "run {name}'s RunReport Debug leaked {credential:?}"
            );
        }
        // Positive control: the reports are real, not empty.
        assert!(
            debug.contains("RunReport"),
            "run {name}'s report must debug-print"
        );
    }
    assert!(debug_a.contains("a0"), "A's report carries its own ids");
    assert!(debug_b.contains("b1"), "B's report carries its own ids");

    // The cancel token's Debug is equally clean.
    let cancel_debug = format!("{:?}", CancelToken::new());
    assert!(cancel_debug.contains("cancelled"));
    for credential in [
        fixture.rec_a.credentials.token.as_str(),
        fixture.rec_b.credentials.token.as_str(),
    ] {
        assert!(!cancel_debug.contains(credential));
    }

    // Static half: the runner source contains no logging calls at all, so
    // there is no path that could log a credential.
    let runner = runner_source();
    assert_absent_ci(
        &runner,
        &[
            "println!",
            "print!",
            "eprintln!",
            "eprint!",
            "dbg!",
            "tracing",
            "log::",
        ],
        "task 325: the runner must contain no logging calls",
    );
}

// ---------------------------------------------------------------------------
// Task 326 — no isolation test uses live credentials
// ---------------------------------------------------------------------------

/// vibe.md V32 task 326: no isolation test uses live credentials. Every
/// credential in this file is minted under the synthetic prefix, the two
/// batches' sets are distinct, and the file reads no environment variables —
/// so no live credential can enter from the shell or the CI environment.
#[test]
fn task_326_all_credentials_are_synthetic_and_nothing_reads_the_environment() {
    let creds_a = fixture_credentials(CONFIG_A, "batch-a");
    let creds_b = fixture_credentials(CONFIG_B, "batch-b");

    let credentials = [
        ("batch a token", creds_a.token.as_str()),
        (
            "batch a signing secret",
            creds_a
                .signing_secret
                .as_deref()
                .expect("fixture signing secret"),
        ),
        ("batch b token", creds_b.token.as_str()),
        (
            "batch b signing secret",
            creds_b
                .signing_secret
                .as_deref()
                .expect("fixture signing secret"),
        ),
        ("batch a planted secret", SECRET_A),
    ];
    for (name, credential) in credentials {
        assert!(
            credential.starts_with(SYNTHETIC_PREFIX),
            "{name} must be synthetic, got {credential:?}"
        );
    }
    assert_ne!(
        creds_a, creds_b,
        "the two batches must hold different credential sets"
    );

    // The prefix check is discriminative: a non-synthetic token fails it.
    let not_synthetic = "provider-issued-token-1234567890";
    assert!(!not_synthetic.starts_with(SYNTHETIC_PREFIX));

    // Mechanical half: this file reads no environment variables, so no live
    // credential can enter through the environment. The needles are assembled
    // from fragments so this source file never contains them itself.
    let source = this_source();
    for needle in [
        format!("{}{}", "env::", "var"),
        format!("{}{}{}", "env::", "var", "_os"),
        format!("{}{}", "std::", "env"),
    ] {
        assert!(
            !source.contains(&needle),
            "task 326: this file must not read the environment, found {needle:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 327 — no-mock audit for the runner source
// ---------------------------------------------------------------------------

/// vibe.md V32 task 327: no-mock audit for the runner source. `src/runner.rs`
/// is read from disk and audited: no `todo!`/`unimplemented!`, no skip-style
/// deferral comments, no mock/fake/stub paths — and the only `ItemExecutor`
/// impl in the file lives behind `#[cfg(test)]`.
#[test]
fn task_327_no_mock_audit_of_runner_source() {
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

    // No deferred work, no skip comments, no mock paths.
    assert_absent_ci(
        &runner,
        &[
            "todo",
            "unimplemented",
            "fixme",
            "xxx",
            "hack",
            "mock",
            "fake",
            "stub",
            "skip",
        ],
        "no-mock audit (task 327): the runner must contain no deferred or mock paths",
    );

    // Test doubles live under `#[cfg(test)]` only: the single `ItemExecutor`
    // impl in the file must appear after the last `#[cfg(test)]` gate.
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
// Task 328 — secret scan for the isolation fixtures
// ---------------------------------------------------------------------------

/// vibe.md V32 task 328: secret scan for the isolation fixtures. Every
/// fixture this file plants (the two config tables, batch A's planted
/// secret, the loaded credential values) and the whole test source carry no
/// live-token shapes; the scan is proven non-vacuous with runtime-built
/// positive controls.
#[test]
fn task_328_secret_scan_for_isolation_fixtures() {
    let creds_a = fixture_credentials(CONFIG_A, "batch-a");
    let creds_b = fixture_credentials(CONFIG_B, "batch-b");

    // Negative controls: the synthetic fixtures are not live-shaped.
    for (name, text) in [
        ("CONFIG_A", CONFIG_A.to_string()),
        ("CONFIG_B", CONFIG_B.to_string()),
        ("SECRET_A", SECRET_A.to_string()),
        ("batch a token", creds_a.token.clone()),
        ("batch b token", creds_b.token.clone()),
    ] {
        assert!(
            !contains_live_shape(&text),
            "{name}: live-token shape in an isolation fixture"
        );
    }

    // The whole test source is clean too (the scanner assembles its shapes
    // from fragments, so this file never contains one itself).
    let source = this_source();
    assert!(
        !contains_live_shape(&source),
        "task 328: live-token shape in this file"
    );

    // Positive controls: each shape family is really detected. Every pattern
    // is built at runtime so no live-shaped literal exists in this file.
    assert!(contains_live_shape(&format!(
        "{}{}{}",
        "AK", "IA", "123456789012"
    )));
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
        "{}{}{}",
        "AI", "za", "1234567890abcdef"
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
    // And the synthetic fixtures are not false positives.
    assert!(!contains_bearer_credential(&creds_a.token));
}

// ---------------------------------------------------------------------------
// Task 329 — isolation surviving adapter failover
// ---------------------------------------------------------------------------

/// vibe.md V32 task 329: isolation surviving adapter failover. Batch A's
/// executor fails EVERY item (its adapter is down) while batch B's succeeds;
/// both run concurrently. A's failure is contained — typed per-item errors,
/// `fatal` stays `None` — and B completes all-`Done` with its full
/// trajectory set, untouched by A's failure markers.
#[test]
fn task_329_adapter_failure_in_one_batch_does_not_affect_the_other() {
    let mut fixture = IsolationFixture::with_counts(3, 3, false);
    fixture.rec_a.fail_items = vec!["a0", "a1", "a2"];
    fixture.rec_b.slow_ms = 40; // keep B in flight while A fails

    let ((report_a, seen_a), (report_b, seen_b)) = run_two_batches(&fixture);

    // A: every item failed with the typed per-item error; the run itself was
    // neither fatal nor cancelled.
    assert_eq!(seen_a, ids("a", 3));
    for r in &report_a.results {
        assert_eq!(r.state, JobState::Failed, "item {} must fail", r.id);
        let error = r
            .error
            .as_deref()
            .unwrap_or_else(|| panic!("item {} must carry an error", r.id));
        assert!(
            error.contains("adapter down"),
            "the typed failure reason must survive, got {error:?}"
        );
    }
    assert!(report_a.fatal.is_none(), "per-item errors are not fatal");
    assert!(!report_a.cancelled && !report_a.budget_exhausted);

    // A's failure records stay in A's own directory, as Failed outcomes.
    assert_eq!(
        dir_file_names(fixture.dir_a()),
        vec!["a0.json", "a1.json", "a2.json"]
    );
    for id in ids("a", 3) {
        let t = Trajectory::read(&fixture.dir_a().join(format!("{id}.json")))
            .expect("A's trajectory must be readable");
        assert!(
            matches!(t.outcome, ItemOutcome::Failed(_)),
            "A's failed item must record a Failed outcome"
        );
    }

    // B: completely unaffected — all Done, with usage, fatal-free.
    assert_eq!(seen_b, ids("b", 3));
    for r in &report_b.results {
        assert_eq!(
            r.state,
            JobState::Done,
            "B's item {} must be unaffected by A's failure",
            r.id
        );
        assert!(r.usage.is_some(), "B's item {} must report usage", r.id);
    }
    assert!(report_b.fatal.is_none());
    assert!(!report_b.cancelled && !report_b.budget_exhausted);

    // B's directory holds exactly B's trajectories and none of A's failure
    // markers.
    assert_eq!(
        dir_file_names(fixture.dir_b()),
        vec!["b0.json", "b1.json", "b2.json"]
    );
    for id in ids("b", 3) {
        let t = Trajectory::read(&fixture.dir_b().join(format!("{id}.json")))
            .expect("B's trajectory must be readable");
        assert_eq!(t.outcome, ItemOutcome::Done);
    }
    let b_disk = dir_concatenated(fixture.dir_b());
    assert!(
        !b_disk.contains("adapter down"),
        "A's failure marker crossed into B's directory"
    );
    assert!(
        !b_disk.contains("batch-a"),
        "A's run marker crossed into B's directory"
    );
}

/// vibe.md V32 task 329 (fatal variant): one batch's executor fails
/// fatally, stopping ITS OWN scheduling; the other batch still completes
/// all-`Done`. The fatal never leaves its own run.
#[test]
fn task_329_fatal_in_one_batch_does_not_poison_the_other() {
    let mut fixture = IsolationFixture::with_counts(4, 3, false);
    fixture.rec_a.fatal_item = Some("a1");
    // a2 stays in flight while the fatal is processed, so the scheduler's
    // stop lands before a3 could ever be dispatched.
    fixture.rec_a.slow_ms = 60;
    fixture.rec_b.slow_ms = 30;

    let ((report_a, _), (report_b, seen_b)) = run_two_batches(&fixture);

    // A: the fatal stopped A's own scheduling.
    assert_eq!(
        report_a.fatal.as_deref(),
        Some("fatal adapter fault on batch-a"),
        "the fatal must be reported on A's own run"
    );
    assert_eq!(report_a.results[0].state, JobState::Done);
    assert_eq!(report_a.results[1].state, JobState::Failed);
    assert_eq!(
        report_a.results[1].error.as_deref(),
        Some("fatal adapter fault on batch-a")
    );
    // a2 either finished (in-flight items are allowed to finish) or was
    // never scheduled; a3 must never have started.
    assert!(matches!(
        report_a.results[2].state,
        JobState::Done | JobState::Queued
    ));
    assert_eq!(
        report_a.results[3].state,
        JobState::Queued,
        "a3 must never have been dispatched after the fatal"
    );
    assert!(!report_a.cancelled && !report_a.budget_exhausted);

    // B: completely unaffected by A's fatal.
    assert_eq!(seen_b, ids("b", 3));
    assert!(
        report_b.results.iter().all(|r| r.state == JobState::Done),
        "the healthy batch must complete all-Done"
    );
    assert!(report_b.fatal.is_none(), "A's fatal must not leak into B");
    assert!(!report_b.cancelled && !report_b.budget_exhausted);

    // The fatal never left A's directory: B's dir is exactly B's own files
    // and carries no fatal marker.
    assert_eq!(
        dir_file_names(fixture.dir_b()),
        vec!["b0.json", "b1.json", "b2.json"]
    );
    let b_disk = dir_concatenated(fixture.dir_b());
    assert!(
        !b_disk.contains("fatal"),
        "A's fatal marker crossed into B's directory"
    );
    assert!(
        !b_disk.contains("batch-a"),
        "A's run marker crossed into B's directory"
    );

    // A's own directory holds a0's and a1's trajectories and never a3's.
    let a_files = dir_file_names(fixture.dir_a());
    assert!(a_files.contains(&"a0.json".to_string()));
    assert!(a_files.contains(&"a1.json".to_string()));
    assert!(
        !a_files.contains(&"a3.json".to_string()),
        "a3 must never have executed"
    );
}

// ---------------------------------------------------------------------------
// Task 330 — isolation limits and residual risks
// ---------------------------------------------------------------------------

/// vibe.md V32 task 330: the isolation limits and residual risks recorded in
/// this file's module docs, re-checked so the documented limits cannot rot,
/// and the two ignored executable specs stay present.
#[test]
fn task_330_documented_isolation_limits_still_hold() {
    let source = this_source();
    for limit in [
        "No run-scoped credential binding",
        "Redaction is caller-invoked",
        "No automatic cross-batch leak detection",
        "MAX_ITEMS is the only quota",
        "No retry or failover policy in the runner",
        "No live credentials",
    ] {
        assert!(
            source.contains(limit),
            "task 330: the module docs must keep documenting the limit {limit:?}"
        );
    }
    for spec in [
        "task_321_gap_run_scoped_credential_binding_must_be_built",
        "task_322_gap_redaction_enforced_write_must_be_built",
    ] {
        assert!(
            source.contains(spec),
            "task 330: the ignored executable spec {spec} must stay present"
        );
    }
}

// ---------------------------------------------------------------------------
// Documented, ignored executable specs for the missing infrastructure
// ---------------------------------------------------------------------------

/// vibe.md V32 task 321 — documented gap, executable spec. There is NO
/// run-scoped credential binding in the crate: nothing binds a credential
/// set to one `run_batch` call, and nothing detects two runs sharing one
/// executor. Isolation holds here only because this test builds separate
/// recorders. MUST BE BUILT: `hermes_batch::runner::RunScope` — a binding of
/// one credential set to one run, so a run physically cannot observe another
/// run's credentials:
///
/// ```ignore
/// let scope_a = RunScope::bind(creds_a);
/// let scope_b = RunScope::bind(creds_b);
/// assert!(scope_a.rejects(&creds_b));
/// assert!(RunScope::detect_shared_executor(&scope_a, &scope_b).is_err());
/// ```
#[test]
#[ignore = "run-scoped credential isolation does not exist yet (vibe.md V32 task 321 gap)"]
fn task_321_gap_run_scoped_credential_binding_must_be_built() {
    panic!(
        "RunScope does not exist in hermes_batch::runner; this ignored test is the \
         executable spec for it: bind one credential set to one run_batch call and \
         reject use of another run's credentials"
    );
}

/// vibe.md V32 task 322 — documented gap, executable spec. Redaction is
/// caller-invoked: `write_atomic` writes whatever it is given, so a caller
/// that forgets `redact_secrets` can persist a credential. MUST BE BUILT: an
/// enforced write path — e.g. `Trajectory::write_atomic_checked` — that
/// refuses to persist a payload still carrying credential-shaped data:
///
/// ```ignore
/// let t = trajectory_with_planted_secret();
/// assert!(matches!(
///     t.write_atomic_checked(&path),
///     Err(TrajectoryError::UnredactedSecret { .. })
/// ));
/// ```
#[test]
#[ignore = "an enforced redaction-on-write path does not exist yet (vibe.md V32 task 322 gap)"]
fn task_322_gap_redaction_enforced_write_must_be_built() {
    panic!(
        "no enforced redaction-on-write exists in hermes_batch::trajectories; this \
         ignored test is the executable spec for it: a write path that refuses \
         credential-shaped payloads with a typed error instead of writing them"
    );
}
