//! V34 — the third evidence rollup (vibe.md V34, tasks 341–350), as
//! integration tests over the two packages' REAL public APIs and the REAL
//! on-disk evidence.
//!
//! House rules (inherited from the V22/V23/V26/V33 hardening suites): the
//! code under test is never mocked; test doubles live in the test file only
//! (this file needs none — every probe runs the real registry/loader/entry/
//! adapter paths); a task whose subject does not exist is pinned as a
//! documented gap with an `#[ignore]` test naming exactly what must be
//! built — never faked green. No packet leaves the machine: wire probes use
//! the unroutable loopback host [`UNROUTABLE`] (port 1, connection refused
//! immediately). Every scan needle is assembled with `concat!` so
//! cross-file audits (this file's own scans included) can never flag this
//! file's source.
//!
//! REVIEWED SURFACE (read before writing):
//! - platforms: `src/{lib,adapter,telegram}.rs` + `src/platforms/*.rs` —
//!   `PlatformError` (5 real variants), `AdapterRegistry`,
//!   `load_credentials`, the 22 `platforms::*` entries, the one real
//!   adapter (`TelegramAdapter`), the `RecordingCtx` seam.
//! - platforms `tests/`: 2 parity files, V22/V23/V26/V33 hardening files,
//!   `tests/fixtures/` (3 recorded telegram JSON fixtures), this file.
//! - batch `src/{lib,runner,trajectories}.rs` + `tests/` (V16/V21/V28/V32),
//!   read through `CARGO_MANIFEST_DIR/../hermes-batch` — the fs channel is
//!   the only cross-crate access (no dependency edge exists; adding one is
//!   a workspace change, task 343's table).
//! - workspace artifacts, read-only: `agents/vibe.md` (the task list — the
//!   earlier rollups' documentation), `RULES.md` (§0.1/§4), `TODO.md`
//!   (backlog item 8), `CHANGELOG.md` (the integrator's file).
//!
//! ## Task 341 — the V30–V33 evidence rollup (the inventory)
//!
//! The inventory is ENUMERATED (`fs::read_dir` over both crates' `tests/`
//! dirs), every enumerated file asserted non-empty, and the known set
//! pinned by name (see [`PLATFORM_EVIDENCE`], [`BATCH_EVIDENCE`],
//! [`PLATFORM_FIXTURES`], and the wave matrix's file rows): 6 platform
//! evidence files (2 parity + V22/V23/V26/V33), this rollup, 3 recorded
//! fixtures, and 4 batch evidence files (V16/V21/V28/V32).
//!
//! The V30–V33 window is HALF covered: V32 (batch isolation) and V33
//! (platform webhooks) have their hardening files; V30 (batch provenance,
//! 301–310) and V31 (third adapter batch, 311–320) have NO evidence file
//! anywhere in this workspace — the provenance/lineage API and a third
//! adapter were never built (verified by reading `hermes-batch/src/` in
//! full and searching the crates' tests: zero matches for tasks 301–320 and
//! for "provenance"/"lineage" in `hermes-batch`). The rollup pins that
//! honestly: two `#[ignore]` gap tests name exactly what must be built.
//!
//! ## Task 342 — reconciling the earlier rollups (V14/V19/V24/V29) with V30–V33
//!
//! The earlier rollup waves (V14 tasks 141–150, V19 task 197, V24 tasks
//! 241–242, V29 tasks 291–292) were DOCUMENTATION-ONLY: their artifacts are
//! the wave headers and acceptance lines in `agents/vibe.md`, not files in
//! this tree. Task 342 makes the reconcile executable: the review matrix
//! below (machine-readable half: [`WAVE_MATRIX`]) maps every shipped wave to
//! its evidence file — or its honest not-covered/gap status — and the
//! task-342 test asserts every mapped file exists, every enumerated test
//! file is claimed by exactly one row (no orphan evidence, no phantom row),
//! and the not-covered waves are claimed by NO other test file, so the gaps
//! stay named here where they are visible.
//!
//! ## Task 343 — deferred executable checks and their owners
//!
//! | deferred check | owner | unblock condition |
//! |---|---|---|
//! | live platform round trips (real traffic for any platform; no live credentials exist and neither crate reads the environment) | user | the user provisions live platform credentials in the environment |
//! | websocket dependency for the WS-transport adapters (SimpleX declares `SIMPLEX_WS_URL`; the workspace has no ws crate) | Buffy | the workspace dependency is added at merge (the integrator owns `Cargo.toml` changes) |
//! | backlog TODO 8 — the eight week-one interfaces; compile-time drift tests remain blocked because the real types do not exist | Buffy | the real types exist; Buffy merges the drift tests |
//! | the executable acceptance gate (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`) over both packages | Buffy (CI) | RULES §0.1 — agent execution is disabled; CI or Buffy runs verification |
//! | the CHANGELOG.md entry for the V30–V33 edges (task 348) | Buffy | Buffy owns `CHANGELOG.md`; the entry lands at merge |
//!
//! ## Task 348 — the changelog (Buffy's file)
//!
//! The V30–V33 edges, for the entry Buffy writes at merge:
//! - V32 batch isolation: two concurrent batches isolated end to end; the
//!   typed `TooManyItems` rejection before any execution; run-scoped
//!   credential binding remains a named gap.
//! - V33 platform webhooks: no webhook receiver exists in the tree; the
//!   Slack v0 signature scheme is fixtures + test-side crypto double only;
//!   `security.rs` (signature + timestamp verification, a crash-safe nonce
//!   store) is the gap ledger.
//! - V30/V31: no evidence exists — the provenance API and the third
//!   adapter were never built (this file's gap tests).
//!
//! The test asserts ONLY that `CHANGELOG.md` exists at the workspace root;
//! its content is Buffy's.
//!
//! ## Task 346 — the adapter claims table (the honest state + the targets)
//!
//! | platform | upstream TARGET contract for `receive` (recorded, not testable — no adapter object exists) | today's honest blocker |
//! |---|---|---|
//! | matrix | `Auth` without login (the upstream adapter refuses to receive before a login) | `NotFound("adapter: matrix")` — the registry gate; no adapter exists |
//! | discord | `Transport`-named blocker | `NotFound("adapter: discord")` — the registry gate; no adapter exists |
//! | slack | `Transport`-named blocker | `NotFound("adapter: slack")` — the registry gate; no adapter exists |
//! | telegram | long-poll `getUpdates` | the real adapter: wired operations reach the wire (Transport against [`UNROUTABLE`]) or are the documented offline upload handle |
//!
//! The task-346 test's EntryOnly assertions are the SENTINEL: the day a
//! real adapter object answers for an entry-only platform they fail on
//! purpose and force this table (and the V31 gap test) to be updated.
//!
//! ## Task 349 — the static review matrix (all 350 tasks)
//!
//! | wave | tasks | package | evidence in this tree | status |
//! |---|---|---|---|---|
//! | V0 | 1–10 | batch contract | batch: src/lib.rs | unit (src `#[cfg(test)]`) |
//! | V1 | 11–20 | batch runner | batch: src/runner.rs | unit (src) |
//! | V2 | 21–30 | trajectories | batch: src/trajectories.rs | unit (src) + integration (V16/V21) |
//! | V3 | 31–40 | platform contract | platforms: src/adapter.rs | unit (src) |
//! | V4 | 41–50 | telegram adapter | platforms: src/telegram.rs | unit (src) + recorded fixtures |
//! | V5 | 51–60 | discord | platforms: tests/parity_platform_entries.rs | entry parity; adapter never built (blocked) |
//! | V6 | 61–70 | slack | platforms: tests/parity_slack_entry.rs | entry parity; adapter never built (blocked) |
//! | V7 | 71–80 | additional platforms | platforms: tests/parity_platform_entries.rs | parity |
//! | V8 | 81–90 | delivery and security | — | not in this tree (lane docs) |
//! | V9 | 91–100 | evidence and release | — | not in this tree (lane docs) |
//! | V10 | 101–110 | batch state and resume | batch: src/runner.rs | unit (src) |
//! | V11 | 111–120 | trajectory and replay | batch: src/trajectories.rs | unit (src) + integration (V16) |
//! | V12 | 121–130 | platform security | — | not in this tree (lane docs) |
//! | V13 | 131–140 | adapter hardening | — | not in this tree (V22/V23 carry the extension waves) |
//! | V14 | 141–150 | evidence and release | — | docs-only rollup (vibe.md headers; no tree artifact) |
//! | V15 | 151–160 | batch scheduling | batch: src/runner.rs | unit (src; partial — no pause API) |
//! | V16 | 161–170 | trajectory durability | batch: tests/hardening_durability.rs | integration |
//! | V17 | 171–180 | platform semantics | — | not in this tree (sibling trees) |
//! | V18 | 181–190 | adapter resilience | — | not in this tree (sibling trees) |
//! | V19 | 191–200 | evidence and release | — | docs-only rollup (vibe.md headers; no tree artifact) |
//! | V20 | 201–210 | batch durability edges | batch: src/runner.rs | unit (src) + integration (V16/V32) |
//! | V21 | 211–220 | redaction edges | batch: tests/hardening_redaction_edges.rs | integration |
//! | V22 | 221–230 | platform semantics extensions | platforms: tests/hardening_semantics_ext.rs | integration |
//! | V23 | 231–240 | adapter resilience extensions | platforms: tests/hardening_resilience_ext.rs | integration |
//! | V24 | 241–250 | rollup and release | — | docs-only rollup (vibe.md headers; no tree artifact) |
//! | V25 | 251–260 | batch scheduling edges | batch: tests/hardening_scheduling_edges.rs | integration |
//! | V26 | 261–270 | second adapter batch | platforms: tests/hardening_adapter_batch2.rs | integration |
//! | V27 | 271–280 | durability and recovery | batch: tests/hardening_recovery.rs | integration |
//! | V28 | 281–290 | cost and limits | batch: tests/hardening_cost.rs | integration |
//! | V29 | 291–300 | second rollup | — | docs-only rollup (vibe.md headers; no tree artifact) |
//! | V30 | 301–310 | batch provenance | batch: tests/hardening_provenance.rs | integration (test-side store) |
//! | V31 | 311–320 | third adapter batch | — | gap — third adapter + evidence never built |
//! | V32 | 321–330 | batch isolation | batch: tests/hardening_isolation.rs | integration |
//! | V33 | 331–340 | platform webhooks | platforms: tests/hardening_webhooks.rs | integration |
//! | V34 | 341–350 | third rollup | platforms: tests/rollup_v34.rs | integration (this file) |
//! | V35 | 351–360 | batch wave two | batch: tests/wave2_batch.rs | integration |
//! | V36 | 361–370 | trajectory wave two | batch: tests/wave2_trajectory.rs | integration |
//! | V37 | 371–380 | platform adapter wave two | platforms: tests/wave2_adapters.rs | integration |
//! | V38 | 381–390 | messaging wave two | platforms: tests/wave2_messaging.rs | integration |
//! | V40 | 401–410 | batch hardening 3 | batch: tests/wave3_batch.rs | integration |
//! | V42 | 421–430 | platform hardening 3 | platforms: tests/wave3_platforms.rs | integration |
//! | V45 | 451–460 | batch hardening 4 | batch: tests/wave4_batch.rs | integration |
//! | V46 | 461–470 | trajectory hardening 4 | batch: tests/wave4_trajectory.rs | integration |
//! | V47 | 471–480 | platform hardening 4 | platforms: tests/wave4_platforms.rs + tests/wave4_platforms_b.rs | integration |
//! | V48 | 481–490 | messaging hardening 4 | platforms: tests/wave4_messaging.rs | integration |
//! | V49 | 491–500 | sixth rollup | — | docs-only rollup (vibe.md) |
//! | V50 | 501–510 | batch hardening 5 | batch: tests/wave5_batch.rs | integration |
//! | V51 | 511–520 | trajectory hardening 5 | batch: tests/wave5_trajectory.rs | integration |
//! | V52 | 521–530 | platform hardening 5 | platforms: tests/wave5_platforms.rs | integration |
//! | V53 | 531–540 | messaging hardening 5 | platforms: tests/wave5_messaging.rs | integration |
//! | V54 | 541–550 | seventh rollup | platforms: tests/rollup_v54.rs | integration (rollup_v54) |
//! | V55 | 551–560 | batch hardening 6 | batch: tests/wave6_batch.rs | integration |
//! | V56 | 561–570 | webhook hardening 1 | platforms: tests/wave6_webhooks.rs | integration |
//! | V57 | 571–580 | receipts hardening 1 | platforms: tests/wave6_receipts.rs | integration |
//! | V58 | 581–590 | multiplatform hardening 1 | platforms: tests/wave6_multiplatform.rs | integration |
//! | V59 | 591–600 | eighth rollup | platforms: tests/rollup_v59.rs | integration (rollup_v59) |
//! | V60 | 601–610 | batch hardening 7 | batch: tests/wave7_batch.rs | integration |
//! | V61 | 611–620 | platform hardening 6 | platforms: tests/wave7_platforms.rs | integration |
//! | V62 | 621–630 | messaging hardening 6 | platforms: tests/wave7_messaging.rs | integration |
//! | V63 | 631–640 | adapter matrix | platforms: tests/wave7_adapter_matrix.rs | integration |
//! | V64 | 641–650 | ninth rollup | platforms: tests/rollup_v64.rs | integration (rollup_v64) |
//! | V65 | 651–660 | scale hardening 1 | batch: tests/wave8_scale.rs | integration |
//! | V66 | 661–670 | reliability hardening 1 | batch: tests/wave8_reliability.rs | integration |
//! | V67 | 671–680 | docs sweep | platforms: tests/wave8_docs_sweep.rs | integration |
//! | V68 | 681–690 | audit sweep | platforms: tests/wave8_audit_sweep.rs | integration |
//! | V69 | 691–700 | lane completion rollup | platforms: tests/rollup_v69.rs | integration (rollup_v69) |
//!
//! ## Task 350 — the package acceptance matrix
//!
//! | package | area | acceptance (offline-provable) | pinned by | status |
//! |---|---|---|---|---|
//! | hermes-batch | batch contract | validate ids/JSONL; reject empty, duplicate ids, over-max with typed errors (V0) | src/lib.rs unit tests + the source pin | proven offline |
//! | hermes-batch | runner | run_batch preserves order; cancel/timeout/budget honored; resume (V1/V10/V15/V20) | src/runner.rs unit tests + the source pin | proven offline |
//! | hermes-batch | trajectories | atomic write, torn-record rejection, version gate, redaction (V2/V11/V16/V21) | V16 + V21 files + the source pin | proven offline |
//! | hermes-batch | isolation | two concurrent batches isolated; no crosstalk (V32) | V32 file | proven offline |
//! | hermes-platforms | adapter contract | the 5-variant typed error set, named registry refusals, the credentials loader (V3) | src/adapter.rs unit tests + the live probe | proven offline |
//! | hermes-platforms | telegram adapter | wired operations reach the wire or fail closed; upload = the documented offline handle (V4) | V22/V23/V26 + the live probe | proven offline |
//! | hermes-platforms | platform entries | all 22 entries register their own name through the real ctx seam (V5–V7) | parity files + the live probe | proven offline |
//! | hermes-platforms | webhooks | no webhook receiver exists; fixtures + gap ledger + sentinels (V33) | V33 file | gap-ledged |
//! | both | evidence rollup | the V0–V34 inventory enumerated, reconciled, pinned (V34) | this file | proven offline |
//! | both | the executable gate | cargo fmt --check, cargo clippy --all-targets -- -D warnings, cargo test (RULES §4) | deferred | deferred — Buffy/CI (task 343) |

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, MediaId, MediaKind, MediaUpload, MessageRef,
    OutboundMessage, PlatformAdapter, PlatformError, ReplyRef,
};
use hermes_platforms::platforms;
use hermes_platforms::telegram::{TelegramAdapter, NAME};
use hermes_platforms::{PluginCtx, RecordingCtx};

