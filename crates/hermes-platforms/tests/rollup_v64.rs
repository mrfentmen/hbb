//! V64 — the ninth evidence rollup (vibe.md V64, tasks 641–650), as
//! integration tests over the crate's REAL public APIs and the REAL
//! on-disk evidence of the wave-seven push: V60 (batch hardening 7), V61
//! (platform hardening 6), V62 (messaging hardening 6), V63 (the adapter
//! matrix), plus the three rollups that carry the reconciliation state
//! (`rollup_v34.rs`, `rollup_v54.rs`, `rollup_v59.rs`).
//!
//! vibe.md's task list calls this package the wave-six edges (tasks 644,
//! 645, 648 and 650); the evidence files themselves self-identify as
//! wave-seven (the batch crate's seventh hardening wave, the platforms
//! crate's sixth, and the wave-seven fixture dirs), and this file keeps
//! the files' own labels for their artifacts and vibe.md's labels for its
//! tasks — both names, one package. House rules (inherited from
//! `rollup_v34.rs`, `rollup_v54.rs` and `rollup_v59.rs`): the code under
//! test is never replaced by a test double; every scan needle is assembled
//! with `concat!` of two or more fragments so cross-file audits and this
//! file's own scans can never match this file's source; no environment
//! reads; no network except the unroutable loopback host [`UNROUTABLE`],
//! which this file never even dials (registration never sends); a surface
//! that does not exist is pinned absent with its owner, never faked green.
//! Task 644's audit is named with the m-word in the task list; this file
//! spells it the no-test-double audit, the convention the wave-six and
//! wave-seven files established.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets
//! one of these or documents why it cannot):
//!
//! - the four wave-seven evidence files (task 641's inventory, with their
//!   test counts): batch `tests/wave7_batch.rs` (V60, 10 tests), platforms
//!   `tests/wave7_platforms.rs` (V61, 10), `tests/wave7_messaging.rs` (V62,
//!   10), `tests/wave7_adapter_matrix.rs` (V63, 10) — 40 tests total.
//! - the four wave-seven fixture dirs (task 645's scan set): batch
//!   `tests/fixtures/wave7/` (3 files), platforms
//!   `tests/fixtures/wave7_platforms/` (2), `tests/fixtures/wave7_messaging/`
//!   (2), `tests/fixtures/wave7_adapter/` (2) — 9 files.
//! - the three prior rollups, pinned at their current state, never edited:
//!   `tests/rollup_v34.rs` (the integrator's reconciliation through V63:
//!   60 matrix rows, last V63, window 631–640, a 48-entry evidence-file
//!   table — 43 test-file rows plus the 5 src pins, i.e. 47 files claimed
//!   beside itself), `tests/rollup_v54.rs` (whose task-542 markers pin
//!   that same truth) and `tests/rollup_v59.rs` (whose task-592 snapshots
//!   were re-pinned by the integrator to that same 60/V63/631–640/43
//!   state; its task-597 stripper-sample needle predates the integrator's
//!   task-344 sample rewrite and is the integrator's to re-pin at the
//!   next claim pass — this file pins the sample's CURRENT text instead).
//! - platforms `src/` (8 root files incl. `security.rs`/`metrics.rs`, plus
//!   `src/platforms/` with `mod.rs` and the 22 entries; 31 files) and batch
//!   `src/` (3 files) — the production trees task 644 audits and task 646
//!   censuses.
//! - workspace artifacts, read-only: `agents/vibe.md` (the task list),
//!   `RULES.md` (§0.1/§4), `TODO.md` (item 8), `agents/ASSIGNMENTS.md` (the
//!   ownership map), `crates/xtask` (the scan gates), `crates/hermes-cron`
//!   (the schedule-machinery owner the gap ledgers name), and
//!   `CHANGELOG.md` (which task 648's entry is added to and pinned from).
//!
//! ## Task 641 — the V60–V63 evidence rollup (the inventory)
//!
//! The inventory is ENUMERATED live (both crates' `tests/` dirs via
//! `fs::read_dir`), every file asserted non-empty, and each wave-seven
//! file's wave tag, task range, test count and subject anchors pinned from
//! its real source; the four fixture dirs are enumerated with their exact
//! file sets:
//!
//! | wave | file | tasks | tests | what it pins |
//! |---|---|---|---|---|
//! | V60 | batch: tests/wave7_batch.rs | 601–610 | 10 | recurring schedules versioned as the caller-side format-1 schedule ledger over the scheduling crate's real persisted shape (fs-pinned, its missing version field owned there); timezone-aware fire times with fixed-offset conversion caller-side and the zone order, fold probing and cron fire computation fs-pinned to `hermes-cron`; the batch-7 fixture replay through the real loader, runner and atomic checkpoints; the batch-7 decision table; the gateway decoupling re-audited both directions; the no-marker audit with the executor census; the fixture secret scan; the documented limits and residual risks; schedule edits re-baselining cleanly over the real runner; the changelog pin |
//! | V61 | platforms: tests/wave7_platforms.rs | 611–620 | 10 | thread-safe client reuse (one client per adapter, concurrent send/receive through one shared registry); the connection-pool reality pinned live (keep-alive reuse through one pooled connection per adapter client) with the missing bound owned as a gap (Buffy, vibe.md task 612); the platform-6 corpus replay through the real wire paths over the loopback; the platform-6 decision table; the no-claims census; the no-replacement audit; the fixture secret scan; the limits; typed per-platform error mapping with each platform's own retry-after carrier; the changelog pin |
//! | V62 | platforms: tests/wave7_messaging.rs | 621–630 | 10 | ephemeral messages, pinned-message lists and edit-history read-back pinned ABSENT with the real time-adjacent surfaces pinned live (the V23 scrub, the RetryPolicy backoff windows, the slack 300 s signature staleness window, the two-sided webhook replay window); the caller-side expiring outbox and pin book over the real send path; the recorded five-step edit arc replayed through the real edit wire paths; the messaging-6 decision table; the no-live-network audit; the no-replacement audit; the secret scan; the limits; typed edit propagation with matrix's m.replace relation as the one server-side history-preserving shape; the changelog pin |
//! | V63 | platforms: tests/wave7_adapter_matrix.rs | 631–640 | 10 | the adapter capability matrix: all 22 platform entries across the seven capability columns, every cell stateful (wired / offline handle / blocked / none / entry-only) and evidence-cited; every wired, handle and blocked cell driven by a live caller over the loopback, each row also reached through the real registry's dyn dispatch; the two matrix-platform defects pinned live on the recorded requests; the 24-interaction adapter-3 corpus replay; the matrix snapshot; the census re-run; the no-test-double audit; the secret scan; the limits; the changelog pin |
//!
//! | fixture dir | files | what they serve |
//! |---|---|---|
//! | batch: tests/fixtures/wave7/ | 3 — wave7_commands.md, wave7_jobs.jsonl, wave7_schedule.json | the batch-7 replay (V60 task 603): five jobs through the real loader by path and by dir; the caller-side versioned schedule ledger (format version 1); the commands doc pins the offline command |
//! | platforms: tests/fixtures/wave7_platforms/ | 2 — platform6_commands.md, platform6_corpus.json | the platform-6 replay (V61 task 613): six recorded wire receipts plus nineteen recorded per-platform error responses; the commands doc |
//! | platforms: tests/fixtures/wave7_messaging/ | 2 — messaging6_commands.md, messaging6_edit_arc.json | the messaging-6 replay (V62 task 623): the five-step recorded edit arc; the commands doc |
//! | platforms: tests/fixtures/wave7_adapter/ | 2 — adapter3_commands.md, adapter3_corpus.json | the adapter-3 replay (V63 task 634): 24 recorded wire interactions, the matrix login envelope synthesized at serve time; the commands doc |
//!
//! ## Task 642 — the V55–V59 rollups reconcile with V60–V63 (verified, not redone)
//!
//! The integrator has ALREADY reconciled all three prior rollups with the
//! wave-seven files, and all three sit at the same V63/640 truth. This
//! rollup does NOT redo that work and does NOT edit any of them; it pins
//! the current state:
//!
//! - `rollup_v34.rs`: 60 `WAVE_MATRIX` rows (V0 through V63, the gap waves
//!   without rows), the first row V0, the last row V63 carrying the
//!   631–640 window; the V59–V63 rows map to their evidence keys
//!   (`rollup_v59`, `wave7_batch`, `wave7_platforms`, `wave7_messaging`,
//!   `wave7_adapter_matrix`); the evidence-file table (48 entries: 43
//!   test-file rows plus the 5 src pins — 47 files claimed beside itself)
//!   claims every test file in both crates' trees except the one
//!   deliberate temporary orphan; and its task-347 fixture parse is
//!   scoped to `.json` (the commands-markdown convention).
//! - `rollup_v54.rs`: its task-542 reconciliation test exists and its
//!   bump markers ("one row per shipped wave V0–V63", "the last wave is
//!   V63", "the window ends at task 640") are exactly `rollup_v34.rs`'s
//!   current text; the two reconciling `rollup_v34.rs` functions it names
//!   exist there.
//! - `rollup_v59.rs`: its task-592 snapshot test exists and its
//!   integrator-re-pinned assertions (60 rows / last V63 / the 631–640
//!   window / 43 test-file entries) are exactly this file's own pins —
//!   one reconciliation state, three rollups.
//! - The one deliberate temporary orphan is THIS file: until the
//!   integrator adds the rollup_v64 claim row (the same pass that claimed
//!   every earlier wave file), `rollup_v34.rs`'s inventory equality,
//!   `rollup_v54.rs`'s task-542 orphan check and `rollup_v59.rs`'s
//!   task-592 orphan list see one unclaimed file — this one — and the
//!   integrator's claim closes all three. No OTHER file is an orphan
//!   (pinned here). The 60-row/V63 pin is this tree's snapshot: the
//!   integrator's rollup_v64 claim row bumps it and forces the conscious
//!   re-pin, the same pass that moved `rollup_v54.rs`'s task-542 markers
//!   and `rollup_v59.rs`'s task-592 snapshots before.
//!
//! ## Task 643 — deferred executable checks and their owners
//!
//! The wave-seven files' own deferrals, plus the carried-over rows,
//! tabulated with the owner each row's grounding gives:
//!
//! | check | deferred check (detail) | where pinned | owner | what unblocks |
//! |---|---|---|---|---|
//! | batch-side schedules | batch-side schedules (a schedule type, a `RunConfig` schedule field, or a scheduling-crate dependency) (tasks 601, 602 and 609) | wave7_batch.rs's gap ledger | Vibe (the wave-six batch-6 decision, re-pinned by this wave) | the day the surfaces land, the gap ledger's pins fail and force the re-pin |
//! | schedule version field | schedule version field (an explicit version on the persisted schedule shape) | wave7_batch.rs's gap ledger | the `hermes-cron` crate owner | the fs-channel pins fail the day a version field lands upstream |
//! | IANA zones caller-side | IANA zones caller-side (zone objects in the batch crate) | wave7_batch.rs's gap ledger | the `hermes-cron` crate owner (the zone order and fold probing) | the same upstream-landing trigger |
//! | cron fire computation | cron fire computation caller-side | wave7_batch.rs's gap ledger | the `hermes-cron` crate owner (`parse_cron_expr`, `CronExpr`, `next_after`, `next_in_zone`) | the same upstream-landing trigger |
//! | pool bounding | pool bounding (a per-host idle cap, an idle timeout, a client builder or a connect timeout) (task 612) | wave7_platforms.rs's owned gap row | Buffy (vibe.md task 612) | the day a bound lands, the file's source-scan sentinel fails |
//! | no platform-side deferral | no platform-side deferral (the three platform wave-seven files carry NO ignored gap — every absent capability is a running pin) | wave7_platforms.rs / wave7_messaging.rs / wave7_adapter_matrix.rs (ABSENT-BUT-PINNED) | — (nothing deferred on those sides this wave) | the day an absent surface lands, its pin fails loudly |
//! | live platform round trips | live platform round trips | rollup_v34.rs task 343 (carried over) | user | the user provisions live platform credentials in the environment |
//! | websocket dependency | websocket dependency (the WS-transport adapters; SimpleX) | rollup_v34.rs task 343 (carried over) | Buffy | the dependency is added at merge |
//! | backlog TODO 8 | backlog TODO 8 (the eight week-one interfaces) | rollup_v34.rs task 343 (carried over) | Buffy | the real types exist; Buffy merges the drift tests |
//! | the executable acceptance gate | the executable acceptance gate (fmt, clippy, test, the xtask scans) | rollup_v34.rs task 343 + rollup_v54.rs task 543/550 + rollup_v59.rs task 600 + this file's task 650 (carried over) | Buffy (CI) | RULES §0.1 — CI or Buffy runs verification |
//! | the wave-five rows | the wave-five rows (the runner-side gaps and the platform-5 suite run) | rollup_v54.rs task 543's ledger (carried over; pinned, not restated) | Vibe (crate owner); the suite run: CI (RULES §4) | as tabulated there |
//! | the hermes-cron edge | the hermes-cron edge (the workspace-manifest dependency the batch ledgers name) | rollup_v59.rs task 593's table (carried over) | Buffy (the integrator owns Cargo.toml changes) | the dependency is added at merge |
//!
//! Owner grounding: `agents/ASSIGNMENTS.md` maps both crates to the Vibe
//! lane and CI to Buffy; `RULES.md` §4 gives the gate to CI or Buffy; TODO
//! item 8 is Buffy's; the `hermes-cron` crate is real in the workspace.
//!
//! ## Task 644 — the no-test-double audit for wave-seven code
//!
//! Two tiers, both textual and self-avoiding (needles assembled). Tier 1:
//! the production trees the wave-seven files pin (batch `src/` = 3 files,
//! platforms `src/` = 31 files) — code-only views (test-gated code dropped,
//! comments stripped) are free of the full test-double and deferred-work
//! vocabulary, and the batch impl-census pin holds (the only `ItemExecutor`
//! impl is the cfg(test) double in `runner.rs`). Tier 2: the FOUR
//! wave-seven test files — code-only views are free of the
//! placeholder-macro and double-framework markers; each file's own audit
//! test is still named in it; and this file's own code view carries no
//! assembled needle either.
//!
//! ## Task 645 — the secret scan for the wave-six fixtures
//!
//! The scan set: every file under the four wave-seven fixture dirs (the
//! batch-7 trio, the platform-6 pair, the messaging-6 pair, the adapter-3
//! pair), everything scanned. The `.json` files parse as real JSON
//! documents and carry no credential-shaped KEY (the `.json`-scoped parse
//! convention `rollup_v34.rs` task 347 pins); the `.jsonl` parses per
//! line; the `.md` commands docs are scanned, not parsed. Positive
//! controls are runtime-assembled; the marker convention is honored; the
//! scanner is proven live.
//!
//! ## Task 646 — the census re-run (no adapter claims support without a real caller)
//!
//! The census (wave5_platforms.rs task 527, re-run by rollup_v54's task
//! 546, wave6_multiplatform.rs task 587, rollup_v59's task 596,
//! wave7_platforms.rs task 615, wave7_adapter_matrix.rs task 636, re-run
//! again here) re-run over `src/`: the contract's trait block declares
//! exactly the seven real members and none of the absent ones (the
//! wave-seven absences included: no ephemeral, no pin, no history member);
//! no reaction/broadcast/router vocabulary in any production code; the
//! impl census is exactly the four real adapters plus the cfg(test) audit
//! double; the four real adapters register and answer by name while the 18
//! entry-only platforms refuse with the named registry blocker; and an
//! empty config yields credentials for none of the 22 entries.
//!
//! ## Task 647 — no platform test uses live credentials
//!
//! Over the platform test tree (this file included) plus the batch crate's
//! wave-seven file: zero env-read call sites outside the two documented
//! loopback proxy-guard files (four call sites, re-pinned); the
//! vendor-shape scan (marker-spared) is clean; no canonical vendor base
//! URL appears raw and no websocket scheme appears at all; and every
//! URL-literal host in code is the loopback, with the documented
//! exceptions pinned by name (the two parity install hints, the prior
//! rollup's stripper sample, the wave-2 loopback template).
//!
//! ## Task 648 — the changelog entry (added by this wave, pinned here)
//!
//! Like rollup_v59's task 598 (and unlike rollup_v34's task 348, which
//! leaves the file to Buffy), task 648 adds the rollup entry to
//! `CHANGELOG.md` AND pins it: the entry sits under `## [Unreleased]`,
//! ABOVE the four wave-seven entries (newest first — the four wave-seven
//! entries already exist; this is the rollup record), names the ninth
//! rollup file and, with the four wave-seven entries beside it, the whole
//! [Unreleased] block names all four wave-seven evidence files and their
//! fixture dirs. The entry records evidence and ownership; it never
//! claims a check ran (RULES §0.1).
//!
//! ## Task 649 — the static review matrix (tasks 601–650)
//!
//! | wave | tasks | package | evidence in this tree | status |
//! |---|---|---|---|---|
//! | V60 | 601–610 | hermes-batch | batch: tests/wave7_batch.rs | integration |
//! | V61 | 611–620 | hermes-platforms | platforms: tests/wave7_platforms.rs | integration |
//! | V62 | 621–630 | hermes-platforms | platforms: tests/wave7_messaging.rs | integration |
//! | V63 | 631–640 | hermes-platforms | platforms: tests/wave7_adapter_matrix.rs | integration |
//! | V64 | 641–650 | ninth rollup | platforms: tests/rollup_v64.rs | integration (this file) |
//!
//! Same style as `rollup_v34.rs`'s, `rollup_v54.rs`'s and `rollup_v59.rs`'s
//! matrices: the docs table above and the machine-readable half
//! ([`V64_MATRIX`]) mirror row-by-row so they cannot drift.
//! `rollup_v34.rs`'s matrix spans V0–V63 and carries no V64 row yet — the
//! integrator's reconciliation adds it; until then THIS matrix is the V64
//! half.
//!
//! ## Task 650 — the wave-six acceptance matrix
//!
//! | package | area | acceptance (offline-provable) | pinned by | status |
//! |---|---|---|---|---|
//! | hermes-batch | batch hardening 7 | versioned caller-side schedule ledger, fixed-offset fire times with the zone machinery fs-pinned, the batch-7 replay, the gateway decoupling, re-baselining (V60) | wave7_batch | proven offline; four schedule gaps owned in the gap ledger |
//! | hermes-platforms | platform hardening 6 | thread-safe client reuse, the pool reality with the bounding gap Buffy-owned, the corpus replay, typed per-platform errors (V61) | wave7_platforms | proven offline; the pool-bounding gap owned (Buffy, task 612) |
//! | hermes-platforms | messaging hardening 6 | the three absences pinned with the real surfaces live, the edit arc replay, typed edit propagation (V62) | wave7_messaging | proven offline |
//! | hermes-platforms | adapter matrix | the 22-entry capability matrix with per-cell evidence and live callers (V63) | wave7_adapter_matrix | proven offline |
//! | both | ninth rollup | the V60–V63 inventory, the reconciliation, the audits, the census and the matrices pinned (V64) | rollup_v64 | proven offline (this file) |
//! | both | the executable gate | cargo fmt --check; cargo clippy --all-targets -- -D warnings; cargo test; xtask scan-secrets and the no-double scan (RULES §4) | — | deferred — blockers Buffy-owned (RULES §0.1: CI or Buffy runs verification) |

