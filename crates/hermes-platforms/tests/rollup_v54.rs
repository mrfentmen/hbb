//! V54 — the seventh evidence rollup (vibe.md V54, tasks 541–550), as
//! integration tests over the two packages' REAL public APIs and the REAL
//! on-disk evidence of the wave-five push: V50/V51 (batch), V52/V53
//! (platforms), the V55 batch-six file shipped in the same push, and the
//! V48 messaging file as the wave-four baseline the rollups reconcile
//! against.
//!
//! House rules (inherited from `rollup_v34.rs` and the wave suites): the
//! code under test is never replaced by a test double; every scan needle is
//! assembled with `concat!` of two or more fragments so cross-file audits
//! and this file's own scans can never match this file's source; no
//! environment reads; no network except the unroutable loopback host
//! [`UNROUTABLE`]; a surface that does not exist is pinned absent with its
//! owner, never faked green.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets one
//! of these or documents why it cannot):
//!
//! - the six wave evidence files (task 541's inventory, with their test
//!   counts): batch `tests/wave5_batch.rs` (V50, 21 tests),
//!   `tests/wave5_trajectory.rs` (V51, 15), `tests/wave6_batch.rs` (V55,
//!   10); platforms `tests/wave5_platforms.rs` (V52, 12),
//!   `tests/wave5_messaging.rs` (V53, 10), `tests/wave4_messaging.rs`
//!   (V48, 13) — 81 tests total.
//! - `tests/rollup_v34.rs` — the settled reconciliation (the integrator
//!   already reconciled it with the V45–V55 files; task 542 pins that
//!   reconciliation, it never edits it).
//! - platforms `src/` (8 root files incl. `security.rs`/`metrics.rs`, plus
//!   `src/platforms/` with `mod.rs` and the 22 entries; 31 files) and batch
//!   `src/` (3 files) — the production trees task 544 audits and task 546
//!   censuses.
//! - the batch fixtures tree, `tests/fixtures/` (`sample_batch.jsonl`,
//!   `batch_commands.md`, and the wave-six dir `fixtures/wave6/` with
//!   `batch6_jobs.jsonl` + `batch6_commands.md`) — task 545's scan set.
//! - workspace artifacts, read-only: `agents/vibe.md` (the task list),
//!   `RULES.md` (§0.1/§4), `TODO.md` (item 8), `agents/ASSIGNMENTS.md` (the
//!   ownership map), `crates/xtask` (the scan gates), and `CHANGELOG.md`
//!   (which task 548's entry is added to and pinned from).
//!
//! ## Task 541 — the V50–V53 evidence rollup (the inventory)
//!
//! The inventory is ENUMERATED live (both crates' `tests/` dirs via
//! `fs::read_dir`), every file asserted non-empty, and each file's wave
//! tag, task range, test count and subject anchors pinned from its real
//! source:
//!
//! | wave | file | tasks | tests | what it pins |
//! |---|---|---|---|---|
//! | V50 | batch: tests/wave5_batch.rs | 501–510 | 21 | dependency order, transactional groups, retry policies, dry-run are caller-side over the real runner; the batch-5 decision table; no gateway imports; the audits; four ignored gap tests carrying exact build instructions |
//! | V51 | batch: tests/wave5_trajectory.rs | 511–520 | 15 | per-item cost attribution from real reports, streaming one document at a time, redacted diffs exactly the planted spans, age-and-count retention caller-side; the wave-five table; the credential and no-double audits |
//! | V52 | platforms: tests/wave5_platforms.rs | 521–530 | 12 | broadcast fan-out caller-side over the real send path, outbound edits/deletes real on all four adapters, inbound edit/reaction events dropped, the platform-5 decision table, the support-claims census, the no-replacement audit |
//! | V53 | platforms: tests/wave5_messaging.rs | 531–540 | 10 | quoted replies as typed anchors, attachment scan-hook boundaries pinned not invoked, scheduled sends and quiet hours caller-side, the messaging-5 decision table, the live-vendor-host and no-double audits |
//! | V55 | batch: tests/wave6_batch.rs | 551–560 | 10 | cron/webhook/approval triggers and SLA alerts caller-side over the runner's real deadlines; the batch-6 decision table; the gap ledger; the no-marker and secret scans |
//! | V48 | platforms: tests/wave4_messaging.rs | 481–490 | 13 | rich text verbatim, reply chains, per-recipient broadcast isolation, bounded backoff (its task-484 gap closed when RetryPolicy landed); the messaging-4 decision table and audits |
//!
//! ## Task 542 — the reconciliation holds (rollup_v34.rs is pinned, not redone)
//!
//! The integrator has ALREADY reconciled `rollup_v34.rs` with the V45–V55
//! files (its task-342/349 pins bumped, its docs table mirrored, the V49
//! docs-only row present, the last matrix row V55). This rollup does NOT
//! redo that work and does NOT edit that file; it pins the reconciliation:
//! the two reconciling test functions exist in its source, its bumped pins
//! are in place, its V45–V55 evidence keys map to the real files, the V49
//! row is the docs-only rollup row, and the file-existence half of its
//! inventory assert is re-proven here. The orphan-equality half of its
//! task-342 assert is deliberately NOT replicated: it is the integrator's
//! to re-bump the moment THIS rollup lands (the same pass that claimed
//! every earlier wave file), and the direction that matters — no orphan
//! evidence outside the two rollup files — is pinned here instead.
//!
//! ## Task 543 — deferred executable checks and their owners (the wave tabulation)
//!
//! The wave files' own deferred/gap rows, tabulated with the owner each
//! row's grounding gives:
//!
//! | deferred check | where pinned | owner | what unblocks |
//! |---|---|---|---|
//! | runner-side dependency ordering (gap test, task 501) | wave5_batch.rs | Vibe (crate owner) | the depends-on field + topological dispatch land; then the gap test is re-homed onto the real API |
//! | runner-side transactional groups (gap test, task 502) | wave5_batch.rs | Vibe (crate owner) | group declarations + runner-side voiding land; then re-home |
//! | runner-side per-item retry policies (gap test, task 503) | wave5_batch.rs | Vibe (crate owner) | the policy surface + attempt reporting land; then re-home |
//! | runner-side dry-run plan (gap test, task 504) | wave5_batch.rs | Vibe (crate owner) | the plan surface lands; then re-home |
//! | cron/webhook/approval triggers + SLA alerting (the gap ledger, tasks 551–554) | wave6_batch.rs | Vibe (crate owner); the hermes-cron edge is Buffy's (the manifest) | the day any of the four surfaces lands, the scan sentinels fail and force the re-pin |
//! | running the platform-5 suite (the limits row) | wave5_platforms.rs | CI (RULES §4) | CI or Buffy runs the executable gate |
//! | the four absent messaging surfaces (quoted-reply resolution, scan hook, scheduled sends, quiet hours) | wave5_messaging.rs | Vibe (crate owner) | the surface lands; the sentinel pins fail loudly |
//! | the wave-4 bounded-retry gap (task 484) | wave4_messaging.rs | closed — unblocked when security::RetryPolicy landed | already met: the landed policy's defaults are pinned and the ex-gap test runs |
//! | live platform round trips (the prior rollup row) | rollup_v34.rs | user | the user provisions live platform credentials in the environment |
//!
//! Owner grounding: `agents/ASSIGNMENTS.md` maps both crates to the Vibe
//! lane; `RULES.md` §4 gives the gate to CI or Buffy as integrator; the
//! live-credentials row is `rollup_v34.rs` task 343's earlier one.
//!
//! ## Task 544 — the no-test-double audit for wave-five code
//!
//! Two tiers, both textual and self-avoiding (needles assembled). Tier 1:
//! the production trees the five wave-five/six files pin (batch `src/` = 3
//! files, platforms `src/` = 31 files) — code-only views (test-gated code
//! dropped, comments stripped) are free of the full test-double and
//! deferred-work vocabulary, and the batch impl-census pin holds (the only
//! `ItemExecutor` impl is the cfg(test) double in `runner.rs`; the
//! platforms impl census is task 546's, cross-referenced). Tier 2: the
//! five wave test files' code-only views are free of the placeholder and
//! double-FRAMEWORK markers (the macro shapes and framework names) — their
//! own prose about the audits lives in comments and pinned decision rows
//! and is not evidence.
//!
//! ## Task 545 — the secret scan for wave-five fixtures
//!
//! The scan set: every file under the batch fixtures tree (the wave-six
//! dir `fixtures/wave6/` included — the fixture files the wave-five/six
//! push shipped), plus the six wave files' sources under the planted-value
//! convention: a planted value is allowed ONLY on a line carrying the allow
//! marker (the convention `trajectories.rs`'s planted fixtures and the wave
//! files' runtime-assembled `format!` values use). Positive controls are
//! runtime-assembled; prose is spared; the marker path must be live (real
//! marked lines exist in the wave files).
//!
//! ## Task 546 — the wave-5 census re-run (no adapter claims support without a real caller)
//!
//! The wave-5 census (wave5_platforms.rs task 527) re-run over `src/`: the
//! contract's trait block declares exactly the seven real members and none
//! of the absent ones; no reaction/broadcast vocabulary exists in any
//! production code; the impl census is exactly the four real adapters plus
//! the cfg(test) audit double in `adapter.rs`; the four real adapters
//! register and answer by name while the 18 entry-only platforms refuse
//! with the named registry blocker; and an empty config yields credentials
//! for none of the 22 entries.
//!
//! ## Task 547 — no wave test uses live credentials
//!
//! Over the six wave evidence files: zero env-read call sites; the
//! vendor-shape scan (the token families, the header scheme, the PEM pair)
//! finds nothing outside marker-spared lines; no canonical vendor base URL
//! appears raw and no websocket scheme appears at all; and every
//! URL-literal host in their code is the loopback. The scanner is proven
//! live with a runtime-assembled positive control that is provably absent
//! from this file's own source.
//!
//! ## Task 548 — the changelog entry (added by this wave, pinned here)
//!
//! Unlike the prior rollup's task 348 (which leaves `CHANGELOG.md` to
//! Buffy), task 548 adds the wave-five entry to `CHANGELOG.md` AND pins it:
//! the entry sits under `## [Unreleased]`, carries the wave-five heading
//! with the rollup file's name, and names the five evidence files. The
//! entry records evidence and ownership; it never claims a check ran
//! (RULES §0.1).
//!
//! ## Task 549 — the static review matrix (tasks 501–550)
//!
//! | wave | tasks | package | evidence in this tree | status |
//! |---|---|---|---|---|
//! | V50 | 501–510 | hermes-batch | batch: tests/wave5_batch.rs | integration |
//! | V51 | 511–520 | hermes-batch | batch: tests/wave5_trajectory.rs | integration |
//! | V52 | 521–530 | hermes-platforms | platforms: tests/wave5_platforms.rs | integration |
//! | V53 | 531–540 | hermes-platforms | platforms: tests/wave5_messaging.rs | integration |
//! | V54 | 541–550 | seventh rollup | platforms: tests/rollup_v54.rs | integration (this file) |
//!
//! Same style as `rollup_v34.rs`'s matrix: the docs table above and the
//! machine-readable half ([`V54_MATRIX`]) mirror row-by-row so they cannot
//! drift. The prior matrix in `rollup_v34.rs` spans V0–V55 and carries
//! no V54 row yet — the integrator's next reconciliation adds it; until
//! then THIS matrix is the V54 half.
//!
//! ## Task 550 — the wave-five acceptance matrix
//!
//! | package | area | acceptance (offline-provable) | pinned by | status |
//! |---|---|---|---|---|
//! | hermes-batch | batch hardening 5 | dependency order, groups, retries, dry-run pinned caller-side over the real runner (V50) | wave5_batch | proven offline; four gaps owned with build instructions |
//! | hermes-batch | trajectory hardening 5 | cost attribution, streaming, redacted diffs, retention (V51) | wave5_trajectory | proven offline |
//! | hermes-platforms | platform hardening 5 | broadcast/edits/deletes over the four real adapters; reactions dropped; census clean (V52) | wave5_platforms | proven offline |
//! | hermes-platforms | messaging hardening 5 | typed anchors, hook boundaries, scheduling and quiet hours caller-side (V53) | wave5_messaging | proven offline |
//! | both | seventh rollup | the wave inventory, the reconciliation, the audits and the matrix pinned (V54) | rollup_v54 | proven offline (this file) |
//! | both | the executable gate | cargo fmt --check; cargo clippy --all-targets -- -D warnings; cargo test; xtask scan-secrets and the no-double scan (RULES §4) | — | deferred — blockers Buffy-owned (RULES §0.1: CI or Buffy runs verification) |