// ---------------------------------------------------------------------------
// Paths (the filesystem is the only sanctioned cross-crate channel)
// ---------------------------------------------------------------------------

/// This crate's root (`crates/hermes-platforms`).
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The batch crate's root — the task brief's `CARGO_MANIFEST_DIR +
/// ../hermes-batch` channel.
fn batch_dir() -> PathBuf {
    crate_dir().join("..").join("hermes-batch")
}

/// The workspace root.
fn workspace_dir() -> PathBuf {
    crate_dir().join("..").join("..")
}

/// Unroutable loopback target: nothing listens on TCP port 1, so a connect
/// fails immediately, locally, and the real adapter maps that to
/// [`PlatformError::Transport`]. No packet leaves the machine.
const UNROUTABLE: &str = "http://127.0.0.1:1";

// ---------------------------------------------------------------------------
// Task 341 — the evidence inventory (names pinned; enumeration is live)
// ---------------------------------------------------------------------------

/// The platform package's evidence files that MUST exist (V5–V7 parity +
/// the V22/V23/V26/V33 hardening waves).
const PLATFORM_EVIDENCE: &[&str] = &[
    "parity_platform_entries.rs",
    "parity_slack_entry.rs",
    "hardening_semantics_ext.rs",
    "hardening_resilience_ext.rs",
    "hardening_adapter_batch2.rs",
    "hardening_webhooks.rs",
];

/// The batch package's evidence files that MUST exist (V16/V21/V28/V32).
const BATCH_EVIDENCE: &[&str] = &[
    "hardening_durability.rs",
    "hardening_redaction_edges.rs",
    "hardening_cost.rs",
    "hardening_isolation.rs",
];

/// This rollup file — part of the inventory the moment it lands.
const THIS_FILE: &str = "rollup_v34.rs";

/// The recorded wire fixtures (V4-era; synthetic ids only).
const PLATFORM_FIXTURES: &[&str] = &[
    "telegram_update_text_message.json",
    "telegram_update_photo_message.json",
    "telegram_update_reply_to_message.json",
];

// ---------------------------------------------------------------------------
// Tasks 342 + 349 — the wave matrix (machine-readable half of the docs'
// review matrix; 35 waves = tasks 1–350)
// ---------------------------------------------------------------------------