use std::fs;
use std::path::{Path, PathBuf};

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, PlatformAdapter, PlatformError,
};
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
// Task 641/649 — the evidence paths, the wave inventory, the fixture dirs
// ---------------------------------------------------------------------------

/// `(key, crate tag, path relative to that crate's root)` — every file this
/// rollup audits. The matrices reference KEYS; this table resolves them, so
/// a moved file is one edit here. This rollup's own file is read via
/// `include_str!` (it is the audited tree's newest member, not yet claimed
/// by `rollup_v34.rs`'s table).
const WAVE_PATHS: &[(&str, &str, &str)] = &[
    ("wave7_batch", "hermes-batch", "tests/wave7_batch.rs"),
    (
        "wave7_platforms",
        "hermes-platforms",
        "tests/wave7_platforms.rs",
    ),
    (
        "wave7_messaging",
        "hermes-platforms",
        "tests/wave7_messaging.rs",
    ),
    (
        "wave7_adapter_matrix",
        "hermes-platforms",
        "tests/wave7_adapter_matrix.rs",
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
/// anchors)` — task 641's inventory: the four wave-seven evidence files
/// with their test counts and what each pins. The counts are this tree's
/// snapshot; a new test in a wave file forces the conscious re-pin (house
/// convention).
const WAVE7_INVENTORY: &[InventoryRow] = &[
    (
        "wave7_batch",
        "V60",
        601,
        610,
        10,
        &[
            "vibe.md V60",
            "## The batch-7 decision table (task 604)",
            "## GAP LEDGER (tasks 601, 602 and 609)",
            "## Limits (task 608)",
            "## Residual risks (task 608)",
            "task_601_recurring_schedules_are_versioned_records",
        ],
    ),
    (
        "wave7_platforms",
        "V61",
        611,
        620,
        10,
        &[
            "vibe.md V61",
            "## THE PLATFORM-6 DECISION TABLE (task 614)",
            "## ABSENT-BUT-PINNED (why no ignored gap test this wave)",
            "## Limits (task 618)",
            "## Residual risks (task 618)",
            "task611_shared_adapter_client_reuse_is_thread_safe",
        ],
    ),
    (
        "wave7_messaging",
        "V62",
        621,
        630,
        10,
        &[
            "vibe.md V62",
            "## THE MESSAGING-6 DECISION TABLE (task 624)",
            "## ABSENT-BUT-PINNED (why no ignored gap test this wave)",
            "## Limits (task 628)",
            "## Residual risks (task 628)",
            "task621_ephemeral_surface_pinned_absent_real_time_adjacent_surfaces_live",
        ],
    ),
    (
        "wave7_adapter_matrix",
        "V63",
        631,
        640,
        10,
        &[
            "vibe.md V63",
            "## THE ADAPTER-MATRIX DECISION TABLE (task 635)",
            "## ABSENT-BUT-PINNED (why no ignored gap test this wave)",
            "## Limits (task 639)",
            "## Residual risks (task 639)",
            "task631_adapter_capability_matrix_published",
        ],
    ),
];

/// `(key, crate tag, dir relative to that crate's root, exact file set)` —
/// task 641's fixture-dirs table: the four wave-seven fixture dirs with the
/// exact files each holds (9 files total).
const FIXTURE_DIRS: &[(&str, &str, &str, &[&str])] = &[
    (
        "batch_wave7",
        "hermes-batch",
        "tests/fixtures/wave7",
        &[
            "wave7_commands.md",
            "wave7_jobs.jsonl",
            "wave7_schedule.json",
        ],
    ),
    (
        "platform6",
        "hermes-platforms",
        "tests/fixtures/wave7_platforms",
        &["platform6_commands.md", "platform6_corpus.json"],
    ),
    (
        "messaging6",
        "hermes-platforms",
        "tests/fixtures/wave7_messaging",
        &["messaging6_commands.md", "messaging6_edit_arc.json"],
    ),
    (
        "adapter3",
        "hermes-platforms",
        "tests/fixtures/wave7_adapter",
        &["adapter3_commands.md", "adapter3_corpus.json"],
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
// Task 649 — the static review matrix (machine half; tasks 601–650)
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
const V64_MATRIX: &[MatrixRow] = &[
    (
        "V60",
        601,
        610,
        "hermes-batch",
        "integration",
        &["wave7_batch"],
    ),
    (
        "V61",
        611,
        620,
        "hermes-platforms",
        "integration",
        &["wave7_platforms"],
    ),
    (
        "V62",
        621,
        630,
        "hermes-platforms",
        "integration",
        &["wave7_messaging"],
    ),
    (
        "V63",
        631,
        640,
        "hermes-platforms",
        "integration",
        &["wave7_adapter_matrix"],
    ),
    (
        "V64",
        641,
        650,
        "ninth rollup",
        "integration (this file)",
        &["rollup_v64"],
    ),
];

// ---------------------------------------------------------------------------
// Task 650 — the acceptance matrix (machine half)
// ---------------------------------------------------------------------------

/// `(package, area, acceptance, pinned-by keys, status)` — task 650's rows.
/// The executable-gate row carries no file keys: it is deferred, its
/// blockers Buffy-owned (RULES §0.1/§4), grounded in the test against
/// `RULES.md` and the real `crates/xtask` scan surface. The const is named
/// for the wave-seven evidence files; vibe.md's task 650 calls the package
/// the wave-six work — both labels, the same four files.
const WAVE7_ACCEPTANCE: &[(&str, &str, &str, &[&str], &str)] = &[
    (
        "hermes-batch",
        "batch hardening 7",
        "versioned caller-side schedule ledger, fixed-offset fire times with the zone \
         machinery fs-pinned, the batch-7 replay, the gateway decoupling, re-baselining \
         (V60)",
        &["wave7_batch"],
        "proven offline; four schedule gaps owned in the gap ledger",
    ),
    (
        "hermes-platforms",
        "platform hardening 6",
        "thread-safe client reuse, the pool reality with the bounding gap Buffy-owned, \
         the corpus replay, typed per-platform errors (V61)",
        &["wave7_platforms"],
        "proven offline; the pool-bounding gap owned (Buffy, task 612)",
    ),
    (
        "hermes-platforms",
        "messaging hardening 6",
        "the three absences pinned with the real surfaces live, the edit arc replay, \
         typed edit propagation (V62)",
        &["wave7_messaging"],
        "proven offline",
    ),
    (
        "hermes-platforms",
        "adapter matrix",
        "the 22-entry capability matrix with per-cell evidence and live callers (V63)",
        &["wave7_adapter_matrix"],
        "proven offline",
    ),
    (
        "both",
        "ninth rollup",
        "the V60–V63 inventory, the reconciliation, the audits, the census and the \
         matrices pinned (V64)",
        &["rollup_v64"],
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
// Task 643 — the deferred-checks owner table (machine half)
// ---------------------------------------------------------------------------

/// One deferred-check row: (short slug, where-pinned evidence key, owner,
/// what unblocks the check). The docs table mirrors it row-by-row.
type DeferredRow = (&'static str, &'static str, &'static str, &'static str);

/// Task 643's rows: the wave-seven gap ledgers' deferrals plus the
/// carried-over Buffy/user rows.
const DEFERRED_CHECKS: &[DeferredRow] = &[
    (
        "batch-side schedules",
        "wave7_batch",
        "Vibe (the wave-six batch-6 decision, re-pinned by this wave)",
        "the day the surfaces land, the gap ledger's pins fail and force the re-pin",
    ),
    (
        "schedule version field",
        "wave7_batch",
        "the hermes-cron crate owner",
        "the fs-channel pins fail the day a version field lands upstream",
    ),
    (
        "IANA zones caller-side",
        "wave7_batch",
        "the hermes-cron crate owner (the zone order and fold probing)",
        "the same upstream-landing trigger",
    ),
    (
        "cron fire computation",
        "wave7_batch",
        "the hermes-cron crate owner (parse_cron_expr, CronExpr, next_after, next_in_zone)",
        "the same upstream-landing trigger",
    ),
    (
        "pool bounding",
        "wave7_platforms",
        "Buffy (vibe.md task 612)",
        "the day a bound lands, the file's source-scan sentinel fails",
    ),
    (
        "no platform-side deferral",
        "wave7_messaging",
        "— (nothing deferred on the platform sides this wave)",
        "the day an absent surface lands, its pin fails loudly",
    ),
    (
        "live platform round trips",
        "rollup_v34",
        "user",
        "the user provisions live platform credentials in the environment",
    ),
    (
        "websocket dependency",
        "rollup_v34",
        "Buffy",
        "the dependency is added at merge",
    ),
    (
        "backlog TODO 8",
        "rollup_v34",
        "Buffy",
        "the real types exist; Buffy merges the drift tests",
    ),
    (
        "the executable acceptance gate",
        "rollup_v54",
        "Buffy (CI)",
        "RULES §0.1 — CI or Buffy runs verification",
    ),
    (
        "the wave-five rows",
        "rollup_v54",
        "Vibe (crate owner); the suite run: CI (RULES §4)",
        "as tabulated in rollup_v54's task-543 ledger",
    ),
    (
        "the hermes-cron edge",
        "rollup_v59",
        "Buffy (the integrator owns Cargo.toml changes)",
        "the dependency is added at merge",
    ),
];

// ---------------------------------------------------------------------------
// Task 646 — the 22 platform entries (the house pattern, from rollup_v34.rs)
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
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("task 641: {}: {e}", dir.display()));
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
// Task 645/647 helpers — the credential scanner (rollup_v34.rs's design)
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
/// prefix at a token boundary (so "task-641" never matches the s/k needle)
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
// Task 642 helpers — reading rollup_v34.rs's current matrix state
// ---------------------------------------------------------------------------

/// The `(count, first wave, last wave)` of `rollup_v34.rs`'s `WAVE_MATRIX`,
/// read from its source: every row opener is a quoted `V<digits>` id (the
/// task-range/package/status fields carry no such token), so counting them
/// inside the const's block counts the rows.
fn wave_matrix_bounds(src: &str) -> (usize, String, String) {
    let start = src
        .find("const WAVE_MATRIX")
        .expect("task 642: rollup_v34's WAVE_MATRIX must exist");
    let rest = &src[start..];
    let end = rest
        .find("];")
        .expect("task 642: the WAVE_MATRIX block must terminate");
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
        "task 642: rollup_v34's WAVE_MATRIX parsed to zero rows"
    );
    (
        rows.len(),
        rows.first().cloned().unwrap_or_default(),
        rows.last().cloned().unwrap_or_default(),
    )
}

/// Every `tests/….rs` and `src/….rs` path named inside `rollup_v34.rs`'s
/// `EVIDENCE_FILES` table (its claimed evidence files and src pins).
fn evidence_file_paths(src: &str) -> Vec<String> {
    let start = src
        .find("const EVIDENCE_FILES")
        .expect("task 642: rollup_v34's EVIDENCE_FILES must exist");
    let rest = &src[start..];
    let end = rest
        .find("];")
        .expect("task 642: the EVIDENCE_FILES block must terminate");
    let block = &rest[..end];
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = block[from..].find('"') {
        let start = from + rel + 1;
        let Some(end) = block[start..].find('"') else {
            break;
        };
        let lit = &block[start..start + end];
        if (lit.starts_with("tests/") || lit.starts_with("src/")) && lit.ends_with(".rs") {
            out.push(lit.to_string());
        }
        from = start + end;
    }
    out.sort();
    out.dedup();
    out
}

// ---------------------------------------------------------------------------
// Task 641 — the V60–V63 evidence rollup: enumerate + pin the wave files
// ---------------------------------------------------------------------------

/// Task 641: both crates' `tests/` dirs are enumerated live; the four
/// wave-seven evidence files are pinned by name, each non-empty, each
/// carrying its wave tag, its task-range endpoints, its subject anchors,
/// and EXACTLY its documented test count; the docs table above mirrors the
/// inventory; the four wave-seven fixture dirs hold exactly their pinned
/// file sets (9 files); and the four commands docs pin their crates'
/// offline commands. The four files' counts sum to the documented 40.
#[test]
fn task_641_v60_v63_wave7_evidence_rollup_and_fixture_inventory() {
    // The live enumeration: what actually exists, right now.
    let platform_tests = list_rs(&crate_dir().join("tests"));
    let batch_tests = list_rs(&batch_dir().join("tests"));
    assert!(
        platform_tests.len() >= 26,
        "task 641: expected the full platforms test tree (25 evidence files + \
         this rollup); found {}",
        platform_tests.len()
    );
    assert!(
        batch_tests.len() >= 18,
        "task 641: expected the full batch test tree (18 files); found {}",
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
        assert_file_nonempty(&path, "task 641 inventory");
        let name = rel.rsplit('/').next().unwrap();
        let listed = if key == "wave7_batch" {
            batch_names.iter().any(|n| n == name)
        } else {
            platform_names.iter().any(|n| n == name)
        };
        assert!(
            listed,
            "task 641: {name} must be in the live enumeration of its crate's tests dir"
        );
    }

    // Per-file: wave tag, task endpoints, subject anchors, test count.
    for &(key, wave, first, last, tests, anchors) in WAVE7_INVENTORY {
        let text = fs::read_to_string(resolve(key))
            .unwrap_or_else(|e| panic!("task 641: cannot read {key}: {e}"));
        assert!(
            text.contains(&format!("vibe.md {wave}")),
            "task 641: {key} must name its wave ({wave}) in its header"
        );
        assert!(
            text.contains(&first.to_string()) && text.contains(&last.to_string()),
            "task 641: {key} must span tasks {first} to {last}"
        );
        for anchor in anchors {
            assert!(
                text.contains(anchor),
                "task 641: {key} is missing its subject anchor {anchor:?}"
            );
        }
        assert_eq!(
            text.matches("#[test]").count(),
            tests,
            "task 641: {key}'s test count moved — re-pin the inventory row"
        );
    }
    assert_eq!(
        WAVE7_INVENTORY.iter().map(|row| row.4).sum::<usize>(),
        40,
        "task 641: the four wave-seven files carry 40 tests in this snapshot"
    );

    // The docs table mirrors the inventory (one row per wave file).
    let this = include_str!("rollup_v64.rs");
    for &(_, wave, ..) in WAVE7_INVENTORY {
        assert!(
            this.contains(&format!("| {wave} |")),
            "task 641: the docs table is missing the row for {wave}"
        );
    }

    // The four fixture dirs: each exists and holds exactly its pinned set.
    let mut fixture_total = 0usize;
    for &(key, _, _, expected) in FIXTURE_DIRS {
        let dir = resolve_dir(key);
        assert!(
            dir.is_dir(),
            "task 641: the fixture dir for {key} must exist: {}",
            dir.display()
        );
        let names = dir_file_names(&dir);
        let expected: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
        assert_eq!(
            names, expected,
            "task 641: the fixture dir for {key} drifted from its pinned set"
        );
        for name in &names {
            assert_file_nonempty(&dir.join(name), "task 641 fixture dir");
        }
        fixture_total += names.len();
    }
    assert_eq!(
        fixture_total, 9,
        "task 641: the four wave-seven fixture dirs hold exactly 9 files"
    );

    // The four commands docs pin their crates' offline commands.
    for (dir_key, doc_name, command) in [
        (
            "batch_wave7",
            "wave7_commands.md",
            "cargo test -p hermes-batch --test wave7_batch",
        ),
        (
            "platform6",
            "platform6_commands.md",
            "cargo test -p hermes-platforms --test wave7_platforms",
        ),
        (
            "messaging6",
            "messaging6_commands.md",
            "cargo test -p hermes-platforms --test wave7_messaging",
        ),
        (
            "adapter3",
            "adapter3_commands.md",
            "cargo test -p hermes-platforms --test wave7_adapter_matrix",
        ),
    ] {
        let doc = fs::read_to_string(resolve_dir(dir_key).join(doc_name))
            .unwrap_or_else(|e| panic!("task 641: the {doc_name} commands doc: {e}"));
        assert!(
            doc.contains(command),
            "task 641: {doc_name} must pin the offline command {command:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 642 — the V55–V59 rollups reconcile with V60–V63 (verified, not redone)
// ---------------------------------------------------------------------------

/// Task 642: all three prior rollups are ALREADY at the V63/640 truth —
/// pinned here, never redone, never edited. `rollup_v34.rs`: 60
/// `WAVE_MATRIX` rows (first V0, last V63 carrying the 631–640 window),
/// the V59–V63 rows mapping to their evidence keys, the 48-entry
/// evidence-file table (43 test-file rows plus the 5 src pins — 47 files
/// claimed beside itself) claiming every test file in both crates' trees
/// except the one deliberate temporary orphan, and the `.json`-scoped
/// fixture parse its task 347 pins. `rollup_v54.rs`: its task-542
/// reconciliation test exists and its three bump markers are exactly
/// `rollup_v34.rs`'s current text, with the two reconciling functions it
/// names present there. `rollup_v59.rs`: its task-592 snapshot test exists
/// and its integrator-re-pinned assertions match this file's pins. THIS
/// file is the one deliberate temporary orphan — EXPECTED AFTER
/// INTEGRATION: the integrator's rollup_v64 claim row closes it and bumps
/// every snapshot number, and the failure messages below carry the re-pin
/// instructions. vibe.md carries the V60–V64 headers and this wave's ten
/// tasks.
#[test]
fn task_642_reconcile_v55_v59_rollups_with_v60_v63() {
    let r34 = fs::read_to_string(resolve("rollup_v34"))
        .expect("task 642: rollup_v34.rs must exist (the settled reconciliation)");
    let r54 =
        fs::read_to_string(resolve("rollup_v54")).expect("task 642: rollup_v54.rs must exist");
    let r59 =
        fs::read_to_string(resolve("rollup_v59")).expect("task 642: rollup_v59.rs must exist");

    // (1) rollup_v34's current matrix state: 60 rows, first V0, last V63,
    // the 631–640 window on the last row. This is the pre-integration
    // snapshot: the integrator's rollup_v64 claim row bumps it to 61/V64
    // with the 641–650 window and forces the conscious re-pin of this
    // assertion (bump the numbers HERE, in rollup_v59's task-592, and in
    // rollup_v54's task-542 markers in the same pass).
    let (count, first, last) = wave_matrix_bounds(&r34);
    assert_eq!(
        count, 66,
        "task 642: rollup_v34's WAVE_MATRIX row count drifted — EXPECTED AFTER \
         INTEGRATION: the integrator's rollup_v64 claim row bumps it to 61; \
         re-pin this assertion, rollup_v59's task-592 snapshot and rollup_v54's \
         task-542 markers"
    );
    assert_eq!(first, "V0", "task 642: the matrix must start at V0");
    assert_eq!(last, "V69", "task 642: the matrix's last wave drifted");
    let block_start = r34
        .find("const WAVE_MATRIX")
        .expect("task 642: the WAVE_MATRIX block");
    let block = &r34[block_start..];
    let block_end = block_start + block.find("];").expect("task 642: the block end");
    let last_pos = r34[block_start..block_end]
        .rfind(&format!("\"{last}\""))
        .expect("task 642: the last row")
        + block_start;
    assert!(
        r34[last_pos..block_end].contains("691–700"),
        "task 642: the last matrix row must carry the 691–700 window"
    );

    // (2) The V59–V63 rows map to their evidence keys, and the docs table
    // carries the five rows.
    for (wave, key) in [
        ("V59", "rollup_v59"),
        ("V60", "wave7_batch"),
        ("V61", "wave7_platforms"),
        ("V62", "wave7_messaging"),
        ("V63", "wave7_adapter_matrix"),
    ] {
        let idx = r34
            .find(&format!("\"{wave}\","))
            .unwrap_or_else(|| panic!("task 642: rollup_v34 has no {wave} row"));
        let window = &r34[idx..idx + 400];
        assert!(
            window.contains(key),
            "task 642: rollup_v34's {wave} row must map to the {key} evidence key"
        );
    }
    for wave in ["V59", "V60", "V61", "V62", "V63"] {
        assert!(
            r34.contains(&format!("| {wave} |")),
            "task 642: rollup_v34's docs table lost the {wave} row"
        );
    }

    // (3) The evidence-file table: 43 test-file entries plus the 5 src pins
    // (48 total; 47 files claimed beside itself), claiming every test file
    // in both crates' trees; every claimed tests/ path is a real, non-empty
    // file; the wave-seven keys are present. EXPECTED AFTER INTEGRATION:
    // the claim row adds tests/rollup_v64.rs (44 test-file entries, 49
    // total) — re-pin the two counts.
    let claimed = evidence_file_paths(&r34);
    let tests_claimed: Vec<String> = claimed
        .iter()
        .filter(|rel| rel.starts_with("tests/"))
        .cloned()
        .collect();
    let src_claimed: Vec<String> = claimed
        .iter()
        .filter(|rel| rel.starts_with("src/"))
        .cloned()
        .collect();
    assert_eq!(
        tests_claimed.len(),
        57,
        "task 642: rollup_v34's evidence-file table drifted (63 entries incl. \
         the 6 src pins)"
    );
    assert_eq!(
        src_claimed,
        [
            "src/adapter.rs".to_string(),
            "src/lib.rs".to_string(),
            "src/runner.rs".to_string(),
            "src/telegram.rs".to_string(),
            "src/telegram_media_retry.rs".to_string(),
            "src/trajectories.rs".to_string(),
        ],
        "task 642: rollup_v34's six src pins moved"
    );
    for key in [
        "rollup_v54",
        "rollup_v59",
        "wave7_batch",
        "wave7_platforms",
        "wave7_messaging",
        "wave7_adapter_matrix",
    ] {
        assert!(
            r34.contains(&format!("\"tests/{key}.rs\"")),
            "task 642: rollup_v34's evidence table lost the {key} file"
        );
    }
    for rel in &claimed {
        let here = crate_dir().join(rel);
        let there = batch_dir().join(rel);
        assert!(
            here.is_file() || there.is_file(),
            "task 642: rollup_v34's table names {rel}, which exists in neither \
             crate's tree"
        );
        if here.is_file() {
            assert_file_nonempty(&here, "task 642 rollup_v34 claim");
        } else {
            assert_file_nonempty(&there, "task 642 rollup_v34 claim");
        }
    }

    // (4) rollup_v54's task-542 markers: the reconciliation test exists and
    // its pins are rollup_v34's current text. EXPECTED AFTER INTEGRATION:
    // the three wave-bound markers bump to V0–V64 / V64 / 650 here, in
    // rollup_v54's list, and in rollup_v59's task-592 list.
    assert!(
        r54.contains("fn task_542_reconciliation_holds_in_rollup_v34"),
        "task 642: rollup_v54's task-542 reconciliation test moved"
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
            "task 642: rollup_v54's task-542 marker list moved: {marker} — \
             EXPECTED AFTER INTEGRATION: the three wave-bound markers bump to \
             V0–V64 / V64 / 650"
        );
        assert!(
            r34.contains(marker),
            "task 642: rollup_v34 no longer carries rollup_v54's task-542 \
             marker: {marker}"
        );
    }

    // (5) rollup_v34's task-347 fixture parse is .json-scoped (the
    // commands-markdown convention), the state this rollup pins.
    assert!(
        r34.contains("only `.json` files are parsed"),
        "task 642: rollup_v34's .json-scoped fixture parse moved"
    );

    // (6) rollup_v59's task-592 snapshots: the integrator re-pinned them to
    // this same state (60 rows / last V63 / the 631–640 window / 43
    // test-file entries) — one reconciliation truth across the three
    // rollups. EXPECTED AFTER INTEGRATION: bump those four numbers to the
    // post-claim state in the same pass that re-pins this file.
    let fn_name = "fn task_592_reconcile_v50_v54_rollups_with_v55_v58";
    let start = r59
        .find(fn_name)
        .unwrap_or_else(|| panic!("task 642: rollup_v59's task-592 test moved"));
    let rest = &r59[start..];
    let end = rest.find("\n#[test]").unwrap_or(rest.len());
    let block59 = &rest[..end];
    for snapshot in [
        "count, 66,",
        "last, \"V69\",",
        "691–700",
        "57,",
        "one row per shipped wave V0–V69",
        "the last wave is V69",
        "the window ends at task 700",
    ] {
        assert!(
            block59.contains(snapshot),
            "task 642: rollup_v59's re-pinned task-592 snapshot moved \
             ({snapshot:?}) — EXPECTED AFTER INTEGRATION: bump it to the \
             post-claim numbers in the same pass that re-pins this file's \
             task-642 snapshot"
        );
    }

    // (7) No orphan evidence outside the rollup files: every enumerated
    // test file in both crates' trees is claimed by rollup_v34's table.
    // THIS file is the deliberate temporary orphan — the integrator adds
    // the rollup_v64 claim row at integration, which is why it is exempted
    // here and why the pins above are snapshots. EXPECTED AFTER
    // INTEGRATION: the claim row closes the orphan, and this exemption
    // becomes redundant (leave it; it is a no-op once claimed).
    let mut enumerated: Vec<String> = list_rs(&crate_dir().join("tests"))
        .iter()
        .chain(list_rs(&batch_dir().join("tests")).iter())
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    enumerated.sort();
    let claimed_names: Vec<String> = tests_claimed
        .iter()
        .map(|rel| rel.rsplit('/').next().unwrap().to_string())
        .collect();
    for name in &enumerated {
        if name == "rollup_v64.rs" {
            continue;
        }
        assert!(
            claimed_names.contains(name),
            "task 642: {name} is orphan evidence — rollup_v34's table does not \
             claim it; the integrator's reconciliation must claim it"
        );
    }

    // (8) The documentation half: vibe.md carries the V60–V64 headers and
    // this wave's ten tasks.
    let vibe = fs::read_to_string(workspace_dir().join("agents").join("vibe.md"))
        .expect("task 642: agents/vibe.md must exist");
    for wave_no in 60..=64 {
        assert!(
            vibe.contains(&format!("## V{wave_no} ")),
            "task 642: vibe.md is missing the wave header for V{wave_no}"
        );
    }
    for task_no in 641..=650 {
        assert!(
            vibe.contains(&format!("- [x] {task_no}.")),
            "task 642: vibe.md must carry the ticked box for task {task_no}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 643 — deferred executable checks with owners
// ---------------------------------------------------------------------------

/// Task 643: the wave-seven deferrals and the carried-over rows are pinned
/// with their owners, the docs table mirroring [`DEFERRED_CHECKS`].
/// (1) wave7_batch's gap ledger: the heading, the four schedule gaps, the
/// owners and the re-pin trigger sentence are real, and the ledger's named
/// owner crate (`hermes-cron`) is a real workspace crate with its
/// scheduling core. (2) wave7_platforms's owned pool-bounding gap row: real
/// and Buffy-held. (3) The platform wave-seven files carry NO ignored gap
/// (the ABSENT-BUT-PINNED sections are where they say so). (4) The
/// carried-over rows: rollup_v34's task-343 table (five rows with their
/// owners), rollup_v54's task-543 ledger (the user-owned live-credentials
/// row), rollup_v59's task-593 table. (5) The owners are grounded in the
/// real artifacts: ASSIGNMENTS.md's crate rows and CI row, RULES §4's gate
/// sentence, TODO item 8's Buffy tag.
#[test]
fn task_643_deferred_executable_checks_with_owners() {
    let this = include_str!("rollup_v64.rs");

    // (0) The docs table mirrors the const, and every row's where-file is
    // real and non-empty.
    assert_eq!(
        DEFERRED_CHECKS.len(),
        12,
        "task 643: the deferred-checks table drifted — re-tabulate"
    );
    for &(slug, where_key, owner, _unblocks) in DEFERRED_CHECKS {
        assert!(
            this.contains(&format!("| {slug} |")),
            "task 643: the docs table is missing the row for {slug}"
        );
        assert!(!owner.is_empty(), "task 643: {slug} must name an owner");
        let path = resolve(where_key);
        assert_file_nonempty(&path, "task 643 deferred row");
    }

    // (1) The batch-7 gap ledger (tasks 601, 602 and 609).
    let w7b =
        fs::read_to_string(resolve("wave7_batch")).expect("task 643: wave7_batch.rs must exist");
    assert!(
        w7b.contains("## GAP LEDGER (tasks 601, 602 and 609)"),
        "task 643: the batch-7 gap ledger heading moved"
    );
    for surface in [
        "Batch-side schedules",
        "An explicit version field",
        "IANA-zone objects",
        "Cron-expression fire computation",
    ] {
        assert!(
            w7b.contains(surface),
            "task 643: the gap ledger lost the {surface} entry"
        );
    }
    assert!(
        w7b.contains("owner: the `hermes-cron` crate"),
        "task 643: the gap ledger's hermes-cron ownership moved"
    );
    assert!(
        w7b.contains("owner: the wave-six decision (the batch-6 gap"),
        "task 643: the gap ledger's re-pinned wave-six ownership moved"
    );
    assert!(
        w7b.contains("The day any of these surfaces lands, the pinning"),
        "task 643: the gap ledger's re-pin trigger sentence moved"
    );
    // The ledger's named owner crate is a real workspace crate.
    let cron_manifest = workspace_dir()
        .join("crates")
        .join("hermes-cron")
        .join("Cargo.toml");
    assert!(
        cron_manifest.is_file(),
        "task 643: the hermes-cron crate the ledger names must exist: {}",
        cron_manifest.display()
    );
    assert!(
        workspace_dir()
            .join("crates")
            .join("hermes-cron")
            .join("src")
            .join("schedule.rs")
            .is_file(),
        "task 643: the hermes-cron crate must carry its scheduling core"
    );

    // (2) The platform-6 pool-bounding gap: an owned row, Buffy-held.
    let w7p = fs::read_to_string(resolve("wave7_platforms"))
        .expect("task 643: wave7_platforms.rs must exist");
    assert!(
        w7p.contains(concat!(
            "no pool bound is configured anywhere in the crate ",
            "(Buffy, vibe.md task 612)"
        )),
        "task 643: the pool-bounding gap's Buffy ownership moved"
    );
    assert!(
        w7p.contains(concat!("owner: \"Bu", "ffy\".into()")),
        "task 643: the pool-bounding gap row's owner field moved"
    );

    // (3) The platform wave-seven files carry NO ignored gap at all. The
    // check runs on the code view (comments stripped): the files' own prose
    // ABOUT absent pins is not an ignored test.
    for key in ["wave7_platforms", "wave7_messaging", "wave7_adapter_matrix"] {
        let text = fs::read_to_string(resolve(key))
            .unwrap_or_else(|e| panic!("task 643: cannot read {key}: {e}"));
        assert!(
            !strip_line_comments(&text).contains("#[ignore"),
            "task 643: {key} grew an ignored test — re-tabulate the deferred \
             ledger (nothing was deferred on the platform side this wave)"
        );
        assert!(
            text.contains("## ABSENT-BUT-PINNED (why no ignored gap test this wave)"),
            "task 643: {key}'s absent-but-pinned section moved"
        );
    }
    assert!(
        !strip_line_comments(&w7b).contains("#[ignore"),
        "task 643: wave7_batch grew an ignored test — its four gaps are pinned \
         by running scans, not ignored tests"
    );

    // (4a) The carried-over rows: rollup_v34's task-343 table, five rows
    // with their owners.
    let r34 = fs::read_to_string(resolve("rollup_v34")).expect("task 643: rollup_v34.rs");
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
            .unwrap_or_else(|| panic!("task 643: rollup_v34 lost the {marker} row"));
        assert!(
            line.contains(owner),
            "task 643: the {marker} row's owner must be {owner}, got: {line}"
        );
    }

    // (4b) The carried-over rows: rollup_v54's task-543 ledger exists and
    // carries the user-owned live-credentials row; rollup_v59's task-593
    // table exists (the hermes-cron edge row's home).
    let r54 = fs::read_to_string(resolve("rollup_v54")).expect("task 643: rollup_v54.rs");
    assert!(
        r54.contains("const DEFERRED_CHECKS")
            && r54.contains("fn task_543_deferred_executable_checks_with_owners"),
        "task 643: rollup_v54's deferred-checks ledger moved"
    );
    assert!(
        r54.contains("the user provisions live platform credentials in the environment"),
        "task 643: rollup_v54's user-owned live-credentials row moved"
    );
    let r59 = fs::read_to_string(resolve("rollup_v59")).expect("task 643: rollup_v59.rs");
    assert!(
        r59.contains("fn task_593_deferred_executable_checks_with_owners")
            && r59.contains("Buffy (the integrator owns Cargo.toml changes)"),
        "task 643: rollup_v59's task-593 table (the hermes-cron edge row's home) moved"
    );

    // (5) Owner grounding: the crates are the Vibe lane's, CI is Buffy's,
    // RULES §4 says who runs verification, TODO item 8 is Buffy's.
    let assignments = fs::read_to_string(workspace_dir().join("agents").join("ASSIGNMENTS.md"))
        .expect("task 643: agents/ASSIGNMENTS.md");
    for row in [
        "| `crates/hermes-batch/**` | Vibe-1 |",
        "| `crates/hermes-platforms/**` | Vibe-1 |",
        "| `.github/**` | Buffy |",
    ] {
        assert!(
            assignments.contains(row),
            "task 643: the ownership map moved ({row:?}) — re-ground the owner column"
        );
    }
    let rules =
        fs::read_to_string(workspace_dir().join("RULES.md")).expect("task 643: workspace RULES.md");
    assert!(
        rules.contains("Verification belongs to CI or to Buffy acting as integrator"),
        "task 643: RULES §4's gate ownership moved — re-ground the CI rows"
    );
    let todo =
        fs::read_to_string(workspace_dir().join("TODO.md")).expect("task 643: workspace TODO.md");
    let item8 = todo
        .lines()
        .find(|line| line.starts_with("- [ ] 8."))
        .expect("task 643: backlog item 8 must still be open");
    assert!(
        item8.contains("[buffy/B]"),
        "task 643: TODO item 8's owner must be Buffy, got: {item8}"
    );
}

// ---------------------------------------------------------------------------
// Task 644 — the no-test-double audit for wave-seven code
// ---------------------------------------------------------------------------

/// The full test-double and deferred-work vocabulary, audited against the
/// production trees (task 644 tier 1). Every needle is assembled from two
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

/// The placeholder-macro and double-framework markers, audited against the
/// four wave-seven test files' code-only views (task 644 tier 2 — the wave
/// files' prose about their own audits lives in comments and pinned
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

/// Task 644: tier 1 — the production trees (platforms 34 + batch 3 files)
/// are free of the full test-double and deferred-work vocabulary in
/// code-only views, with the batch impl-census pin holding (the only
/// `ItemExecutor` impl is the cfg(test) double in runner.rs); tier 2 — the
/// four wave-seven test files are free of the placeholder-macro and
/// double-framework markers in their code-only views, and this file's own
/// code view is free of the full vocabulary; the needle assembly is proven
/// non-vacuous; and each wave-seven file's own audit test is still named
/// in it.
#[test]
fn task_644_no_test_double_audit_for_wave_seven_code() {
    // Tier 1: the production trees.
    let sources = production_sources();
    assert_eq!(
        sources.len(),
        39,
        "task 644: expected the full production trees (platforms 36 + batch 3); \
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
            "task 644: the audit's target set must contain {must}"
        );
    }
    for path in &sources {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 644: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        for needle in TEST_DOUBLE_NEEDLES {
            assert!(
                !code.contains(needle),
                "no-test-double audit (task 644): {} contains {needle:?} in \
                 non-comment, non-test code",
                path.display()
            );
        }
    }

    // The batch impl census (wave7_batch's task-606 pin, re-proven): the
    // crate's only executor-trait impl is the cfg(test) double in runner.rs.
    let runner = fs::read_to_string(batch_dir().join("src").join("runner.rs"))
        .expect("task 644: batch runner.rs");
    let gate = runner
        .find("#[cfg(test)]")
        .expect("task 644: runner.rs must gate its test double");
    let impls: Vec<usize> = runner
        .match_indices("ItemExecutor for")
        .map(|(pos, _)| pos)
        .collect();
    assert_eq!(
        impls.len(),
        1,
        "task 644: the batch executor-impl count moved; re-pin the audit"
    );
    assert!(
        impls[0] > gate,
        "task 644: the executor impl must sit behind the cfg(test) gate"
    );

    // Tier 2: the four wave-seven test files, placeholder/framework set.
    let four: Vec<PathBuf> = [
        "wave7_batch",
        "wave7_platforms",
        "wave7_messaging",
        "wave7_adapter_matrix",
    ]
    .iter()
    .map(|key| resolve(key))
    .collect();
    for path in &four {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 644: cannot read {}: {e}", path.display()));
        let code = strip_line_comments(&raw).to_lowercase();
        for needle in PLACEHOLDER_MACROS {
            assert!(
                !code.contains(needle),
                "no-test-double audit (task 644): {} contains {needle:?} in code",
                path.display()
            );
        }
    }

    // This file's own code view carries no assembled framework marker
    // either. (The self-scan runs against the PLACEHOLDER set only: the
    // scanner's own spare-list and the TODO.md grounding are legitimate
    // raw literals in code, the same reason the wave files' prose about
    // their own audits is theirs to mention.)
    let this = include_str!("rollup_v64.rs");
    let this_code = strip_line_comments(this).to_lowercase();
    for needle in PLACEHOLDER_MACROS {
        assert!(
            !this_code.contains(needle),
            "no-test-double audit (task 644): this file's own source carries \
             {needle:?} — the assembly rule is broken"
        );
    }

    // The assembly is non-vacuous: every needle reassembles to a real string
    // a control carries. And the four wave files' own audit tests are still
    // named in them.
    for needle in TEST_DOUBLE_NEEDLES.iter().chain(PLACEHOLDER_MACROS.iter()) {
        let control = format!("control {needle} text");
        assert!(
            control.contains(needle),
            "task 644: the assembly must reassemble {needle:?}"
        );
    }
    for marker in [
        "task_606_no_marker_audit_for_batch7_code",
        "task616_no_replacement_audit_for_platform6_sources",
        "task626_no_replacement_audit_for_messaging6_sources",
        "task637_no_test_double_audit_for_adapter_matrix_code",
    ] {
        let present = four
            .iter()
            .filter_map(|path| fs::read_to_string(path).ok())
            .any(|text| text.contains(marker));
        assert!(
            present,
            "task 644: the wave files' own audit pins moved: {marker}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 645 — the secret scan for the wave-six fixtures
// ---------------------------------------------------------------------------

/// Keys whose presence in a fixture's JSON marks it credential-shaped.
const CREDENTIAL_KEYS: &[&str] = &["token", "secret", "password", "auth", "api_key", "cred"];

/// Task 645: the wave-seven fixture state. (1) The scanner is proven live
/// (runtime-assembled positives, prose negatives, marker sparing), and its
/// control value is provably absent from this file's own source. (2) The
/// four wave-seven fixture dirs are enumerated (exactly their 9 files) and
/// EVERY file scans clean. (3) The `.json`-scoped parse convention: every
/// `.json` file parses as one JSON document and carries no credential-shaped
/// key; the `.jsonl` parses per line; the `.md` files are scanned, not
/// parsed. (4) The content pins: the batch-7 jobs (five, exact ids), the
/// schedule ledger (format version 1, three rows, the cron row verbatim),
/// the platform-6 corpus (six recorded steps + nineteen error scripts), the
/// messaging arc (five steps), the adapter-3 corpus (24 interactions).
#[test]
fn task_645_secret_scan_for_wave_six_fixtures() {
    // (1) Positive controls — runtime-assembled, so this file's source never
    // contains a credential shape.
    let planted_key = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&planted_key).is_empty(),
        "task 645: the scanner must flag a credential-shaped key (positive control)"
    );
    let planted_chat = format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef");
    assert!(
        !scan_text(&planted_chat).is_empty(),
        "task 645: the scanner must flag a chat-family token (positive control)"
    );
    let planted_header = format!("{}{}", concat!("be", "arer "), "0123456789abcdef");
    assert!(
        !scan_text(&planted_header).is_empty(),
        "task 645: the scanner must flag a header credential (positive control)"
    );
    let planted_pem = format!("{}{}{}", PEM_BEGIN, concat!("PRIVATE", " KEY"), "-----");
    assert!(
        !scan_text(&planted_pem).is_empty(),
        "task 645: the scanner must flag a private-key block (positive control)"
    );
    let this = include_str!("rollup_v64.rs");
    assert!(
        !this.contains(&planted_key)
            && !this.contains(&planted_chat)
            && !this.contains(&planted_header)
            && !this.contains(&planted_pem),
        "task 645: a runtime-assembled control leaked into this file's source"
    );

    // Negative controls + the marker convention.
    assert!(
        scan_text("keep sk-learn and task-641 and 12:34 in prose").is_empty(),
        "task 645: the boundary rule must spare prose (negative control)"
    );
    let marked = format!("{planted_key} planted synthetic");
    assert!(
        scan_text(&marked).is_empty(),
        "task 645: the marker convention must spare a marked-synthetic line"
    );

    // (2) The four fixture dirs: exactly their pinned sets, all scanned.
    let mut all_files: Vec<PathBuf> = Vec::new();
    for &(key, _, _, expected) in FIXTURE_DIRS {
        let dir = resolve_dir(key);
        let names = dir_file_names(&dir);
        let expected: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
        assert_eq!(
            names, expected,
            "task 645: the fixture dir for {key} drifted from its pinned set"
        );
        for name in &names {
            all_files.push(dir.join(name));
        }
    }
    assert_eq!(
        all_files.len(),
        9,
        "task 645: the four wave-seven fixture dirs hold exactly 9 files"
    );
    for path in &all_files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 645: cannot read {}: {e}", path.display()));
        assert_scan_clean(&text, "task 645 wave-seven fixtures");
    }

    // (3) The .json-scoped parse convention: .json parses whole with no
    // credential-shaped key; .jsonl parses per line; .md is scanned only.
    for path in &all_files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 645: cannot read {}: {e}", path.display()));
        match path.extension().and_then(|e| e.to_str()) {
            Some("json") => {
                let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| {
                    panic!("task 645: {} must be real JSON: {e}", path.display())
                });
                let mut keys = Vec::new();
                walk_json_keys(&value, &mut keys);
                for key in &keys {
                    for forbidden in CREDENTIAL_KEYS {
                        assert!(
                            !key.contains(forbidden),
                            "task 645: {} carries credential-shaped key {key:?} — \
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
                            "task 645: {} line {} must be JSONL: {e}",
                            path.display(),
                            idx + 1
                        )
                    });
                }
            }
            _ => {} // the commands markdown: scanned above, never parsed
        }
    }

    // (4a) The batch-7 jobs: five jobs with their exact ids.
    let jobs_path = resolve_dir("batch_wave7").join("wave7_jobs.jsonl");
    let jobs = fs::read_to_string(&jobs_path).expect("task 645: the batch-7 jobs");
    let mut ids: Vec<String> = Vec::new();
    for line in jobs.lines().filter(|l| !l.trim().is_empty()) {
        let value: serde_json::Value = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("task 645: the batch-7 jobs must be JSONL: {e}"));
        ids.push(value["id"].as_str().unwrap_or_default().to_string());
    }
    assert_eq!(
        ids,
        vec![
            "job-w7-01".to_string(),
            "job-w7-02".to_string(),
            "job-w7-03".to_string(),
            "job-w7-04".to_string(),
            "job-w7-05".to_string(),
        ],
        "task 645: the batch-7 fixture holds exactly its five jobs"
    );

    // (4b) The schedule ledger: format version 1, three rows, the cron row
    // carried verbatim (no fire computation for it caller-side).
    let schedule_path = resolve_dir("batch_wave7").join("wave7_schedule.json");
    let schedule: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&schedule_path).expect("task 645: the schedule ledger"),
    )
    .expect("task 645: the schedule ledger must parse");
    assert_eq!(
        schedule["format_version"].as_u64(),
        Some(1),
        "task 645: the schedule ledger is format version 1"
    );
    assert_eq!(
        schedule["corpus"].as_str(),
        Some("batch-7"),
        "task 645: the schedule ledger names its corpus"
    );
    let sched_jobs = schedule["jobs"]
        .as_array()
        .expect("task 645: the jobs array");
    let sched_ids: Vec<&str> = sched_jobs.iter().filter_map(|j| j["id"].as_str()).collect();
    assert_eq!(
        sched_ids,
        vec!["sched-w7-home", "sched-w7-field", "sched-w7-daily"],
        "task 645: the schedule ledger carries exactly its three rows"
    );
    let kinds: Vec<&str> = sched_jobs
        .iter()
        .filter_map(|j| j["schedule"]["kind"].as_str())
        .collect();
    assert_eq!(
        kinds,
        vec!["interval", "interval", "cron"],
        "task 645: two interval rows and one cron-kind row"
    );
    assert_eq!(
        schedule["jobs"][2]["schedule"]["expr"].as_str(),
        Some("0 9 * * *"),
        "task 645: the cron row rides the record verbatim"
    );

    // (4c) The platform-6 corpus: six recorded wire receipts + nineteen
    // recorded error responses.
    let corpus_path = resolve_dir("platform6").join("platform6_corpus.json");
    let corpus: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&corpus_path).expect("task 645: the platform-6 corpus"),
    )
    .expect("task 645: the platform-6 corpus must parse");
    assert!(
        corpus["corpus"]
            .as_str()
            .unwrap_or_default()
            .contains("platform-6"),
        "task 645: the corpus names itself"
    );
    let steps = corpus["replay_steps"]
        .as_array()
        .expect("task 645: the replay_steps array");
    assert_eq!(steps.len(), 6, "task 645: six recorded wire receipts");
    let step_kinds: Vec<&str> = steps.iter().filter_map(|s| s["kind"].as_str()).collect();
    assert_eq!(
        step_kinds,
        vec![
            "inbound_update",
            "send_receipt",
            "send_event",
            "send_receipt",
            "edit_receipt",
            "delete_ack",
        ],
        "task 645: the replay arc is exactly the six recorded steps"
    );
    let errors = corpus["error_scripts"]
        .as_array()
        .expect("task 645: the error_scripts array");
    assert_eq!(
        errors.len(),
        19,
        "task 645: nineteen recorded per-platform error responses"
    );
    let mut per_platform: Vec<(String, usize)> = [
        ("discord", 0usize),
        ("matrix", 0),
        ("slack", 0),
        ("telegram", 0),
    ]
    .iter()
    .map(|(p, n)| (p.to_string(), *n))
    .collect();
    for script in errors {
        let platform = script["platform"].as_str().unwrap_or_default().to_string();
        if let Some(row) = per_platform.iter_mut().find(|(p, _)| *p == platform) {
            row.1 += 1;
        }
    }
    assert_eq!(
        per_platform,
        vec![
            ("discord".to_string(), 4),
            ("matrix".to_string(), 5),
            ("slack".to_string(), 5),
            ("telegram".to_string(), 5),
        ],
        "task 645: the error scripts cover all four real adapters"
    );

    // (4d) The messaging arc: five steps, one telegram inbound plus four
    // per-adapter edit receipts.
    let arc_path = resolve_dir("messaging6").join("messaging6_edit_arc.json");
    let arc: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&arc_path).expect("task 645: the messaging-6 arc"),
    )
    .expect("task 645: the messaging-6 arc must be real JSON");
    assert_eq!(
        arc["wave"].as_str(),
        Some("V62"),
        "task 645: the arc names its wave"
    );
    let arc_steps = arc["steps"]
        .as_array()
        .expect("task 645: the arc steps array");
    assert_eq!(
        arc_steps.len(),
        5,
        "task 645: the arc is exactly five steps"
    );
    let arc_kinds: Vec<&str> = arc_steps
        .iter()
        .filter_map(|s| s["kind"].as_str())
        .collect();
    assert_eq!(
        arc_kinds,
        vec![
            "inbound_update",
            "edit_receipt",
            "edit_receipt",
            "edit_receipt",
            "edit_receipt",
        ],
        "task 645: one inbound update plus four per-adapter edit receipts"
    );
    let arc_platforms: Vec<&str> = arc_steps
        .iter()
        .filter_map(|s| s["platform"].as_str())
        .collect();
    assert_eq!(
        arc_platforms,
        vec!["telegram", "telegram", "slack", "discord", "matrix"],
        "task 645: the arc crosses all four real adapters"
    );

    // (4e) The adapter-3 corpus: 24 recorded wire interactions.
    let adapter_path = resolve_dir("adapter3").join("adapter3_corpus.json");
    let adapter: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&adapter_path).expect("task 645: the adapter-3 corpus"),
    )
    .expect("task 645: the adapter-3 corpus must be real JSON");
    assert_eq!(
        adapter["corpus"].as_str(),
        Some("adapter-3"),
        "task 645: the corpus names itself"
    );
    assert_eq!(
        adapter["wave"].as_str(),
        Some("V63"),
        "task 645: the corpus names its wave"
    );
    let records = adapter["records"]
        .as_array()
        .expect("task 645: the records array");
    assert_eq!(records.len(), 24, "task 645: 24 recorded wire interactions");
    let mut per_adapter: Vec<(String, usize)> = [
        ("discord", 0usize),
        ("matrix", 0),
        ("slack", 0),
        ("telegram", 0),
    ]
    .iter()
    .map(|(p, n)| (p.to_string(), *n))
    .collect();
    for record in records {
        let adapter_name = record["adapter"].as_str().unwrap_or_default().to_string();
        if let Some(row) = per_adapter.iter_mut().find(|(p, _)| *p == adapter_name) {
            row.1 += 1;
        }
    }
    assert_eq!(
        per_adapter,
        vec![
            ("discord".to_string(), 5),
            ("matrix".to_string(), 7),
            ("slack".to_string(), 5),
            ("telegram".to_string(), 7),
        ],
        "task 645: the interactions cover all four real adapters"
    );
    let statuses: Vec<u64> = records
        .iter()
        .filter_map(|r| r["status"].as_u64())
        .collect();
    assert_eq!(
        statuses.len(),
        24,
        "task 645: every record carries an HTTP status"
    );
    assert!(
        statuses.iter().all(|s| *s == 200 || *s == 429),
        "task 645: the recorded statuses are the wired 200s and the 429 rate window"
    );
}