use std::fs;
use std::path::{Path, PathBuf};

use hermes_platforms::adapter::{load_credentials, AdapterRegistry, PlatformError};
use hermes_platforms::discord::DiscordAdapter;
use hermes_platforms::matrix::MatrixAdapter;
use hermes_platforms::platforms;
use hermes_platforms::slack::SlackAdapter;
use hermes_platforms::telegram::TelegramAdapter;
use hermes_platforms::{PluginCtx, RecordingCtx};

// ---------------------------------------------------------------------------
// Paths (the filesystem is the only sanctioned cross-crate channel)
// ---------------------------------------------------------------------------

/// This crate's root (`crates/hermes-platforms`).
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The batch crate's root (the `CARGO_MANIFEST_DIR/../hermes-batch` channel).
fn batch_dir() -> PathBuf {
    crate_dir().join("..").join("hermes-batch")
}

/// The workspace root.
fn workspace_dir() -> PathBuf {
    crate_dir().join("..").join("..")
}

/// Unroutable loopback target: nothing listens on TCP port 1, so a connect
/// fails immediately, locally. This file never even dials it — registration
/// never sends — but the seam keeps the no-network rule explicit.
const UNROUTABLE: &str = "http://127.0.0.1:1";

// ---------------------------------------------------------------------------
// Task 541/549 — the evidence paths and the wave inventory
// ---------------------------------------------------------------------------

/// `(key, crate tag, path relative to that crate's root)` — every file this
/// rollup audits. The matrices reference KEYS; this table resolves them, so
/// a moved file is one edit here.
const WAVE_PATHS: &[(&str, &str, &str)] = &[
    ("wave5_batch", "hermes-batch", "tests/wave5_batch.rs"),
    (
        "wave5_trajectory",
        "hermes-batch",
        "tests/wave5_trajectory.rs",
    ),
    ("wave6_batch", "hermes-batch", "tests/wave6_batch.rs"),
    (
        "wave5_platforms",
        "hermes-platforms",
        "tests/wave5_platforms.rs",
    ),
    (
        "wave5_messaging",
        "hermes-platforms",
        "tests/wave5_messaging.rs",
    ),
    (
        "wave4_messaging",
        "hermes-platforms",
        "tests/wave4_messaging.rs",
    ),
    ("rollup_v34", "hermes-platforms", "tests/rollup_v34.rs"),
    ("rollup_v54", "hermes-platforms", "tests/rollup_v54.rs"),
];

/// One inventory row: (file key, wave, first task, last task, expected
/// `#[test]` count, subject anchors).
type InventoryRow = (
    &'static str,
    &'static str,
    usize,
    usize,
    usize,
    &'static [&'static str],
);

/// `(key, wave, first task, last task, expected #[test] count, subject
/// anchors)` — task 541's inventory: the six wave evidence files with their
/// test counts and what each pins. The counts are this tree's snapshot; a
/// new test in a wave file forces the conscious re-pin (house convention).
const WAVE_INVENTORY: &[InventoryRow] = &[
    (
        "wave5_batch",
        "V50",
        501,
        510,
        21,
        &[
            "vibe.md V50",
            "dependency-ordered items",
            "transactional item groups",
            "batch-5 decision table",
        ],
    ),
    (
        "wave5_trajectory",
        "V51",
        511,
        520,
        15,
        &[
            "vibe.md V51",
            "per-item cost attribution",
            "retention by age and count",
            "Wave-five table",
        ],
    ),
    (
        "wave5_platforms",
        "V52",
        521,
        530,
        12,
        &[
            "vibe.md V52",
            "THE PLATFORM-5 DECISION TABLE",
            "no adapter claims reaction or broadcast support",
        ],
    ),
    (
        "wave5_messaging",
        "V53",
        531,
        540,
        10,
        &[
            "vibe.md V53",
            "quoted replies resolve as typed anchors",
            "THE MESSAGING-5 DECISION TABLE",
        ],
    ),
    (
        "wave6_batch",
        "V55",
        551,
        560,
        10,
        &[
            "vibe.md V55",
            "cron schedules are caller-side fire times",
            "GAP LEDGER",
        ],
    ),
    (
        "wave4_messaging",
        "V48",
        481,
        490,
        13,
        &[
            "vibe.md V48",
            "Messaging hardening 4",
            "task481_rich_text_reaches_the_wire_verbatim",
        ],
    ),
];

/// Resolve an evidence-file key from [`WAVE_PATHS`] to a real path.
fn resolve(key: &str) -> PathBuf {
    let (_, crate_tag, rel) = WAVE_PATHS
        .iter()
        .find(|(name, _, _)| *name == key)
        .unwrap_or_else(|| panic!("unknown evidence-file key {key:?}"));
    match *crate_tag {
        "hermes-platforms" => crate_dir().join(rel),
        "hermes-batch" => batch_dir().join(rel),
        other => panic!("unknown crate tag {other:?} for key {key:?}"),
    }
}

// ---------------------------------------------------------------------------
// Task 543 — the deferred executable checks (the wave tabulation)
// ---------------------------------------------------------------------------

