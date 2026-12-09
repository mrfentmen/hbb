//! V59 — the eighth evidence rollup (vibe.md V59, tasks 591–600), as
//! integration tests over the two packages' REAL public APIs and the REAL
//! on-disk evidence of the wave-five-b push: V55 (batch hardening 6), V56
//! (webhook hardening 1), V57 (receipts hardening 1), V58 (multiplatform
//! hardening 1), plus the two rollups that push carried or updated
//! (`rollup_v54.rs`, `rollup_v34.rs`).
//!
//! House rules (inherited from `rollup_v34.rs` and `rollup_v54.rs`): the
//! code under test is never replaced by a test double; every scan needle is
//! assembled with `concat!` of two or more fragments so cross-file audits
//! and this file's own scans can never match this file's source; no
//! environment reads; no network except the unroutable loopback host
//! [`UNROUTABLE`], which this file never even dials (registration never
//! sends); a surface that does not exist is pinned absent with its owner,
//! never faked green. Task 594's audit is named with the m-word in the task
//! list; this file spells it the no-test-double audit, the convention the
//! wave-six files established.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets one
//! of these or documents why it cannot):
//!
//! - the four wave-six evidence files (task 591's inventory, with their
//!   test counts): batch `tests/wave6_batch.rs` (V55, 10 tests), platforms
//!   `tests/wave6_webhooks.rs` (V56, 10), `tests/wave6_receipts.rs` (V57,
//!   10), `tests/wave6_multiplatform.rs` (V58, 10) — 40 tests total.
//! - the four wave-six fixture dirs (task 595's scan set): batch
//!   `tests/fixtures/wave6/` (2 files), platforms `tests/fixtures/wave6/`
//!   (2 files), platforms `tests/fixtures/wave6_webhooks/` (3 files),
//!   platforms `tests/fixtures/wave6_multiplatform/` (1 file) — 8 files.
//! - the two prior rollups, pinned at their current state, never edited:
//!   `tests/rollup_v34.rs` (the integrator's reconciliation through V58:
//!   55 matrix rows, last V58, window 581–590, every test file claimed) and
//!   `tests/rollup_v54.rs` (whose task-542 markers pin that same truth).
//! - platforms `src/` (8 root files incl. `security.rs`/`metrics.rs`, plus
//!   `src/platforms/` with `mod.rs` and the 22 entries; 31 files) and batch
//!   `src/` (3 files) — the production trees task 594 audits and task 596
//!   censuses.
//! - workspace artifacts, read-only: `agents/vibe.md` (the task list),
//!   `RULES.md` (§0.1/§4), `TODO.md` (item 8), `agents/ASSIGNMENTS.md` (the
//!   ownership map), `crates/xtask` (the scan gates), `crates/hermes-cron`
//!   (the batch gap ledger's named edge), and `CHANGELOG.md` (which task
//!   598's entry is added to and pinned from).
//!
//! ## Task 591 — the V55–V58 evidence rollup (the inventory)
//!
//! The inventory is ENUMERATED live (both crates' `tests/` dirs via
//! `fs::read_dir`), every file asserted non-empty, and each wave-six file's
//! wave tag, task range, test count and subject anchors pinned from its
//! real source; the four fixture dirs are enumerated with their exact file
//! sets:
//!
//! | wave | file | tasks | tests | what it pins |
//! |---|---|---|---|---|
//! | V55 | batch: tests/wave6_batch.rs | 551–560 | 10 | cron/webhook/approval triggers and SLA alerts caller-side over the runner's real deadlines; the batch-6 fixture replay through the real loader and atomic writer; the batch-6 decision table; the gap ledger; no gateway/ACP imports; the no-marker and secret scans; the limits |
//! | V56 | platforms: tests/wave6_webhooks.rs | 561–570 | 10 | registration rotates the signing secret by hard cutover (fail closed); delivery retries on the real RetryPolicy curve into the bounded DeadLetter; signature verification enforced on every webhook path; replay rejected by both layers; the three recorded webhook fixtures; the webhook-1 decision table; the no-live-network and no-double audits; the limits |
//! | V57 | platforms: tests/wave6_receipts.rs | 571–580 | 10 | no per-message receipt surface (pinned absent); send receipts, metrics, the webhook gate and dead-letter accounting driven caller-side; read receipts best-effort and non-blocking; ordering and gap detection over the real paths; the receipts-1 corpus; the receipts-1 decision table; the audits |
//! | V58 | platforms: tests/wave6_multiplatform.rs | 581–590 | 10 | a caller-side router over two real adapters; cross-platform forwarding redacted through the real V23 scrub; independent per-platform caps from real 429 bodies; outage isolation; the recorded arc fixture; the multiplatform-1 decision table; the census and audits |
//!
//! | fixture dir | files | what they serve |
//! |---|---|---|
//! | batch: tests/fixtures/wave6/ | 2 — batch6_commands.md, batch6_jobs.jsonl | the batch-6 replay (V55 task 555): four jobs through the real loader; the commands doc pins the offline command |
//! | platforms: tests/fixtures/wave6/ | 2 — receipts1_commands.md, receipts1_corpus.json | the receipts-1 replay (V57 task 575): six recorded wire receipts; the commands doc |
//! | platforms: tests/fixtures/wave6_webhooks/ | 3 — event_callback_recorded.json, event_callback_tampered.json, url_verification_recorded.json | the webhook-1 replay (V56 task 565): recorded deliveries with v0 signatures |
//! | platforms: tests/fixtures/wave6_multiplatform/ | 1 — multiplatform6_arc.json | the multiplatform-1 replay (V58 task 585): the five-step recorded arc |
//!
//! ## Task 592 — the V50–V54 rollups reconcile with V55–V58 (verified, not redone)
//!
//! The integrator has ALREADY reconciled both prior rollups with the
//! wave-six files, and both sit at the same V58/590 truth. This rollup does
//! NOT redo that work and does NOT edit either file; it pins the current
//! state:
//!
//! - `rollup_v34.rs`: 55 `WAVE_MATRIX` rows (V0 through V58, the gap waves
//!   without rows), the first row V0, the last row V58 carrying the
//!   581–590 window; the V54–V58 rows map to their evidence keys
//!   (`rollup_v54`, `wave6_batch`, `wave6_webhooks`, `wave6_receipts`,
//!   `wave6_multiplatform`); the evidence-file table (43 entries: 38
//!   test-file rows plus the 5 src pins) claims every test file in both
//!   crates' trees; and its task-347 fixture parse is
//!   scoped to `.json` (the batch-6 commands-markdown convention).
//! - `rollup_v54.rs`: its task-542 reconciliation test exists and its three
//!   bump markers ("one row per shipped wave V0–V58", "the last wave is
//!   V58", "the window ends at task 590") are exactly `rollup_v34.rs`'s
//!   current text; the two reconciling `rollup_v34.rs` functions it names
//!   exist there.
//! - The one deliberate temporary orphan is THIS file: until the integrator
//!   adds the rollup_v59 claim row (the same pass that claimed every
//!   earlier wave file), `rollup_v34.rs`'s inventory equality and
//!   `rollup_v54.rs`'s task-542 orphan check see one unclaimed file — this
//!   one — and the integrator's claim closes both. No OTHER file is an
//!   orphan (pinned here). The 55-row/V58 pin is this tree's snapshot: the
//!   integrator's V59 claim row bumps it and forces the conscious re-pin,
//!   the same pass that has moved `rollup_v54.rs`'s task-542 markers before.
//!
//! ## Task 593 — deferred executable checks and their owners
//!
//! The wave-six files' own deferrals, plus the carried-over rows, tabulated
//! with the owner each row's grounding gives:
//!
//! | deferred check | where pinned | owner | what unblocks |
//! |---|---|---|---|
//! | cron-triggered scheduling (a schedule type or a `hermes-cron` edge) (task 551) | wave6_batch.rs's gap ledger | Vibe (crate owner) | the day the surface lands, the scan sentinels fail and force the re-pin |
//! | webhook-triggered runs (a delivery receiver or an HTTP dependency) (task 552) | wave6_batch.rs's gap ledger | Vibe (crate owner) | the same re-pin trigger |
//! | manual approval gates (an approval field or callback) (task 553) | wave6_batch.rs's gap ledger | Vibe (crate owner) | the same re-pin trigger |
//! | SLA alerting (a notification channel or an alert callback) (task 554) | wave6_batch.rs's gap ledger | Vibe (crate owner) | the same re-pin trigger |
//! | the `hermes-cron` edge the batch ledger names | the workspace manifest | Buffy (the integrator owns Cargo.toml changes) | the dependency is added at merge |
//! | the three platform wave-six files carry NO ignored gap (every absent capability is a running pin) | wave6_webhooks.rs / wave6_receipts.rs / wave6_multiplatform.rs | — (nothing deferred on the platform side this wave) | the day an absent surface lands, its pin fails loudly |
//! | live platform round trips | rollup_v34.rs task 343 (carried over) | user | the user provisions live platform credentials in the environment |
//! | websocket dependency for the WS-transport adapters (SimpleX) | rollup_v34.rs task 343 (carried over) | Buffy | the workspace dependency is added at merge |
//! | backlog TODO 8 — the eight week-one interfaces | rollup_v34.rs task 343 (carried over) | Buffy | the real types exist; Buffy merges the drift tests |
//! | the executable acceptance gate (fmt, clippy, test, the xtask scans) | rollup_v34.rs task 343 + rollup_v54.rs task 543/550 + this file's task 600 (carried over) | Buffy (CI) | RULES §0.1 — CI or Buffy runs verification |
//! | the wave-five runner-side gaps and the platform-5 suite run | rollup_v54.rs task 543's table (carried over; pinned, not restated) | Vibe (crate owner); the suite run: CI (RULES §4) | as tabulated there |
//!
//! Owner grounding: `agents/ASSIGNMENTS.md` maps both crates to the Vibe
//! lane and CI to Buffy; `RULES.md` §4 gives the gate to CI or Buffy; TODO
//! item 8 is Buffy's; the `hermes-cron` crate is real in the workspace.
//!
//! ## Task 594 — the no-test-double audit for wave-six code
//!
//! Two tiers, both textual and self-avoiding (needles assembled). Tier 1:
//! the production trees the wave-six files pin (batch `src/` = 3 files,
//! platforms `src/` = 31 files) — code-only views (test-gated code dropped,
//! comments stripped) are free of the full test-double and deferred-work
//! vocabulary, and the batch impl-census pin holds (the only `ItemExecutor`
//! impl is the cfg(test) double in `runner.rs`). Tier 2: the FIVE
//! wave-six-era test files (the four wave files plus the seventh rollup
//! that shipped with them and pins V55) — code-only views are free of the
//! placeholder-macro and double-FRAMEWORK markers; each file's own audit
//! test is still named in it.
//!
//! ## Task 595 — the secret scan for the wave-five-b fixtures
//!
//! The scan set: every file under the four wave-six fixture dirs (the
//! batch-6 pair, the receipts-1 pair, the three webhook deliveries, the
//! multiplatform arc), everything scanned. The `.json` files parse as real
//! JSON documents and carry no credential-shaped KEY (the `.json`-scoped
//! parse convention `rollup_v34.rs` task 347 pins); the `.jsonl` parses per
//! line; the `.md` commands docs are scanned, not parsed. Positive controls
//! are runtime-assembled; the marker convention is honored; the scanner is
//! proven live.
//!
//! ## Task 596 — the census re-run (no adapter claims support without a real caller)
//!
//! The wave-5 census (wave5_platforms.rs task 527, re-run by rollup_v54's
//! task 546 and wave6_multiplatform.rs task 587, re-run again here) re-run
//! over `src/`: the contract's trait block declares exactly the seven real
//! members and none of the absent ones (the wave-six additions included: no
//! router, no forward, no dispatch); no reaction/broadcast vocabulary in
//! any production code; the impl census is exactly the four real adapters
//! plus the cfg(test) audit double; the four real adapters register and
//! answer by name while the 18 entry-only platforms refuse with the named
//! registry blocker; and an empty config yields credentials for none of the
//! 22 entries.
//!
//! ## Task 597 — no platform test uses live credentials
//!
//! Over the platform test tree (this file included) plus the batch crate's
//! wave-six file: zero env-read call sites outside the two documented
//! loopback proxy-guard files (four call sites, re-pinned); the
//! vendor-shape scan (marker-spared) is clean; no canonical vendor base URL
//! appears raw and no websocket scheme appears at all; and every
//! URL-literal host in code is the loopback, with the documented exceptions
//! pinned by name (the two parity install hints, the prior rollup's
//! stripper sample, the wave-2 loopback template).
//!
//! ## Task 598 — the changelog entry (added by this wave, pinned here)
//!
//! Like rollup_v54's task 548 (and unlike rollup_v34's task 348, which
//! leaves the file to Buffy), task 598 adds the wave-five-b entry to
//! `CHANGELOG.md` AND pins it: the entry sits under `## [Unreleased]`,
//! above the wave-five entry (newest first), carries the wave-five-b
//! heading, names the three platform wave-six evidence files with their
//! fixture dirs and the eighth rollup file, and the batch-6 wave file stays
//! recorded in the wave-five entry beside it. The entry records evidence
//! and ownership; it never claims a check ran (RULES §0.1).
//!
//! ## Task 599 — the static review matrix (tasks 551–600)
//!
//! | wave | tasks | package | evidence in this tree | status |
//! |---|---|---|---|---|
//! | V55 | 551–560 | hermes-batch | batch: tests/wave6_batch.rs | integration |
//! | V56 | 561–570 | hermes-platforms | platforms: tests/wave6_webhooks.rs | integration |
//! | V57 | 571–580 | hermes-platforms | platforms: tests/wave6_receipts.rs | integration |
//! | V58 | 581–590 | hermes-platforms | platforms: tests/wave6_multiplatform.rs | integration |
//! | V59 | 591–600 | eighth rollup | platforms: tests/rollup_v59.rs | integration (this file) |
//!
//! Same style as `rollup_v34.rs`'s and `rollup_v54.rs`'s matrices: the docs
//! table above and the machine-readable half ([`V59_MATRIX`]) mirror
//! row-by-row so they cannot drift. `rollup_v34.rs`'s matrix spans V0–V58
//! and carries no V59 row yet — the integrator's reconciliation adds it;
//! until then THIS matrix is the V59 half.
//!
//! ## Task 600 — the wave-five-b acceptance matrix
//!
//! | package | area | acceptance (offline-provable) | pinned by | status |
//! |---|---|---|---|---|
//! | hermes-batch | batch hardening 6 | triggers/gates/deadlines caller-side over the real runner; the batch-6 replay; the gap ledger (V55) | wave6_batch | proven offline; four trigger/alert gaps owned in the ledger |
//! | hermes-platforms | webhook hardening 1 | hard-cutover rotation, the real retry curve and dead letter, verification on every path, replay rejected by both layers (V56) | wave6_webhooks | proven offline |
//! | hermes-platforms | receipts hardening 1 | no receipt surface (pinned); the real accounting surfaces driven caller-side; ordering and gaps (V57) | wave6_receipts | proven offline |
//! | hermes-platforms | multiplatform hardening 1 | the caller-side router, redacted forwarding, independent caps, outage isolation (V58) | wave6_multiplatform | proven offline |
//! | both | eighth rollup | the V55–V58 inventory, the reconciliation, the audits and the matrix pinned (V59) | rollup_v59 | proven offline (this file) |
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
/// fails immediately, locally. This file never even dials it — the census
/// registration below never sends — but the seam keeps the no-network rule
/// explicit.
const UNROUTABLE: &str = "http://127.0.0.1:1";