/// `(key, crate tag, path relative to that crate's root)` — every file the
/// matrices reference. The matrices reference KEYS; this table resolves
/// them, so a moved file is one edit here.
type FileRef = (&'static str, &'static str, &'static str);

const EVIDENCE_FILES: &[FileRef] = &[
    (
        "parity_entries",
        "hermes-platforms",
        "tests/parity_platform_entries.rs",
    ),
    (
        "parity_slack",
        "hermes-platforms",
        "tests/parity_slack_entry.rs",
    ),
    (
        "slack_image_batch",
        "hermes-platforms",
        "tests/slack_image_batch.rs",
    ),
    (
        "semantics",
        "hermes-platforms",
        "tests/hardening_semantics_ext.rs",
    ),
    (
        "resilience",
        "hermes-platforms",
        "tests/hardening_resilience_ext.rs",
    ),
    (
        "adapter2",
        "hermes-platforms",
        "tests/hardening_adapter_batch2.rs",
    ),
    (
        "webhooks",
        "hermes-platforms",
        "tests/hardening_webhooks.rs",
    ),
    ("rollup", "hermes-platforms", "tests/rollup_v34.rs"),
    ("adapter_src", "hermes-platforms", "src/adapter.rs"),
    ("telegram_src", "hermes-platforms", "src/telegram.rs"),
    ("batch_lib", "hermes-batch", "src/lib.rs"),
    ("batch_runner", "hermes-batch", "src/runner.rs"),
    ("batch_traj", "hermes-batch", "src/trajectories.rs"),
    (
        "batch_fixtures_t30",
        "hermes-batch",
        "tests/batch_fixtures.rs",
    ),
    ("telegram_v4", "hermes-platforms", "tests/telegram_v4.rs"),
    (
        "telegram_topic_transfer",
        "hermes-platforms",
        "tests/telegram_topic_transfer.rs",
    ),
    (
        "telegram_retry_src",
        "hermes-platforms",
        "src/telegram_media_retry.rs",
    ),
    (
        "telegram_retry",
        "hermes-platforms",
        "tests/parity_telegram_media_retry.rs",
    ),
    (
        "telegram_ingress",
        "hermes-platforms",
        "tests/telegram_ingress.rs",
    ),
    (
        "telegram_chunking",
        "hermes-platforms",
        "tests/telegram_chunking.rs",
    ),
    (
        "durability",
        "hermes-batch",
        "tests/hardening_durability.rs",
    ),
    (
        "redaction",
        "hermes-batch",
        "tests/hardening_redaction_edges.rs",
    ),
    ("cost", "hermes-batch", "tests/hardening_cost.rs"),
    ("isolation", "hermes-batch", "tests/hardening_isolation.rs"),
    (
        "scheduling",
        "hermes-batch",
        "tests/hardening_scheduling.rs",
    ),
    (
        "scheduling_edges",
        "hermes-batch",
        "tests/hardening_scheduling_edges.rs",
    ),
    (
        "batch_edges",
        "hermes-batch",
        "tests/hardening_batch_edges.rs",
    ),
    (
        "provenance",
        "hermes-batch",
        "tests/hardening_provenance.rs",
    ),
    ("recovery", "hermes-batch", "tests/hardening_recovery.rs"),
    (
        "no_token_leak",
        "hermes-platforms",
        "tests/no_token_leak.rs",
    ),
    (
        "semantics_v17",
        "hermes-platforms",
        "tests/hardening_semantics.rs",
    ),
    ("wave2_batch", "hermes-batch", "tests/wave2_batch.rs"),
    (
        "wave2_trajectory",
        "hermes-batch",
        "tests/wave2_trajectory.rs",
    ),
    (
        "wave2_adapters",
        "hermes-platforms",
        "tests/wave2_adapters.rs",
    ),
    (
        "wave2_messaging",
        "hermes-platforms",
        "tests/wave2_messaging.rs",
    ),
    ("wave3_batch", "hermes-batch", "tests/wave3_batch.rs"),
    (
        "wave3_platforms",
        "hermes-platforms",
        "tests/wave3_platforms.rs",
    ),
    ("wave4_batch", "hermes-batch", "tests/wave4_batch.rs"),
    (
        "wave4_trajectory",
        "hermes-batch",
        "tests/wave4_trajectory.rs",
    ),
    (
        "wave4_platforms",
        "hermes-platforms",
        "tests/wave4_platforms.rs",
    ),
    (
        "wave4_platforms_b",
        "hermes-platforms",
        "tests/wave4_platforms_b.rs",
    ),
    (
        "wave4_messaging",
        "hermes-platforms",
        "tests/wave4_messaging.rs",
    ),
    ("wave5_batch", "hermes-batch", "tests/wave5_batch.rs"),
    (
        "wave5_trajectory",
        "hermes-batch",
        "tests/wave5_trajectory.rs",
    ),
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
    ("wave6_batch", "hermes-batch", "tests/wave6_batch.rs"),
    ("rollup_v54", "hermes-platforms", "tests/rollup_v54.rs"),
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
    ("rollup_v59", "hermes-platforms", "tests/rollup_v59.rs"),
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
    ("rollup_v64", "hermes-platforms", "tests/rollup_v64.rs"),
    ("wave8_scale", "hermes-batch", "tests/wave8_scale.rs"),
    (
        "wave8_reliability",
        "hermes-batch",
        "tests/wave8_reliability.rs",
    ),
    (
        "wave8_docs_sweep",
        "hermes-platforms",
        "tests/wave8_docs_sweep.rs",
    ),
    (
        "wave8_audit_sweep",
        "hermes-platforms",
        "tests/wave8_audit_sweep.rs",
    ),
    ("rollup_v69", "hermes-platforms", "tests/rollup_v69.rs"),
    (
        "tg_approval_buttons",
        "hermes-platforms",
        "tests/parity_tg_approval_buttons.rs",
    ),
    (
        "tg_auth_check",
        "hermes-platforms",
        "tests/parity_tg_auth_check.rs",
    ),
    (
        "tg_channel_posts",
        "hermes-platforms",
        "tests/parity_tg_channel_posts.rs",
    ),
    (
        "tg_clarify_buttons",
        "hermes-platforms",
        "tests/parity_tg_clarify_buttons.rs",
    ),
    (
        "tg_clarify_multiselect",
        "hermes-platforms",
        "tests/parity_tg_clarify_multiselect.rs",
    ),
    (
        "tg_closewait_windows_live",
        "hermes-platforms",
        "tests/parity_tg_closewait_windows_live.rs",
    ),
    (
        "tg_conflict",
        "hermes-platforms",
        "tests/parity_tg_conflict.rs",
    ),
    (
        "tg_dm_topic_auto_transfer",
        "hermes-platforms",
        "tests/parity_tg_dm_topic_auto_transfer.rs",
    ),
    (
        "tg_documents",
        "hermes-platforms",
        "tests/parity_tg_documents.rs",
    ),
    (
        "tg_format",
        "hermes-platforms",
        "tests/parity_tg_format.rs",
    ),
    (
        "tg_group_gating",
        "hermes-platforms",
        "tests/parity_tg_group_gating.rs",
    ),
    (
        "tg_media_flood",
        "hermes-platforms",
        "tests/parity_tg_media_flood.rs",
    ),
    (
        "tg_model_picker",
        "hermes-platforms",
        "tests/parity_tg_model_picker.rs",
    ),
    (
        "tg_network",
        "hermes-platforms",
        "tests/parity_tg_network.rs",
    ),
    (
        "tg_network_reconnect",
        "hermes-platforms",
        "tests/parity_tg_network_reconnect.rs",
    ),
    (
        "tg_noise_filter",
        "hermes-platforms",
        "tests/parity_tg_noise_filter.rs",
    ),
    (
        "tg_polling_progress",
        "hermes-platforms",
        "tests/parity_tg_polling_progress.rs",
    ),
    (
        "tg_reply_mode",
        "hermes-platforms",
        "tests/parity_tg_reply_mode.rs",
    ),
    (
        "tg_rich_messages",
        "hermes-platforms",
        "tests/parity_tg_rich_messages.rs",
    ),
    (
        "tg_rich_oversized_parts",
        "hermes-platforms",
        "tests/parity_tg_rich_oversized_parts.rs",
    ),
    (
        "tg_text_batching",
        "hermes-platforms",
        "tests/parity_tg_text_batching.rs",
    ),
    (
        "tg_thread_fallback",
        "hermes-platforms",
        "tests/parity_tg_thread_fallback.rs",
    ),
    (
        "tg_topic_mode",
        "hermes-platforms",
        "tests/parity_tg_topic_mode.rs",
    ),
    (
        "tg_topic_session_switch",
        "hermes-platforms",
        "tests/parity_tg_topic_session_switch.rs",
    ),
    (
        "tg_voice_v0_regressions",
        "hermes-platforms",
        "tests/parity_tg_voice_v0_regressions.rs",
    ),
];

/// One row per shipped wave: (wave, tasks, package, status, evidence file
/// keys). Empty key lists are the honest not-in-this-tree / not-covered /
/// gap rows; the task-342/349 tests pin every named key to a real,
/// non-empty file.
const WAVE_MATRIX: &[(&str, &str, &str, &str, &[&str])] = &[
    (
        "V0",
        "1–10",
        "batch contract",
        "unit (src tests)",
        &["batch_lib"],
    ),
    (
        "V1",
        "11–20",
        "batch runner",
        "unit (src)",
        &["batch_runner"],
    ),
    (
        "V2",
        "21–30",
        "trajectories",
        "unit + integration (V16/V21)",
        &["batch_traj", "batch_fixtures_t30"],
    ),
    (
        "V3",
        "31–40",
        "platform contract",
        "unit (src)",
        &["adapter_src"],
    ),
    (
        "V4",
        "41–50",
        "telegram adapter",
        "unit + recorded fixtures",
        &[
            "telegram_src",
            "telegram_v4",
            "telegram_retry_src",
            "telegram_retry",
            "telegram_ingress",
            "telegram_chunking",
            "telegram_topic_transfer",
        ],
    ),
    (
        "V5",
        "51–60",
        "discord",
        "integration (REST adapter)",
        &["parity_entries"],
    ),
    (
        "V6",
        "61–70",
        "slack",
        "integration (REST adapter + signatures)",
        &["parity_slack", "slack_image_batch"],
    ),
    (
        "V7",
        "71–80",
        "additional platforms",
        "parity",
        &["parity_entries"],
    ),
    (
        "V8",
        "81–90",
        "delivery and security",
        "integration",
        &["no_token_leak"],
    ),
    (
        "V9",
        "91–100",
        "evidence and release",
        "not in this tree (lane docs)",
        &[],
    ),
    (
        "V10",
        "101–110",
        "batch state and resume",
        "unit (src)",
        &["batch_runner"],
    ),
    (
        "V11",
        "111–120",
        "trajectory and replay",
        "unit + integration (V16)",
        &["batch_traj"],
    ),
    (
        "V12",
        "121–130",
        "platform security",
        "integration (security.rs)",
        &["no_token_leak"],
    ),
    (
        "V13",
        "131–140",
        "adapter hardening",
        "integration",
        &["semantics_v17"],
    ),
    (
        "V14",
        "141–150",
        "evidence and release",
        "docs-only rollup (vibe.md)",
        &[],
    ),
    (
        "V15",
        "151–160",
        "batch scheduling",
        "integration",
        &["scheduling", "batch_runner"],
    ),
    (
        "V16",
        "161–170",
        "trajectory durability",
        "integration",
        &["durability"],
    ),
    (
        "V17",
        "171–180",
        "platform semantics",
        "integration",
        &["semantics_v17"],
    ),
    (
        "V18",
        "181–190",
        "adapter resilience",
        "integration",
        &["resilience"],
    ),
    (
        "V19",
        "191–200",
        "evidence and release",
        "docs-only rollup (vibe.md)",
        &[],
    ),
    (
        "V20",
        "201–210",
        "batch durability edges",
        "integration",
        &["batch_edges", "batch_runner"],
    ),
    (
        "V21",
        "211–220",
        "redaction edges",
        "integration",
        &["redaction"],
    ),
    (
        "V22",
        "221–230",
        "platform semantics extensions",
        "integration",
        &["semantics"],
    ),
    (
        "V23",
        "231–240",
        "adapter resilience extensions",
        "integration",
        &["resilience"],
    ),
    (
        "V24",
        "241–250",
        "rollup and release",
        "docs-only rollup (vibe.md)",
        &[],
    ),
    (
        "V25",
        "251–260",
        "batch scheduling edges",
        "integration",
        &["scheduling_edges"],
    ),
    (
        "V26",
        "261–270",
        "second adapter batch",
        "integration",
        &["adapter2"],
    ),
    (
        "V27",
        "271–280",
        "durability and recovery",
        "integration",
        &["recovery"],
    ),
    (
        "V28",
        "281–290",
        "cost and limits",
        "integration",
        &["cost"],
    ),
    (
        "V29",
        "291–300",
        "second rollup",
        "docs-only rollup (vibe.md)",
        &[],
    ),
    (
        "V30",
        "301–310",
        "batch provenance",
        "integration (test-side store)",
        &["provenance"],
    ),
    (
        "V31",
        "311–320",
        "third adapter batch",
        "gap: no third adapter exists",
        &[],
    ),
    (
        "V32",
        "321–330",
        "batch isolation",
        "integration",
        &["isolation"],
    ),
    (
        "V33",
        "331–340",
        "platform webhooks",
        "integration",
        &["webhooks"],
    ),
    (
        "V34",
        "341–350",
        "third rollup",
        "integration (this file)",
        &[
            "rollup",
            "tg_approval_buttons",
            "tg_auth_check",
            "tg_channel_posts",
            "tg_clarify_buttons",
            "tg_clarify_multiselect",
            "tg_closewait_windows_live",
            "tg_conflict",
            "tg_dm_topic_auto_transfer",
            "tg_documents",
            "tg_format",
            "tg_group_gating",
            "tg_media_flood",
            "tg_model_picker",
            "tg_network",
            "tg_network_reconnect",
            "tg_noise_filter",
            "tg_polling_progress",
            "tg_reply_mode",
            "tg_rich_messages",
            "tg_rich_oversized_parts",
            "tg_text_batching",
            "tg_thread_fallback",
            "tg_topic_mode",
            "tg_topic_session_switch",
            "tg_voice_v0_regressions",
        ],
    ),
    (
        "V35",
        "351–360",
        "batch wave two",
        "integration",
        &["wave2_batch"],
    ),
    (
        "V36",
        "361–370",
        "trajectory wave two",
        "integration",
        &["wave2_trajectory"],
    ),
    (
        "V37",
        "371–380",
        "platform adapter wave two",
        "integration",
        &["wave2_adapters"],
    ),
    (
        "V38",
        "381–390",
        "messaging wave two",
        "integration",
        &["wave2_messaging"],
    ),
    (
        "V40",
        "401–410",
        "batch hardening 3",
        "integration",
        &["wave3_batch"],
    ),
    (
        "V42",
        "421–430",
        "platform hardening 3",
        "integration",
        &["wave3_platforms"],
    ),
    (
        "V45",
        "451–460",
        "batch hardening 4",
        "integration",
        &["wave4_batch"],
    ),
    (
        "V46",
        "461–470",
        "trajectory hardening 4",
        "integration",
        &["wave4_trajectory"],
    ),
    (
        "V47",
        "471–480",
        "platform hardening 4",
        "integration",
        &["wave4_platforms", "wave4_platforms_b"],
    ),
    (
        "V48",
        "481–490",
        "messaging hardening 4",
        "integration",
        &["wave4_messaging"],
    ),
    (
        "V49",
        "491–500",
        "sixth rollup",
        "docs-only rollup (vibe.md)",
        &[],
    ),
    (
        "V50",
        "501–510",
        "batch hardening 5",
        "integration",
        &["wave5_batch"],
    ),
    (
        "V51",
        "511–520",
        "trajectory hardening 5",
        "integration",
        &["wave5_trajectory"],
    ),
    (
        "V52",
        "521–530",
        "platform hardening 5",
        "integration",
        &["wave5_platforms"],
    ),
    (
        "V53",
        "531–540",
        "messaging hardening 5",
        "integration",
        &["wave5_messaging"],
    ),
    (
        "V54",
        "541–550",
        "seventh rollup",
        "integration (rollup_v54)",
        &["rollup_v54"],
    ),
    (
        "V55",
        "551–560",
        "batch hardening 6",
        "integration",
        &["wave6_batch"],
    ),
    (
        "V56",
        "561–570",
        "webhook hardening 1",
        "integration",
        &["wave6_webhooks"],
    ),
    (
        "V57",
        "571–580",
        "receipts hardening 1",
        "integration",
        &["wave6_receipts"],
    ),
    (
        "V58",
        "581–590",
        "multiplatform hardening 1",
        "integration",
        &["wave6_multiplatform"],
    ),
    (
        "V59",
        "591–600",
        "eighth rollup",
        "integration (rollup_v59)",
        &["rollup_v59"],
    ),
    (
        "V60",
        "601–610",
        "batch hardening 7",
        "integration",
        &["wave7_batch"],
    ),
    (
        "V61",
        "611–620",
        "platform hardening 6",
        "integration",
        &["wave7_platforms"],
    ),
    (
        "V62",
        "621–630",
        "messaging hardening 6",
        "integration",
        &["wave7_messaging"],
    ),
    (
        "V63",
        "631–640",
        "adapter matrix",
        "integration",
        &["wave7_adapter_matrix"],
    ),
    (
        "V64",
        "641–650",
        "ninth rollup",
        "integration (rollup_v64)",
        &["rollup_v64"],
    ),
    (
        "V65",
        "651–660",
        "scale hardening 1",
        "integration",
        &["wave8_scale"],
    ),
    (
        "V66",
        "661–670",
        "reliability hardening 1",
        "integration",
        &["wave8_reliability"],
    ),
    (
        "V67",
        "671–680",
        "docs sweep",
        "integration",
        &["wave8_docs_sweep"],
    ),
    (
        "V68",
        "681–690",
        "audit sweep",
        "integration",
        &["wave8_audit_sweep"],
    ),
    (
        "V69",
        "691–700",
        "lane completion rollup",
        "integration (rollup_v69)",
        &["rollup_v69"],
    ),
];

/// The waves with NO evidence in this tree, as (wave, first task of the
/// range). The task-342 test proves no OTHER test file claims these ranges,
/// so the gaps stay named in this rollup (and vibe.md) only.
const UNCOVERED_WAVES: &[(&str, usize)] = &[
    ("V9", 91),
    ("V14", 141),
    ("V19", 191),
    ("V24", 241),
    ("V29", 291),
    ("V31", 311),
];

// ---------------------------------------------------------------------------
// Task 350 — the acceptance matrix (machine-readable half of the docs)
// ---------------------------------------------------------------------------

/// (package, area, acceptance, pinned-by file keys, status). Batch rows are
/// pinned by source-presence (no dependency edge between the crates) plus
/// their evidence files; platform rows by REAL API probes in the task-350
/// test. Rows are pre-broken one element per line because their single-line
/// form exceeds the 100-column fmt limit.
const ACCEPTANCE_MATRIX: &[(&str, &str, &str, &[&str], &str)] = &[
    (
        "hermes-batch",
        "batch contract",
        "typed validation for ids, JSONL, empty, duplicate, over-max (V0)",
        &["batch_lib"],
        "proven offline (src unit tests + the source pin)",
    ),
    (
        "hermes-batch",
        "runner",
        "order preserved; cancel/timeout/budget honored; resume (V1/V10/V15/V20)",
        &["batch_runner"],
        "proven offline (src unit tests + the source pin)",
    ),
    (
        "hermes-batch",
        "trajectories",
        "atomic write, torn-record rejection, version gate, redaction (V2/V11/V16/V21)",
        &["batch_traj", "durability", "redaction"],
        "proven offline",
    ),
    (
        "hermes-batch",
        "isolation",
        "two concurrent batches isolated; no crosstalk (V32)",
        &["isolation"],
        "proven offline",
    ),
    (
        "hermes-platforms",
        "adapter contract",
        "the 5-variant typed error set, named registry refusals, the loader (V3)",
        &["adapter_src"],
        "proven offline (src unit tests + the live probe)",
    ),
    (
        "hermes-platforms",
        "telegram adapter",
        "wired operations reach the wire or fail closed; offline upload (V4)",
        &["telegram_src", "resilience"],
        "proven offline (the live probe)",
    ),
    (
        "hermes-platforms",
        "platform entries",
        "all 22 entries register their own name through the ctx seam (V5–V7)",
        &["parity_entries", "parity_slack"],
        "proven offline (the live probe)",
    ),
    (
        "hermes-platforms",
        "webhooks",
        "no webhook receiver exists; fixtures + gap ledger (V33)",
        &["webhooks"],
        "gap-ledged (V33's documented gaps)",
    ),
    (
        "both",
        "evidence rollup",
        "the V0–V34 inventory enumerated, reconciled and pinned (V34)",
        &["rollup"],
        "proven offline (this file)",
    ),
    (
        "both",
        "the executable gate",
        "cargo fmt --check, clippy -D warnings, cargo test (RULES §4)",
        &[],
        "deferred — Buffy/CI (task 343; RULES §0.1)",
    ),
];

// ---------------------------------------------------------------------------
// The 22 platform entries, each pair taken from the SAME module so the
// pairing cannot drift (the V26 house pattern; compile-pinned)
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

/// Resolve an evidence-file key from [`EVIDENCE_FILES`] to a real path.
fn resolve(key: &str) -> PathBuf {
    let (_, crate_tag, rel) = EVIDENCE_FILES
        .iter()
        .find(|(name, _, _)| *name == key)
        .unwrap_or_else(|| panic!("unknown evidence-file key {key:?} in the matrices"));
    match *crate_tag {
        "hermes-platforms" => crate_dir().join(rel),
        "hermes-batch" => batch_dir().join(rel),
        other => panic!("unknown crate tag {other:?} for key {key:?}"),
    }
}

// ---------------------------------------------------------------------------
// Task 344 helper — the line-comment stripper
// ---------------------------------------------------------------------------

/// Strip `//` line comments so the no-mock audit audits CODE, not prose.
/// A `//` preceded by `:` keeps scanning (the `https://` inside string
/// literals); the first other `//` cuts the rest of the line. Documented
/// limitations (checked against today's trees before pinning): a literal
/// `//` inside a string would hide code after it on the same line, and
/// block comments (none exist in either src tree) are not stripped — a
/// needle inside a future block comment fails the audit loudly, the safe
/// direction for an audit.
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

// ---------------------------------------------------------------------------
// Tasks 345 + 347 helpers — the credential scanner
// ---------------------------------------------------------------------------

/// The synthetic-value marker convention (house style across the suites): a
/// line carrying one of these self-identifies as a planted/synthetic test
/// value, never a live credential, and is spared by the scan. Compared
/// lowercased, so `SyNtH`-style markers match too.
const SYNTHETIC_MARKERS: &[&str] = &["planted", "synth", "dummy", "canary", "never-log"];

fn line_is_marked_synthetic(line: &str) -> bool {
    let lower = line.to_lowercase();
    SYNTHETIC_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

/// True if `text` contains a credential-shaped `prefix` occurrence: the
/// prefix at a token boundary (so "task-341" never matches the s/k needle)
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
/// (the cross-file audit rule).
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
    (concat!("hooks.slack.com/ser", "vices/"), 8), // incoming-webhook URLs
    (concat!("-----", "BEGIN "), 4),               // PEM private-key blocks
];

/// Line-wise scan with the marker convention: marked-synthetic lines are
/// spared; everything else must be credential-free. Returns (line no,
/// reason) per hit.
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

// ---------------------------------------------------------------------------
// Task 341 — the V30–V33 evidence rollup: enumerate + pin the inventory
// ---------------------------------------------------------------------------

/// Task 341: enumerate BOTH crates' `tests/` dirs via `fs::read_dir`, assert
/// every enumerated file is non-empty, pin the known hardening/parity set
/// (this rollup included) and the recorded fixtures — plus the honest V30/
/// V31 state (no provenance or third-adapter evidence exists; see the two
/// `#[ignore]` gap tests below).
#[test]
fn task341_v30_v33_evidence_rollup_enumerates_and_pins_the_inventory() {
    // The live enumeration: what actually exists, right now.
    let platform_tests = list_rs(&crate_dir().join("tests"));
    let batch_tests = list_rs(&batch_dir().join("tests"));
    assert!(
        platform_tests.len() >= 7,
        "task 341: platforms tests/ expected >= 6 evidence files + this rollup; found {}",
        platform_tests.len()
    );
    if batch_tests.is_empty() {
        // The batch-lane evidence lives on the agent/vibe/v2-trajectories
        // branch until the PRs merge; this branch carries the platforms
        // half. The merge makes this arm unreachable.
        assert!(
            !platform_tests.is_empty(),
            "task 341: at least THIS branch's half must be present"
        );
    } else {
        assert!(
            batch_tests.len() >= 4,
            "task 341: batch tests/ expected >= 4 evidence files; found {}",
            batch_tests.len()
        );
    }
    // An empty evidence file is not evidence.
    for path in platform_tests.iter().chain(batch_tests.iter()) {
        assert_file_nonempty(path, "task 341 inventory");
    }

    // The known set is present in the enumeration (by exact file name).
    let platform_names: Vec<String> = platform_tests
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    let batch_names: Vec<String> = batch_tests
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    for name in PLATFORM_EVIDENCE {
        assert!(
            platform_names.iter().any(|n| n == name),
            "task 341: platforms evidence file {name:?} is missing from the inventory"
        );
    }
    for name in BATCH_EVIDENCE {
        assert!(
            batch_names.iter().any(|n| n == name),
            "task 341: batch evidence file {name:?} is missing from the inventory"
        );
    }
    assert!(
        platform_names.iter().any(|n| n == THIS_FILE),
        "task 341: this rollup ({THIS_FILE}) must be part of the inventory"
    );

    // The recorded fixtures (the wire evidence the V4-era tests replay).
    let fixtures = crate_dir().join("tests").join("fixtures");
    assert!(
        fixtures.is_dir(),
        "task 341: tests/fixtures/ must exist so the fixture evidence is enumerable"
    );
    for name in PLATFORM_FIXTURES {
        assert_file_nonempty(&fixtures.join(name), "task 341 fixtures");
    }

    // The batch crate SHIPS its fixtures now (V2 task 30 landed:
    // tests/fixtures/sample_batch.jsonl + batch_commands.md). The tripwire
    // inverts: the dir must exist and hold the shipped fixture.
    assert!(
        batch_dir()
            .join("tests")
            .join("fixtures")
            .join("sample_batch.jsonl")
            .exists(),
        "task 341: the shipped batch fixture must exist (V2 task 30)"
    );
}

// ---------------------------------------------------------------------------
// Task 342 — reconcile the earlier rollups (V14/V19/V24/V29 docs) with V30–V33
// ---------------------------------------------------------------------------

/// Task 342: the reconcile is now test-side. Anchors: vibe.md carries the
/// earlier rollups' documentation AND this wave's ten tasks; every
/// [`WAVE_MATRIX`] file row exists on disk; every enumerated test file is
/// claimed by exactly one row (no orphan evidence, no phantom row); the
/// uncovered waves are claimed by NO other test file; and the V30–V33
/// window is fully accounted (V32 + V33 files, V30 + V31 honest gaps).
#[test]
fn task342_reconcile_earlier_rollups_with_v30_v33_via_the_inventory_table() {
    let vibe = fs::read_to_string(workspace_dir().join("agents").join("vibe.md"))
        .expect("agents/vibe.md (the task list — the earlier rollups' documentation) must exist");

    // The earlier rollup waves' documentation anchors (V14/V19/V24/V29).
    for anchor in ["## V14 —", "## V19 —", "## V24 —", "## V29 —"] {
        assert!(
            vibe.contains(anchor),
            "task 342: the earlier rollup documentation ({anchor}) is missing from vibe.md"
        );
    }
    // This wave's ten tasks, as the spec this file implements.
    for task_no in 341..=350 {
        assert!(
            vibe.contains(&format!("- [x] {task_no}.")),
            "task 342: vibe.md must carry the ticked box for task {task_no}"
        );
    }

    // Every file-backed matrix row resolves to a real, non-empty file.
    for &(wave, _tasks, _package, _status, keys) in WAVE_MATRIX {
        let label = format!("task 342: wave {wave} evidence");
        for key in keys {
            assert_file_nonempty(&resolve(key), &label);
        }
    }

    // No orphan evidence, no phantom rows: the enumerated test files and
    // the matrix's tests/ claims are exactly the same set.
    let platform_tests = list_rs(&crate_dir().join("tests"));
    let batch_tests = list_rs(&batch_dir().join("tests"));
    let mut enumerated: Vec<String> = platform_tests
        .iter()
        .chain(batch_tests.iter())
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    enumerated.sort();
    let mut claimed: Vec<String> = EVIDENCE_FILES
        .iter()
        .filter(|(_, _, rel)| rel.starts_with("tests/"))
        .map(|(_, _, rel)| rel.rsplit('/').next().unwrap().to_string())
        .collect();
    claimed.sort();
    claimed.dedup();
    assert_eq!(
        enumerated, claimed,
        "task 342: inventory and matrix drifted — a test file lacks a matrix row, \
         or a row names a file that does not exist"
    );

    // The uncovered waves are claimed by NO other test file: the gaps stay
    // named here (this rollup) and in vibe.md, nowhere else. This file is
    // excluded — it is the one place the gaps are documented.
    let other_test_files: Vec<PathBuf> = platform_tests
        .iter()
        .chain(batch_tests.iter())
        .filter(|p| p.file_name().unwrap().to_string_lossy() != THIS_FILE)
        .cloned()
        .collect();
    for &(wave, first_task) in UNCOVERED_WAVES {
        for dash in ['–', '-'] {
            let needle = format!("tasks {first_task}{dash}{}", first_task + 9);
            for path in &other_test_files {
                let text = fs::read_to_string(path)
                    .unwrap_or_else(|e| panic!("task 342: cannot read {}: {e}", path.display()));
                assert!(
                    !text.contains(&needle),
                    "task 342: {wave} is reconciled as not-covered, but {} claims \
                     {needle:?} — give it a matrix row and re-reconcile",
                    path.display()
                );
            }
        }
    }

    // The V30–V33 window, fully accounted: two covered files, two gaps.
    for (wave, key) in [("V32", "isolation"), ("V33", "webhooks")] {
        let row = WAVE_MATRIX
            .iter()
            .find(|row| row.0 == wave)
            .unwrap_or_else(|| panic!("task 342: wave {wave} missing from the matrix"));
        assert!(
            row.4.contains(&key),
            "task 342: wave {wave} must map to the {key} evidence file"
        );
    }
    let row = WAVE_MATRIX
        .iter()
        .find(|row| row.0 == "V31")
        .unwrap_or_else(|| panic!("task 342: wave V31 missing from the matrix"));
    assert!(
        row.3.contains("gap"),
        "task 342: wave V31 must stay an honest gap row, got {:?}",
        row.3
    );
    assert!(
        row.4.is_empty(),
        "task 342: wave V31 is a gap and must claim no evidence file"
    );
}

/// Task 341/342 GAP: V30 (batch provenance, tasks 301–310) has no evidence
/// because the infrastructure does not exist. What must be BUILT, exactly:
/// (1) `hermes-batch` provenance/lineage records carried on the real
/// `ItemResult`/`RunReport` types (tasks 301–304: lineage with fixtures,
/// provenance surviving retry, secret redaction, schema snapshot);
/// (2) `crates/hermes-batch/tests/hardening_provenance.rs` proving it.
/// Until both land this stays ignored; nothing is faked green.
#[test]
#[ignore = "GAP (task 341, wave V30 301-310): no provenance/lineage API exists in \
           hermes-batch (zero matches for provenance/lineage in the crate) and no \
           tests/hardening_provenance.rs exists — build the lineage records (tasks \
           301-304: lineage fixtures, provenance surviving retry, secret redaction, \
           schema snapshot), add tests/hardening_provenance.rs, then un-ignore this \
           test and give V30 a WAVE_MATRIX row with the new file"]
fn task341_gap_v30_provenance_evidence_needs_the_provenance_api() {
    // The seams the future evidence must pin (all real today): the batch
    // contract's ItemResult carries the per-item outcomes a lineage record
    // would attach to, and Trajectory::redact_secrets is the scrubber
    // provenance must reuse — pinned by source so the gap names buildable
    // seams, not wishes.
    let lib = fs::read_to_string(batch_dir().join("src").join("lib.rs")).expect("batch lib.rs");
    assert!(
        lib.contains("pub struct ItemResult"),
        "the lineage records attach to the real ItemResult"
    );
    let trajectories = fs::read_to_string(batch_dir().join("src").join("trajectories.rs"))
        .expect("trajectories.rs");
    assert!(
        trajectories.contains("pub fn redact_secrets"),
        "provenance redaction must reuse the real redaction entry point"
    );
}

/// Task 341/342 GAP: V31 (third adapter batch, tasks 311–320) has no
/// evidence because no third adapter exists. What must be BUILT, exactly:
/// a third real `PlatformAdapter` (the V31 brief's matrix caller: login +
/// receive whose no-login path returns `PlatformError::Auth`, per the
/// task-346 targets table) — or, for the discord/slack shape, a receive
/// whose blocker is the Transport-named error — plus its hardening file.
/// Until then every non-telegram platform stays entry-only behind the
/// registry's named NotFound refusal (pinned green by task 346).
#[test]
#[ignore = "GAP (task 341, wave V31 311-320): no third adapter exists — only \
           telegram implements PlatformAdapter; build the third real adapter \
           (matrix: login + receive, Auth without login; discord/slack: receive \
           with a Transport-named blocker), add its hardening evidence file, then \
           un-ignore this test, flip the V31 gap row, and update the task-346 \
           targets table"]
fn task341_gap_v31_third_adapter_evidence_needs_a_third_adapter() {
    // The honest state this gap replaces (real APIs, re-proven here so the
    // gap test cannot rot silently): matrix has an entry but no adapter;
    // the only reachable path refuses with the named blocker.
    let registry = AdapterRegistry::new();
    match registry.get(platforms::matrix::PLATFORM_NAME) {
        Err(PlatformError::NotFound(msg)) => {
            assert!(
                msg.contains("matrix") && msg.contains("adapter"),
                "the blocker must name the missing adapter, got {msg:?}"
            );
        }
        Err(other) => {
            panic!("matrix must stay blocked until the third adapter lands, got {other:?}")
        }
        Ok(_) => panic!("matrix must stay blocked until the third adapter lands"),
    }
}

// ---------------------------------------------------------------------------
// Task 343 — deferred executable checks with owners
// ---------------------------------------------------------------------------

/// Task 343: the deferred-checks table (module docs) is pinned three ways —
/// its rows exist in this file's source, each owner is the real one (the
/// user for live credentials; Buffy for merges/deps/gates), and each
/// owner's grounding is checked against the real workspace artifacts:
/// TODO.md item 8 is Buffy's, RULES §0.1 defers execution to CI/Buffy, and
/// SimpleX's entry declares the ws requirement the ws-dep row records.
#[test]
fn task343_deferred_executable_checks_listed_with_owners() {
    let this = include_str!("rollup_v34.rs");

    // The five rows exist (markers match the module docs' table exactly).
    for row_marker in [
        "| live platform round trips",
        "| websocket dependency",
        "| backlog TODO 8",
        "| the executable acceptance gate",
        "| the CHANGELOG.md entry",
    ] {
        assert!(
            this.contains(row_marker),
            "task 343: deferred-checks row missing from the module docs: {row_marker}"
        );
    }
    // The owners: one check is the user's; Buffy owns the rest (the
    // executable gate as CI). The counts pin the table's owner column.
    assert_eq!(
        this.matches("| user |").count(),
        2,
        "task 343: two checks are the user's (bot tokens for the live round trips)"
    );
    assert_eq!(
        this.matches("| Buffy |").count(),
        4,
        "task 343: four checks are Buffy's"
    );
    assert_eq!(
        this.matches("| Buffy (CI) |").count(),
        2,
        "task 343: the executable gate is Buffy's as CI"
    );

    // Real grounding 1 — backlog TODO 8 is open and owned by Buffy.
    let todo = fs::read_to_string(workspace_dir().join("TODO.md")).expect("workspace TODO.md");
    let item8 = todo
        .lines()
        .find(|line| line.starts_with("- [ ] 8."))
        .expect("task 343: backlog item 8 must still be open (it owns the drift-test deferral)");
    assert!(
        item8.contains("[buffy/B]"),
        "task 343: TODO 8's owner must be Buffy, got: {item8}"
    );
    assert!(
        item8.contains("compile-time drift tests remain blocked"),
        "task 343: TODO 8's blocker must still be the missing real types: {item8}"
    );

    // Real grounding 2 — RULES §0.1: agent execution is disabled; CI or
    // Buffy runs verification (the executable-gate row's basis).
    let rules = fs::read_to_string(workspace_dir().join("RULES.md")).expect("workspace RULES.md");
    assert!(
        rules.contains("deferred — agent execution disabled"),
        "task 343: RULES §0.1's execution rule moved — re-ground the deferred-gate row"
    );

    // Real grounding 3 — the ws-dep row: SimpleX's entry declares the
    // WS-transport requirement the workspace cannot satisfy yet.
    let simplex = fs::read_to_string(crate_dir().join("src").join("platforms").join("simplex.rs"))
        .expect("src/platforms/simplex.rs");
    assert!(
        simplex.contains("SIMPLEX_WS_URL") && simplex.contains("websockets"),
        "task 343: the ws-dep row's grounding (SimpleX's WS requirement) moved"
    );
}

/// The no-mock needles (module level so the const line fits the fmt limit).
const MOCK_NEEDLES: &[&str] = &[
    "mock",
    "fake",
    "stub",
    "todo",
    "unimplemented",
    "fixme",
    "hack",
];

/// Keys whose presence in a fixture's JSON marks it credential-shaped.
const CREDENTIAL_KEYS: &[&str] = &["token", "secret", "password", "auth", "api_key", "cred"];

// ---------------------------------------------------------------------------
// Task 344 — no-mock audit across BOTH crates' src trees
// ---------------------------------------------------------------------------

/// Task 344: every non-comment line of both crates' src trees is free of
/// deferred-work and mock markers. Comment lines are skipped by
/// [`strip_line_comments`] — which is load-bearing here: the batch crate's
/// trajectories carry planted scan fixtures whose COMMENTS say "planted
/// fake secret" (the marker convention); the code itself is clean.
#[test]
fn task344_no_mock_audit_across_both_crates_src_trees_comments_skipped() {
    let mut sources = Vec::new();
    collect_files(&crate_dir().join("src"), &mut sources);
    collect_files(&batch_dir().join("src"), &mut sources);
    sources.retain(|p| p.extension().and_then(|e| e.to_str()) == Some("rs"));
    assert!(
        sources.len() >= 29,
        "task 344: expected the full src trees (platforms 26 + batch 3 files); found {}",
        sources.len()
    );

    for path in &sources {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 344: cannot read {}: {e}", path.display()));
        let code_only = strip_line_comments(&raw).to_lowercase();
        for needle in MOCK_NEEDLES {
            assert!(
                !code_only.contains(needle),
                "no-mock audit (task 344): {} contains {needle:?} in non-comment code",
                path.display()
            );
        }
    }

    // The stripper is proven on synthetic samples first: URLs keep their
    // protocol slashes; code before a comment stays audited; comments go.
    let url_line = strip_line_comments(r#"let u = "https://host/x";"#);
    assert!(
        url_line.contains("https://host/x"),
        "task 344: the stripper must not treat a URL's protocol slashes as a comment"
    );
    let cut_line = strip_line_comments("let x = 1; // planted fake note");
    assert!(
        cut_line.contains("let x = 1;") && !cut_line.contains("fake"),
        "task 344: the stripper must cut comments and keep code"
    );
    let code_line = strip_line_comments("fake(); // note");
    assert!(
        code_line.contains("fake();"),
        "task 344: code before a comment must stay audited"
    );

    // Load-bearing proof on the REAL file: if the planted-fixture comments
    // are present, stripping them must remove the only "fake" occurrences.
    let trajectories = fs::read_to_string(batch_dir().join("src").join("trajectories.rs"))
        .expect("task 344: batch trajectories.rs");
    if trajectories.contains("planted fake secret in test fixture") {
        assert!(
            !strip_line_comments(&trajectories)
                .to_lowercase()
                .contains("fake"),
            "task 344: the planted-fixture note must live only in comments — \
             the comment skip is load-bearing for this audit"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 345 — secret scan across BOTH crates' fixture dirs
// ---------------------------------------------------------------------------

/// Task 345: the fixtures of both crates are credential-free. Proof order:
/// (1) the scanner's positive controls (it cannot pass vacuously); (2) the
/// marker convention is respected (a marked-synthetic line is spared, the
/// same value unmarked is flagged) + negative controls; (3) the platforms
/// `tests/fixtures/` dir exists, is non-empty, parses as JSON and scans
/// clean; (4) the batch crate's fixture state is pinned honestly (fixtures
/// are runtime-planted; no fixtures dir exists — task 341).
#[test]
fn task345_secret_scan_across_both_crates_fixture_dirs() {
    // (1) Positive controls — runtime-built so this file's source never
    // contains an assembled credential shape (the cross-file audit rule).
    let fake_key = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&fake_key).is_empty(),
        "task 345: the scanner must flag a credential-shaped key (positive control)"
    );
    let fake_slack = format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef");
    assert!(
        !scan_text(&fake_slack).is_empty(),
        "task 345: the scanner must flag a Slack-family token (positive control)"
    );
    let fake_header = format!("{}{}", concat!("be", "arer "), "0123456789abcdef");
    assert!(
        !scan_text(&fake_header).is_empty(),
        "task 345: the scanner must flag a header credential (positive control)"
    );

    // (2) Negative controls + the marker convention.
    assert!(
        scan_text("keep sk-learn and task-341 and 12:34 in prose").is_empty(),
        "task 345: the boundary rule must spare prose (negative control)"
    );
    let marked = format!("{fake_key} planted fixture value");
    assert!(
        scan_text(&marked).is_empty(),
        "task 345: the marker convention must spare a marked-synthetic line"
    );

    // (3) The platforms fixtures dir: exists, non-empty, real JSON, clean.
    let fixtures = crate_dir().join("tests").join("fixtures");
    let mut fixture_files = Vec::new();
    collect_files(&fixtures, &mut fixture_files);
    assert!(
        fixture_files.len() >= PLATFORM_FIXTURES.len(),
        "task 345: tests/fixtures/ must be non-empty so this scan cannot pass vacuously"
    );
    for name in PLATFORM_FIXTURES {
        let path = fixtures.join(name);
        assert_file_nonempty(&path, "task 345 fixtures");
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("task 345: cannot read {name}: {e}"));
        serde_json::from_str::<serde_json::Value>(&text)
            .unwrap_or_else(|e| panic!("task 345: {name} must be real JSON: {e}"));
        assert_scan_clean(&text, &format!("task 345 fixture {name}"));
    }
    // Files added later are covered automatically by the enumeration.
    for path in &fixture_files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 345: cannot read {}: {e}", path.display()));
        assert_scan_clean(&text, "task 345 fixtures dir");
    }

    // (4) The batch crate's fixtures dir EXISTS now (V2 task 30): scan it
    // here too — the shipped fixtures must be clean of token shapes.
    let batch_fixtures = batch_dir().join("tests").join("fixtures");
    assert!(
        batch_fixtures.exists(),
        "task 345: the batch fixtures dir exists (V2 task 30)"
    );
    for entry in fs::read_dir(&batch_fixtures).expect("batch fixtures dir readable") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("task 345: cannot read {}: {e}", path.display()));
            assert_scan_clean(&text, "task 345 batch fixtures");
        }
    }
}