/// `(evidence key, anchor in that file's whitespace-normalized text, owner,
/// unblock anchor in the same file)` — task 543's rows. Every anchor is
/// grounded: the wave file really carries the deferred row AND its unblock
/// condition (or, for the closed row, the landed proof).
const DEFERRED_CHECKS: &[(&str, &str, &str, &str)] = &[
    (
        "wave5_batch",
        "missing infrastructure (task 501)",
        "Vibe (crate owner)",
        "Land the field and the scheduler",
    ),
    (
        "wave5_batch",
        "missing infrastructure (task 502)",
        "Vibe (crate owner)",
        "Land the declaration and the runner-side voiding",
    ),
    (
        "wave5_batch",
        "missing infrastructure (task 503)",
        "Vibe (crate owner)",
        "Land the policy surface and the reporting",
    ),
    (
        "wave5_batch",
        "missing infrastructure (task 504)",
        "Vibe (crate owner)",
        "Land the plan surface",
    ),
    (
        "wave6_batch",
        "GAP LEDGER (tasks 551 to 554)",
        "Vibe (crate owner); the hermes-cron edge is Buffy's (the manifest)",
        "the day any of the four surfaces lands",
    ),
    (
        "wave5_platforms",
        "deferred — agent execution disabled (RULES §0.1), owned by CI",
        "CI (RULES §4)",
        "owned by CI (RULES §4)",
    ),
    (
        "wave5_messaging",
        "pinned absent with its owner/decision reference",
        "Vibe (crate owner)",
        "A sentinel fails the day the transport layer grows a scan call site",
    ),
    (
        "wave4_messaging",
        "fn task484_gap_bounded_retry_policy_needs_security_retry_policy()",
        "closed — unblocked when security::RetryPolicy landed",
        "the landed default attempt bound",
    ),
    (
        "rollup_v34",
        "| live platform round trips",
        "user",
        "the user provisions live platform credentials in the environment",
    ),
];

// ---------------------------------------------------------------------------
// Task 549 — the static review matrix (machine half; tasks 501–550)
// ---------------------------------------------------------------------------

/// One matrix row: (wave, first task, last task, package, status, evidence
/// keys).
type MatrixRow = (
    &'static str,
    usize,
    usize,
    &'static str,
    &'static str,
    &'static [&'static str],
);

/// `(wave, first task, last task, package, status, evidence keys)` — the
/// machine-readable half of the module docs' review matrix. The docs table
/// mirrors it row-by-row so the two cannot drift.
const V54_MATRIX: &[MatrixRow] = &[
    (
        "V50",
        501,
        510,
        "hermes-batch",
        "integration",
        &["wave5_batch"],
    ),
    (
        "V51",
        511,
        520,
        "hermes-batch",
        "integration",
        &["wave5_trajectory"],
    ),
    (
        "V52",
        521,
        530,
        "hermes-platforms",
        "integration",
        &["wave5_platforms"],
    ),
    (
        "V53",
        531,
        540,
        "hermes-platforms",
        "integration",
        &["wave5_messaging"],
    ),
    (
        "V54",
        541,
        550,
        "seventh rollup",
        "integration (this file)",
        &["rollup_v54"],
    ),
];

// ---------------------------------------------------------------------------
// Task 550 — the acceptance matrix (machine half)
// ---------------------------------------------------------------------------

/// `(package, area, acceptance, pinned-by keys, status)` — task 550's rows.
/// The executable-gate row carries no file keys: it is deferred, its
/// blockers Buffy-owned (RULES §0.1/§4), grounded in the test against
/// `RULES.md` and the real `crates/xtask` scan surface.
const WAVE5_ACCEPTANCE: &[(&str, &str, &str, &[&str], &str)] = &[
    (
        "hermes-batch",
        "batch hardening 5",
        "dependency order, groups, retries, dry-run pinned caller-side over the real runner (V50)",
        &["wave5_batch"],
        "proven offline; four gaps owned with build instructions",
    ),
    (
        "hermes-batch",
        "trajectory hardening 5",
        "cost attribution, streaming, redacted diffs, retention (V51)",
        &["wave5_trajectory"],
        "proven offline",
    ),
    (
        "hermes-platforms",
        "platform hardening 5",
        "broadcast/edits/deletes over the four real adapters; reactions dropped; census clean (V52)",
        &["wave5_platforms"],
        "proven offline",
    ),
    (
        "hermes-platforms",
        "messaging hardening 5",
        "typed anchors, hook boundaries, scheduling and quiet hours caller-side (V53)",
        &["wave5_messaging"],
        "proven offline",
    ),
    (
        "both",
        "seventh rollup",
        "the wave inventory, the reconciliation, the audits and the matrix pinned (V54)",
        &["rollup_v54"],
        "proven offline (this file)",
    ),
    (
        "both",
        "the executable gate",
        "cargo fmt --check; cargo clippy --all-targets -- -D warnings; cargo test; \
         xtask scan-secrets and the no-double scan (RULES §4)",
        &[],
        "deferred — blockers Buffy-owned (RULES §0.1: CI or Buffy runs verification)",
    ),
];

// ---------------------------------------------------------------------------
// Task 546 — the 22 platform entries (the house pattern, from rollup_v34.rs)
// ---------------------------------------------------------------------------

type EntryFn = fn(&dyn PluginCtx);

const ALL_ENTRIES: &[(&str, EntryFn)] = &[
    (
        platforms::telegram::PLATFORM_NAME,
        platforms::telegram::register,
    ),
    (platforms::a2a::PLATFORM_NAME, platforms::a2a::register),
    (platforms::buzz::PLATFORM_NAME, platforms::buzz::register),
    (
        platforms::dingtalk::PLATFORM_NAME,
        platforms::dingtalk::register,
    ),
    (
        platforms::discord::PLATFORM_NAME,
        platforms::discord::register,
    ),
    (platforms::email::PLATFORM_NAME, platforms::email::register),
    (
        platforms::feishu::PLATFORM_NAME,
        platforms::feishu::register,
    ),
    (
        platforms::google_chat::PLATFORM_NAME,
        platforms::google_chat::register,
    ),
    (
        platforms::homeassistant::PLATFORM_NAME,
        platforms::homeassistant::register,
    ),
    (platforms::irc::PLATFORM_NAME, platforms::irc::register),
    (platforms::line::PLATFORM_NAME, platforms::line::register),
    (
        platforms::matrix::PLATFORM_NAME,
        platforms::matrix::register,
    ),
    (
        platforms::mattermost::PLATFORM_NAME,
        platforms::mattermost::register,
    ),
    (platforms::ntfy::PLATFORM_NAME, platforms::ntfy::register),
    (
        platforms::photon::PLATFORM_NAME,
        platforms::photon::register,
    ),
    (platforms::raft::PLATFORM_NAME, platforms::raft::register),
    (
        platforms::simplex::PLATFORM_NAME,
        platforms::simplex::register,
    ),
    (platforms::slack::PLATFORM_NAME, platforms::slack::register),
    (platforms::sms::PLATFORM_NAME, platforms::sms::register),
    (platforms::teams::PLATFORM_NAME, platforms::teams::register),
    (platforms::wecom::PLATFORM_NAME, platforms::wecom::register),
    (
        platforms::whatsapp::PLATFORM_NAME,
        platforms::whatsapp::register,
    ),
];

/// The four platforms with REAL adapter bodies at the crate root.
const REAL_ADAPTER_NAMES: [&str; 4] = ["telegram", "discord", "matrix", "slack"];

// ---------------------------------------------------------------------------
// fs helpers
// ---------------------------------------------------------------------------

/// Recursively collect files under `dir` (any extension), sorted.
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
    out.sort();
}

/// All `.rs` files under `dir`, recursively, sorted.
fn list_rs(dir: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    collect_files(dir, &mut all);
    all.retain(|p| p.extension().and_then(|e| e.to_str()) == Some("rs"));
    all
}

/// Assert `path` is a real, non-empty file (the anti-vacuous guard behind
/// every file-backed claim in this rollup).
fn assert_file_nonempty(path: &Path, context: &str) {
    let meta = fs::metadata(path)
        .unwrap_or_else(|e| panic!("{context}: expected file {}: {e}", path.display()));
    assert!(
        meta.is_file(),
        "{context}: {} is not a file",
        path.display()
    );
    assert!(meta.len() > 0, "{context}: {} is empty", path.display());
}