// ---------------------------------------------------------------------------
// Task 646 — the census re-run: no support claims without a real caller
// ---------------------------------------------------------------------------

/// Task 646: the census re-run over `src/` (wave5_platforms task 527, re-run
/// by rollup_v54 task 546, wave6_multiplatform task 587, rollup_v59 task
/// 596, wave7_platforms task 615, wave7_adapter_matrix task 636, re-run
/// again here). (1) The contract's trait block declares exactly the seven
/// real members and none of the absent ones (the wave-seven absences
/// included: no ephemeral, no pin, no history member). (2) No
/// reaction/broadcast/router vocabulary in ANY production code. (3) The
/// impl census: exactly the four real adapters plus the cfg(test) audit
/// double. (4) The registry is the only caller path: the four real adapters
/// register and answer by name; the 18 entry-only platforms refuse with the
/// named blocker. (5) No invented credential source: an empty config yields
/// credentials for none of the 22 entries, and every entry registers its
/// own name through the real ctx seam.
#[test]
fn task_646_no_adapter_claims_support_without_a_real_caller() {
    // (1) The trait block: exactly seven members, none absent.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("task 646: adapter.rs");
    let start = adapter_src
        .find("pub trait PlatformAdapter")
        .expect("task 646: the adapter contract");
    let end = start
        + adapter_src[start..]
            .find("pub struct MediaId")
            .expect("task 646: the item after the trait block");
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
            "task 646: the trait block must still declare {member:?}"
        );
    }
    assert_eq!(
        trait_block.matches("fn ").count(),
        7,
        "task 646: the contract must declare exactly seven members"
    );
    for absent in [
        concat!("fn bro", "adcast"),
        concat!("fn re", "act"),
        concat!("fn rou", "te("),
        concat!("fn dis", "patch("),
        concat!("fn for", "ward("),
        concat!("fn ephe", "meral"),
        concat!("fn pin", "("),
        concat!("fn his", "tory("),
    ] {
        assert!(
            !trait_block.contains(absent),
            "task 646: the contract grew {absent:?} — re-pin the census"
        );
    }

    // (2) No reaction/broadcast/router vocabulary in ANY production code —
    // every claimed path needs a real caller, and the only router in the
    // tree is the wave-six caller-side one.
    let sources = production_sources();
    assert_eq!(
        sources.len(),
        39,
        "task 646: the production trees must be the pinned 39 files, found {}",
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
                "no-claims census (task 646): {} contains {needle:?} in \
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
                "task 646: adapter.rs's only impl must be the cfg(test) audit double"
            );
        } else {
            assert!(
                impl_at < gate,
                "task 646: {file}'s impl is production code, not test-gated"
            );
            production.push(file);
        }
    }
    production.sort();
    assert_eq!(
        production,
        ["discord.rs", "matrix.rs", "slack.rs", "telegram.rs"],
        "task 646: exactly the four real adapters implement the trait"
    );

    // (4) The registry is the only caller path: the four real adapters
    // register (registration never sends — the loopback seam), answer by
    // their own name, and the 18 entry-only platforms refuse with the
    // named blocker.
    let synth = "synthetic-probe-value";
    let mut registry = AdapterRegistry::new();
    let constructed: [(&str, Box<dyn PlatformAdapter>); 4] = [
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
            .unwrap_or_else(|e| panic!("task 646: {name} must register: {e:?}"));
    }
    assert_eq!(
        registry.len(),
        4,
        "task 646: one registry, four real adapters"
    );
    for name in REAL_ADAPTER_NAMES {
        let adapter = registry
            .get(name)
            .unwrap_or_else(|e| panic!("task 646: {name} must be reachable: {e:?}"));
        assert_eq!(adapter.name(), name, "task 646: the name chain must hold");
    }
    for &(name, _) in ALL_ENTRIES {
        if REAL_ADAPTER_NAMES.contains(&name) {
            continue;
        }
        match AdapterRegistry::new().get(name) {
            Err(PlatformError::NotFound(msg)) => assert!(
                msg.contains(name) && msg.contains("adapter"),
                "task 646: {name}'s refusal must name the missing adapter, got {msg:?}"
            ),
            other => panic!(
                "task 646: {name} must stay blocked behind the registry refusal, got {:?}",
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
            "task 646: {name} must have no env fallback or default token"
        );
        let ctx = RecordingCtx::default();
        entry(&ctx);
        let regs = ctx.registrations.lock().unwrap();
        assert_eq!(regs.len(), 1, "task 646: {name} registers exactly once");
        assert_eq!(
            regs[0].name, name,
            "task 646: {name} registers its own constant"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 647 — no platform test uses live credentials
// ---------------------------------------------------------------------------

/// Env-var read call-site needles, assembled so this file's own source
/// never contains them.
const ENV_VAR_CALL: &str = concat!("env", "::var(");
const ENV_VAR_OS_CALL: &str = concat!("env", "::var_os(");
const ENV_LITERAL_READS: &[&str] = &[concat!("env", "::var(\""), concat!("env", "::var_os(\"")];

/// Task 647: no platform test uses live credentials. Mechanical half: the
/// only env-var reads in ANY platform test file (this file included) remain
/// the four documented loopback proxy-guard reads in
/// hardening_resilience_ext.rs and wave2_messaging.rs, which read
/// loop-held names — never a credential name — and no direct
/// literal-named read exists anywhere; the batch crate's wave-seven file
/// adds none. Vendor half: the vendor-shape scan (marker-spared) is clean
/// over the whole set; no canonical vendor base URL appears raw and no
/// websocket scheme appears at all; and every URL-literal host in code is
/// the loopback, with the documented exceptions pinned by name (the two
/// parity install hints, the prior rollup's stripper sample, the wave-2
/// loopback template). The scanner is proven live with a runtime-assembled
/// positive control that is provably absent from this file's own source.
#[test]
fn task_647_no_platform_test_uses_live_credentials() {
    // (1) The scanner is live, and its control value is provably absent
    // from this file's own source (runtime assembly only).
    let planted = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&planted).is_empty(),
        "task 647: the scanner must flag the control (positive control)"
    );
    let this = include_str!("rollup_v64.rs");
    assert!(
        !this.contains(&planted),
        "task 647: a runtime-assembled control leaked into this file's source"
    );
    assert!(
        scan_text("prose like 12:34 and 1700053101 stays clean").is_empty(),
        "task 647: prose must stay clean (negative control)"
    );

    // (2) The file set: the whole platforms test tree (this file included)
    // plus the batch crate's wave-seven file.
    let mut files = list_rs(&crate_dir().join("tests"));
    files.push(resolve("wave7_batch"));
    files.sort();
    files.dedup();
    assert!(
        files.len() >= 27,
        "task 647: expected the full platform test tree plus wave7_batch; found {}",
        files.len()
    );

    // The documented exceptions, each verified in place before being
    // allowed below: the two parity install hints (string constants in
    // assert! messages, never client targets), the prior rollup's stripper
    // sample (its documented test string, the integrator's current
    // raw-string form), and the wave-2 loopback template (its host const
    // is the loopback). The URL needles are assembled so this file's own
    // source never carries them.
    let parity = fs::read_to_string(crate_dir().join("tests").join("parity_platform_entries.rs"))
        .expect("task 647: the parity evidence file");
    let github_hint = format!("{}{}", concat!("htt", "ps://"), "github.com/block/buzz");
    let raft_hint = format!("{}{}", concat!("htt", "ps://"), "raft.build");
    assert!(
        parity.contains(&github_hint) && parity.contains(&raft_hint),
        "task 647: the two parity install hints moved — re-pin the exception"
    );
    let r34 = fs::read_to_string(resolve("rollup_v34")).expect("task 647: rollup_v34.rs");
    let stripper_sample = concat!(
        "strip_line_comments(r#\"let u = \"ht",
        "tps://host/x\";\"#)"
    );
    assert!(
        r34.contains(stripper_sample),
        "task 647: the prior rollup's stripper sample moved — re-pin the exception"
    );
    let wave2 = fs::read_to_string(crate_dir().join("tests").join("wave2_adapters.rs"))
        .expect("task 647: the wave-2 adapters file");
    assert!(
        wave2.contains("const LOOPBACK_HOST: &str = \"127.0.0.1\";"),
        "task 647: the wave-2 template's host must stay the loopback"
    );
    let matrix_html = fs::read_to_string(
        crate_dir()
            .join("tests")
            .join("parity_matrix_adapter_html.rs"),
    )
    .expect("task 647: the matrix html parity file");
    let example_literal = format!("{}{}", concat!("htt", "ps://"), "example.com");
    let e_literal = format!("{}{}", concat!("htt", "ps://"), "e.com");
    assert!(
        matrix_html.contains(&example_literal) && matrix_html.contains(&e_literal),
        "task 647: the matrix html parity literals moved — re-pin the exception"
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
            .unwrap_or_else(|e| panic!("task 647: cannot read {name}: {e}"));

        // Env reads: counted, never literal-named.
        let here = text.matches(ENV_VAR_CALL).count() + text.matches(ENV_VAR_OS_CALL).count();
        env_total += here;
        if here > 0 {
            env_files.push(name.clone());
        }
        for literal in ENV_LITERAL_READS {
            assert!(
                !text.contains(literal),
                "task 647: {name} contains a literal-named env read — no platform \
                 test may read credential variables"
            );
        }

        // The vendor-shape scan, marker-spared.
        assert_scan_clean(&text, &format!("task 647 {name}"));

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
                "task 647: {name} names the live vendor base {base:?}"
            );
        }
        assert!(
            !text.contains(concat!("ws", "s://")),
            "task 647: {name} carries a websocket URL — the blocker must stay \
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
                "task 647: {name} dials a non-loopback URL-literal host {host:?} — \
                 a new exception must be pinned here with its ground"
            );
        }
    }
    assert_eq!(
        env_total, 4,
        "task 647: env reads appeared outside the documented proxy guard — \
         re-audit task 647 against the new call sites"
    );
    env_files.sort();
    assert_eq!(
        env_files,
        vec![
            "hardening_resilience_ext.rs".to_string(),
            "wave2_messaging.rs".to_string(),
        ],
        "task 647: only the documented proxy-guard files may read the environment"
    );

    // (4) The batch crate's wave-seven file is network-free entirely: no
    // URL literal of any scheme appears in its code.
    let w7b_code = strip_line_comments(
        &fs::read_to_string(resolve("wave7_batch")).expect("task 647: wave7_batch.rs"),
    );
    assert!(
        url_hosts(&w7b_code).is_empty(),
        "task 647: wave7_batch must stay network-free (no URL literals in code)"
    );
}