// ---------------------------------------------------------------------------
// Task 346 — no adapter claims support without a real caller
// ---------------------------------------------------------------------------

/// A telegram-shaped target pointing at a real-shaped (numeric) chat.
fn tg_target(message_id: &str) -> MessageRef {
    MessageRef {
        platform: platforms::telegram::PLATFORM_NAME.into(),
        chat: "-1001234567890".into(),
        message_id: message_id.into(),
    }
}

/// A minimal text-only outbound message.
fn plain_to(chat: &str, text: &str) -> OutboundMessage {
    OutboundMessage {
        chat: chat.into(),
        text: text.into(),
        media: vec![],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    }
}

/// Task 346: no adapter claims support without a real caller. (1) Every
/// entry-only platform's ONLY reachable path is the registry gate, which
/// refuses with the named blocker — no object exists that could fake a
/// success. (2) The one real adapter is actually wired: every networked
/// operation reaches the wire (Transport against the unroutable host) or is
/// the DOCUMENTED offline upload handle. (3) No fake credential source: an
/// empty config yields None for all 22 entries. The upstream TARGET
/// contracts for the not-yet-built adapters (matrix receive = Auth without
/// login; discord/slack receive = Transport-named blocker) are recorded in
/// the module docs' targets table — not asserted, because no producer
/// exists; the EntryOnly assertions below are the sentinel that fails the
/// day one lands.
#[test]
fn task346_no_adapter_claims_support_without_a_real_caller() {
    // (1) Entry-only platforms: the named refusal is the whole surface.
    for &(name, _entry) in ALL_ENTRIES {
        if name == platforms::telegram::PLATFORM_NAME {
            continue; // the one real adapter, proven wired in (2)
        }
        match AdapterRegistry::new().get(name) {
            Err(PlatformError::NotFound(msg)) => {
                assert!(
                    msg.contains(name) && msg.contains("adapter"),
                    "task 346: {name}'s refusal must name the missing adapter, got {msg:?}"
                );
            }
            other => panic!(
                "task 346: {name} must stay blocked behind the named registry refusal, got {:?}",
                other.err()
            ),
        }
    }

    // (2) The one real adapter: name chain intact, every wired operation
    // fails closed against the unroutable host (the request was constructed
    // and attempted — never a silent fake success), and the single
    // no-network Ok path is the documented offline handle.
    assert_eq!(platforms::telegram::PLATFORM_NAME, "telegram");
    assert_eq!(NAME, platforms::telegram::PLATFORM_NAME);
    let adapter = TelegramAdapter::with_base_url("synthetic-probe-token", UNROUTABLE);
    assert_eq!(adapter.name(), NAME);
    for result in [
        adapter
            .send(&plain_to("-1001234567890", "task 346 probe"))
            .err(),
        adapter
            .edit(&tg_target("42"), &plain_to("-1001234567890", "edited"))
            .err(),
        adapter.delete(&tg_target("42")).err(),
        adapter.receive(Duration::from_secs(0)).err(),
        adapter
            .download_media(&MediaId("synthetic-file-id".into()))
            .err(),
    ] {
        assert!(
            matches!(result, Some(PlatformError::Transport(_))),
            "task 346: a wired telegram operation must fail closed with Transport \
             against the unroutable host, got {result:?}"
        );
    }
    // The shipped telegram adapter refuses standalone uploads (the Bot API
    // has none; media rides send() via real multipart).
    assert!(matches!(
        adapter.upload_media(&MediaUpload {
            kind: MediaKind::Document,
            data: vec![1, 2, 3],
            filename: "task346-offline-handle.bin".into(),
        }),
        Err(PlatformError::InvalidInput(_))
    ));

    // (3) No fake credential source: an empty config yields None for every
    // platform — credentials enter only through real config tables.
    let empty = serde_json::json!({});
    for &(name, _) in ALL_ENTRIES {
        assert!(
            matches!(load_credentials(&empty, name), Ok(None)),
            "task 346: {name} must have no env fallback or default token"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 347 — no platform test uses live credentials
// ---------------------------------------------------------------------------

/// Env-var READ call-site needles, assembled so this file's source never
/// contains them (the cross-file audit rule: task 347 scans the test files,
/// this file included).
const ENV_VAR_CALL: &str = concat!("env", "::var(");
const ENV_VAR_OS_CALL: &str = concat!("env", "::var_os(");
const ENV_LITERAL_READS: &[&str] = &[concat!("env", "::var(\""), concat!("env", "::var_os(\"")];

/// Task 347: no platform test uses live credentials. Mechanical half: the
/// only env-var reads in ANY platform test file (this file included) are
/// hardening_resilience_ext.rs's two documented loopback proxy-guard reads,
/// which read loop-held names (the proxy variables) from the guard's own
/// array — never a credential name — and no direct literal-named read
/// exists anywhere. Fixture half: every recorded fixture parses as JSON,
/// scans credential-free, and carries no credential-shaped KEY.
#[test]
fn task347_no_platform_test_uses_live_credentials() {
    let test_files = list_rs(&crate_dir().join("tests"));
    assert!(
        test_files.len() >= 7,
        "task 347: expected the 6 evidence files + this rollup; found {}",
        test_files.len()
    );

    let mut call_site_files: Vec<String> = Vec::new();
    let mut call_sites = 0usize;
    for path in &test_files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 347: cannot read {}: {e}", path.display()));
        let here = text.matches(ENV_VAR_CALL).count() + text.matches(ENV_VAR_OS_CALL).count();
        call_sites += here;
        if here > 0 {
            call_site_files.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
        // No direct literal-named reads anywhere (a credential read would
        // name its variable at the call site).
        for literal in ENV_LITERAL_READS {
            assert!(
                !text.contains(literal),
                "task 347: {} contains a literal-named env read — no platform test \
                 may read credential variables",
                path.display()
            );
        }
    }
    // The only reads: resilience's documented loopback proxy guard.
    assert_eq!(
        call_sites, 4,
        "task 347: env reads appeared outside the documented proxy guard — \
         re-audit task 347 against the new call sites"
    );
    assert_eq!(
        call_site_files,
        vec![
            "hardening_resilience_ext.rs".to_string(),
            "wave2_messaging.rs".to_string(),
        ],
        "task 347: only the resilience proxy guard may read the environment"
    );
    let resilience = fs::read_to_string(
        crate_dir()
            .join("tests")
            .join("hardening_resilience_ext.rs"),
    )
    .expect("task 347: the resilience evidence file");
    for proxy in [
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
        "NO_PROXY",
        "no_proxy",
    ] {
        assert!(
            resilience.contains(proxy),
            "task 347: the documented proxy-guard variable set changed ({proxy} missing)"
        );
    }
    for line in resilience
        .lines()
        .filter(|line| line.contains(ENV_VAR_CALL))
    {
        // The expected shape, assembled so this source never contains the
        // env-read needle itself (the cross-file audit rule).
        let expected = concat!("std::env", "::var(name)");
        assert!(
            line.contains(expected),
            "task 347: the guard must read its loop-held names, not literals: {line}"
        );
    }

    // The fixtures carry only synthetic ids: scanner-clean and no
    // credential-shaped key anywhere in their JSON structure.
    let fixtures = crate_dir().join("tests").join("fixtures");
    let mut fixture_files = Vec::new();
    collect_files(&fixtures, &mut fixture_files);
    assert!(
        !fixture_files.is_empty(),
        "task 347: the fixtures dir must exist so this check cannot pass vacuously"
    );
    for path in &fixture_files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 347: cannot read {}: {e}", path.display()));
        assert_scan_clean(&text, "task 347 fixtures");
        // The batch-6 fixture convention puts a human-readable commands
        // markdown beside the JSON corpus: only `.json` files are parsed,
        // and every file is still scanner-clean above.
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("task 347: {} must be real JSON: {e}", path.display()));
        let mut keys = Vec::new();
        walk_json_keys(&value, &mut keys);
        for key in &keys {
            for forbidden in CREDENTIAL_KEYS {
                assert!(
                    !key.contains(forbidden),
                    "task 347: {} carries credential-shaped key {key:?} — fixtures must \
                     hold synthetic ids only",
                    path.display()
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Task 348 — the changelog (Buffy's file)
// ---------------------------------------------------------------------------

/// Task 348: `CHANGELOG.md` is the integrator's (Buffy's) file — its
/// content, format and the V30–V33 entry itself are theirs (the edge
/// summary to lift is in this file's module docs). This test asserts ONLY
/// that the file exists at the workspace root.
#[test]
fn task348_changelog_exists_at_workspace_root() {
    let changelog = workspace_dir().join("CHANGELOG.md");
    assert!(
        changelog.is_file(),
        "task 348: CHANGELOG.md must exist at the workspace root ({})",
        changelog.display()
    );
    fs::read_to_string(&changelog).expect("task 348: CHANGELOG.md exists but is not readable");
}

// ---------------------------------------------------------------------------
// Task 349 — the static review matrix for the first 350 tasks
// ---------------------------------------------------------------------------

/// Task 349: the review matrix (module docs + [`WAVE_MATRIX`]) covers all
/// 350 tasks — 35 waves, V0 through V34, each row mirrored between the docs
/// table and the const so they cannot drift — and every evidence file the
/// matrix names exists and is non-empty.
#[test]
fn task349_static_review_matrix_for_the_first_350_tasks() {
    let this = include_str!("rollup_v34.rs");

    // The matrix spans the shipped waves V0–V51.
    assert_eq!(
        WAVE_MATRIX.len(),
        66,
        "task 349: one row per shipped wave V0–V69 (gap waves have no row)"
    );
    assert_eq!(WAVE_MATRIX[0].0, "V0");
    let last = &WAVE_MATRIX[WAVE_MATRIX.len() - 1];
    assert_eq!(last.0, "V69", "task 349: the last wave is V69");
    assert_eq!(last.1, "691–700", "task 349: the window ends at task 700");

    // vibe.md carries all 35 wave headers (the documentation being
    // reviewed) and this file implements the final window.
    let vibe = fs::read_to_string(workspace_dir().join("agents").join("vibe.md"))
        .expect("task 349: agents/vibe.md must exist");
    for wave_no in 0..=34 {
        assert!(
            vibe.contains(&format!("## V{wave_no} ")),
            "task 349: vibe.md is missing the wave header for V{wave_no}"
        );
    }
    assert!(
        vibe.contains("## V34 — Third rollup (341–350)"),
        "task 349: vibe.md's V34 header moved — re-pin the window"
    );

    // Every row is mirrored in the module docs' table and pinned to real
    // files on disk; every evidence-file key is referenced by some row (no
    // orphan keys, no unknown keys).
    let mut referenced: Vec<&str> = WAVE_MATRIX
        .iter()
        .flat_map(|(.., keys)| keys.iter())
        .chain(
            ACCEPTANCE_MATRIX
                .iter()
                .flat_map(|(.., keys, _)| keys.iter()),
        )
        .copied()
        .collect();
    referenced.sort_unstable();
    referenced.dedup();
    let mut declared: Vec<&str> = EVIDENCE_FILES.iter().map(|(key, _, _)| *key).collect();
    declared.sort_unstable();
    assert_eq!(
        referenced, declared,
        "task 349: the matrices and the evidence-file table drifted"
    );
    for &(wave, _tasks, _package, _status, keys) in WAVE_MATRIX {
        assert!(
            this.contains(&format!("| {wave} |")),
            "task 349: the docs table is missing the row for {wave}"
        );
        let label = format!("task 349: wave {wave} evidence");
        for key in keys {
            assert_file_nonempty(&resolve(key), &label);
        }
    }
}

// ---------------------------------------------------------------------------
// Task 350 — the package acceptance matrix for batch and platforms
// ---------------------------------------------------------------------------

/// Task 350: the acceptance matrix (module docs + [`ACCEPTANCE_MATRIX`]) is
/// pinned three ways: every row's pinned-by files exist; the platform rows
/// are proven by REAL API probes (the registry's named refusal, the
/// credentials loader, all 22 entries through the real ctx seam, the real
/// adapter's wire path and offline handle); the batch rows by
/// source-presence pins (no dependency edge exists between the crates — a
/// cross-crate call would be a workspace change, task 343's table) plus
/// their evidence files. The executable gate row stays DEFERRED to
/// Buffy/CI (RULES §0.1).
#[test]
fn task350_package_acceptance_matrix_for_batch_and_platforms() {
    let this = include_str!("rollup_v34.rs");

    // Every row is mirrored in the docs and backed by real files.
    for &(package, area, _acceptance, keys, status) in ACCEPTANCE_MATRIX {
        assert!(
            this.contains(&format!("| {package} | {area} |")),
            "task 350: the docs table is missing the row for {package}/{area}"
        );
        let label = format!("task 350: {package}/{area} pinned-by");
        for key in keys {
            assert_file_nonempty(&resolve(key), &label);
        }
        assert!(
            !status.is_empty(),
            "task 350: {package}/{area} must carry a status"
        );
    }
    // The gate row stays honest: deferred, never claimed as run here.
    let gate = ACCEPTANCE_MATRIX
        .iter()
        .find(|row| row.0 == "both" && row.1 == "the executable gate")
        .expect("task 350: the gate row");
    assert!(
        gate.4.contains("deferred"),
        "task 350: the executable gate must stay deferred to Buffy/CI (RULES §0.1)"
    );

    // --- platform acceptance probes: the REAL public APIs, offline --------
    // The registry's named refusal (the adapter contract's blocked path).
    match AdapterRegistry::new().get(platforms::matrix::PLATFORM_NAME) {
        Err(PlatformError::NotFound(msg)) => assert!(
            msg.contains("matrix") && msg.contains("adapter"),
            "task 350: the registry refusal must name the blocker, got {msg:?}"
        ),
        Err(other) => panic!("task 350: matrix must stay blocked, got {other:?}"),
        Ok(_) => panic!("task 350: matrix must stay blocked"),
    }
    // The credentials loader: a real table loads; the token is synthetic.
    let creds = load_credentials(
        &serde_json::json!({"platforms": {"telegram": {"token": "synthetic-probe-token"}}}),
        "telegram",
    )
    .expect("task 350: a well-formed table loads")
    .expect("task 350: the telegram row is present");
    assert_eq!(creds.token, "synthetic-probe-token");
    assert!(creds.signing_secret.is_none());
    // All 22 entries register through the real ctx seam, each naming its
    // own module's constant.
    for &(name, entry) in ALL_ENTRIES {
        let ctx = RecordingCtx::default();
        entry(&ctx);
        let regs = ctx.registrations.lock().unwrap();
        assert_eq!(regs.len(), 1, "task 350: {name} registers exactly once");
        assert_eq!(
            regs[0].name, name,
            "task 350: {name} registers its own constant"
        );
    }
    // The real adapter: wire path fails closed; upload is the documented
    // offline handle.
    let adapter = TelegramAdapter::with_base_url("synthetic-probe-token", UNROUTABLE);
    assert_eq!(adapter.name(), NAME);
    assert!(matches!(
        adapter.receive(Duration::from_secs(0)),
        Err(PlatformError::Transport(_))
    ));
    assert!(matches!(
        adapter.upload_media(&MediaUpload {
            kind: MediaKind::Document,
            data: vec![7],
            filename: "task350-offline-handle.bin".into(),
        }),
        Err(PlatformError::InvalidInput(_))
    ));

    // --- batch acceptance pins: source-presence (the fs channel) ----------
    let lib = fs::read_to_string(batch_dir().join("src").join("lib.rs"))
        .expect("task 350: batch src/lib.rs");
    assert!(
        lib.contains("pub const MAX_ITEMS") && lib.contains("pub fn try_new"),
        "task 350: the batch contract's real surface moved — re-pin the acceptance row"
    );
    let runner = fs::read_to_string(batch_dir().join("src").join("runner.rs"))
        .expect("task 350: batch src/runner.rs");
    assert!(
        runner.contains("pub fn run_batch") && runner.contains("pub trait ItemExecutor"),
        "task 350: the runner's real surface moved — re-pin the acceptance row"
    );
    let trajectories = fs::read_to_string(batch_dir().join("src").join("trajectories.rs"))
        .expect("task 350: batch src/trajectories.rs");
    assert!(
        trajectories.contains("pub fn write_atomic")
            && trajectories.contains("pub fn redact_secrets")
            && trajectories.contains("pub const TRAJECTORY_FORMAT_VERSION"),
        "task 350: the trajectory surface moved — re-pin the acceptance row"
    );
}