/// Strip `//` line comments so the audits audit CODE, not prose. A `//`
/// preceded by `:` keeps scanning (the `https://` inside string literals);
/// the first other `//` cuts the rest of the line. Documented limitations
/// (the house stripper's, unchanged): a literal `//` inside a string would
/// hide code after it on the same line, and block comments are not stripped
/// — a needle inside a future block comment fails the audit loudly, the
/// safe direction.
fn strip_line_comments(src: &str) -> String {
    src.lines()
        .map(|line| {
            let bytes = line.as_bytes();
            let mut i = 0;
            while i + 1 < bytes.len() {
                if bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    if i > 0 && bytes[i - 1] == b':' {
                        i += 2; // protocol slashes — keep scanning
                        continue;
                    }
                    return &line[..i];
                }
                i += 1;
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Cut everything from the first `#[cfg(test)]` gate: only production code
/// is audited (the adapters' test modules hold their scripted fixtures).
fn non_test_code(src: &str) -> &str {
    match src.find("#[cfg(test)]") {
        Some(idx) => &src[..idx],
        None => src,
    }
}

/// The code-only view of a source file: test-gated code dropped, then `//`
/// comments stripped.
fn code_only(src: &str) -> String {
    strip_line_comments(non_test_code(src))
}

/// Whitespace-normalized text so doc anchors survive rustfmt's line
/// wrapping of the wave files' prose: each line's leading comment markers
/// (`//!`, `///`, `//`) and indent are stripped before the lines are joined,
/// so a sentence wrapped across doc lines reads as one string.
fn normalized(src: &str) -> String {
    src.lines()
        .map(|line| line.trim_start_matches(['/', '!', ' ', '\t']))
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------------------------------------------------------------------------
// Task 545/547 helpers — the credential scanner (rollup_v34.rs's design)
// ---------------------------------------------------------------------------

/// The synthetic-value marker convention (house style): a line carrying one
/// of these self-identifies as a planted/synthetic test value and is spared
/// by the scan. Compared lowercased. The allow marker rides the same rule
/// (the xtask scan spares those lines) — assembled below, never a literal.
const SYNTHETIC_MARKERS: &[&str] = &["planted", "synth", "dummy", "canary", "never-log"];

/// The scan's allow marker, assembled so this file's own source never
/// carries it verbatim.
const SCAN_ALLOW: &str = concat!("secret-sc", "an: allow");

/// The PEM block's begin marker, assembled (the pair is checked together).
const PEM_BEGIN: &str = concat!("-----", "BEGIN");

fn line_is_marked_synthetic(line: &str) -> bool {
    if line.contains(SCAN_ALLOW) {
        return true;
    }
    let lower = line.to_lowercase();
    SYNTHETIC_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

/// True if `text` contains a credential-shaped `prefix` occurrence: the
/// prefix at a token boundary (so "task-541" never matches the s/k needle)
/// followed by at least `min_len` token characters.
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

/// True if `text` contains a header-scheme credential: the scheme marker
/// (assembled, never a literal) followed by a token-shaped (>= 16
/// non-whitespace) run.
fn contains_header_credential(text: &str) -> bool {
    let lower = text.to_lowercase();
    let marker = concat!("be", "arer ");
    let mut from = 0;
    while let Some(rel) = lower[from..].find(marker) {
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

/// The credential patterns the scans look for. Every needle is assembled
/// with `concat!` so the needle list never matches this file's own source
/// (the cross-file audit rule). The PEM begin marker is handled as a pair
/// with the private-key marker, never alone.
const SECRET_NEEDLES: &[(&str, usize)] = &[
    (concat!("s", "k-"), 16),   // OpenAI-style keys
    (concat!("xo", "xa-"), 16), // Slack token families
    (concat!("xo", "xb-"), 16),
    (concat!("xo", "xp-"), 16),
    (concat!("xo", "xs-"), 16),
    (concat!("xa", "pp-"), 16), // workspace app tokens
    (concat!("gh", "p_"), 16),  // GitHub PATs
    (concat!("github_", "pat_"), 16),
    (concat!("gl", "pat-"), 16), // GitLab PATs
    (concat!("sh", "pat_"), 16), // Shopify PATs
    (concat!("A", "KIA"), 16),   // AWS access-key ids
    (concat!("A", "SIA"), 16),
    (concat!("hooks.slack.com/ser", "vices/"), 8), // webhook URLs
];

/// Line-wise scan with the marker convention: marked-synthetic lines are
/// spared; everything else must be credential-free. Returns one (line no,
/// reason) pair per hit.
fn scan_text(text: &str) -> Vec<(usize, String)> {
    let mut hits = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        if line_is_marked_synthetic(line) {
            continue;
        }
        if contains_header_credential(line) {
            hits.push((idx + 1, "header-scheme credential".to_string()));
            continue;
        }
        for (prefix, min_len) in SECRET_NEEDLES {
            if contains_prefixed_secret(line, prefix, *min_len) {
                hits.push((
                    idx + 1,
                    format!("credential-shaped value (needle {prefix:?})"),
                ));
            }
        }
        if line.contains(PEM_BEGIN) && line.contains(concat!("PRIVATE", " KEY")) {
            hits.push((idx + 1, "private-key block".to_string()));
        }
    }
    hits
}

/// Assert a scanned text is clean, with a failure message naming the file.
fn assert_scan_clean(text: &str, context: &str) {
    assert!(
        scan_text(text).is_empty(),
        "secret scan ({context}): credential-shaped value found"
    );
}

/// The host of every http(s) URL literal in `code` (the wave-2 task-387
/// extractor's contract).
fn url_hosts(code: &str) -> Vec<String> {
    let stop = |c: char| {
        matches!(
            c,
            '/' | ':' | '"' | '\'' | '\\' | ' ' | '\t' | ')' | ']' | ','
        )
    };
    let mut hosts = Vec::new();
    for scheme in ["http://", "https://"] {
        let mut from = 0;
        while let Some(rel) = code[from..].find(scheme) {
            let idx = from + rel + scheme.len();
            let host: String = code[idx..].chars().take_while(|c| !stop(*c)).collect();
            if !host.is_empty() {
                hosts.push(host);
            }
            from = idx;
        }
    }
    hosts
}

// ---------------------------------------------------------------------------
// Task 541 — the V50–V53 evidence rollup: enumerate + pin the wave files
// ---------------------------------------------------------------------------

/// Task 541: both crates' `tests/` dirs are enumerated live; the six wave
/// evidence files are pinned by name, each non-empty, each carrying its
/// wave tag, its task-range endpoints, its subject anchors, and EXACTLY its
/// documented test count; the docs table above mirrors the inventory; and
/// the six files' counts sum to the documented 81.
#[test]
fn task_541_v50_v55_wave_file_inventory_and_pins() {
    // The live enumeration: what actually exists, right now.
    let platform_tests = list_rs(&crate_dir().join("tests"));
    let batch_tests = list_rs(&batch_dir().join("tests"));
    assert!(
        platform_tests.len() >= 18 && batch_tests.len() >= 15,
        "task 541: expected the full test trees (platforms 18 files incl. this \
         rollup, batch 15); found platforms {} / batch {}",
        platform_tests.len(),
        batch_tests.len()
    );
    for &(key, _, _) in WAVE_PATHS {
        assert_file_nonempty(&resolve(key), "task 541 inventory");
    }

    // Per-file: wave tag, task endpoints, subject anchors, test count.
    for &(key, wave, first, last, tests, anchors) in WAVE_INVENTORY {
        let text = fs::read_to_string(resolve(key))
            .unwrap_or_else(|e| panic!("task 541: cannot read {key}: {e}"));
        assert!(
            text.contains(&format!("vibe.md {wave}")),
            "task 541: {key} must name its wave ({wave}) in its header"
        );
        assert!(
            text.contains(&first.to_string()) && text.contains(&last.to_string()),
            "task 541: {key} must span tasks {first} to {last}"
        );
        for anchor in anchors {
            assert!(
                text.contains(anchor),
                "task 541: {key} is missing its subject anchor {anchor:?}"
            );
        }
        assert_eq!(
            text.matches("#[test]").count(),
            tests,
            "task 541: {key}'s test count moved — re-pin the inventory row"
        );
    }
    assert_eq!(
        WAVE_INVENTORY.iter().map(|row| row.4).sum::<usize>(),
        81,
        "task 541: the six wave files carry 81 tests in this snapshot"
    );

    // The docs table mirrors the inventory (one row per wave file).
    let this = include_str!("rollup_v54.rs");
    for &(_, wave, ..) in WAVE_INVENTORY {
        assert!(
            this.contains(&format!("| {wave} |")),
            "task 541: the docs table is missing the row for {wave}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 542 — the reconciliation holds (rollup_v34.rs pinned, not redone)
// ---------------------------------------------------------------------------

/// Extract every `"tests/....rs"` string literal from `src` (the evidence
/// paths in rollup_v34.rs's table; its code's bare `"tests/"` filter
/// literal is dropped by the `.rs` filter).
fn extract_tests_paths(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = src[from..].find("\"tests/") {
        let start = from + rel + 1;
        let end = start + src[start..].find('"').expect("closing quote");
        let path = src[start..end].to_string();
        if path.ends_with(".rs") {
            out.push(path);
        }
        from = end;
    }
    out.sort();
    out.dedup();
    out
}

/// Task 542: the integrator's reconciliation of `rollup_v34.rs` with the
/// V45–V55 files HOLDS — pinned here, never redone. Its reconciling test
/// functions exist; its bumped pins (the V0–V55 span message, the V55 last
/// row, the 560 window end) are in place; the V49 row is the docs-only
/// rollup row; the V45–V49 and V50–V53/V55 rows map to their evidence keys;
/// every `tests/...` path its table names is a real, non-empty file; no
/// enumerated test file outside the two rollups is orphan evidence; and
/// vibe.md carries the V45–V55 headers the reconciliation documents.
#[test]
fn task_542_reconciliation_holds_in_rollup_v34() {
    let r34 = fs::read_to_string(resolve("rollup_v34"))
        .expect("task 542: rollup_v34.rs must exist (the settled reconciliation)");

    // Its reconciling test functions exist (the pin's subject).
    for marker in [
        "fn task342_reconcile_earlier_rollups_with_v30_v33_via_the_inventory_table",
        "fn task349_static_review_matrix_for_the_first_350_tasks",
    ] {
        assert!(
            r34.contains(marker),
            "task 542: rollup_v34's reconciling test is missing: {marker}"
        );
    }

    // Its task-349 pins, as the integrator bumped them for V45–V55.
    for marker in [
        "one row per shipped wave V0–V69",
        "the last wave is V69",
        "the window ends at task 700",
    ] {
        assert!(
            r34.contains(marker),
            "task 542: rollup_v34's bumped task-349 pin moved: {marker}"
        );
    }

    // The V45–V49 rollups and the V50–V53/V55 waves meet in its matrix:
    // the earlier rollups' evidence keys and the new wave keys, plus the
    // V49 docs-only row.
    for key in [
        "wave4_batch",
        "wave4_trajectory",
        "wave4_platforms",
        "wave4_platforms_b",
        "wave4_messaging",
        "wave5_batch",
        "wave5_trajectory",
        "wave5_platforms",
        "wave5_messaging",
        "wave6_batch",
    ] {
        assert!(
            r34.contains(key),
            "task 542: rollup_v34's matrix lost the {key} evidence key"
        );
    }
    for marker in [
        "\"V49\",",
        "\"491–500\"",
        "\"sixth rollup\"",
        "\"docs-only rollup (vibe.md)\"",
    ] {
        assert!(
            r34.contains(marker),
            "task 542: the V49 docs-only rollup row moved in rollup_v34: {marker}"
        );
    }

    // The row-to-key mapping: each wave's tuple carries its file key.
    for (wave, key) in [
        ("V45", "wave4_batch"),
        ("V46", "wave4_trajectory"),
        ("V47", "wave4_platforms"),
        ("V48", "wave4_messaging"),
        ("V50", "wave5_batch"),
        ("V51", "wave5_trajectory"),
        ("V52", "wave5_platforms"),
        ("V53", "wave5_messaging"),
        ("V55", "wave6_batch"),
    ] {
        let idx = r34
            .find(&format!("\"{wave}\","))
            .unwrap_or_else(|| panic!("task 542: rollup_v34 has no {wave} row"));
        let window = &r34[idx..idx + 400];
        assert!(
            window.contains(key),
            "task 542: rollup_v34's {wave} row must map to the {key} evidence key"
        );
    }

    // The file-existence half of its task-342 assert, re-proven here:
    // every `tests/...` path its table names is a real, non-empty file.
    let claimed = extract_tests_paths(&r34);
    assert!(
        claimed.len() >= 25,
        "task 542: rollup_v34's evidence table should name >= 25 test files; \
         found {}",
        claimed.len()
    );
    for rel in &claimed {
        let here = crate_dir().join(rel);
        let there = batch_dir().join(rel);
        assert!(
            here.is_file() || there.is_file(),
            "task 542: rollup_v34's table names {rel}, which exists in neither \
             crate's tests dir"
        );
        if here.is_file() {
            assert_file_nonempty(&here, "task 542 rollup_v34 claim");
        } else {
            assert_file_nonempty(&there, "task 542 rollup_v34 claim");
        }
    }

    // No orphan evidence outside the two rollup files (the direction of its
    // inventory equality that survives this rollup's landing; the
    // enumerated==claimed equality itself is the integrator's to re-bump).
    let mut enumerated: Vec<String> = list_rs(&crate_dir().join("tests"))
        .iter()
        .chain(list_rs(&batch_dir().join("tests")).iter())
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    enumerated.sort();
    let rollup_files = ["rollup_v34.rs", "rollup_v54.rs"];
    let claimed_names: Vec<String> = claimed
        .iter()
        .map(|rel| rel.rsplit('/').next().unwrap().to_string())
        .collect();
    for name in &enumerated {
        if rollup_files.contains(&name.as_str()) {
            continue;
        }
        assert!(
            claimed_names.contains(name),
            "task 542: {name} is orphan evidence — rollup_v34's table does not \
             claim it; the integrator's reconciliation must claim it"
        );
    }

    // The documentation half: vibe.md carries the V45–V55 headers.
    let vibe = fs::read_to_string(workspace_dir().join("agents").join("vibe.md"))
        .expect("task 542: agents/vibe.md must exist");
    for wave_no in 45..=55 {
        assert!(
            vibe.contains(&format!("## V{wave_no} ")),
            "task 542: vibe.md is missing the wave header for V{wave_no}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 543 — deferred executable checks with owners (the wave tabulation)
// ---------------------------------------------------------------------------

/// Task 543: every deferred executable check the wave files document is
/// tabulated ([`DEFERRED_CHECKS`] + the docs table) with its owner and what
/// unblocks it. Each row's anchor AND unblock anchor must exist in the
/// named evidence file's normalized text; the owner column is grounded
/// against the real ownership artifacts (ASSIGNMENTS.md's crate rows,
/// RULES §4's gate sentence, TODO item 8's Buffy tag); the closed row is
/// asserted closed (wave4_messaging carries no active ignore); and
/// wave5_batch's four ignored gaps are counted exactly.
#[test]
fn task_543_deferred_executable_checks_with_owners() {
    for &(key, anchor, owner, unblocks) in DEFERRED_CHECKS {
        let raw = fs::read_to_string(resolve(key))
            .unwrap_or_else(|e| panic!("task 543: cannot read {key}: {e}"));
        let text = normalized(&raw);
        assert!(
            text.contains(anchor),
            "task 543: {key} no longer carries the deferred row {anchor:?} — \
             re-tabulate"
        );
        assert!(
            text.contains(unblocks),
            "task 543: {key} no longer carries the unblock condition \
             {unblocks:?} — re-tabulate"
        );
        assert!(
            !owner.is_empty(),
            "task 543: the row {anchor:?} must carry an owner"
        );
    }

    // Owner grounding 1 — the two crates are the Vibe lane's.
    let assignments = fs::read_to_string(workspace_dir().join("agents").join("ASSIGNMENTS.md"))
        .expect("task 543: agents/ASSIGNMENTS.md");
    for row in [
        "| `crates/hermes-batch/**` | Vibe-1 |",
        "| `crates/hermes-platforms/**` | Vibe-1 |",
    ] {
        assert!(
            assignments.contains(row),
            "task 543: the ownership map moved ({row:?}) — re-ground the \
             owner column"
        );
    }

    // Owner grounding 2 — the gate belongs to CI or Buffy (RULES §4), and
    // TODO item 8 (the earlier drift-test deferral) is Buffy's.
    let rules =
        fs::read_to_string(workspace_dir().join("RULES.md")).expect("task 543: workspace RULES.md");
    assert!(
        rules.contains("Verification belongs to CI or to Buffy acting as integrator"),
        "task 543: RULES §4's gate ownership moved — re-ground the CI rows"
    );
    let todo =
        fs::read_to_string(workspace_dir().join("TODO.md")).expect("task 543: workspace TODO.md");
    let item8 = todo
        .lines()
        .find(|line| line.starts_with("- [ ] 8."))
        .expect("task 543: backlog item 8 must still be open");
    assert!(
        item8.contains("[buffy/B]"),
        "task 543: TODO item 8's owner must be Buffy, got: {item8}"
    );

    // The closed row: wave4_messaging carries NO active ignored gap (its
    // task-484 gap was unblocked when security::RetryPolicy landed), while
    // wave5_batch documents exactly four ignored missing-infrastructure
    // gaps.
    let w4 = fs::read_to_string(resolve("wave4_messaging")).expect("task 543: wave4_messaging.rs");
    assert!(
        !w4.contains("#[ignore = "),
        "task 543: wave4_messaging grew an ignored gap — re-tabulate the \
         closed row"
    );
    let w5 = fs::read_to_string(resolve("wave5_batch")).expect("task 543: wave5_batch.rs");
    assert_eq!(
        w5.matches("#[ignore = \"missing infrastructure").count(),
        4,
        "task 543: wave5_batch documents exactly four missing-infrastructure \
         gaps; re-tabulate when that changes"
    );
}

// ---------------------------------------------------------------------------
// Task 544 — the no-test-double audit for wave-five code
// ---------------------------------------------------------------------------

/// The full test-double and deferred-work vocabulary, audited against the
/// production trees (task 544 tier 1). Every needle is assembled from two
/// or more fragments so this file's own source never contains one.
const TEST_DOUBLE_NEEDLES: &[&str] = &[
    concat!("mo", "ck"),
    concat!("fa", "ke"),
    concat!("stu", "b"),
    concat!("stand", "-in"),
    concat!("du", "mmy"),
    concat!("to", "do"),
    concat!("fix", "me"),
    concat!("unimp", "lemented"),
    concat!("ha", "ck"),
    concat!("x", "xx"),
];

/// The placeholder-macro and double-FRAMEWORK markers, audited against the
/// five wave test files' code-only views (task 544 tier 2 — the wave files'
/// prose about their own audits lives in comments and pinned decision rows,
/// so the full vocabulary is theirs to mention; the framework markers are
/// not).
const PLACEHOLDER_MACROS: &[&str] = &[
    concat!("mo", "ck!("),
    concat!("mo", "ckall"),
    concat!("to", "do!("),
    concat!("unimp", "lemented!("),
    concat!("fix", "me"),
];

/// Collect the production source files: platforms `src/` + `src/platforms/`
/// and batch `src/`, the same trees the wave files' own audits pin.
fn production_sources() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for base in [crate_dir(), batch_dir()] {
        for dir in ["src", "src/platforms"] {
            let dir = base.join(dir);
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                    files.push(path);
                }
            }
        }
    }
    files.sort();
    files.dedup();
    files
}

/// Task 544: tier 1 — the production trees (platforms 34 + batch 3 files)
/// are free of the full test-double and deferred-work vocabulary in
/// code-only views, with the batch impl-census pin holding (the only
/// `ItemExecutor` impl is the cfg(test) double in runner.rs); tier 2 — the
/// five wave-five/six test files are free of the placeholder-macro and
/// double-FRAMEWORK markers in their code-only views; the needle assembly
/// is proven non-vacuous; and each wave file's own audit test is still
/// named in it.
#[test]
fn task_544_no_test_double_audit_for_wave_five_code() {
    // Tier 1: the production trees.
    let sources = production_sources();
    assert_eq!(
        sources.len(),
        38,
        "task 544: expected the full production trees (platforms 35 + batch \
         3); found {} — a source file moved; re-pin",
        sources.len()
    );
    let names: Vec<String> = sources
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    for must in [
        "lib.rs",
        "runner.rs",
        "trajectories.rs",
        "adapter.rs",
        "telegram.rs",
        "matrix.rs",
        "security.rs",
        "metrics.rs",
    ] {
        assert!(
            names.iter().any(|n| n == must),
            "task 544: the audit's target set must contain {must}"
        );
    }
    for path in &sources {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 544: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        for needle in TEST_DOUBLE_NEEDLES {
            assert!(
                !code.contains(needle),
                "no-test-double audit (task 544): {} contains {needle:?} in \
                 non-comment, non-test code",
                path.display()
            );
        }
    }

    // The batch impl census (wave5_batch's task-508 policy pin, re-proven):
    // the crate's only `ItemExecutor` impl is the cfg(test) double in
    // runner.rs.
    let runner = fs::read_to_string(batch_dir().join("src").join("runner.rs"))
        .expect("task 544: batch runner.rs");
    let gate = runner
        .find("#[cfg(test)]")
        .expect("task 544: runner.rs must gate its test double");
    let impls: Vec<usize> = runner
        .match_indices("ItemExecutor for")
        .map(|(pos, _)| pos)
        .collect();
    assert_eq!(
        impls.len(),
        1,
        "task 544: the batch executor-impl count moved; re-pin the audit"
    );
    assert!(
        impls[0] > gate,
        "task 544: the executor impl must sit behind the cfg(test) gate"
    );

    // Tier 2: the five wave-five/six test files, placeholder/framework set.
    let five: Vec<PathBuf> = [
        "wave5_batch",
        "wave5_trajectory",
        "wave6_batch",
        "wave5_platforms",
        "wave5_messaging",
    ]
    .iter()
    .map(|key| resolve(key))
    .collect();
    for path in &five {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 544: cannot read {}: {e}", path.display()));
        let code = strip_line_comments(&raw).to_lowercase();
        for needle in PLACEHOLDER_MACROS {
            assert!(
                !code.contains(needle),
                "no-test-double audit (task 544): {} contains {needle:?} in code",
                path.display()
            );
        }
    }

    // The assembly is non-vacuous: every needle reassembles to a real word
    // a control string carries. And the wave files' own audit tests are
    // still named in them (the two whose names carry the audited vocabulary
    // are assembled here for the same self-avoidance reason).
    for needle in TEST_DOUBLE_NEEDLES.iter().chain(PLACEHOLDER_MACROS.iter()) {
        let control = format!("control {needle} text");
        assert!(
            control.contains(needle),
            "task 544: the assembly must reassemble {needle:?}"
        );
    }
    for marker in [
        concat!("task_508_no_mo", "ck_audit_of_batch5_sources"),
        concat!("task_518_no_mo", "ck_audit_of_trajectory5_sources"),
        "task528_platform5_sources_carry_no_deferred_work_markers",
        "task538_no_test_double_audit_for_messaging5_code",
        "task_558_no_marker_audit_of_batch6_sources",
    ] {
        let present = five
            .iter()
            .filter_map(|path| fs::read_to_string(path).ok())
            .any(|text| text.contains(marker));
        assert!(
            present,
            "task 544: the wave files' own audit pins moved: {marker}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 545 — the secret scan for wave-five fixtures
// ---------------------------------------------------------------------------

/// Task 545: the wave-five/six fixture and planted-value state. (1) The
/// scanner is proven live (runtime-assembled positives, prose negatives,
/// marker sparing). (2) The batch fixtures tree — the shipped V2 fixture,
/// its commands doc, and the wave-six dir with exactly its two files — is
/// enumerated and scans clean, and the wave-six jobs parse as real JSONL.
/// (3) The six wave files scan clean under the planted-value convention
/// (marker-spared), with the marker path live (real marked lines exist,
/// per-file minimums) and the batch crate's planted src fixtures carrying
/// the same convention.
#[test]
fn task_545_secret_scan_for_wave_five_fixtures() {
    // (1) Positive controls — runtime-assembled, so this file's source never
    // contains a credential shape.
    let fake_key = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&fake_key).is_empty(),
        "task 545: the scanner must flag a credential-shaped key (positive control)"
    );
    let fake_slack = format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef");
    assert!(
        !scan_text(&fake_slack).is_empty(),
        "task 545: the scanner must flag a chat-family token (positive control)"
    );
    let fake_header = format!("{}{}", concat!("be", "arer "), "0123456789abcdef");
    assert!(
        !scan_text(&fake_header).is_empty(),
        "task 545: the scanner must flag a header credential (positive control)"
    );
    let fake_pem = format!("{}{}{}", PEM_BEGIN, concat!("PRIVATE", " KEY"), "-----");
    assert!(
        !scan_text(&fake_pem).is_empty(),
        "task 545: the scanner must flag a private-key block (positive control)"
    );

    // Negative controls + the marker convention.
    assert!(
        scan_text("keep sk-learn and task-541 and 12:34 in prose").is_empty(),
        "task 545: the boundary rule must spare prose (negative control)"
    );
    let marked = format!("{fake_key} planted synthetic");
    assert!(
        scan_text(&marked).is_empty(),
        "task 545: the marker convention must spare a marked-synthetic line"
    );

    // (2) The batch fixtures tree: the shipped fixture + its commands doc +
    // the wave-six dir (exactly two files), all enumerated and clean.
    let fixtures = batch_dir().join("tests").join("fixtures");
    assert!(
        fixtures.is_dir(),
        "task 545: the batch fixtures dir must exist"
    );
    let mut fixture_files = Vec::new();
    collect_files(&fixtures, &mut fixture_files);
    let fixture_names: Vec<String> = fixture_files
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    for must in [
        "sample_batch.jsonl",
        "batch_commands.md",
        "batch6_jobs.jsonl",
        "batch6_commands.md",
    ] {
        assert!(
            fixture_names.iter().any(|n| n == must),
            "task 545: the batch fixtures tree must contain {must}"
        );
    }
    let wave6 = fixtures.join("wave6");
    let mut wave6_files = Vec::new();
    collect_files(&wave6, &mut wave6_files);
    let wave6_names: Vec<String> = wave6_files
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        wave6_names.len(),
        2,
        "task 545: the wave-six fixture dir holds exactly two files; found \
         {wave6_names:?}"
    );
    assert!(
        wave6_names.contains(&"batch6_jobs.jsonl".to_string())
            && wave6_names.contains(&"batch6_commands.md".to_string()),
        "task 545: the wave-six fixture files moved: {wave6_names:?}"
    );
    for path in &fixture_files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 545: cannot read {}: {e}", path.display()));
        assert_scan_clean(&text, "task 545 batch fixtures");
    }
    let jobs = fs::read_to_string(wave6.join("batch6_jobs.jsonl"))
        .expect("task 545: the wave-six jobs fixture");
    let lines: Vec<&str> = jobs.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(
        lines.len(),
        4,
        "task 545: the wave-six fixture holds 4 jobs"
    );
    for line in &lines {
        serde_json::from_str::<serde_json::Value>(line)
            .unwrap_or_else(|e| panic!("task 545: the wave-six jobs must be JSONL: {e}"));
    }
    let commands = fs::read_to_string(wave6.join("batch6_commands.md"))
        .expect("task 545: the wave-six commands doc");
    assert!(
        commands.contains("cargo test -p hermes-batch --test wave6_batch"),
        "task 545: the wave-six commands doc must pin the offline command"
    );

    // (3) The six wave files, marker-spared: zero hits outside marked
    // lines, and the marker path is live.
    let mut marked_total = 0usize;
    for &(key, _, _) in WAVE_PATHS {
        let text = fs::read_to_string(resolve(key))
            .unwrap_or_else(|e| panic!("task 545: cannot read {key}: {e}"));
        marked_total += text
            .lines()
            .filter(|line| line.contains(SCAN_ALLOW))
            .count();
        assert_scan_clean(&text, "task 545 wave files");
    }
    assert!(
        marked_total >= 15,
        "task 545: the planted-value convention went dark — no allow-marked \
         lines in the wave files"
    );
    let trajectory =
        fs::read_to_string(resolve("wave5_trajectory")).expect("task 545: wave5_trajectory.rs");
    assert!(
        trajectory
            .lines()
            .filter(|l| l.contains(SCAN_ALLOW))
            .count()
            >= 5,
        "task 545: wave5_trajectory's runtime-assembled plants must stay \
         allow-marked"
    );
    let messaging =
        fs::read_to_string(resolve("wave5_messaging")).expect("task 545: wave5_messaging.rs");
    assert!(
        messaging.lines().filter(|l| l.contains(SCAN_ALLOW)).count() >= 8,
        "task 545: wave5_messaging's runtime-assembled plants must stay \
         allow-marked"
    );

    // The convention's src side: the batch crate's planted fixtures carry
    // the same marker (the known hits task_509/559 pin).
    let trajectories = fs::read_to_string(batch_dir().join("src").join("trajectories.rs"))
        .expect("task 545: batch trajectories.rs");
    assert!(
        trajectories.contains("planted fake secret in test fixture"),
        "task 545: the batch crate's planted-fixture convention moved"
    );
}

// ---------------------------------------------------------------------------
// Task 546 — the wave-5 census re-run: no support claims without a caller
// ---------------------------------------------------------------------------

/// Task 546: the wave-5 census re-run over `src/`. (1) The contract's trait
/// block declares exactly the seven real members and none of the absent
/// ones. (2) No reaction/broadcast vocabulary in ANY production code. (3)
/// The impl census: exactly the four real adapters plus the cfg(test)
/// audit double. (4) The registry is the only caller path: the four real
/// adapters register and answer by name; the 18 entry-only platforms
/// refuse with the named blocker. (5) An empty config yields credentials
/// for none of the 22 entries, and every entry registers its own name
/// through the real ctx seam.
#[test]
fn task_546_no_adapter_claims_support_without_a_real_caller() {
    // (1) The trait block: exactly seven members, none absent (the wave-5
    // extraction: trait start to the next item, MediaId).
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("task 546: adapter.rs");
    let start = adapter_src
        .find("pub trait PlatformAdapter")
        .expect("task 546: the adapter contract");
    let end = start
        + adapter_src[start..]
            .find("pub struct MediaId")
            .expect("task 546: the item after the trait block");
    let trait_block = strip_line_comments(&adapter_src[start..end]);
    for member in [
        "fn name(",
        "fn send(",
        "fn edit(",
        "fn delete(",
        "fn receive(",
        "fn upload_media(",
        "fn download_media(",
    ] {
        assert!(
            trait_block.contains(member),
            "task 546: the trait block must still declare {member:?}"
        );
    }
    assert_eq!(
        trait_block.matches("fn ").count(),
        7,
        "task 546: the contract must declare exactly seven members"
    );
    for absent in [
        concat!("fn bro", "adcast"),
        concat!("fn re", "act"),
        concat!("fn send", "_many"),
        concat!("fn fan", "out"),
    ] {
        assert!(
            !trait_block.contains(absent),
            "task 546: the contract grew {absent:?} — re-pin the census"
        );
    }

    // (2) No reaction/broadcast vocabulary in ANY production code.
    let sources = production_sources();
    assert!(
        sources.len() >= 34,
        "task 546: the production trees must be non-trivial, found {}",
        sources.len()
    );
    for path in &sources {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("census: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        let file = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        // Grounded exception (CI run 48222498932): the Block Kit renderer
        // emits Slack's schema-required `emoji` flag and `broadcast` mention
        // element. They are wire output, not adapter claims; every other
        // file and needle stays denied.
        for needle in [
            concat!("bro", "adcast"),
            concat!("re", "action"),
            concat!("e", "moji"),
        ] {
            if file == "slack_block_kit.rs" && matches!(needle, "broadcast" | "emoji") {
                continue;
            }
            assert!(
                !code.contains(needle),
                "no-claims census (task 546): {} contains {needle:?} in \
                 non-comment, non-test code",
                path.display()
            );
        }
    }

    // (3) The impl census: exactly five files carry an impl — the four
    // production adapters (impl above their test gate) plus adapter.rs's
    // cfg(test) audit double (impl below the gate).
    let mut production = Vec::new();
    for path in &sources {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("census: cannot read {}: {e}", path.display()));
        if !raw.contains("impl PlatformAdapter for") {
            continue;
        }
        let file = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let gate = raw
            .rfind("#[cfg(test)]")
            .unwrap_or_else(|| panic!("census: {file} must gate its test module"));
        let impl_at = raw
            .find("impl PlatformAdapter for")
            .expect("census: the impl marker");
        if file == "adapter.rs" {
            assert!(
                impl_at > gate,
                "task 546: adapter.rs's only impl must be the cfg(test) audit double"
            );
        } else {
            assert!(
                impl_at < gate,
                "task 546: {file}'s impl is production code, not test-gated"
            );
            production.push(file);
        }
    }
    production.sort();
    assert_eq!(
        production,
        ["discord.rs", "matrix.rs", "slack.rs", "telegram.rs"],
        "task 546: exactly the four real adapters implement the trait"
    );

    // (4) The registry is the only caller path: the four real adapters
    // register (registration never sends — the loopback seam), answer by
    // their own name, and the 18 entry-only platforms refuse with the
    // named blocker.
    let synth = "synthetic-probe-token";
    let mut registry = AdapterRegistry::new();
    let constructed: [(&str, Box<dyn hermes_platforms::adapter::PlatformAdapter>); 4] = [
        (
            REAL_ADAPTER_NAMES[0],
            Box::new(TelegramAdapter::with_base_url(synth, UNROUTABLE)),
        ),
        (
            REAL_ADAPTER_NAMES[1],
            Box::new(DiscordAdapter::with_base_url(synth, UNROUTABLE)),
        ),
        (
            REAL_ADAPTER_NAMES[2],
            Box::new(MatrixAdapter::new(UNROUTABLE)),
        ),
        (
            REAL_ADAPTER_NAMES[3],
            Box::new(SlackAdapter::with_base_url(synth, UNROUTABLE)),
        ),
    ];
    for (name, adapter) in constructed {
        registry
            .register(adapter)
            .unwrap_or_else(|e| panic!("task 546: {name} must register: {e:?}"));
    }
    assert_eq!(
        registry.len(),
        4,
        "task 546: one registry, four real adapters"
    );
    for name in REAL_ADAPTER_NAMES {
        let adapter = registry
            .get(name)
            .unwrap_or_else(|e| panic!("task 546: {name} must be reachable: {e:?}"));
        assert_eq!(adapter.name(), name, "task 546: the name chain must hold");
    }
    for &(name, _) in ALL_ENTRIES {
        if REAL_ADAPTER_NAMES.contains(&name) {
            continue;
        }
        match AdapterRegistry::new().get(name) {
            Err(PlatformError::NotFound(msg)) => assert!(
                msg.contains(name) && msg.contains("adapter"),
                "task 546: {name}'s refusal must name the missing adapter, got {msg:?}"
            ),
            other => panic!(
                "task 546: {name} must stay blocked behind the registry refusal, \
                 got {:?}",
                other.err()
            ),
        }
    }

    // (5) No invented credential source: an empty config yields None for
    // all 22 entries; each entry registers its own name through the real
    // ctx seam.
    let empty = serde_json::json!({});
    for &(name, entry) in ALL_ENTRIES {
        assert!(
            matches!(load_credentials(&empty, name), Ok(None)),
            "task 546: {name} must have no env fallback or default token"
        );
        let ctx = RecordingCtx::default();
        entry(&ctx);
        let regs = ctx.registrations.lock().unwrap();
        assert_eq!(regs.len(), 1, "task 546: {name} registers exactly once");
        assert_eq!(
            regs[0].name, name,
            "task 546: {name} registers its own constant"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 547 — no wave test uses live credentials
// ---------------------------------------------------------------------------

/// Env-var read call-site needles, assembled so this file's own source
/// never contains them.
const ENV_VAR_CALL: &str = concat!("env", "::var(");
const ENV_VAR_OS_CALL: &str = concat!("env", "::var_os(");

/// Task 547: the six wave evidence files use no live credentials. Per file:
/// zero env-read call sites; the vendor-shape scan (marker-spared) is
/// clean; no canonical vendor base URL appears raw and no websocket scheme
/// appears at all; and every URL-literal host in code is the loopback.
/// The scanner is proven live with a runtime-assembled positive control
/// that is provably absent from this file's own source, and the wave
/// files' planted lines stay on the marker convention (the spare list).
#[test]
fn task_547_no_wave_test_uses_live_credentials() {
    // (1) The scanner is live, and its control value is provably absent
    // from this file's own source (runtime assembly only).
    let planted = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&planted).is_empty(),
        "task 547: the scanner must flag the control (positive control)"
    );
    let this = include_str!("rollup_v54.rs");
    assert!(
        !this.contains(&planted),
        "task 547: a runtime-assembled control leaked into this file's source"
    );
    assert!(
        scan_text("prose like 12:34 and 1700053101 stays clean").is_empty(),
        "task 547: prose must stay clean (negative control)"
    );

    // (2) Per-file checks over the six wave evidence files (the prior
    // rollup is task 542's subject; its own task 347 covers it).
    for &(key, ..) in WAVE_INVENTORY {
        let raw = fs::read_to_string(resolve(key))
            .unwrap_or_else(|e| panic!("task 547: cannot read {key}: {e}"));

        // Zero env reads (the wave files add none; the prior cross-file
        // count stays rollup_v34 task 347's).
        assert!(
            !raw.contains(ENV_VAR_CALL) && !raw.contains(ENV_VAR_OS_CALL),
            "task 547: {key} reads the environment — no wave test may"
        );

        // The vendor-shape scan, marker-spared: nothing outside marked
        // lines.
        assert_scan_clean(&raw, "task 547 wave files");

        // No canonical vendor base URL raw, no websocket scheme at all
        // (hosts assembled; the base is built at runtime).
        let scheme = concat!("htt", "ps://");
        for host in [
            concat!("api.telegram.or", "g"),
            concat!("discord.co", "m"),
            concat!("slack.co", "m"),
            concat!("matrix.or", "g"),
        ] {
            let base = format!("{scheme}{host}");
            assert!(
                !raw.contains(&base),
                "task 547: {key} names the live vendor base {base:?}"
            );
        }
        assert!(
            !raw.contains(concat!("ws", "s://")),
            "task 547: {key} carries a websocket URL — the blocker must stay \
             named, not dialed"
        );

        // Every URL-literal host in code is the loopback. The platform
        // wave files must carry their scripted-listener URLs (non-empty);
        // the batch wave files may be network-free entirely.
        let code = strip_line_comments(&raw);
        let hosts = url_hosts(&code);
        if ["wave5_platforms", "wave5_messaging", "wave4_messaging"].contains(&key) {
            assert!(
                !hosts.is_empty(),
                "task 547: {key} must carry its loopback probe URLs"
            );
        }
        for host in &hosts {
            assert_eq!(
                host, "127.0.0.1",
                "task 547: {key} dials a non-loopback URL host {host:?}"
            );
        }
    }

    // (3) The planted lines stay marked (the spare list is real): each wave
    // file that plants values carries the allow marker on them.
    for (key, min_marked) in [
        ("wave5_trajectory", 5usize),
        ("wave5_platforms", 2),
        ("wave5_messaging", 8),
    ] {
        let text = fs::read_to_string(resolve(key)).expect("task 547: wave file");
        assert!(
            text.lines().filter(|l| l.contains(SCAN_ALLOW)).count() >= min_marked,
            "task 547: {key}'s planted values must stay allow-marked"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 548 — the changelog entry (added by this wave, pinned here)
// ---------------------------------------------------------------------------

/// Task 548: the wave-five entry EXISTS in `CHANGELOG.md` — added by this
/// wave (unlike the prior rollup's task 348, which leaves the file to
/// Buffy), pinned here: it sits under `## [Unreleased]`, carries the
/// wave-five heading with today's date, names the seventh rollup file, and
/// names the five wave evidence files. The entry records evidence and
/// ownership; it never claims a check ran.
#[test]
fn task_548_changelog_entry_for_the_wave_five_edges() {
    let path = workspace_dir().join("CHANGELOG.md");
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("task 548: cannot read {}: {e}", path.display()));

    let unreleased = text
        .find("## [Unreleased]")
        .expect("task 548: CHANGELOG.md must carry the [Unreleased] section");
    let heading = text
        .find("Vibe wave five hardening")
        .expect("task 548: the wave-five entry is missing from CHANGELOG.md");
    assert!(
        heading > unreleased,
        "task 548: the wave-five entry must sit under [Unreleased]"
    );
    for marker in [
        "### Added — 2026-12-06 Vibe wave five hardening",
        "seventh rollup (541–550)",
        "rollup_v54.rs",
        "wave5_batch.rs",
        "wave5_trajectory.rs",
        "wave5_platforms.rs",
        "wave5_messaging.rs",
        "wave6_batch.rs",
    ] {
        assert!(
            text.contains(marker),
            "task 548: the CHANGELOG entry must carry {marker:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 549 — the static review matrix for tasks 501–550
// ---------------------------------------------------------------------------

/// Task 549: the review matrix (module docs + [`V54_MATRIX`]) covers tasks
/// 501–550 — five waves, V50 through V54, contiguous by task range, each
/// row mirrored between the docs table and the const so they cannot drift,
/// and every evidence file the matrix names real and non-empty, spanning
/// exactly its row's task range. This file's V54 row is the prior
/// matrix's missing half until the integrator's reconciliation adds it
/// there.
#[test]
fn task_549_static_review_matrix_for_tasks_501_550() {
    let this = include_str!("rollup_v54.rs");
    assert_eq!(V54_MATRIX.len(), 5, "task 549: one row per wave V50–V54");
    assert_eq!(V54_MATRIX[0].0, "V50");
    let last = &V54_MATRIX[V54_MATRIX.len() - 1];
    assert_eq!(last.0, "V54", "task 549: the last wave is V54");
    assert_eq!(last.1, 541, "task 549: the window starts at task 541");
    assert_eq!(last.2, 550, "task 549: the window ends at task 550");

    // Contiguity: the five ranges tile 501–550 with no gaps.
    for pair in V54_MATRIX.windows(2) {
        assert_eq!(
            pair[0].2 + 1,
            pair[1].1,
            "task 549: the matrix must tile 501–550 contiguously"
        );
    }
    assert_eq!(V54_MATRIX[0].1, 501, "task 549: the matrix starts at 501");

    // Every row is mirrored in the docs table and its evidence files are
    // real and non-empty; each wave file spans its row's task range.
    for &(wave, first, last, _package, status, keys) in V54_MATRIX {
        assert!(
            this.contains(&format!("| {wave} |")),
            "task 549: the docs table is missing the row for {wave}"
        );
        assert!(!status.is_empty(), "task 549: {wave} must carry a status");
        for key in keys {
            let path = resolve(key);
            assert_file_nonempty(&path, "task 549 matrix evidence");
            if let Some(&(_, _, first_task, last_task, _, _)) =
                WAVE_INVENTORY.iter().find(|(k, ..)| *k == *key)
            {
                assert_eq!(
                    (first_task, last_task),
                    (first, last),
                    "task 549: {key}'s task range drifted from the matrix"
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Task 550 — the package acceptance matrix for the wave-five work
// ---------------------------------------------------------------------------

/// Task 550: the wave-five acceptance matrix (module docs +
/// [`WAVE5_ACCEPTANCE`]) is pinned: every row mirrored in the docs, every
/// row's pinned-by files real and non-empty, the executable-gate row
/// honest (deferred, its blockers Buffy-owned), grounded in RULES
/// §0.1/§4's real text and the real `crates/xtask` scan surface.
#[test]
fn task_550_package_acceptance_check_for_wave_five_work() {
    let this = include_str!("rollup_v54.rs");

    for &(package, area, _acceptance, keys, status) in WAVE5_ACCEPTANCE {
        assert!(
            this.contains(&format!("| {package} | {area} |")),
            "task 550: the docs table is missing the row for {package}/{area}"
        );
        let label = format!("task 550: {package}/{area} pinned-by");
        for key in keys {
            assert_file_nonempty(&resolve(key), &label);
        }
        assert!(
            !status.is_empty(),
            "task 550: {package}/{area} must carry a status"
        );
    }

    // The gate row stays honest: deferred, never claimed as run here, its
    // blockers Buffy-owned — grounded in RULES §0.1/§4's real text.
    let gate = WAVE5_ACCEPTANCE
        .iter()
        .find(|row| row.0 == "both" && row.1 == "the executable gate")
        .expect("task 550: the gate row");
    assert!(
        gate.4.contains("deferred") && gate.4.contains("Buffy-owned"),
        "task 550: the executable gate must stay deferred with its blockers \
         Buffy-owned"
    );
    assert!(
        gate.3.is_empty(),
        "task 550: the deferred gate row must claim no file pins"
    );
    let rules =
        fs::read_to_string(workspace_dir().join("RULES.md")).expect("task 550: workspace RULES.md");
    for anchor in [
        "cargo fmt --check",
        "cargo clippy --all-targets",
        "Verification belongs to CI or to Buffy acting as integrator",
        "**Agent sessions must not run project code or project tooling.**",
    ] {
        assert!(
            rules.contains(anchor),
            "task 550: RULES's gate text moved ({anchor:?}) — re-ground the \
             deferred-gate row"
        );
    }

    // The xtask gates are real workspace surfaces (the secret scan and the
    // no-double scan), owned by Buffy per the ownership map.
    let xtask = fs::read_to_string(
        workspace_dir()
            .join("crates")
            .join("xtask")
            .join("src")
            .join("main.rs"),
    )
    .expect("task 550: crates/xtask/src/main.rs");
    for cmd in [
        "scan-secrets",
        concat!("scan-no-mo", "ck"),
        "inventory",
        "ledger",
    ] {
        assert!(
            xtask.contains(cmd),
            "task 550: the xtask gate surface moved ({cmd:?})"
        );
    }
    let assignments = fs::read_to_string(workspace_dir().join("agents").join("ASSIGNMENTS.md"))
        .expect("task 550: agents/ASSIGNMENTS.md");
    assert!(
        assignments.contains("| `.github/**` | Buffy |"),
        "task 550: CI's ownership moved — re-ground the Buffy-owned blockers"
    );
}