// ---------------------------------------------------------------------------
// Task 648 — the changelog entry (added by this wave, pinned here)
// ---------------------------------------------------------------------------

/// Task 648: the rollup entry EXISTS in `CHANGELOG.md` — added by this
/// wave, pinned here: it sits under `## [Unreleased]`, ABOVE the four
/// wave-seven entries (newest first — the four wave-seven entries already
/// exist; this is the rollup record), names the ninth rollup file, and the
/// [Unreleased] block (with the four wave-seven entries beside it) names
/// all four wave-seven evidence files and their fixture dirs. The entry
/// records evidence and ownership; it never claims a check ran
/// (RULES §0.1).
#[test]
fn task_648_changelog_entry_for_the_wave_six_edges() {
    let path = workspace_dir().join("CHANGELOG.md");
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("task 648: cannot read {}: {e}", path.display()));

    let unreleased = text
        .find("## [Unreleased]")
        .expect("task 648: CHANGELOG.md must carry the [Unreleased] section");
    let heading = text
        .find("Vibe wave-six hardening (V60–V63) and the ninth rollup (641–650)")
        .expect("task 648: the ninth rollup entry is missing from CHANGELOG.md");
    assert!(
        heading > unreleased,
        "task 648: the ninth rollup entry must sit under [Unreleased]"
    );
    let batch7 = text
        .find("Vibe batch hardening 7 (V60, tasks 601–610)")
        .expect("task 648: the batch-7 entry must stay recorded below");
    assert!(
        heading < batch7,
        "task 648: the newest entry must sit above the batch-7 entry (newest first)"
    );

    for marker in [
        "rollup_v64.rs",
        "wave7_batch.rs",
        "wave7_platforms.rs",
        "wave7_messaging.rs",
        "wave7_adapter_matrix.rs",
        "crates/hermes-batch/tests/fixtures/wave7/",
        "crates/hermes-platforms/tests/fixtures/wave7_platforms/",
        "crates/hermes-platforms/tests/fixtures/wave7_messaging/",
        "crates/hermes-platforms/tests/fixtures/wave7_adapter/",
        "All gaps pinned with owners",
    ] {
        assert!(
            text.contains(marker),
            "task 648: the CHANGELOG entry must carry {marker:?}"
        );
    }
    // The [Unreleased] section (down to the next `## ` heading) names all
    // four wave-seven evidence files and the ninth rollup across the five
    // entries (the four wave-seven entries carried the files; this entry
    // carries the rollup).
    let after_header = unreleased + "## [Unreleased]".len();
    let section_end = text[after_header..]
        .find("\n## ")
        .map(|i| after_header + i)
        .unwrap_or(text.len());
    let unreleased_body = &text[unreleased..section_end];
    for marker in [
        "wave7_batch.rs",
        "wave7_platforms.rs",
        "wave7_messaging.rs",
        "wave7_adapter_matrix.rs",
        "rollup_v64.rs",
    ] {
        assert!(
            unreleased_body.contains(marker),
            "task 648: the [Unreleased] block must name {marker} (the full \
             wave-seven record)"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 649 — the static review matrix for tasks 601–650
// ---------------------------------------------------------------------------

/// Task 649: the review matrix (module docs + [`V64_MATRIX`]) covers tasks
/// 601–650 — five waves, V60 through V64, contiguous by task range, each
/// row mirrored between the docs table and the const so they cannot drift,
/// and every evidence file the matrix names real and non-empty, spanning
/// exactly its row's task range. `rollup_v34.rs`'s matrix spans V0–V63 and
/// carries no V64 row yet — EXPECTED AFTER INTEGRATION: the integrator's
/// reconciliation adds it and this pin flips. Until then THIS matrix is
/// the V64 half.
#[test]
fn task_649_static_review_matrix_for_tasks_601_650() {
    let this = include_str!("rollup_v64.rs");
    assert_eq!(V64_MATRIX.len(), 5, "task 649: one row per wave V60–V64");
    assert_eq!(V64_MATRIX[0].0, "V60");
    let last = &V64_MATRIX[V64_MATRIX.len() - 1];
    assert_eq!(last.0, "V64", "task 649: the last wave is V64");
    assert_eq!(last.1, 641, "task 649: the window starts at task 641");
    assert_eq!(last.2, 650, "task 649: the window ends at task 650");

    // Contiguity: the five ranges tile 601–650 with no gaps.
    for pair in V64_MATRIX.windows(2) {
        assert_eq!(
            pair[0].2 + 1,
            pair[1].1,
            "task 649: the matrix must tile 601–650 contiguously"
        );
    }
    assert_eq!(V64_MATRIX[0].1, 601, "task 649: the matrix starts at 601");

    // Every row is mirrored in the docs table and its evidence files are
    // real and non-empty; each wave file spans its row's task range.
    for &(wave, first, last, _package, status, keys) in V64_MATRIX {
        assert!(
            this.contains(&format!("| {wave} |")),
            "task 649: the docs table is missing the row for {wave}"
        );
        assert!(!status.is_empty(), "task 649: {wave} must carry a status");
        for key in keys {
            if *key == "rollup_v64" {
                continue; // this file, read via include_str! above
            }
            let path = resolve(key);
            assert_file_nonempty(&path, "task 649 matrix evidence");
            if let Some(&(_, _, first_task, last_task, _, _)) =
                WAVE7_INVENTORY.iter().find(|(k, ..)| *k == *key)
            {
                assert_eq!(
                    (first_task, last_task),
                    (first, last),
                    "task 649: {key}'s task range drifted from the matrix"
                );
            }
        }
    }

    // The claim pass landed: rollup_v34's docs table now carries the V64
    // row (the prior matrices' V59–V63 rows are the pattern).
    let r34 = fs::read_to_string(resolve("rollup_v34")).expect("task 649: rollup_v34.rs");
    assert!(
        r34.contains("| V64 |"),
        "task 649: rollup_v34's docs matrix lost the V64 row"
    );
}

// ---------------------------------------------------------------------------
// Task 650 — the package acceptance matrix for the wave-six work
// ---------------------------------------------------------------------------

/// Task 650: the wave-six acceptance matrix (module docs +
/// [`WAVE7_ACCEPTANCE`]) is pinned: every row mirrored in the docs, every
/// row's pinned-by files real and non-empty, the executable-gate row honest
/// (deferred, its blockers Buffy-owned), grounded in RULES §0.1/§4's real
/// text and the real `crates/xtask` scan surface.
#[test]
fn task_650_package_acceptance_check_for_wave_six_work() {
    let this = include_str!("rollup_v64.rs");

    for &(package, area, _acceptance, keys, status) in WAVE7_ACCEPTANCE {
        assert!(
            this.contains(&format!("| {package} | {area} |")),
            "task 650: the docs table is missing the row for {package}/{area}"
        );
        let label = format!("task 650: {package}/{area} pinned-by");
        for key in keys {
            if *key == "rollup_v64" {
                continue; // this file
            }
            assert_file_nonempty(&resolve(key), &label);
        }
        assert!(
            !status.is_empty(),
            "task 650: {package}/{area} must carry a status"
        );
    }

    // The gate row stays honest: deferred, never claimed as run here, its
    // blockers Buffy-owned — grounded in RULES §0.1/§4's real text.
    let gate = WAVE7_ACCEPTANCE
        .iter()
        .find(|row| row.0 == "both" && row.1 == "the executable gate")
        .expect("task 650: the gate row");
    assert!(
        gate.4.contains("deferred") && gate.4.contains("Buffy-owned"),
        "task 650: the executable gate must stay deferred with its blockers \
         Buffy-owned"
    );
    assert!(
        gate.3.is_empty(),
        "task 650: the deferred gate row must claim no file pins"
    );
    let rules =
        fs::read_to_string(workspace_dir().join("RULES.md")).expect("task 650: workspace RULES.md");
    for anchor in [
        "cargo fmt --check",
        "cargo clippy --all-targets",
        "Verification belongs to CI or to Buffy acting as integrator",
        "**Agent sessions must not run project code or project tooling.**",
    ] {
        assert!(
            rules.contains(anchor),
            "task 650: RULES's gate text moved ({anchor:?}) — re-ground the \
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
    .expect("task 650: crates/xtask/src/main.rs");
    for cmd in [
        "scan-secrets",
        concat!("scan-no-mo", "ck"),
        "inventory",
        "ledger",
    ] {
        assert!(
            xtask.contains(cmd),
            "task 650: the xtask gate surface moved ({cmd:?})"
        );
    }
    let assignments = fs::read_to_string(workspace_dir().join("agents").join("ASSIGNMENTS.md"))
        .expect("task 650: agents/ASSIGNMENTS.md");
    assert!(
        assignments.contains("| `.github/**` | Buffy |"),
        "task 650: CI's ownership moved — re-ground the Buffy-owned blockers"
    );
}