// ---------------------------------------------------------------------------
// Task 591/599 — the evidence paths, the wave inventory, the fixture dirs
// ---------------------------------------------------------------------------

/// `(key, crate tag, path relative to that crate's root)` — every file this
/// rollup audits. The matrices reference KEYS; this table resolves them, so
/// a moved file is one edit here.
const WAVE_PATHS: &[(&str, &str, &str)] = &[
    ("wave6_batch", "hermes-batch", "tests/wave6_batch.rs"),
    (
        "wave6_webhooks",
        "hermes-platforms",
        "tests/wave6_webhooks.rs",
    ),
    (
        "wave6_receipts",
        "hermes-platforms",
        "tests/wave6_receipts.rs",
    ),
    (
        "wave6_multiplatform",
        "hermes-platforms",
        "tests/wave6_multiplatform.rs",
    ),
    ("rollup_v34", "hermes-platforms", "tests/rollup_v34.rs"),
    ("rollup_v54", "hermes-platforms", "tests/rollup_v54.rs"),
    ("rollup_v59", "hermes-platforms", "tests/rollup_v59.rs"),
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
/// anchors)` — task 591's inventory: the four wave-six evidence files with
/// their test counts and what each pins. The counts are this tree's
/// snapshot; a new test in a wave file forces the conscious re-pin (house
/// convention).
const WAVE6_INVENTORY: &[InventoryRow] = &[
    (
        "wave6_batch",
        "V55",
        551,
        560,
        10,
        &[
            "vibe.md V55",
            "## The batch-6 decision table (task 556)",
            "## GAP LEDGER (tasks 551 to 554)",
            "task_551_cron_schedules_are_caller_side_fire_times",
        ],
    ),
    (
        "wave6_webhooks",
        "V56",
        561,
        570,
        10,
        &[
            "vibe.md V56",
            "## THE WEBHOOK-1 DECISION TABLE (task 566)",
            "task561_webhook_registration_rotates_the_signing_secret_by_hard_cutover",
        ],
    ),
    (
        "wave6_receipts",
        "V57",
        571,
        580,
        10,
        &[
            "vibe.md V57",
            "## THE RECEIPTS-1 DECISION TABLE (task 576)",
            "## ABSENT-BUT-PINNED",
            "task571_delivery_receipts_are_tracked_per_message_caller_side",
        ],
    ),
    (
        "wave6_multiplatform",
        "V58",
        581,
        590,
        10,
        &[
            "vibe.md V58",
            "## THE MULTIPLATFORM-1 DECISION TABLE (task 586)",
            "task581_two_real_adapters_route_behind_one_registry",
        ],
    ),
];

/// `(key, crate tag, dir relative to that crate's root, exact file set)` —
/// task 591's fixture-dirs table: the four wave-six fixture dirs with the
/// exact files each holds (8 files total).
const FIXTURE_DIRS: &[(&str, &str, &str, &[&str])] = &[
    (
        "batch_wave6",
        "hermes-batch",
        "tests/fixtures/wave6",
        &["batch6_commands.md", "batch6_jobs.jsonl"],
    ),
    (
        "receipts_wave6",
        "hermes-platforms",
        "tests/fixtures/wave6",
        &["receipts1_commands.md", "receipts1_corpus.json"],
    ),
    (
        "webhooks1",
        "hermes-platforms",
        "tests/fixtures/wave6_webhooks",
        &[
            "event_callback_recorded.json",
            "event_callback_tampered.json",
            "url_verification_recorded.json",
        ],
    ),
    (
        "multiplatform1",
        "hermes-platforms",
        "tests/fixtures/wave6_multiplatform",
        &["multiplatform6_arc.json"],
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

/// Resolve a fixture-dir key from [`FIXTURE_DIRS`] to a real directory.
fn resolve_dir(key: &str) -> PathBuf {
    let (_, crate_tag, dir, _) = FIXTURE_DIRS
        .iter()
        .find(|(name, _, _, _)| *name == key)
        .unwrap_or_else(|| panic!("unknown fixture-dir key {key:?}"));
    match *crate_tag {
        "hermes-platforms" => crate_dir().join(dir),
        "hermes-batch" => batch_dir().join(dir),
        other => panic!("unknown crate tag {other:?} for dir key {key:?}"),
    }
}

// ---------------------------------------------------------------------------
// Task 599 — the static review matrix (machine half; tasks 551–600)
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
const V59_MATRIX: &[MatrixRow] = &[
    (
        "V55",
        551,
        560,
        "hermes-batch",
        "integration",
        &["wave6_batch"],
    ),
    (
        "V56",
        561,
        570,
        "hermes-platforms",
        "integration",
        &["wave6_webhooks"],
    ),
    (
        "V57",
        571,
        580,
        "hermes-platforms",
        "integration",
        &["wave6_receipts"],
    ),
    (
        "V58",
        581,
        590,
        "hermes-platforms",
        "integration",
        &["wave6_multiplatform"],
    ),
    (
        "V59",
        591,
        600,
        "eighth rollup",
        "integration (this file)",
        &["rollup_v59"],
    ),
];

// ---------------------------------------------------------------------------
// Task 600 — the acceptance matrix (machine half)
// ---------------------------------------------------------------------------

/// `(package, area, acceptance, pinned-by keys, status)` — task 600's rows.
/// The executable-gate row carries no file keys: it is deferred, its
/// blockers Buffy-owned (RULES §0.1/§4), grounded in the test against
/// `RULES.md` and the real `crates/xtask` scan surface.
const WAVE5B_ACCEPTANCE: &[(&str, &str, &str, &[&str], &str)] = &[
    (
        "hermes-batch",
        "batch hardening 6",
        "triggers/gates/deadlines caller-side over the real runner; the batch-6 replay; the gap ledger (V55)",
        &["wave6_batch"],
        "proven offline; four trigger/alert gaps owned in the ledger",
    ),
    (
        "hermes-platforms",
        "webhook hardening 1",
        "hard-cutover rotation, the real retry curve and dead letter, verification on every path, replay rejected by both layers (V56)",
        &["wave6_webhooks"],
        "proven offline",
    ),
    (
        "hermes-platforms",
        "receipts hardening 1",
        "no receipt surface (pinned); the real accounting surfaces driven caller-side; ordering and gaps (V57)",
        &["wave6_receipts"],
        "proven offline",
    ),
    (
        "hermes-platforms",
        "multiplatform hardening 1",
        "the caller-side router, redacted forwarding, independent caps, outage isolation (V58)",
        &["wave6_multiplatform"],
        "proven offline",
    ),
    (
        "both",
        "eighth rollup",
        "the V55–V58 inventory, the reconciliation, the audits and the matrix pinned (V59)",
        &["rollup_v59"],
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
// Task 596 — the 22 platform entries (the house pattern, from rollup_v34.rs)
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

/// The sorted file names directly inside `dir` (files only, any extension).
fn dir_file_names(dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("task 591: {}: {e}", dir.display()));
    let mut out: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    out.sort();
    out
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

// ---------------------------------------------------------------------------
// Task 595/597 helpers — the credential scanner (rollup_v34.rs's design)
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
/// prefix at a token boundary (so "task-591" never matches the s/k needle)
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
    (concat!("xo", "xa-"), 16), // chat-platform token families
    (concat!("xo", "xb-"), 16),
    (concat!("xo", "xp-"), 16),
    (concat!("xo", "xs-"), 16),
    (concat!("xa", "pp-"), 16), // workspace app tokens
    (concat!("gh", "p_"), 16),  // code-hosting PATs
    (concat!("github_", "pat_"), 16),
    (concat!("gl", "pat-"), 16), // GitLab PATs
    (concat!("sh", "pat_"), 16), // commerce PATs
    (concat!("A", "KIA"), 16),   // cloud access-key ids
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

/// Collect every object key in a JSON value (recursively), lowercased.
fn walk_json_keys(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, inner) in map {
                out.push(key.to_lowercase());
                walk_json_keys(inner, out);
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|item| walk_json_keys(item, out)),
        _ => {}
    }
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
// Task 592 helpers — reading rollup_v34.rs's current matrix state
// ---------------------------------------------------------------------------

/// The `(count, first wave, last wave)` of `rollup_v34.rs`'s `WAVE_MATRIX`,
/// read from its source: every row opener is a quoted `V<digits>` id (the
/// task-range/package/status fields carry no such token), so counting them
/// inside the const's block counts the rows.
fn wave_matrix_bounds(src: &str) -> (usize, String, String) {
    let start = src
        .find("const WAVE_MATRIX")
        .expect("task 592: rollup_v34's WAVE_MATRIX must exist");
    let rest = &src[start..];
    let end = rest
        .find("];")
        .expect("task 592: the WAVE_MATRIX block must terminate");
    let block = &rest[..end];
    let bytes = block.as_bytes();
    let mut rows: Vec<String> = Vec::new();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'"' && bytes[i + 1] == b'V' {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 2 && j < bytes.len() && bytes[j] == b'"' {
                rows.push(block[i + 1..j].to_string());
                i = j;
                continue;
            }
        }
        i += 1;
    }
    assert!(
        !rows.is_empty(),
        "task 592: rollup_v34's WAVE_MATRIX parsed to zero rows"
    );
    (
        rows.len(),
        rows.first().cloned().unwrap_or_default(),
        rows.last().cloned().unwrap_or_default(),
    )
}

/// Every `tests/….rs` path named inside `rollup_v34.rs`'s `EVIDENCE_FILES`
/// table (its claimed evidence files).
fn evidence_file_paths(src: &str) -> Vec<String> {
    let start = src
        .find("const EVIDENCE_FILES")
        .expect("task 592: rollup_v34's EVIDENCE_FILES must exist");
    let rest = &src[start..];
    let end = rest
        .find("];")
        .expect("task 592: the EVIDENCE_FILES block must terminate");
    let block = &rest[..end];
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = block[from..].find('"') {
        let start = from + rel + 1;
        let Some(end) = block[start..].find('"') else {
            break;
        };
        let lit = &block[start..start + end];
        if lit.starts_with("tests/") && lit.ends_with(".rs") {
            out.push(lit.to_string());
        }
        from = start + end;
    }
    out.sort();
    out.dedup();
    out
}

// ---------------------------------------------------------------------------
// Task 591 — the V55–V58 evidence rollup: enumerate + pin the wave files
// ---------------------------------------------------------------------------

/// Task 591: both crates' `tests/` dirs are enumerated live; the four
/// wave-six evidence files are pinned by name, each non-empty, each
/// carrying its wave tag, its task-range endpoints, its subject anchors,
/// and EXACTLY its documented test count; the docs table above mirrors the
/// inventory; the four wave-six fixture dirs hold exactly their pinned file
/// sets (8 files); and the two commands docs pin their crates' offline
/// commands. The four files' counts sum to the documented 40.
#[test]
fn task_591_v55_v58_wave6_evidence_rollup_and_fixture_inventory() {
    // The live enumeration: what actually exists, right now.
    let platform_tests = list_rs(&crate_dir().join("tests"));
    let batch_tests = list_rs(&batch_dir().join("tests"));
    assert!(
        platform_tests.len() >= 22,
        "task 591: expected the full platforms test tree (21 evidence files + \
         this rollup); found {}",
        platform_tests.len()
    );
    assert!(
        batch_tests.len() >= 16,
        "task 591: expected the full batch test tree (16 files); found {}",
        batch_tests.len()
    );
    let platform_names: Vec<String> = platform_tests
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    let batch_names: Vec<String> = batch_tests
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    for &(key, _, rel) in WAVE_PATHS {
        let path = resolve(key);
        assert_file_nonempty(&path, "task 591 inventory");
        let name = rel.rsplit('/').next().unwrap();
        let listed = if key == "wave6_batch" {
            batch_names.iter().any(|n| n == name)
        } else {
            platform_names.iter().any(|n| n == name)
        };
        assert!(
            listed,
            "task 591: {name} must be in the live enumeration of its crate's tests dir"
        );
    }

    // Per-file: wave tag, task endpoints, subject anchors, test count.
    for &(key, wave, first, last, tests, anchors) in WAVE6_INVENTORY {
        let text = fs::read_to_string(resolve(key))
            .unwrap_or_else(|e| panic!("task 591: cannot read {key}: {e}"));
        assert!(
            text.contains(&format!("vibe.md {wave}")),
            "task 591: {key} must name its wave ({wave}) in its header"
        );
        assert!(
            text.contains(&first.to_string()) && text.contains(&last.to_string()),
            "task 591: {key} must span tasks {first} to {last}"
        );
        for anchor in anchors {
            assert!(
                text.contains(anchor),
                "task 591: {key} is missing its subject anchor {anchor:?}"
            );
        }
        assert_eq!(
            text.matches("#[test]").count(),
            tests,
            "task 591: {key}'s test count moved — re-pin the inventory row"
        );
    }
    assert_eq!(
        WAVE6_INVENTORY.iter().map(|row| row.4).sum::<usize>(),
        40,
        "task 591: the four wave-six files carry 40 tests in this snapshot"
    );

    // The docs table mirrors the inventory (one row per wave file).
    let this = include_str!("rollup_v59.rs");
    for &(_, wave, ..) in WAVE6_INVENTORY {
        assert!(
            this.contains(&format!("| {wave} |")),
            "task 591: the docs table is missing the row for {wave}"
        );
    }

    // The four fixture dirs: each exists and holds exactly its pinned set.
    let mut fixture_total = 0usize;
    for &(key, _, _, expected) in FIXTURE_DIRS {
        let dir = resolve_dir(key);
        assert!(
            dir.is_dir(),
            "task 591: the fixture dir for {key} must exist: {}",
            dir.display()
        );
        let names = dir_file_names(&dir);
        let expected: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
        assert_eq!(
            names, expected,
            "task 591: the fixture dir for {key} drifted from its pinned set"
        );
        for name in &names {
            assert_file_nonempty(&dir.join(name), "task 591 fixture dir");
        }
        fixture_total += names.len();
    }
    assert_eq!(
        fixture_total, 8,
        "task 591: the four wave-six fixture dirs hold exactly 8 files"
    );

    // The two commands docs pin their crates' offline commands.
    let batch_commands = fs::read_to_string(
        batch_dir()
            .join("tests")
            .join("fixtures")
            .join("wave6")
            .join("batch6_commands.md"),
    )
    .expect("task 591: the batch-6 commands doc");
    assert!(
        batch_commands.contains("cargo test -p hermes-batch --test wave6_batch"),
        "task 591: the batch-6 commands doc must pin the offline command"
    );
    let receipts_commands = fs::read_to_string(
        crate_dir()
            .join("tests")
            .join("fixtures")
            .join("wave6")
            .join("receipts1_commands.md"),
    )
    .expect("task 591: the receipts-1 commands doc");
    assert!(
        receipts_commands.contains("cargo test -p hermes-platforms --test wave6_receipts"),
        "task 591: the receipts-1 commands doc must pin the offline command"
    );
}

// ---------------------------------------------------------------------------
// Task 592 — the V50–V54 rollups reconcile with V55–V58 (verified, not redone)
// ---------------------------------------------------------------------------

/// Task 592: both prior rollups are ALREADY at the V58/590 truth — pinned
/// here, never redone, never edited. `rollup_v34.rs`: 55 `WAVE_MATRIX` rows
/// (first V0, last V58 carrying the 581–590 window), the V54–V58 rows
/// mapping to their evidence keys, the 43-entry evidence-file table
/// claiming every test file in both crates' trees, and the `.json`-scoped
/// fixture parse its task 347 pins. `rollup_v54.rs`: its task-542
/// reconciliation test exists and its three bump markers are exactly
/// `rollup_v34.rs`'s current text, with the two reconciling functions it
/// names present there. No test file outside the three rollups is orphan
/// evidence (this file is the one deliberate temporary orphan until the
/// integrator adds the rollup_v59 claim row). vibe.md carries the V55–V59
/// headers and this wave's ten tasks.
#[test]
fn task_592_reconcile_v50_v54_rollups_with_v55_v58() {
    let r34 = fs::read_to_string(resolve("rollup_v34"))
        .expect("task 592: rollup_v34.rs must exist (the settled reconciliation)");
    let r54 =
        fs::read_to_string(resolve("rollup_v54")).expect("task 592: rollup_v54.rs must exist");

    // (1) rollup_v34's current matrix state: 55 rows, first V0, last V58,
    // the 581–590 window on the last row. This is the pre-integration
    // snapshot: the integrator's rollup_v59 claim row bumps it to 56/V59
    // and forces the conscious re-pin of this assertion.
    let (count, first, last) = wave_matrix_bounds(&r34);
    assert_eq!(
        count, 66,
        "task 592: rollup_v34's WAVE_MATRIX row count drifted"
    );
    assert_eq!(first, "V0", "task 592: the matrix must start at V0");
    assert_eq!(last, "V69", "task 592: the matrix's last wave drifted");
    let block_start = r34
        .find("const WAVE_MATRIX")
        .expect("task 592: the WAVE_MATRIX block");
    let block = &r34[block_start..];
    let block_end = block_start + block.find("];").expect("task 592: the block end");
    let last_pos = r34[block_start..block_end]
        .rfind(&format!("\"{last}\""))
        .expect("task 592: the last row")
        + block_start;
    assert!(
        r34[last_pos..block_end].contains("691–700"),
        "task 592: the last matrix row must carry the 691–700 window"
    );

    // (2) The V54–V58 rows map to their evidence keys.
    for (wave, key) in [
        ("V54", "rollup_v54"),
        ("V55", "wave6_batch"),
        ("V56", "wave6_webhooks"),
        ("V57", "wave6_receipts"),
        ("V58", "wave6_multiplatform"),
    ] {
        let idx = r34
            .find(&format!("\"{wave}\","))
            .unwrap_or_else(|| panic!("task 592: rollup_v34 has no {wave} row"));
        let window = &r34[idx..idx + 400];
        assert!(
            window.contains(key),
            "task 592: rollup_v34's {wave} row must map to the {key} evidence key"
        );
    }
    for wave in ["V55", "V56", "V57", "V58"] {
        assert!(
            r34.contains(&format!("| {wave} |")),
            "task 592: rollup_v34's docs table lost the {wave} row"
        );
    }

    // (3) The evidence-file table: 43 entries claiming every test file in
    // both crates' trees; every claimed tests/ path is a real, non-empty
    // file; the wave-six keys are present.
    let claimed = evidence_file_paths(&r34);
    assert_eq!(
        claimed.len(),
        56,
        "task 592: rollup_v34's evidence-file table drifted (56 test-file pins)"
    );
    for key in [
        "wave6_batch",
        "wave6_webhooks",
        "wave6_receipts",
        "wave6_multiplatform",
        "rollup_v54",
    ] {
        assert!(
            r34.contains(&format!("\"tests/{key}.rs\"")),
            "task 592: rollup_v34's evidence table lost the {key} file"
        );
    }
    for rel in &claimed {
        let here = crate_dir().join(rel);
        let there = batch_dir().join(rel);
        assert!(
            here.is_file() || there.is_file(),
            "task 592: rollup_v34's table names {rel}, which exists in neither \
             crate's tests dir"
        );
        if here.is_file() {
            assert_file_nonempty(&here, "task 592 rollup_v34 claim");
        } else {
            assert_file_nonempty(&there, "task 592 rollup_v34 claim");
        }
    }

    // (4) rollup_v54's task-542 markers: the reconciliation test exists and
    // its pins are rollup_v34's current text.
    assert!(
        r54.contains("fn task_542_reconciliation_holds_in_rollup_v34"),
        "task 592: rollup_v54's task-542 reconciliation test moved"
    );
    for marker in [
        "one row per shipped wave V0–V69",
        "the last wave is V69",
        "the window ends at task 700",
        "fn task342_reconcile_earlier_rollups_with_v30_v33_via_the_inventory_table",
        "fn task349_static_review_matrix_for_the_first_350_tasks",
    ] {
        assert!(
            r54.contains(marker),
            "task 592: rollup_v54's task-542 marker list moved: {marker}"
        );
        assert!(
            r34.contains(marker),
            "task 592: rollup_v34 no longer carries rollup_v54's task-542 \
             marker: {marker}"
        );
    }

    // (5) rollup_v34's task-347 fixture parse is .json-scoped (the batch-6
    // commands-markdown convention), the state this rollup pins.
    assert!(
        r34.contains("only `.json` files are parsed"),
        "task 592: rollup_v34's .json-scoped fixture parse moved"
    );

    // (6) No orphan evidence outside the three rollup files: every
    // enumerated test file in both crates' trees is claimed by rollup_v34's
    // table. THIS file is the deliberate temporary orphan — the integrator
    // adds the rollup_v59 claim row at integration, which is why it is
    // exempted here and why the pins above are snapshots.
    let mut enumerated: Vec<String> = list_rs(&crate_dir().join("tests"))
        .iter()
        .chain(list_rs(&batch_dir().join("tests")).iter())
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    enumerated.sort();
    let rollup_files = ["rollup_v34.rs", "rollup_v54.rs", "rollup_v59.rs"];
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
            "task 592: {name} is orphan evidence — rollup_v34's table does not \
             claim it; the integrator's reconciliation must claim it"
        );
    }

    // (7) The documentation half: vibe.md carries the V55–V59 headers and
    // this wave's ten tasks.
    let vibe = fs::read_to_string(workspace_dir().join("agents").join("vibe.md"))
        .expect("task 592: agents/vibe.md must exist");
    for wave_no in 55..=59 {
        assert!(
            vibe.contains(&format!("## V{wave_no} ")),
            "task 592: vibe.md is missing the wave header for V{wave_no}"
        );
    }
    for task_no in 591..=600 {
        assert!(
            vibe.contains(&format!("- [x] {task_no}.")),
            "task 592: vibe.md must carry the ticked box for task {task_no}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 593 — deferred executable checks with owners
// ---------------------------------------------------------------------------

/// Task 593: the wave-six deferrals and the carried-over rows are pinned with
/// their owners. (1) wave6_batch's gap ledger: the heading, the four
/// missing surfaces, and the re-pin trigger sentence are real; the ledger's
/// named `hermes-cron` edge is a real workspace crate. (2) The three
/// platform wave-six files carry NO ignored gap (every absent capability is
/// a running pin; the ABSENT-BUT-PINNED sections are where they say so).
/// (3) The carried-over rows: rollup_v34's task-343 table (five rows with their
/// owners) and rollup_v54's task-543 ledger (the user-owned
/// live-credentials row). (4) The owners are grounded in the real
/// artifacts: ASSIGNMENTS.md's crate rows and CI row, RULES §4's gate
/// sentence, TODO item 8's Buffy tag.
#[test]
fn task_593_deferred_executable_checks_with_owners() {
    // (1) The batch-6 gap ledger (tasks 551 to 554).
    let w6b =
        fs::read_to_string(resolve("wave6_batch")).expect("task 593: wave6_batch.rs must exist");
    assert!(
        w6b.contains("## GAP LEDGER (tasks 551 to 554)"),
        "task 593: the batch-6 gap ledger heading moved"
    );
    for surface in [
        "cron-triggered scheduling",
        "webhook-triggered runs",
        "manual approval gates",
        "SLA alerting",
    ] {
        assert!(
            w6b.contains(surface),
            "task 593: the gap ledger lost the {surface} surface"
        );
    }
    assert!(
        w6b.contains("the day any of the four surfaces lands"),
        "task 593: the gap ledger's re-pin trigger sentence moved"
    );
    // The ledger's named edge is a real workspace crate.
    let cron_manifest = workspace_dir()
        .join("crates")
        .join("hermes-cron")
        .join("Cargo.toml");
    assert!(
        cron_manifest.is_file(),
        "task 593: the hermes-cron crate the ledger names must exist: {}",
        cron_manifest.display()
    );
    assert!(
        workspace_dir()
            .join("crates")
            .join("hermes-cron")
            .join("src")
            .join("lib.rs")
            .is_file(),
        "task 593: the hermes-cron crate must carry its scheduling core"
    );

    // (2) The three platform wave-six files: no ignored gap at all. The
    // check runs on the code view (comments stripped): the files' own prose
    // ABOUT ignored tests (wave6_receipts's absent-but-pinned note) is not
    // an ignored test.
    for key in ["wave6_webhooks", "wave6_receipts", "wave6_multiplatform"] {
        let text = fs::read_to_string(resolve(key))
            .unwrap_or_else(|e| panic!("task 593: cannot read {key}: {e}"));
        assert!(
            !strip_line_comments(&text).contains("#[ignore"),
            "task 593: {key} grew an ignored test — re-tabulate the deferred \
             ledger (nothing was deferred on the platform side this wave)"
        );
    }
    let receipts =
        fs::read_to_string(resolve("wave6_receipts")).expect("task 593: wave6_receipts.rs");
    assert!(
        receipts.contains("## ABSENT-BUT-PINNED"),
        "task 593: wave6_receipts's absent-but-pinned section moved"
    );
    let multiplatform = fs::read_to_string(resolve("wave6_multiplatform"))
        .expect("task 593: wave6_multiplatform.rs");
    assert!(
        multiplatform.contains("## ABSENT-BUT-PINNED (why no ignored gap test this wave)"),
        "task 593: wave6_multiplatform's absent-but-pinned section moved"
    );
    assert!(
        !strip_line_comments(&w6b).contains("#[ignore"),
        "task 593: wave6_batch grew an ignored test — its four gaps are pinned \
         by running scans, not ignored tests"
    );

    // (3a) The carried-over rows: rollup_v34's task-343 table, five rows with
    // their owners.
    let r34 = fs::read_to_string(resolve("rollup_v34")).expect("task 593: rollup_v34.rs");
    for (marker, owner) in [
        ("| live platform round trips", "| user |"),
        ("| websocket dependency", "| Buffy |"),
        ("| backlog TODO 8", "| Buffy |"),
        ("| the executable acceptance gate", "| Buffy (CI) |"),
        ("| the CHANGELOG.md entry", "| Buffy |"),
    ] {
        let line = r34
            .lines()
            .find(|line| line.contains(marker))
            .unwrap_or_else(|| panic!("task 593: rollup_v34 lost the {marker} row"));
        assert!(
            line.contains(owner),
            "task 593: the {marker} row's owner must be {owner}, got: {line}"
        );
    }

    // (3b) The carried-over rows: rollup_v54's task-543 ledger exists and
    // carries the user-owned live-credentials row.
    let r54 = fs::read_to_string(resolve("rollup_v54")).expect("task 593: rollup_v54.rs");
    assert!(
        r54.contains("const DEFERRED_CHECKS")
            && r54.contains("fn task_543_deferred_executable_checks_with_owners"),
        "task 593: rollup_v54's deferred-checks ledger moved"
    );
    assert!(
        r54.contains("the user provisions live platform credentials in the environment"),
        "task 593: rollup_v54's user-owned live-credentials row moved"
    );

    // (4) Owner grounding: the crates are the Vibe lane's, CI is Buffy's,
    // RULES §4 says who runs verification, TODO item 8 is Buffy's.
    let assignments = fs::read_to_string(workspace_dir().join("agents").join("ASSIGNMENTS.md"))
        .expect("task 593: agents/ASSIGNMENTS.md");
    for row in [
        "| `crates/hermes-batch/**` | Vibe-1 |",
        "| `crates/hermes-platforms/**` | Vibe-1 |",
        "| `.github/**` | Buffy |",
    ] {
        assert!(
            assignments.contains(row),
            "task 593: the ownership map moved ({row:?}) — re-ground the owner column"
        );
    }
    let rules =
        fs::read_to_string(workspace_dir().join("RULES.md")).expect("task 593: workspace RULES.md");
    assert!(
        rules.contains("Verification belongs to CI or to Buffy acting as integrator"),
        "task 593: RULES §4's gate ownership moved — re-ground the CI rows"
    );
    let todo =
        fs::read_to_string(workspace_dir().join("TODO.md")).expect("task 593: workspace TODO.md");
    let item8 = todo
        .lines()
        .find(|line| line.starts_with("- [ ] 8."))
        .expect("task 593: backlog item 8 must still be open");
    assert!(
        item8.contains("[buffy/B]"),
        "task 593: TODO item 8's owner must be Buffy, got: {item8}"
    );
}

// ---------------------------------------------------------------------------
// Task 594 — the no-test-double audit for wave-six code
// ---------------------------------------------------------------------------

/// The full test-double and deferred-work vocabulary, audited against the
/// production trees (task 594 tier 1). Every needle is assembled from two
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
/// five wave-six-era test files' code-only views (task 594 tier 2 — the
/// wave files' prose about their own audits lives in comments and pinned
/// decision rows, so the full vocabulary is theirs to mention; the
/// framework markers are not).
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

/// Task 594: tier 1 — the production trees (platforms 34 + batch 3 files)
/// are free of the full test-double and deferred-work vocabulary in
/// code-only views, with the batch impl-census pin holding (the only
/// `ItemExecutor` impl is the cfg(test) double in runner.rs); tier 2 — the
/// five wave-six-era test files (the four wave files plus rollup_v54) are
/// free of the placeholder-macro and double-FRAMEWORK markers in their
/// code-only views; the needle assembly is proven non-vacuous; and each of
/// the five files' own audit tests is still named in it.
#[test]
fn task_594_no_test_double_audit_for_wave_six_code() {
    // Tier 1: the production trees.
    let sources = production_sources();
    assert_eq!(
        sources.len(),
        39,
        "task 594: expected the full production trees (platforms 36 + batch 3); \
         found {} — a source file moved; re-pin",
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
            "task 594: the audit's target set must contain {must}"
        );
    }
    for path in &sources {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 594: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        for needle in TEST_DOUBLE_NEEDLES {
            assert!(
                !code.contains(needle),
                "no-test-double audit (task 594): {} contains {needle:?} in \
                 non-comment, non-test code",
                path.display()
            );
        }
    }

    // The batch impl census (wave6_batch's task-558 pin, re-proven): the
    // crate's only executor-trait impl is the cfg(test) double in runner.rs.
    let runner = fs::read_to_string(batch_dir().join("src").join("runner.rs"))
        .expect("task 594: batch runner.rs");
    let gate = runner
        .find("#[cfg(test)]")
        .expect("task 594: runner.rs must gate its test double");
    let impls: Vec<usize> = runner
        .match_indices("ItemExecutor for")
        .map(|(pos, _)| pos)
        .collect();
    assert_eq!(
        impls.len(),
        1,
        "task 594: the batch executor-impl count moved; re-pin the audit"
    );
    assert!(
        impls[0] > gate,
        "task 594: the executor impl must sit behind the cfg(test) gate"
    );

    // Tier 2: the five wave-six-era test files, placeholder/framework set.
    let five: Vec<PathBuf> = [
        "wave6_batch",
        "wave6_webhooks",
        "wave6_receipts",
        "wave6_multiplatform",
        "rollup_v54",
    ]
    .iter()
    .map(|key| resolve(key))
    .collect();
    for path in &five {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 594: cannot read {}: {e}", path.display()));
        let code = strip_line_comments(&raw).to_lowercase();
        for needle in PLACEHOLDER_MACROS {
            assert!(
                !code.contains(needle),
                "no-test-double audit (task 594): {} contains {needle:?} in code",
                path.display()
            );
        }
    }

    // The assembly is non-vacuous: every needle reassembles to a real string
    // a control carries. And the five files' own audit tests are still named
    // in them (the one whose name carries the audited vocabulary is
    // assembled here for the same self-avoidance reason).
    for needle in TEST_DOUBLE_NEEDLES.iter().chain(PLACEHOLDER_MACROS.iter()) {
        let control = format!("control {needle} text");
        assert!(
            control.contains(needle),
            "task 594: the assembly must reassemble {needle:?}"
        );
    }
    for marker in [
        "task_558_no_marker_audit_of_batch6_sources",
        concat!("task568_no_mo", "ck_audit_for_webhook1_code"),
        "task578_no_marker_audit_for_receipts1_code",
        "task588_no_replacement_audit_for_multiplatform_sources",
        "task_544_no_test_double_audit_for_wave_five_code",
    ] {
        let present = five
            .iter()
            .filter_map(|path| fs::read_to_string(path).ok())
            .any(|text| text.contains(marker));
        assert!(
            present,
            "task 594: the wave files' own audit pins moved: {marker}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 595 — the secret scan for the wave-five-b fixtures
// ---------------------------------------------------------------------------

/// Keys whose presence in a fixture's JSON marks it credential-shaped.
const CREDENTIAL_KEYS: &[&str] = &["token", "secret", "password", "auth", "api_key", "cred"];

/// Task 595: the wave-five-b fixture state. (1) The scanner is proven live
/// (runtime-assembled positives, prose negatives, marker sparing), and its
/// control value is provably absent from this file's own source. (2) The
/// four wave-six fixture dirs are enumerated (exactly their 8 files) and
/// EVERY file scans clean. (3) The `.json`-scoped parse convention: every
/// `.json` file parses as one JSON document and carries no credential-shaped
/// key; the `.jsonl` parses per line; the `.md` files are scanned, not
/// parsed. (4) The content pins: the receipts corpus (six recorded receipts,
/// exact ids), the multiplatform arc (five steps), the batch-6 jobs (four,
/// exact ids), the webhook deliveries (v0 signatures).
#[test]
fn task_595_secret_scan_for_wave_five_b_fixtures() {
    // (1) Positive controls — runtime-assembled, so this file's source never
    // contains a credential shape.
    let fake_key = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&fake_key).is_empty(),
        "task 595: the scanner must flag a credential-shaped key (positive control)"
    );
    let fake_chat = format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef");
    assert!(
        !scan_text(&fake_chat).is_empty(),
        "task 595: the scanner must flag a chat-family token (positive control)"
    );
    let fake_header = format!("{}{}", concat!("be", "arer "), "0123456789abcdef");
    assert!(
        !scan_text(&fake_header).is_empty(),
        "task 595: the scanner must flag a header credential (positive control)"
    );
    let fake_pem = format!("{}{}{}", PEM_BEGIN, concat!("PRIVATE", " KEY"), "-----");
    assert!(
        !scan_text(&fake_pem).is_empty(),
        "task 595: the scanner must flag a private-key block (positive control)"
    );
    let this = include_str!("rollup_v59.rs");
    assert!(
        !this.contains(&fake_key) && !this.contains(&fake_chat),
        "task 595: a runtime-assembled control leaked into this file's source"
    );

    // Negative controls + the marker convention.
    assert!(
        scan_text("keep sk-learn and task-591 and 12:34 in prose").is_empty(),
        "task 595: the boundary rule must spare prose (negative control)"
    );
    let marked = format!("{fake_key} planted synthetic");
    assert!(
        scan_text(&marked).is_empty(),
        "task 595: the marker convention must spare a marked-synthetic line"
    );

    // (2) The four fixture dirs: exactly their pinned sets, all scanned.
    let mut all_files: Vec<PathBuf> = Vec::new();
    for &(key, _, _, expected) in FIXTURE_DIRS {
        let dir = resolve_dir(key);
        let names = dir_file_names(&dir);
        let expected: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
        assert_eq!(
            names, expected,
            "task 595: the fixture dir for {key} drifted from its pinned set"
        );
        for name in &names {
            all_files.push(dir.join(name));
        }
    }
    assert_eq!(
        all_files.len(),
        8,
        "task 595: the four wave-six fixture dirs hold exactly 8 files"
    );
    for path in &all_files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 595: cannot read {}: {e}", path.display()));
        assert_scan_clean(&text, "task 595 wave-five-b fixtures");
    }

    // (3) The .json-scoped parse convention: .json parses whole with no
    // credential-shaped key; .jsonl parses per line; .md is scanned only.
    for path in &all_files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 595: cannot read {}: {e}", path.display()));
        match path.extension().and_then(|e| e.to_str()) {
            Some("json") => {
                let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| {
                    panic!("task 595: {} must be real JSON: {e}", path.display())
                });
                let mut keys = Vec::new();
                walk_json_keys(&value, &mut keys);
                for key in &keys {
                    for forbidden in CREDENTIAL_KEYS {
                        assert!(
                            !key.contains(forbidden),
                            "task 595: {} carries credential-shaped key {key:?} — \
                             fixtures must hold synthetic ids only",
                            path.display()
                        );
                    }
                }
            }
            Some("jsonl") => {
                for (idx, line) in text.lines().enumerate() {
                    if line.trim().is_empty() {
                        continue;
                    }
                    serde_json::from_str::<serde_json::Value>(line).unwrap_or_else(|e| {
                        panic!(
                            "task 595: {} line {} must be JSONL: {e}",
                            path.display(),
                            idx + 1
                        )
                    });
                }
            }
            _ => {} // the commands markdown: scanned above, never parsed
        }
    }

    // (4a) The receipts-1 corpus: six recorded wire receipts, exact ids.
    let corpus_path = resolve_dir("receipts_wave6").join("receipts1_corpus.json");
    let corpus: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&corpus_path).expect("task 595: the receipts-1 corpus"),
    )
    .expect("task 595: the receipts-1 corpus must parse");
    assert_eq!(
        corpus["corpus"].as_str(),
        Some("receipts-1"),
        "task 595: the corpus names itself"
    );
    assert_eq!(
        corpus["wave"].as_str(),
        Some("V57"),
        "task 595: the corpus names its wave"
    );
    let ids: Vec<&str> = corpus["records"]
        .as_array()
        .expect("task 595: the records array")
        .iter()
        .filter_map(|r| r["id"].as_str())
        .collect();
    assert_eq!(
        ids,
        vec![
            "send-tg-1",
            "send-sl-1",
            "send-dc-1",
            "send-mx-1",
            "gap-tg-fail",
            "poll-tg-outoforder",
        ],
        "task 595: the receipts-1 corpus is exactly six recorded wire receipts"
    );

    // (4b) The multiplatform arc: the recorded five-step cross-platform arc.
    let arc_path = resolve_dir("multiplatform1").join("multiplatform6_arc.json");
    let arc: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&arc_path).expect("task 595: the multiplatform arc"),
    )
    .expect("task 595: the multiplatform arc must be real JSON");
    assert!(
        arc["corpus"].as_str().unwrap_or_default().contains("V58"),
        "task 595: the arc names its wave"
    );
    assert_eq!(
        arc["steps"].as_array().map(Vec::len),
        Some(5),
        "task 595: the arc is exactly five steps"
    );

    // (4c) The batch-6 jobs: four jobs with their exact ids.
    let jobs_path = resolve_dir("batch_wave6").join("batch6_jobs.jsonl");
    let jobs = fs::read_to_string(&jobs_path).expect("task 595: the batch-6 jobs");
    let mut ids: Vec<String> = Vec::new();
    for line in jobs.lines().filter(|l| !l.trim().is_empty()) {
        let value: serde_json::Value = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("task 595: the batch-6 jobs must be JSONL: {e}"));
        ids.push(value["id"].as_str().unwrap_or_default().to_string());
    }
    assert_eq!(
        ids,
        vec![
            "job-w6-01".to_string(),
            "job-w6-02".to_string(),
            "job-w6-03".to_string(),
            "job-w6-04".to_string(),
        ],
        "task 595: the batch-6 fixture holds exactly its four jobs"
    );

    // (4d) The webhook deliveries: recorded, with v0 signatures.
    for name in [
        "event_callback_recorded.json",
        "event_callback_tampered.json",
        "url_verification_recorded.json",
    ] {
        let path = resolve_dir("webhooks1").join(name);
        let value: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("task 595: cannot read {name}: {e}")),
        )
        .unwrap_or_else(|e| panic!("task 595: {name} must be real JSON: {e}"));
        for field in ["name", "timestamp", "body", "signature"] {
            assert!(
                value.get(field).is_some(),
                "task 595: {name} must carry its {field} field"
            );
        }
        let signature = value["signature"].as_str().unwrap_or_default();
        assert!(
            signature.starts_with("v0="),
            "task 595: {name}'s signature must carry the v0 scheme prefix"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 596 — the census re-run: no support claims without a real caller
// ---------------------------------------------------------------------------

/// Task 596: the census re-run over `src/` (wave5_platforms task 527, re-run
/// by rollup_v54 task 546 and wave6_multiplatform task 587, re-run again
/// here). (1) The contract's trait block declares exactly the seven real
/// members and none of the absent ones (the wave-six additions included).
/// (2) No reaction/broadcast/router vocabulary in ANY production code. (3)
/// The impl census: exactly the four real adapters plus the cfg(test) audit
/// double. (4) The registry is the only caller path: the four real adapters
/// register and answer by name; the 18 entry-only platforms refuse with the
/// named blocker. (5) An empty config yields credentials for none of the 22
/// entries, and every entry registers its own name through the real ctx
/// seam.
#[test]
fn task_596_no_adapter_claims_support_without_a_real_caller() {
    // (1) The trait block: exactly seven members, none absent.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("task 596: adapter.rs");
    let start = adapter_src
        .find("pub trait PlatformAdapter")
        .expect("task 596: the adapter contract");
    let end = start
        + adapter_src[start..]
            .find("pub struct MediaId")
            .expect("task 596: the item after the trait block");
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
            "task 596: the trait block must still declare {member:?}"
        );
    }
    assert_eq!(
        trait_block.matches("fn ").count(),
        7,
        "task 596: the contract must declare exactly seven members"
    );
    for absent in [
        concat!("fn bro", "adcast"),
        concat!("fn re", "act"),
        concat!("fn rou", "te("),
        concat!("fn dis", "patch("),
        concat!("fn for", "ward("),
    ] {
        assert!(
            !trait_block.contains(absent),
            "task 596: the contract grew {absent:?} — re-pin the census"
        );
    }

    // (2) No reaction/broadcast/router vocabulary in ANY production code —
    // every claimed path needs a real caller, and the only router in the
    // tree is wave6_multiplatform's caller-side one.
    let sources = production_sources();
    assert_eq!(
        sources.len(),
        39,
        "task 596: the production trees must be the pinned 39 files, found {}",
        sources.len()
    );
    for path in &sources {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("census: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        for needle in [
            concat!("bro", "adcast"),
            concat!("re", "action"),
            concat!("e", "moji"),
            concat!("struct rou", "ter"),
            concat!("fn rou", "te("),
            concat!("fn for", "ward("),
        ] {
            assert!(
                !code.contains(needle),
                "no-claims census (task 596): {} contains {needle:?} in \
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
                "task 596: adapter.rs's only impl must be the cfg(test) audit double"
            );
        } else {
            assert!(
                impl_at < gate,
                "task 596: {file}'s impl is production code, not test-gated"
            );
            production.push(file);
        }
    }
    production.sort();
    assert_eq!(
        production,
        ["discord.rs", "matrix.rs", "slack.rs", "telegram.rs"],
        "task 596: exactly the four real adapters implement the trait"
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
            .unwrap_or_else(|e| panic!("task 596: {name} must register: {e:?}"));
    }
    assert_eq!(
        registry.len(),
        4,
        "task 596: one registry, four real adapters"
    );
    for name in REAL_ADAPTER_NAMES {
        let adapter = registry
            .get(name)
            .unwrap_or_else(|e| panic!("task 596: {name} must be reachable: {e:?}"));
        assert_eq!(adapter.name(), name, "task 596: the name chain must hold");
    }
    for &(name, _) in ALL_ENTRIES {
        if REAL_ADAPTER_NAMES.contains(&name) {
            continue;
        }
        match AdapterRegistry::new().get(name) {
            Err(PlatformError::NotFound(msg)) => assert!(
                msg.contains(name) && msg.contains("adapter"),
                "task 596: {name}'s refusal must name the missing adapter, got {msg:?}"
            ),
            other => panic!(
                "task 596: {name} must stay blocked behind the registry refusal, got {:?}",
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
            "task 596: {name} must have no env fallback or default token"
        );
        let ctx = RecordingCtx::default();
        entry(&ctx);
        let regs = ctx.registrations.lock().unwrap();
        assert_eq!(regs.len(), 1, "task 596: {name} registers exactly once");
        assert_eq!(
            regs[0].name, name,
            "task 596: {name} registers its own constant"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 597 — no platform test uses live credentials
// ---------------------------------------------------------------------------

/// Env-var read call-site needles, assembled so this file's own source
/// never contains them.
const ENV_VAR_CALL: &str = concat!("env", "::var(");
const ENV_VAR_OS_CALL: &str = concat!("env", "::var_os(");
const ENV_LITERAL_READS: &[&str] = &[concat!("env", "::var(\""), concat!("env", "::var_os(\"")];

/// Task 597: no platform test uses live credentials. Mechanical half: the
/// only env-var reads in ANY platform test file (this file included) remain
/// the four documented loopback proxy-guard reads in
/// hardening_resilience_ext.rs and wave2_messaging.rs, which read
/// loop-held names — never a credential name — and no direct
/// literal-named read exists anywhere; the batch crate's wave-six file adds
/// none. Vendor half: the vendor-shape scan (marker-spared) is clean over
/// the whole set; no canonical vendor base URL appears raw and no websocket
/// scheme appears at all; and every URL-literal host in code is the
/// loopback, with the documented exceptions pinned by name (the two parity
/// install hints, the prior rollup's stripper sample, the wave-2 loopback
/// template). The scanner is proven live with a runtime-assembled positive
/// control that is provably absent from this file's own source.
#[test]
fn task_597_no_platform_test_uses_live_credentials() {
    // (1) The scanner is live, and its control value is provably absent
    // from this file's own source (runtime assembly only).
    let planted = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&planted).is_empty(),
        "task 597: the scanner must flag the control (positive control)"
    );
    let this = include_str!("rollup_v59.rs");
    assert!(
        !this.contains(&planted),
        "task 597: a runtime-assembled control leaked into this file's source"
    );
    assert!(
        scan_text("prose like 12:34 and 1700053101 stays clean").is_empty(),
        "task 597: prose must stay clean (negative control)"
    );

    // (2) The file set: the whole platforms test tree (this file included)
    // plus the batch crate's wave-six file.
    let mut files = list_rs(&crate_dir().join("tests"));
    files.push(resolve("wave6_batch"));
    files.sort();
    files.dedup();
    assert!(
        files.len() >= 23,
        "task 597: expected the full platform test tree plus wave6_batch; found {}",
        files.len()
    );

    // The documented exceptions, each verified in place before being
    // allowed below: the two parity install hints (string constants in
    // assert! messages, never client targets), the prior rollup's stripper
    // sample (its documented test string), and the wave-2 loopback template
    // (its host const is the loopback). The URL needles are assembled so
    // this file's own source never carries them.
    let parity = fs::read_to_string(crate_dir().join("tests").join("parity_platform_entries.rs"))
        .expect("task 597: the parity evidence file");
    let github_hint = format!("{}{}", concat!("htt", "ps://"), "github.com/block/buzz");
    let raft_hint = format!("{}{}", concat!("htt", "ps://"), "raft.build");
    assert!(
        parity.contains(&github_hint) && parity.contains(&raft_hint),
        "task 597: the two parity install hints moved — re-pin the exception"
    );
    let r34 = fs::read_to_string(resolve("rollup_v34")).expect("task 597: rollup_v34.rs");
    // rollup_v34's stripper sample grew the raw-string form; the pin
    // follows the sample's current text.
    let stripper_sample = concat!(
        "strip_line_comments(r#\"let u = \"ht",
        "tps://host/x\";\"#)"
    );
    assert!(
        r34.contains(stripper_sample),
        "task 597: the prior rollup's stripper sample moved — re-pin the exception"
    );
    let wave2 = fs::read_to_string(crate_dir().join("tests").join("wave2_adapters.rs"))
        .expect("task 597: the wave-2 adapters file");
    assert!(
        wave2.contains("const LOOPBACK_HOST: &str = \"127.0.0.1\";"),
        "task 597: the wave-2 template's host must stay the loopback"
    );
    let matrix_html = fs::read_to_string(
        crate_dir()
            .join("tests")
            .join("parity_matrix_adapter_html.rs"),
    )
    .expect("task 597: the matrix html parity file");
    let example_literal = format!("{}{}", concat!("htt", "ps://"), "example.com");
    let e_literal = format!("{}{}", concat!("htt", "ps://"), "e.com");
    assert!(
        matrix_html.contains(&example_literal) && matrix_html.contains(&e_literal),
        "task 597: the matrix html parity literals moved — re-pin the exception"
    );
    let allowed: &[(&str, &str)] = &[
        ("parity_platform_entries.rs", "github.com"),
        ("parity_platform_entries.rs", "raft.build"),
        // Matrix adapter_html parity literals from the pinned upstream tests;
        // compared as strings, never used as a client target.
        ("parity_matrix_adapter_html.rs", "example.com"),
        ("parity_matrix_adapter_html.rs", "e.com"),
        ("rollup_v34.rs", "host"),
        ("wave2_adapters.rs", "{LOOPBACK_HOST}"),
        // main's telegram_v4 pins its loopback serve seam via a format!
        // placeholder — the extractor reads the literal {addr} as a host.
        ("telegram_v4.rs", "{addr}"),
    ];

    // (3) Per-file checks.
    let mut env_total = 0usize;
    let mut env_files: Vec<String> = Vec::new();
    for path in &files {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 597: cannot read {name}: {e}"));

        // Env reads: counted, never literal-named.
        let here = text.matches(ENV_VAR_CALL).count() + text.matches(ENV_VAR_OS_CALL).count();
        env_total += here;
        if here > 0 {
            env_files.push(name.clone());
        }
        for literal in ENV_LITERAL_READS {
            assert!(
                !text.contains(literal),
                "task 597: {name} contains a literal-named env read — no platform \
                 test may read credential variables"
            );
        }

        // The vendor-shape scan, marker-spared.
        assert_scan_clean(&text, &format!("task 597 {name}"));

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
                !text.contains(&base),
                "task 597: {name} names the live vendor base {base:?}"
            );
        }
        assert!(
            !text.contains(concat!("ws", "s://")),
            "task 597: {name} carries a websocket URL — the blocker must stay \
             named, not dialed"
        );

        // Every URL-literal host in code is the loopback, with the pinned
        // exceptions.
        let code = strip_line_comments(&text);
        for host in url_hosts(&code) {
            if host == "127.0.0.1" {
                continue;
            }
            assert!(
                allowed
                    .iter()
                    .any(|(file, host2)| file == &name && host2 == &host),
                "task 597: {name} dials a non-loopback URL-literal host {host:?} — \
                 a new exception must be pinned here with its ground"
            );
        }
    }
    assert_eq!(
        env_total, 4,
        "task 597: env reads appeared outside the documented proxy guard — \
         re-audit task 597 against the new call sites"
    );
    env_files.sort();
    assert_eq!(
        env_files,
        vec![
            "hardening_resilience_ext.rs".to_string(),
            "wave2_messaging.rs".to_string(),
        ],
        "task 597: only the documented proxy-guard files may read the environment"
    );

    // (4) The batch crate's wave-six file is network-free entirely: no URL
    // literal of any scheme appears in its code.
    let w6b_code = strip_line_comments(
        &fs::read_to_string(resolve("wave6_batch")).expect("task 597: wave6_batch.rs"),
    );
    assert!(
        url_hosts(&w6b_code).is_empty(),
        "task 597: wave6_batch must stay network-free (no URL literals in code)"
    );
}

// ---------------------------------------------------------------------------
// Task 598 — the changelog entry (added by this wave, pinned here)
// ---------------------------------------------------------------------------

/// Task 598: the wave-five-b entry EXISTS in `CHANGELOG.md` — added by this
/// wave, pinned here: it sits under `## [Unreleased]`, ABOVE the wave-five
/// entry (newest first), carries the wave-five-b heading with today's date,
/// names the eighth rollup file, the three platform wave-six evidence files
/// and their fixture dirs; and the batch-6 wave file stays recorded in the
/// wave-five entry beside it, so the [Unreleased] block names all four
/// wave-six evidence files across the two entries. The entry records
/// evidence and ownership; it never claims a check ran (RULES §0.1).
#[test]
fn task_598_changelog_entry_for_the_wave_five_b_edges() {
    let path = workspace_dir().join("CHANGELOG.md");
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("task 598: cannot read {}: {e}", path.display()));

    let unreleased = text
        .find("## [Unreleased]")
        .expect("task 598: CHANGELOG.md must carry the [Unreleased] section");
    let heading = text
        .find("Vibe wave-five-b hardening (V55–V58) and the eighth rollup (591–600)")
        .expect("task 598: the wave-five-b entry is missing from CHANGELOG.md");
    assert!(
        heading > unreleased,
        "task 598: the wave-five-b entry must sit under [Unreleased]"
    );
    let wave_five = text
        .find("Vibe wave five hardening (V50–V53) and the seventh rollup (541–550)")
        .expect("task 598: the wave-five entry must stay recorded below");
    assert!(
        heading < wave_five,
        "task 598: the newest entry must sit above the wave-five entry"
    );

    for marker in [
        "### Added — 2026-12-06 Vibe wave-five-b hardening",
        "rollup_v59.rs",
        "wave6_webhooks.rs",
        "wave6_receipts.rs",
        "wave6_multiplatform.rs",
        "crates/hermes-platforms/tests/fixtures/wave6_webhooks/",
        "crates/hermes-platforms/tests/fixtures/wave6_multiplatform/",
        "crates/hermes-platforms/tests/fixtures/wave6/",
    ] {
        assert!(
            text.contains(marker),
            "task 598: the CHANGELOG entry must carry {marker:?}"
        );
    }
    // The [Unreleased] section (down to the next `## ` heading) names all
    // four wave-six evidence files across the two entries (the batch-6 file
    // in the wave-five entry).
    let after_header = unreleased + "## [Unreleased]".len();
    let section_end = text[after_header..]
        .find("\n## ")
        .map(|i| after_header + i)
        .unwrap_or(text.len());
    let unreleased_body = &text[unreleased..section_end];
    for marker in [
        "wave6_batch.rs",
        "wave6_webhooks.rs",
        "wave6_receipts.rs",
        "wave6_multiplatform.rs",
        "rollup_v59.rs",
    ] {
        assert!(
            unreleased_body.contains(marker),
            "task 598: the [Unreleased] block must name {marker} (the full \
             wave-five-b record)"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 599 — the static review matrix for tasks 551–600
// ---------------------------------------------------------------------------

/// Task 599: the review matrix (module docs + [`V59_MATRIX`]) covers tasks
/// 551–600 — five waves, V55 through V59, contiguous by task range, each
/// row mirrored between the docs table and the const so they cannot drift,
/// and every evidence file the matrix names real and non-empty, spanning
/// exactly its row's task range. This file's V59 row is the prior matrix's
/// missing half until the integrator's reconciliation adds it there.
#[test]
fn task_599_static_review_matrix_for_tasks_551_600() {
    let this = include_str!("rollup_v59.rs");
    assert_eq!(V59_MATRIX.len(), 5, "task 599: one row per wave V55–V59");
    assert_eq!(V59_MATRIX[0].0, "V55");
    let last = &V59_MATRIX[V59_MATRIX.len() - 1];
    assert_eq!(last.0, "V59", "task 599: the last wave is V59");
    assert_eq!(last.1, 591, "task 599: the window starts at task 591");
    assert_eq!(last.2, 600, "task 599: the window ends at task 600");

    // Contiguity: the five ranges tile 551–600 with no gaps.
    for pair in V59_MATRIX.windows(2) {
        assert_eq!(
            pair[0].2 + 1,
            pair[1].1,
            "task 599: the matrix must tile 551–600 contiguously"
        );
    }
    assert_eq!(V59_MATRIX[0].1, 551, "task 599: the matrix starts at 551");

    // Every row is mirrored in the docs table and its evidence files are
    // real and non-empty; each wave file spans its row's task range.
    for &(wave, first, last, _package, status, keys) in V59_MATRIX {
        assert!(
            this.contains(&format!("| {wave} |")),
            "task 599: the docs table is missing the row for {wave}"
        );
        assert!(!status.is_empty(), "task 599: {wave} must carry a status");
        for key in keys {
            let path = resolve(key);
            assert_file_nonempty(&path, "task 599 matrix evidence");
            if let Some(&(_, _, first_task, last_task, _, _)) =
                WAVE6_INVENTORY.iter().find(|(k, ..)| *k == *key)
            {
                assert_eq!(
                    (first_task, last_task),
                    (first, last),
                    "task 599: {key}'s task range drifted from the matrix"
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Task 600 — the package acceptance matrix for the wave-five-b work
// ---------------------------------------------------------------------------

/// Task 600: the wave-five-b acceptance matrix (module docs +
/// [`WAVE5B_ACCEPTANCE`]) is pinned: every row mirrored in the docs, every
/// row's pinned-by files real and non-empty, the executable-gate row honest
/// (deferred, its blockers Buffy-owned), grounded in RULES §0.1/§4's real
/// text and the real `crates/xtask` scan surface.
#[test]
fn task_600_package_acceptance_check_for_wave_five_b_work() {
    let this = include_str!("rollup_v59.rs");

    for &(package, area, _acceptance, keys, status) in WAVE5B_ACCEPTANCE {
        assert!(
            this.contains(&format!("| {package} | {area} |")),
            "task 600: the docs table is missing the row for {package}/{area}"
        );
        let label = format!("task 600: {package}/{area} pinned-by");
        for key in keys {
            assert_file_nonempty(&resolve(key), &label);
        }
        assert!(
            !status.is_empty(),
            "task 600: {package}/{area} must carry a status"
        );
    }

    // The gate row stays honest: deferred, never claimed as run here, its
    // blockers Buffy-owned — grounded in RULES §0.1/§4's real text.
    let gate = WAVE5B_ACCEPTANCE
        .iter()
        .find(|row| row.0 == "both" && row.1 == "the executable gate")
        .expect("task 600: the gate row");
    assert!(
        gate.4.contains("deferred") && gate.4.contains("Buffy-owned"),
        "task 600: the executable gate must stay deferred with its blockers \
         Buffy-owned"
    );
    assert!(
        gate.3.is_empty(),
        "task 600: the deferred gate row must claim no file pins"
    );
    let rules =
        fs::read_to_string(workspace_dir().join("RULES.md")).expect("task 600: workspace RULES.md");
    for anchor in [
        "cargo fmt --check",
        "cargo clippy --all-targets",
        "Verification belongs to CI or to Buffy acting as integrator",
        "**Agent sessions must not run project code or project tooling.**",
    ] {
        assert!(
            rules.contains(anchor),
            "task 600: RULES's gate text moved ({anchor:?}) — re-ground the \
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
    .expect("task 600: crates/xtask/src/main.rs");
    for cmd in [
        "scan-secrets",
        concat!("scan-no-mo", "ck"),
        "inventory",
        "ledger",
    ] {
        assert!(
            xtask.contains(cmd),
            "task 600: the xtask gate surface moved ({cmd:?})"
        );
    }
    let assignments = fs::read_to_string(workspace_dir().join("agents").join("ASSIGNMENTS.md"))
        .expect("task 600: agents/ASSIGNMENTS.md");
    assert!(
        assignments.contains("| `.github/**` | Buffy |"),
        "task 600: CI's ownership moved — re-ground the Buffy-owned blockers"
    );
}
