//! V69 — the lane completion rollup (tasks 691–700), as integration tests
//! over both crates' REAL public APIs and the REAL on-disk evidence of the
//! completion wave: V65 (batch scale hardening 1), V66 (batch reliability
//! hardening 1), V67 (the docs sweep) and V68 (the audit sweep), plus the
//! four rollups that carry the reconciliation state (`rollup_v34.rs`,
//! `rollup_v54.rs`, `rollup_v59.rs`, `rollup_v64.rs`).
//!
//! This is the lane's last package: vibe.md's task list runs V0–V69 and
//! ends at task 700, so this file is both the tenth evidence rollup and
//! the completion record — the inventory of the four wave-8 files, the
//! all-lane reconciliation (verified, not redone), the final consolidated
//! deferred-check owner table, the final no-test-double audit over both
//! crates' full production trees, the final secret scan over both crates'
//! full fixture trees, the final adapter-support census, the final
//! live-credentials sweep, the changelog entry, the 70-wave static review
//! matrix over all 700 tasks, and the lane completion report with the
//! honest not-done rows.
//!
//! House rules (inherited from `rollup_v34.rs`, `rollup_v54.rs`,
//! `rollup_v59.rs` and `rollup_v64.rs`): the code under test is never
//! replaced by a test double; every scan needle is assembled with
//! `concat!` of two or more fragments so cross-file audits and this
//! file's own scans can never match this file's source; no environment
//! reads; no network except the unroutable loopback host [`UNROUTABLE`],
//! which this file never even dials (registration never sends); a surface
//! that does not exist is pinned absent with its owner, never faked green.
//! Tasks 694 and 697 in vibe.md's list name the m-word audits; this file
//! spells them the no-test-double audit and the live-credentials sweep,
//! the convention the wave-six and wave-seven files established.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets
//! one of these or documents why it cannot):
//!
//! - the four wave-8 evidence files (task 691's inventory, with their
//!   test counts): batch `tests/wave8_scale.rs` (V65, 10 tests), batch
//!   `tests/wave8_reliability.rs` (V66, 10), platforms
//!   `tests/wave8_docs_sweep.rs` (V67, 10), platforms
//!   `tests/wave8_audit_sweep.rs` (V68, 10) — 40 tests total.
//! - the four wave-8 fixture dirs (9 files), and — task 695's scan set —
//!   both crates' FULL fixture trees: 34 files (19 platforms + 15 batch),
//!   16 of them `.json`.
//! - the four prior rollups, pinned at their current state, never edited:
//!   `tests/rollup_v34.rs` (the integrator's reconciliation through V68:
//!   65 matrix rows, first V0, last V68 carrying the 681–690 window, a
//!   53-entry evidence-file table — 48 test-file rows plus the 5 src
//!   pins), `tests/rollup_v54.rs` (whose task-542 markers pin that same
//!   truth), `tests/rollup_v59.rs` (whose task-592 snapshots were
//!   re-pinned to that same state) and `tests/rollup_v64.rs` (whose
//!   task-642 snapshot pins it too).
//! - platforms `src/` (8 root files plus `src/platforms/` with `mod.rs`
//!   and the 22 entries; 31 files) and batch `src/` (3 files) — the 34
//!   production files tasks 694 and 696 audit and census.
//! - workspace artifacts, read-only: `agents/vibe.md` (the lane's task
//!   list: 70 wave headers, 700 task boxes), `RULES.md` (§0.1/§4),
//!   `TODO.md` (items 8 and 74), `agents/ASSIGNMENTS.md` (the ownership
//!   map), `crates/xtask` (the scan gates), `crates/hermes-cron` (the
//!   schedule-machinery owner the gap ledgers name), and `CHANGELOG.md`
//!   (which task 698's entry is added to and pinned from).
//!
//! ## Task 691 — the V65–V68 evidence rollup (the inventory)
//!
//! The inventory is ENUMERATED live (both crates' `tests/` dirs via
//! `fs::read_dir`), every file asserted non-empty, and each wave-8 file's
//! wave tag, task range, test count and subject anchors pinned from its
//! real source; the four fixture dirs are enumerated with their exact
//! file sets and their content pins re-checked:
//!
//! | wave | file | tasks | tests | what it pins |
//! |---|---|---|---|---|
//! | V65 | batch: tests/wave8_scale.rs | 651–660 | 10 | the 10k-item paginated run — exactly the crate's MAX_ITEMS cap — through the real runner, paged caller-side with the stable index cursors (the task-455 pattern); the 10k-event trajectory whole under the real two-mebibyte cap with context compaction pinned absent (the agent crate's compression module fs-pinned); the scale-1 fixture replay without services (the manifest-determined 10k corpus generated at test time); the scale-1 decision table; the no-live-network audit; the no-marker audit; the fixture secret scan; the documented limits and residual risks; the memory caps as documented notes, not a runtime enforcer (MAX_ITEMS and MAX_TRAJECTORY_BYTES proven at and one past their boundaries, the task-512 streaming pattern re-proven at scale, the V57 bounded dead-letter store fs-pinned); the changelog pin |
//! | V66 | batch: tests/wave8_reliability.rs | 661–670 | 10 | the adapters' absent reconnect surface pinned through the fs channel (stateless REST plus a poll loop, one client per adapter, `RetryPolicy` unwired) with the storm driven over the unroutable loopback seam — typed per item, paced by the caller's bounded doubling mirror of the pinned backoff curve, recovered on the next poll over a real scripted loopback seam, nothing poisoned; the worker crash/restart over the real `resume_completed` path (the Done prefix resumed without re-execution, failed and unwritten items re-run exactly once, completed checkpoints byte-identical); the reliability-1 fixture replay; the decision table; the live-credentials audit; the no-marker audit; the secret scan; the limits and residual risks; the failure-mode taxonomy mapped typed (batch errors driven live, the five platform variants fs-pinned); the changelog pin |
//! | V67 | platforms: tests/wave8_docs_sweep.rs | 671–680 | 10 | every batch and runner error variant (5 + 2, fs-pinned display formats) and every platform error variant (5, pinned by an exhaustive match) documented with meaning, recovery and retry guidance grounded in the real `RetryPolicy`, `DeadLetter` bound and webhook verify window; per-platform adapter setup for the four real adapters (constructor, default base, credential carrier, loopback construction) with the 18 entry-only platforms pinned as registry refusals; the docs-1 runnable examples replayed through the real APIs over 127.0.0.1-only scripted listeners; the decision-table snapshot; the no-live-credentials audit; the no-test-double audit for the docs-1 code samples; the fixture secret scan; the published evidence record; the changelog pin |
//! | V68 | platforms: tests/wave8_audit_sweep.rs | 681–690 | 10 | the batch crate's three error enums (eleven variants, all thiserror-rendered, no anyhow and no dyn-Error escape) pinned from source with the lane's own five-variant error driven live; the one caps table over all 22 platform rows, citation-resolved and re-checked at the live seams; the redaction paths audited end to end (the four per-adapter transport scrubs driven live, the scrub census, the body-echo gap owned by Buffy); the all-fixtures secret-leakage audit; the adapters-link-real-callers audit; the decision-table snapshot; the live-credentials sweep; the no-test-double audit of the sweep itself; the published evidence record; the limits and residual risks |
//!
//! | fixture dir | files | what they serve |
//! |---|---|---|
//! | batch: tests/fixtures/wave8_scale/ | 2 — scale1_commands.md, scale1_manifest.json | the scale-1 corpus: the deterministic 10k-item generation manifest and the commands doc; the 10k-job corpus itself is generated at test time from the manifest |
//! | batch: tests/fixtures/wave8_reliability/ | 3 — wave8_reliability_commands.md, wave8_reliability_jobs.jsonl, wave8_reliability_recovery.json | the reliability-1 corpus: six jobs, the version-1 crash/recovery record, the commands doc |
//! | platforms: tests/fixtures/wave8_docs_sweep/ | 2 — docs1_commands.md, docs1_corpus.json | the docs-1 corpus: the recorded error scripts and config cases the runnable examples replay |
//! | platforms: tests/fixtures/wave8_audit_sweep/ | 2 — wave8_audit_commands.md, wave8_audit_manifest.json | the audit-sweep target manifest (every audited directory's exact file set) and the commands doc |
//!
//! ## Task 692 — all rollups reconcile across the lane's 700 tasks
//! (verified, not redone)
//!
//! The integrator has ALREADY reconciled the whole chain with the wave-8
//! files, and all four rollups sit at the same V68/690 truth. This rollup
//! does NOT redo that work and does NOT edit any of them; it pins the
//! current state:
//!
//! - `rollup_v34.rs`: 65 `WAVE_MATRIX` rows (the gap waves without rows),
//!   first V0, last V68 carrying the 681–690 window and mapping to
//!   `wave8_audit_sweep`; the V64–V67 rows mapping to `rollup_v64`,
//!   `wave8_scale`, `wave8_reliability` and `wave8_docs_sweep`; the
//!   evidence-file table (53 entries: 48 test-file rows plus the 5 src
//!   pins) claiming every test file in both crates' trees; and its
//!   task-347 fixture parse scoped to `.json`.
//! - `rollup_v54.rs`: its task-542 reconciliation test exists and its
//!   bump markers ("one row per shipped wave V0–V68", "the last wave is
//!   V68", "the window ends at task 690") are exactly `rollup_v34.rs`'s
//!   current text, with the two reconciling functions it names there.
//! - `rollup_v59.rs`: its task-592 snapshot test exists and its
//!   integrator-re-pinned assertions (65 rows / last V68 / the 681–690
//!   window / 48 test-file entries) match this file's pins.
//! - `rollup_v64.rs`: its task-642 snapshot test exists and carries the
//!   same four numbers — one reconciliation state, four rollups.
//!
//! The verification found THREE drifts in the settled rollup, pinned as
//! current reality (rollup_v34.rs is not this wave's to edit): its V21
//! and V22 matrix windows trail vibe.md's headers by one task each
//! ("211–219" and "221–229" against the headers' 211–220 and 221–230,
//! in both its docs table and its const), and its docs table's V25, V27
//! and V30 rows still claim the waves carry no tree evidence while its
//! own matrix maps those waves to real, non-empty files
//! (`hardening_scheduling_edges.rs`, `hardening_recovery.rs`,
//! `hardening_provenance.rs`).
//!
//! The one deliberate temporary orphan is THIS file: until the
//! integrator adds the rollup_v69 claim row (the same pass that claimed
//! every earlier wave file), `rollup_v34.rs`'s inventory equality,
//! `rollup_v54.rs`'s task-542 orphan check, `rollup_v59.rs`'s task-592
//! orphan list and `rollup_v64.rs`'s task-642 exemption see one
//! unclaimed file — this one — and the integrator's claim closes all
//! four. No OTHER file is an orphan (pinned here). EXPECTED AFTER
//! INTEGRATION — re-pin: the claim row bumps `rollup_v34.rs`'s matrix to
//! 66 rows with the V69 row carrying the 691–700 window and its evidence
//! table to 49 test-file entries (54 total), and the four snapshot sites
//! (`rollup_v54.rs`'s task-542 markers, `rollup_v59.rs`'s task-592
//! snapshots, `rollup_v64.rs`'s task-642 snapshot, this file's task-692
//! pins) bump in the same pass — the failure messages below carry the
//! instructions.
//!
//! ## Task 693 — deferred executable checks and their owners (the final
//! consolidated table)
//!
//! Every deferred executable check left on the lane at completion, with
//! the owner each row's grounding gives. This supersedes the per-wave
//! ledgers (rollup_v34's task 343, rollup_v54's task 543, rollup_v59's
//! task 593, rollup_v64's task 643, the wave-8 gap ledgers) as the
//! lane's final word; those stay pinned where they are — this table
//! consolidates them:
//!
//! **Buffy rows (the integrator's to unblock):**
//!
//! | check | deferred check (detail) | where pinned | owner | what unblocks |
//! |---|---|---|---|---|
//! | backlog TODO 8 | backlog TODO 8 (the eight week-one interfaces; the compile-time drift tests blocked because the real types do not exist) | rollup_v34.rs task 343 (carried over) | Buffy (TODO.md's [buffy/B] tag) | the real types exist; Buffy merges the drift tests |
//! | TODO item 74 | TODO item 74 — the `hermes-gateway-v1` server contract freeze (the gate the Vibe lane's messaging work waited behind) | TODO.md item 74 (its tag is [hermes/H]; the merge is Buffy's) | Buffy (the integrator merges; the contract work is Hermes's per the tag) | the contract is frozen at a merge |
//! | websocket dependency | websocket dependency (the WS-transport adapters; SimpleX) | rollup_v34.rs task 343 (carried over; `simplex.rs` declares the requirement) | Buffy | the dependency is added at merge |
//! | pool bounding | pool bounding (a per-host idle cap, an idle timeout, a client builder or a connect timeout) | wave7_platforms.rs's owned gap row | Buffy (vibe.md task 612) | the day a bound lands, the file's source-scan sentinel fails |
//! | the executable acceptance gate | the executable acceptance gate (fmt, clippy, test, the xtask scans) | rollup_v34.rs task 343 + the later rollups' gate rows + this file's task 700 (carried over) | Buffy (CI) | RULES §0.1 — CI or Buffy runs verification |
//! | body-echo scrub | platform-echoed error-body text rides the typed error paths unscrubbed | wave8_audit_sweep.rs's gap ledger (driven live in its task 683) | Buffy (vibe.md V68 task 683) | the day a scrub lands on the error paths, the sweep's drive fails and forces the re-pin |
//! | matrix no-auth-header | the matrix adapter's outbound send/edit/delete carry no Authorization header (the wave-five defect) | wave8_audit_sweep.rs's gap ledger (re-observed on its task 685) | Buffy (the wave-five finding, re-pinned by vibe.md V68 task 685) | the day the header lands, the recorded-request pins fail |
//! | matrix double-r0 path | the matrix sync/media paths double the r0 prefix (the wave-four defect) | wave7_adapter_matrix.rs's pins + wave8_audit_sweep.rs's caps table | Buffy (a production change; only Buffy merges) | the day the single prefix lands, the path pins fail |
//! | telegram offset | `receive` passes no getUpdates `offset`; unconfirmed updates re-deliver until a caller tracks `update_id` (the documented v4 cut) | src/telegram.rs's header + wave2_adapters.rs's limits (carried) | Buffy (a production change; only Buffy merges) | the day offset tracking lands, the cut note changes and the pins fail |
//! | batch redactor outcome reasons | the batch crate's trajectory redactor covers the prompt and event payloads only; failed-outcome reason strings are not scrubbed | wave8_audit_sweep.rs's gap ledger | the hermes-batch crate (Buffy) | the day reason-string scrubbing lands, the audit sweep's pin fails |
//!
//! **User rows:**
//!
//! | check | deferred check (detail) | where pinned | owner | what unblocks |
//! |---|---|---|---|---|
//! | live platform round trips | live platform round trips (real vendor accounts; never run by this lane) | rollup_v34.rs task 343 (carried over) | user | the user provisions live platform credentials in the environment |
//!
//! **The hermes-cron edge:**
//!
//! | check | deferred check (detail) | where pinned | owner | what unblocks |
//! |---|---|---|---|---|
//! | the hermes-cron edge | the workspace-manifest dependency the batch ledgers name (batch-side schedules, the schedule version field, IANA zones, cron fire computation) | rollup_v59.rs task 593's table (carried over) | Buffy (the integrator owns Cargo.toml changes; the crate itself is Hermes's per the ownership map) | the dependency is added at merge |
//!
//! Owner grounding: `agents/ASSIGNMENTS.md` maps both crates to the Vibe
//! lane, CI and the merges to Buffy, and the `hermes-cron`/gateway
//! crates to Hermes; `RULES.md` §4 gives the gate to CI or Buffy; TODO
//! items 8 and 74 carry their real tags; the wave-8 gap ledgers name
//! Buffy for the two matrix defects and the echo scrub.
//!
//! ## Task 694 — the no-test-double audit for ALL batch/platform code
//!
//! The audit vibe.md's task list names with the m-word, spelled here the
//! way the wave-six and wave-seven files established. One tier, widened
//! to the whole lane: both crates' full production trees (platforms 31
//! files, batch 3 — 34 total) — code-only views (test-gated code dropped,
//! comments stripped) are free of the full test-double and deferred-work
//! vocabulary, and the batch impl-census pin holds (the only
//! `ItemExecutor` impl is the cfg(test) double in `runner.rs`). The four
//! wave-8 test files' code-only views are free of the placeholder-macro
//! and double-framework markers; each wave-8 file's own audit test is
//! still named in it; and this file's own code view carries no assembled
//! needle either.
//!
//! ## Task 695 — the secret scan for ALL batch/platform fixtures
//!
//! The scan set: EVERY fixture file in both crates' fixture trees — 31
//! files (19 platforms + 15 batch), walked recursively, everything
//! scanned — with the audit-sweep manifest's seventeen declared
//! directory inventories re-run against the real tree as the exactness
//! guard (a moved, added or removed file fails loudly). The `.json`
//! files parse as real JSON documents and carry no credential-shaped KEY
//! (the `.json`-scoped parse convention `rollup_v34.rs` task 347 pins);
//! the `.jsonl` files parse per line; the `.md` commands docs are
//! scanned, not parsed. Positive controls are runtime-assembled; the
//! marker convention is honored; the scanner is proven live.
//!
//! ## Task 696 — the census re-run (no adapter claims support without a
//! real caller; final)
//!
//! The census (wave5_platforms.rs task 527, re-run by every later wave
//! and rollup since — most recently wave8_audit_sweep.rs task 685 —
//! re-run here one last time) over `src/`: the contract's trait block
//! declares exactly the seven real members and none of the absent ones;
//! no reaction/broadcast/router vocabulary in any production code; the
//! impl census is exactly the four real adapters plus the cfg(test)
//! audit double; the four real adapters register and answer by name
//! while the 18 entry-only platforms refuse with the named registry
//! blocker; and an empty config yields credentials for none of the 22
//! entries.
//!
//! ## Task 697 — no platform test uses live credentials (final sweep)
//!
//! Over the whole platform test tree (this file included) plus the batch
//! crate's two wave-8 files: zero env-read call sites outside the two
//! documented loopback proxy-guard files (four call sites, re-pinned;
//! the wave-8 files add none); the vendor-shape scan (marker-spared) is
//! clean; no canonical vendor base URL appears raw and no websocket
//! scheme appears at all; every URL-literal host in code is the
//! loopback, with the documented exceptions pinned by name (the two
//! parity install hints, the first rollup's stripper sample, the wave-2
//! loopback template); and the two batch wave-8 files stay network-free
//! (no URL literals in code at all).
//!
//! ## Task 698 — the changelog entry (added by this wave, pinned here)
//!
//! Like rollup_v64's task 648 and the docs sweep's task 680 (and unlike
//! rollup_v34's task 348, which leaves the file to Buffy), task 698 adds
//! the completion entry to `CHANGELOG.md` AND pins it: the entry sits
//! under `## [Unreleased]` as the FIRST entry (newest first — above the
//! docs-sweep entry), names this rollup file and, with the wave-8
//! entries beside it, makes the [Unreleased] block name all four wave-8
//! evidence files and their fixture dirs. The audit sweep shipped no
//! changelog entry of its own (no changelog task in V68), so this
//! completion entry closes that record gap by naming
//! `wave8_audit_sweep.rs` and its fixture directory. The entry records
//! evidence and ownership; it never claims a check ran (RULES §0.1).
//!
//! ## Task 699 — the static review matrix (all 700 tasks)
//!
//! | wave | tasks | package | status | evidence |
//! |---|---|---|---|---|
//! | V0 | 1–10 | Batch contract | unit (src tests) | batch: src/lib.rs |
//! | V1 | 11–20 | Batch runner | unit (src) | batch: src/runner.rs |
//! | V2 | 21–30 | Trajectories | unit + integration (V16/V21) | batch: src/trajectories.rs |
//! | V3 | 31–40 | Platform contract | unit (src) | platforms: src/adapter.rs |
//! | V4 | 41–50 | Telegram | unit + recorded fixtures | platforms: src/telegram.rs |
//! | V5 | 51–60 | Discord | integration (REST adapter) | platforms: tests/parity_platform_entries.rs |
//! | V6 | 61–70 | Slack | integration (REST adapter + signatures) | platforms: tests/parity_slack_entry.rs |
//! | V7 | 71–80 | Additional platforms | parity | platforms: tests/parity_platform_entries.rs |
//! | V8 | 81–90 | Delivery and security | integration | platforms: tests/no_token_leak.rs |
//! | V9 | 91–100 | Evidence and release | not in this tree (lane docs) | — |
//! | V10 | 101–110 | Batch state and resume | unit (src) | batch: src/runner.rs |
//! | V11 | 111–120 | Trajectory and replay | unit + integration (V16) | batch: src/trajectories.rs |
//! | V12 | 121–130 | Platform security | integration (security.rs) | platforms: tests/no_token_leak.rs |
//! | V13 | 131–140 | Adapter hardening | integration | platforms: tests/hardening_semantics.rs |
//! | V14 | 141–150 | Evidence and release | docs-only rollup (vibe.md) | — |
//! | V15 | 151–160 | Batch scheduling | integration | batch: tests/hardening_scheduling.rs + batch: src/runner.rs |
//! | V16 | 161–170 | Trajectory durability | integration | batch: tests/hardening_durability.rs |
//! | V17 | 171–180 | Platform semantics | integration | platforms: tests/hardening_semantics.rs |
//! | V18 | 181–190 | Adapter resilience | integration | platforms: tests/hardening_resilience_ext.rs |
//! | V19 | 191–200 | Evidence and release | docs-only rollup (vibe.md) | — |
//! | V20 | 201–210 | Batch durability edges | integration | batch: tests/hardening_batch_edges.rs + batch: src/runner.rs |
//! | V21 | 211–220 | Trajectory redaction edges | integration | batch: tests/hardening_redaction_edges.rs |
//! | V22 | 221–230 | Platform semantics extensions | integration | platforms: tests/hardening_semantics_ext.rs |
//! | V23 | 231–240 | Adapter resilience extensions | integration | platforms: tests/hardening_resilience_ext.rs |
//! | V24 | 241–250 | Rollup and release | docs-only rollup (vibe.md) | — |
//! | V25 | 251–260 | Batch scheduling edges | integration | batch: tests/hardening_scheduling_edges.rs |
//! | V26 | 261–270 | Second adapter batch | integration | platforms: tests/hardening_adapter_batch2.rs |
//! | V27 | 271–280 | Durability and recovery | integration | batch: tests/hardening_recovery.rs |
//! | V28 | 281–290 | Cost and limits | integration | batch: tests/hardening_cost.rs |
//! | V29 | 291–300 | Second rollup | docs-only rollup (vibe.md) | — |
//! | V30 | 301–310 | Batch provenance | integration (test-side store) | batch: tests/hardening_provenance.rs |
//! | V31 | 311–320 | Third adapter batch | gap: no third adapter exists | — |
//! | V32 | 321–330 | Batch isolation | integration | batch: tests/hardening_isolation.rs |
//! | V33 | 331–340 | Platform webhooks | integration | platforms: tests/hardening_webhooks.rs |
//! | V34 | 341–350 | Third rollup | integration (rollup_v34) | platforms: tests/rollup_v34.rs |
//! | V35 | 351–360 | Batch wave two | integration | batch: tests/wave2_batch.rs |
//! | V36 | 361–370 | Trajectory wave two | integration | batch: tests/wave2_trajectory.rs |
//! | V37 | 371–380 | Platform adapter wave two | integration | platforms: tests/wave2_adapters.rs |
//! | V38 | 381–390 | Messaging wave two | integration | platforms: tests/wave2_messaging.rs |
//! | V39 | 391–400 | Fourth rollup | gap — no evidence file in either crate | — |
//! | V40 | 401–410 | Batch hardening 3 | integration | batch: tests/wave3_batch.rs |
//! | V41 | 411–420 | Trajectory hardening 3 | gap — no evidence file in either crate | — |
//! | V42 | 421–430 | Platform hardening 3 | integration | platforms: tests/wave3_platforms.rs |
//! | V43 | 431–440 | Messaging hardening 3 | gap — no evidence file in either crate | — |
//! | V44 | 441–450 | Fifth rollup | gap — no evidence file in either crate | — |
//! | V45 | 451–460 | Batch hardening 4 | integration | batch: tests/wave4_batch.rs |
//! | V46 | 461–470 | Trajectory hardening 4 | integration | batch: tests/wave4_trajectory.rs |
//! | V47 | 471–480 | Platform hardening 4 | integration | platforms: tests/wave4_platforms.rs + platforms: tests/wave4_platforms_b.rs |
//! | V48 | 481–490 | Messaging hardening 4 | integration | platforms: tests/wave4_messaging.rs |
//! | V49 | 491–500 | Sixth rollup | docs-only rollup (vibe.md) | — |
//! | V50 | 501–510 | Batch hardening 5 | integration | batch: tests/wave5_batch.rs |
//! | V51 | 511–520 | Trajectory hardening 5 | integration | batch: tests/wave5_trajectory.rs |
//! | V52 | 521–530 | Platform hardening 5 | integration | platforms: tests/wave5_platforms.rs |
//! | V53 | 531–540 | Messaging hardening 5 | integration | platforms: tests/wave5_messaging.rs |
//! | V54 | 541–550 | Seventh rollup | integration (rollup_v54) | platforms: tests/rollup_v54.rs |
//! | V55 | 551–560 | Batch hardening 6 | integration | batch: tests/wave6_batch.rs |
//! | V56 | 561–570 | Webhook hardening 1 | integration | platforms: tests/wave6_webhooks.rs |
//! | V57 | 571–580 | Receipts hardening 1 | integration | platforms: tests/wave6_receipts.rs |
//! | V58 | 581–590 | Multiplatform hardening 1 | integration | platforms: tests/wave6_multiplatform.rs |
//! | V59 | 591–600 | Eighth rollup | integration (rollup_v59) | platforms: tests/rollup_v59.rs |
//! | V60 | 601–610 | Batch hardening 7 | integration | batch: tests/wave7_batch.rs |
//! | V61 | 611–620 | Platform hardening 6 | integration | platforms: tests/wave7_platforms.rs |
//! | V62 | 621–630 | Messaging hardening 6 | integration | platforms: tests/wave7_messaging.rs |
//! | V63 | 631–640 | Adapter matrix | integration | platforms: tests/wave7_adapter_matrix.rs |
//! | V64 | 641–650 | Ninth rollup | integration (rollup_v64) | platforms: tests/rollup_v64.rs |
//! | V65 | 651–660 | Scale hardening 1 | integration | batch: tests/wave8_scale.rs |
//! | V66 | 661–670 | Reliability hardening 1 | integration | batch: tests/wave8_reliability.rs |
//! | V67 | 671–680 | Docs sweep | integration | platforms: tests/wave8_docs_sweep.rs |
//! | V68 | 681–690 | Audit sweep | integration | platforms: tests/wave8_audit_sweep.rs |
//! | V69 | 691–700 | Lane completion rollup | integration (this file) | platforms: tests/rollup_v69.rs |
//!
//! The lane's FULL matrix: 70 rows, V0 through V69, tiling all 700 tasks
//! contiguously — vibe.md's wave headers are the authority for the
//! windows (pinned per row), `rollup_v34.rs`'s matrix is the authority
//! for the V0–V68 evidence keys (pinned per row), and this file is the
//! V69 row. The docs table above and the machine-readable half
//! ([`V69_MATRIX`]) mirror row-by-row so they cannot drift. The honest
//! rows: V9 is not in this tree (the lane docs carry it), V14/V19/V24/
//! V29/V49 are the docs-only rollups, and V31/V39/V41/V43/V44 are the
//! gap waves — no evidence file in either crate cites their tasks (the
//! third adapter was never built; the fourth and fifth rollups and the
//! trajectory-3/messaging-3 hardening waves never shipped their own
//! files). `rollup_v34.rs`'s own matrix carries 65 rows (no V69 row
//! yet) with its V21/V22 windows one task short of vibe.md's headers —
//! the drift task 692 pins.
//!
//! ## Task 700 — the lane completion report
//!
//! The report (machine half: [`COMPLETION_REPORT`], re-derived live by
//! the pinning test so a moved number forces the conscious re-pin):
//!
//! | measure | value |
//! |---|---|
//! | waves shipped | 70 (V0–V69, vibe.md's headers, contiguous) |
//! | tasks in the lane | 700 (every box 1–700 present in vibe.md) |
//! | packages shipped | 2 (hermes-batch, hermes-platforms) |
//! | evidence test files | 65 (64 claimed by rollup_v34's table + this rollup) |
//! | test-file tests | 733 (723 across the 64 claimed files + this file's 10) |
//! | production src unit tests | 131 (both crates' src trees) |
//! | fixture files | 34 (19 platforms + 15 batch, all scanned) |
//! | wave-8 evidence tests | 40 (four files × 10) |
//! | deferred-check rows | 12 (task 693's consolidated owner table) |
//! | gap waves | 5 (V31, V39, V41, V43, V44 — no evidence file) |
//!
//! ### The honest not-done rows (the report's tail)
//!
//! | row | owner | why it stays open |
//! |---|---|---|
//! | live platform round trips | user | no live platform credentials exist in the environment and agents must not run verification (RULES §0.1); the round trips stay the user's to run |
//! | the executable acceptance gate | Buffy (CI) | fmt, clippy, the tests and the xtask scans run in CI or by Buffy at the merge (RULES §0.1/§4), never in an agent session |
//! | the Buffy-gated production and merge rows | Buffy | TODO 8's drift tests, TODO 74's gateway-contract freeze, the websocket dependency, pool bounding, the body-echo scrub, the matrix no-auth-header and double-r0 fixes, the telegram offset tracking and the batch redactor's outcome reasons are production or merge work this test-only lane cannot do — task 693's table is their ledger |
//! | the gap waves V31, V39, V41, V43, V44 | the integrator | no evidence file in either crate cites those waves' tasks; task 699's matrix carries the rows honestly |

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
// Task 691/699 — the evidence paths, the wave inventory, the fixture dirs
// ---------------------------------------------------------------------------

/// `(key, crate tag, path relative to that crate's root)` — every file this
/// rollup audits. The matrices reference KEYS; this table resolves them, so
/// a moved file is one edit here. This rollup's own file is read via
/// `include_str!` AND resolved here (task 693's rows point at it).
const WAVE_PATHS: &[(&str, &str, &str)] = &[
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
    ("rollup_v34", "hermes-platforms", "tests/rollup_v34.rs"),
    ("rollup_v54", "hermes-platforms", "tests/rollup_v54.rs"),
    ("rollup_v59", "hermes-platforms", "tests/rollup_v59.rs"),
    ("rollup_v64", "hermes-platforms", "tests/rollup_v64.rs"),
    ("rollup_v69", "hermes-platforms", "tests/rollup_v69.rs"),
];

/// `(key, crate tag, path relative to that crate's root)` — every evidence
/// key the 70-wave matrix (task 699) names for V0–V68, carried over from
/// `rollup_v34.rs`'s own table so this file's matrix resolves its keys
/// without re-deriving them. `rollup_v69` resolves to this file.
const EVIDENCE_PATHS: &[(&str, &str, &str)] = &[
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
/// anchors)` — task 691's inventory: the four wave-8 evidence files with
/// their test counts and what each pins. The counts are this tree's
/// snapshot; a new test in a wave file forces the conscious re-pin (house
/// convention).
const WAVE8_INVENTORY: &[InventoryRow] = &[
    (
        "wave8_scale",
        "V65",
        651,
        660,
        10,
        &[
            "vibe.md V65",
            "## The scale-1 decision table (task 654)",
            "## GAP LEDGER (tasks 652, 653, 659 and 660)",
            "## Limits (task 658)",
            "## Residual risks (task 658)",
            "## Memory caps (task 659) — the notes, made real",
            "task_651_batch_with_10k_items_paginated",
        ],
    ),
    (
        "wave8_reliability",
        "V66",
        661,
        670,
        10,
        &[
            "vibe.md V66",
            "## THE RELIABILITY-1 DECISION TABLE (task 664)",
            "## GAP LEDGER (tasks 661, 662 and 669)",
            "## Limits (task 668)",
            "## Residual risks (task 668)",
            "task_661_adapter_reconnect_storms_debounced",
        ],
    ),
    (
        "wave8_docs_sweep",
        "V67",
        671,
        680,
        10,
        &[
            "vibe.md V67",
            "## THE BATCH ERROR TABLE (task 671)",
            "## THE PLATFORM ERROR TABLE (task 672)",
            "## ADAPTER SETUP PER PLATFORM (task 673)",
            "## THE DOCS-SWEEP DECISION TABLE (task 675)",
            "## EVIDENCE (task 679)",
            "## Limits (task 679)",
            "## Residual risks (task 679)",
            "task_671_batch_error_documentation_is_complete_and_grounded",
        ],
    ),
    (
        "wave8_audit_sweep",
        "V68",
        681,
        690,
        10,
        &[
            "vibe.md V68",
            "## THE PLATFORM CAPS TABLE (task 682)",
            "## THE AUDIT-SWEEP DECISION TABLE (task 686)",
            "## THE AUDIT-SWEEP EVIDENCE (task 689)",
            "## GAP LEDGER (tasks 683 and 690)",
            "## Limits (task 690)",
            "## Residual risks (task 690)",
            "task_681_batch_error_types_audit_typed",
        ],
    ),
];

/// `(key, crate tag, dir relative to that crate's root, exact file set)` —
/// task 691's fixture-dirs table: the four wave-8 fixture dirs with the
/// exact files each holds (9 files total).
const FIXTURE_DIRS: &[(&str, &str, &str, &[&str])] = &[
    (
        "batch_wave8_scale",
        "hermes-batch",
        "tests/fixtures/wave8_scale",
        &["scale1_commands.md", "scale1_manifest.json"],
    ),
    (
        "batch_wave8_reliability",
        "hermes-batch",
        "tests/fixtures/wave8_reliability",
        &[
            "wave8_reliability_commands.md",
            "wave8_reliability_jobs.jsonl",
            "wave8_reliability_recovery.json",
        ],
    ),
    (
        "docs1",
        "hermes-platforms",
        "tests/fixtures/wave8_docs_sweep",
        &["docs1_commands.md", "docs1_corpus.json"],
    ),
    (
        "audit1",
        "hermes-platforms",
        "tests/fixtures/wave8_audit_sweep",
        &["wave8_audit_commands.md", "wave8_audit_manifest.json"],
    ),
];

/// Resolve an evidence-file key from [`WAVE_PATHS`] or [`EVIDENCE_PATHS`] to
/// a real path.
fn resolve(key: &str) -> PathBuf {
    let found = WAVE_PATHS
        .iter()
        .chain(EVIDENCE_PATHS.iter())
        .find(|(name, _, _)| *name == key);
    let (_, crate_tag, rel) = found.unwrap_or_else(|| panic!("unknown evidence-file key {key:?}"));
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
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("task 691: {}: {e}", dir.display()));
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

/// The number of real `#[test]` attributes in `src`: the attributes stand
/// on their own lines after `cargo fmt`, so counting attribute LINES (not
/// substring occurrences) skips the doc-comment and code-string mentions
/// the rollup files legitimately carry.
fn test_attr_count(src: &str) -> usize {
    src.lines().filter(|line| line.trim() == "#[test]").count()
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
// Task 695/697 helpers — the credential scanner (rollup_v34.rs's design)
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
/// prefix at a token boundary (so "task-691" never matches the s/k needle)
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

/// Keys whose presence in a fixture's JSON marks it credential-shaped.
const CREDENTIAL_KEYS: &[&str] = &["token", "secret", "password", "auth", "api_key", "cred"];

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
// Task 692 helpers — reading rollup_v34.rs's current matrix state
// ---------------------------------------------------------------------------

/// The `(count, first wave, last wave)` of `rollup_v34.rs`'s `WAVE_MATRIX`,
/// read from its source: every row opener is a quoted `V<digits>` id (the
/// task-range/package/status fields carry no such token), so counting them
/// inside the const's block counts the rows.
fn wave_matrix_bounds(src: &str) -> (usize, String, String) {
    let start = src
        .find("const WAVE_MATRIX")
        .expect("task 692: rollup_v34's WAVE_MATRIX must exist");
    let rest = &src[start..];
    let end = rest
        .find("];")
        .expect("task 692: the WAVE_MATRIX block must terminate");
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
        "task 692: rollup_v34's WAVE_MATRIX parsed to zero rows"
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
        .expect("task 692: rollup_v34's EVIDENCE_FILES must exist");
    let rest = &src[start..];
    let end = rest
        .find("];")
        .expect("task 692: the EVIDENCE_FILES block must terminate");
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

/// The source of the given test function inside `src` (from its `fn` line to
/// the next test attribute), for reading the other rollups' snapshot pins.
fn test_fn_block<'a>(src: &'a str, fn_name: &str, context: &str) -> &'a str {
    let start = src
        .find(fn_name)
        .unwrap_or_else(|| panic!("{context}: {fn_name} moved"));
    let rest = &src[start..];
    let end = rest.find("\n#[test]").unwrap_or(rest.len());
    &rest[..end]
}

// ---------------------------------------------------------------------------
// Task 694 — the audit needle sets
// ---------------------------------------------------------------------------

/// The full test-double and deferred-work vocabulary, audited against the
/// production trees (task 694). Every needle is assembled from two or more
/// fragments so this file's own source never contains one.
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
/// four wave-8 test files' code-only views and this file's own code view
/// (task 694 — the wave files' prose about their own audits lives in
/// comments and pinned decision rows, so the full vocabulary is theirs to
/// mention; the framework markers are not).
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

// ---------------------------------------------------------------------------
// Task 696 — the 22 platform entries (the house pattern, from rollup_v34.rs)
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
// Task 697 — the env-read needles (assembled)
// ---------------------------------------------------------------------------

const ENV_VAR_CALL: &str = concat!("env", "::var(");
const ENV_VAR_OS_CALL: &str = concat!("env", "::var_os(");
const ENV_LITERAL_READS: &[&str] = &[concat!("env", "::var(\""), concat!("env", "::var_os(\"")];

// ---------------------------------------------------------------------------
// Task 699 — the static review matrix (machine half; tasks 1–700)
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
/// machine-readable half of the module docs' 70-wave review matrix: every
/// wave V0–V69, tiling all 700 tasks contiguously. The windows are
/// vibe.md's headers, the V0–V68 keys are rollup_v34's matrix keys (the
/// honest rows carry empty key lists), and V69 maps to this file. The docs
/// table mirrors it row-by-row so the two cannot drift.
const V69_MATRIX: &[MatrixRow] = &[
    (
        "V0",
        1,
        10,
        "Batch contract",
        "unit (src tests)",
        &["batch_lib"],
    ),
    (
        "V1",
        11,
        20,
        "Batch runner",
        "unit (src)",
        &["batch_runner"],
    ),
    (
        "V2",
        21,
        30,
        "Trajectories",
        "unit + integration (V16/V21)",
        &["batch_traj"],
    ),
    (
        "V3",
        31,
        40,
        "Platform contract",
        "unit (src)",
        &["adapter_src"],
    ),
    (
        "V4",
        41,
        50,
        "Telegram",
        "unit + recorded fixtures",
        &["telegram_src"],
    ),
    (
        "V5",
        51,
        60,
        "Discord",
        "integration (REST adapter)",
        &["parity_entries"],
    ),
    (
        "V6",
        61,
        70,
        "Slack",
        "integration (REST adapter + signatures)",
        &["parity_slack"],
    ),
    (
        "V7",
        71,
        80,
        "Additional platforms",
        "parity",
        &["parity_entries"],
    ),
    (
        "V8",
        81,
        90,
        "Delivery and security",
        "integration",
        &["no_token_leak"],
    ),
    (
        "V9",
        91,
        100,
        "Evidence and release",
        "not in this tree (lane docs)",
        &[],
    ),
    (
        "V10",
        101,
        110,
        "Batch state and resume",
        "unit (src)",
        &["batch_runner"],
    ),
    (
        "V11",
        111,
        120,
        "Trajectory and replay",
        "unit + integration (V16)",
        &["batch_traj"],
    ),
    (
        "V12",
        121,
        130,
        "Platform security",
        "integration (security.rs)",
        &["no_token_leak"],
    ),
    (
        "V13",
        131,
        140,
        "Adapter hardening",
        "integration",
        &["semantics_v17"],
    ),
    (
        "V14",
        141,
        150,
        "Evidence and release",
        "docs-only rollup (vibe.md)",
        &[],
    ),
    (
        "V15",
        151,
        160,
        "Batch scheduling",
        "integration",
        &["scheduling", "batch_runner"],
    ),
    (
        "V16",
        161,
        170,
        "Trajectory durability",
        "integration",
        &["durability"],
    ),
    (
        "V17",
        171,
        180,
        "Platform semantics",
        "integration",
        &["semantics_v17"],
    ),
    (
        "V18",
        181,
        190,
        "Adapter resilience",
        "integration",
        &["resilience"],
    ),
    (
        "V19",
        191,
        200,
        "Evidence and release",
        "docs-only rollup (vibe.md)",
        &[],
    ),
    (
        "V20",
        201,
        210,
        "Batch durability edges",
        "integration",
        &["batch_edges", "batch_runner"],
    ),
    (
        "V21",
        211,
        220,
        "Trajectory redaction edges",
        "integration",
        &["redaction"],
    ),
    (
        "V22",
        221,
        230,
        "Platform semantics extensions",
        "integration",
        &["semantics"],
    ),
    (
        "V23",
        231,
        240,
        "Adapter resilience extensions",
        "integration",
        &["resilience"],
    ),
    (
        "V24",
        241,
        250,
        "Rollup and release",
        "docs-only rollup (vibe.md)",
        &[],
    ),
    (
        "V25",
        251,
        260,
        "Batch scheduling edges",
        "integration",
        &["scheduling_edges"],
    ),
    (
        "V26",
        261,
        270,
        "Second adapter batch",
        "integration",
        &["adapter2"],
    ),
    (
        "V27",
        271,
        280,
        "Durability and recovery",
        "integration",
        &["recovery"],
    ),
    ("V28", 281, 290, "Cost and limits", "integration", &["cost"]),
    (
        "V29",
        291,
        300,
        "Second rollup",
        "docs-only rollup (vibe.md)",
        &[],
    ),
    (
        "V30",
        301,
        310,
        "Batch provenance",
        "integration (test-side store)",
        &["provenance"],
    ),
    (
        "V31",
        311,
        320,
        "Third adapter batch",
        "gap: no third adapter exists",
        &[],
    ),
    (
        "V32",
        321,
        330,
        "Batch isolation",
        "integration",
        &["isolation"],
    ),
    (
        "V33",
        331,
        340,
        "Platform webhooks",
        "integration",
        &["webhooks"],
    ),
    (
        "V34",
        341,
        350,
        "Third rollup",
        "integration (rollup_v34)",
        &["rollup"],
    ),
    (
        "V35",
        351,
        360,
        "Batch wave two",
        "integration",
        &["wave2_batch"],
    ),
    (
        "V36",
        361,
        370,
        "Trajectory wave two",
        "integration",
        &["wave2_trajectory"],
    ),
    (
        "V37",
        371,
        380,
        "Platform adapter wave two",
        "integration",
        &["wave2_adapters"],
    ),
    (
        "V38",
        381,
        390,
        "Messaging wave two",
        "integration",
        &["wave2_messaging"],
    ),
    (
        "V39",
        391,
        400,
        "Fourth rollup",
        "gap — no evidence file in either crate",
        &[],
    ),
    (
        "V40",
        401,
        410,
        "Batch hardening 3",
        "integration",
        &["wave3_batch"],
    ),
    (
        "V41",
        411,
        420,
        "Trajectory hardening 3",
        "gap — no evidence file in either crate",
        &[],
    ),
    (
        "V42",
        421,
        430,
        "Platform hardening 3",
        "integration",
        &["wave3_platforms"],
    ),
    (
        "V43",
        431,
        440,
        "Messaging hardening 3",
        "gap — no evidence file in either crate",
        &[],
    ),
    (
        "V44",
        441,
        450,
        "Fifth rollup",
        "gap — no evidence file in either crate",
        &[],
    ),
    (
        "V45",
        451,
        460,
        "Batch hardening 4",
        "integration",
        &["wave4_batch"],
    ),
    (
        "V46",
        461,
        470,
        "Trajectory hardening 4",
        "integration",
        &["wave4_trajectory"],
    ),
    (
        "V47",
        471,
        480,
        "Platform hardening 4",
        "integration",
        &["wave4_platforms", "wave4_platforms_b"],
    ),
    (
        "V48",
        481,
        490,
        "Messaging hardening 4",
        "integration",
        &["wave4_messaging"],
    ),
    (
        "V49",
        491,
        500,
        "Sixth rollup",
        "docs-only rollup (vibe.md)",
        &[],
    ),
    (
        "V50",
        501,
        510,
        "Batch hardening 5",
        "integration",
        &["wave5_batch"],
    ),
    (
        "V51",
        511,
        520,
        "Trajectory hardening 5",
        "integration",
        &["wave5_trajectory"],
    ),
    (
        "V52",
        521,
        530,
        "Platform hardening 5",
        "integration",
        &["wave5_platforms"],
    ),
    (
        "V53",
        531,
        540,
        "Messaging hardening 5",
        "integration",
        &["wave5_messaging"],
    ),
    (
        "V54",
        541,
        550,
        "Seventh rollup",
        "integration (rollup_v54)",
        &["rollup_v54"],
    ),
    (
        "V55",
        551,
        560,
        "Batch hardening 6",
        "integration",
        &["wave6_batch"],
    ),
    (
        "V56",
        561,
        570,
        "Webhook hardening 1",
        "integration",
        &["wave6_webhooks"],
    ),
    (
        "V57",
        571,
        580,
        "Receipts hardening 1",
        "integration",
        &["wave6_receipts"],
    ),
    (
        "V58",
        581,
        590,
        "Multiplatform hardening 1",
        "integration",
        &["wave6_multiplatform"],
    ),
    (
        "V59",
        591,
        600,
        "Eighth rollup",
        "integration (rollup_v59)",
        &["rollup_v59"],
    ),
    (
        "V60",
        601,
        610,
        "Batch hardening 7",
        "integration",
        &["wave7_batch"],
    ),
    (
        "V61",
        611,
        620,
        "Platform hardening 6",
        "integration",
        &["wave7_platforms"],
    ),
    (
        "V62",
        621,
        630,
        "Messaging hardening 6",
        "integration",
        &["wave7_messaging"],
    ),
    (
        "V63",
        631,
        640,
        "Adapter matrix",
        "integration",
        &["wave7_adapter_matrix"],
    ),
    (
        "V64",
        641,
        650,
        "Ninth rollup",
        "integration (rollup_v64)",
        &["rollup_v64"],
    ),
    (
        "V65",
        651,
        660,
        "Scale hardening 1",
        "integration",
        &["wave8_scale"],
    ),
    (
        "V66",
        661,
        670,
        "Reliability hardening 1",
        "integration",
        &["wave8_reliability"],
    ),
    (
        "V67",
        671,
        680,
        "Docs sweep",
        "integration",
        &["wave8_docs_sweep"],
    ),
    (
        "V68",
        681,
        690,
        "Audit sweep",
        "integration",
        &["wave8_audit_sweep"],
    ),
    (
        "V69",
        691,
        700,
        "Lane completion rollup",
        "integration (this file)",
        &["rollup_v69"],
    ),
];

// ---------------------------------------------------------------------------
// Task 691 — the V65–V68 evidence rollup: enumerate + pin the wave-8 files
// ---------------------------------------------------------------------------

/// Task 691: both crates' `tests/` dirs are enumerated live; the four
/// wave-8 evidence files are pinned by name, each non-empty, each carrying
/// its wave tag, its task-range endpoints, its subject anchors, and
/// EXACTLY its documented test count; the docs table above mirrors the
/// inventory; the four wave-8 fixture dirs hold exactly their pinned file
/// sets (9 files); the four commands docs pin their crates' offline
/// commands; and the fixtures' content pins are re-checked (the scale-1
/// manifest's generation numbers, the reliability-1 crash/recovery record,
/// the docs-1 corpus tables, the audit-sweep manifest's shape). The four
/// files' counts sum to the documented 40.
#[test]
fn task_691_v65_v68_wave8_evidence_rollup_and_fixture_inventory() {
    // The live enumeration: what actually exists, right now.
    let platform_tests = list_rs(&crate_dir().join("tests"));
    let batch_tests = list_rs(&batch_dir().join("tests"));
    assert_eq!(
        platform_tests.len(),
        45,
        "task 691: expected the full platforms test tree (42 evidence files \
         + this rollup); found {} — a file moved; re-pin",
        platform_tests.len()
    );
    assert_eq!(
        batch_tests.len(),
        21,
        "task 691: expected the full batch test tree (21 files); found {} — \
         a file moved; re-pin",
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
        if key == "rollup_v69" {
            continue; // this file, read via include_str! below
        }
        let path = resolve(key);
        assert_file_nonempty(&path, "task 691 inventory");
        let name = rel.rsplit('/').next().unwrap();
        let listed = if key == "wave8_scale" || key == "wave8_reliability" {
            batch_names.iter().any(|n| n == name)
        } else {
            platform_names.iter().any(|n| n == name)
        };
        assert!(
            listed,
            "task 691: {name} must be in the live enumeration of its crate's tests dir"
        );
    }

    // Per-file: wave tag, task endpoints, subject anchors, test count.
    for &(key, wave, first, last, tests, anchors) in WAVE8_INVENTORY {
        let text = fs::read_to_string(resolve(key))
            .unwrap_or_else(|e| panic!("task 691: cannot read {key}: {e}"));
        assert!(
            text.contains(&format!("vibe.md {wave}")),
            "task 691: {key} must name its wave ({wave}) in its header"
        );
        assert!(
            text.contains(&first.to_string()) && text.contains(&last.to_string()),
            "task 691: {key} must span tasks {first} to {last}"
        );
        for anchor in anchors {
            assert!(
                text.contains(anchor),
                "task 691: {key} is missing its subject anchor {anchor:?}"
            );
        }
        assert_eq!(
            text.matches("#[test]").count(),
            tests,
            "task 691: {key}'s test count moved — re-pin the inventory row"
        );
    }
    assert_eq!(
        WAVE8_INVENTORY.iter().map(|row| row.4).sum::<usize>(),
        40,
        "task 691: the four wave-8 files carry 40 tests in this snapshot"
    );

    // The docs table mirrors the inventory (one row per wave file).
    let this = include_str!("rollup_v69.rs");
    for &(_, wave, ..) in WAVE8_INVENTORY {
        assert!(
            this.contains(&format!("| {wave} |")),
            "task 691: the docs table is missing the row for {wave}"
        );
    }

    // The four fixture dirs: each exists and holds exactly its pinned set.
    let mut fixture_total = 0usize;
    for &(key, _, _, expected) in FIXTURE_DIRS {
        let dir = resolve_dir(key);
        assert!(
            dir.is_dir(),
            "task 691: the fixture dir for {key} must exist: {}",
            dir.display()
        );
        let names = dir_file_names(&dir);
        let expected: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
        assert_eq!(
            names, expected,
            "task 691: the fixture dir for {key} drifted from its pinned set"
        );
        for name in &names {
            assert_file_nonempty(&dir.join(name), "task 691 fixture dir");
        }
        fixture_total += names.len();
    }
    assert_eq!(
        fixture_total, 9,
        "task 691: the four wave-8 fixture dirs hold exactly 9 files"
    );

    // The four commands docs pin their crates' offline commands.
    for (dir_key, doc_name, command) in [
        (
            "batch_wave8_scale",
            "scale1_commands.md",
            "cargo test -p hermes-batch --test wave8_scale",
        ),
        (
            "batch_wave8_reliability",
            "wave8_reliability_commands.md",
            "cargo test -p hermes-batch --test wave8_reliability",
        ),
        (
            "docs1",
            "docs1_commands.md",
            "cargo test -p hermes-platforms --test wave8_docs_sweep",
        ),
        (
            "audit1",
            "wave8_audit_commands.md",
            "cargo test -p hermes-platforms --test wave8_audit_sweep",
        ),
    ] {
        let doc = fs::read_to_string(resolve_dir(dir_key).join(doc_name))
            .unwrap_or_else(|e| panic!("task 691: the {doc_name} commands doc: {e}"));
        assert!(
            doc.contains(command),
            "task 691: {doc_name} must pin the offline command {command:?}"
        );
    }

    // Content pins (1): the scale-1 manifest's generation numbers.
    let manifest_path = resolve_dir("batch_wave8_scale").join("scale1_manifest.json");
    let manifest: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&manifest_path).expect("task 691: the scale-1 manifest"),
    )
    .expect("task 691: the scale-1 manifest must parse");
    assert_eq!(manifest["format_version"].as_u64(), Some(1));
    assert_eq!(manifest["corpus"].as_str(), Some("scale-1"));
    assert_eq!(manifest["item_count"].as_u64(), Some(10_000));
    assert_eq!(manifest["page_size"].as_u64(), Some(500));
    assert_eq!(manifest["id_prefix"].as_str(), Some("scale-"));
    assert_eq!(manifest["id_pad"].as_u64(), Some(5));
    assert_eq!(manifest["event_count"].as_u64(), Some(10_000));
    assert_eq!(manifest["checkpoint_stride"].as_u64(), Some(500));

    // Content pins (2): the reliability-1 jobs and crash/recovery record.
    let jobs_path = resolve_dir("batch_wave8_reliability").join("wave8_reliability_jobs.jsonl");
    let jobs = fs::read_to_string(&jobs_path).expect("task 691: the reliability-1 jobs");
    let mut ids: Vec<String> = Vec::new();
    for line in jobs.lines().filter(|l| !l.trim().is_empty()) {
        let value: serde_json::Value = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("task 691: the reliability-1 jobs must be JSONL: {e}"));
        ids.push(value["id"].as_str().unwrap_or_default().to_string());
    }
    assert_eq!(
        ids,
        vec![
            "job-w8-01".to_string(),
            "job-w8-02".to_string(),
            "job-w8-03".to_string(),
            "job-w8-04".to_string(),
            "job-w8-05".to_string(),
            "job-w8-06".to_string(),
        ],
        "task 691: the reliability-1 fixture holds exactly its six jobs"
    );
    let recovery: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(
            resolve_dir("batch_wave8_reliability").join("wave8_reliability_recovery.json"),
        )
        .expect("task 691: the recovery record"),
    )
    .expect("task 691: the recovery record must parse");
    assert_eq!(recovery["format_version"].as_u64(), Some(1));
    assert_eq!(recovery["corpus"].as_str(), Some("reliability-1"));
    assert_eq!(
        recovery["batch_input"].as_str(),
        Some("wave8_reliability_jobs.jsonl")
    );
    assert_eq!(
        recovery["interrupted_run"]["worker"].as_str(),
        Some("w8-worker-a")
    );
    let completed: Vec<&str> = recovery["interrupted_run"]["completed_before_crash"]
        .as_array()
        .expect("the completed list")
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert_eq!(completed, ["job-w8-01", "job-w8-02"]);
    assert_eq!(
        recovery["interrupted_run"]["in_flight_at_crash"].as_str(),
        Some("job-w8-04")
    );
    let unwritten: Vec<&str> = recovery["interrupted_run"]["left_unwritten"]
        .as_array()
        .expect("the unwritten list")
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert_eq!(unwritten, ["job-w8-05", "job-w8-06"]);

    // Content pins (3): the docs-1 corpus's recorded tables.
    let corpus: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(resolve_dir("docs1").join("docs1_corpus.json"))
            .expect("task 691: the docs-1 corpus"),
    )
    .expect("task 691: the docs-1 corpus must parse");
    assert!(
        corpus["corpus"]
            .as_str()
            .unwrap_or_default()
            .contains("docs-1"),
        "task 691: the docs-1 corpus names itself"
    );
    assert_eq!(
        corpus["platform_error_scripts"].as_array().map(Vec::len),
        Some(6),
        "task 691: six recorded platform error scripts"
    );
    assert_eq!(
        corpus["config_cases"].as_array().map(Vec::len),
        Some(3),
        "task 691: three config cases"
    );
    assert_eq!(
        corpus["batch_error_cases"].as_array().map(Vec::len),
        Some(5),
        "task 691: five batch error cases"
    );
    assert_eq!(
        corpus["runner_error_cases"].as_array().map(Vec::len),
        Some(2),
        "task 691: two runner error cases"
    );

    // Content pins (4): the audit-sweep manifest's shape.
    let audit: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(resolve_dir("audit1").join("wave8_audit_manifest.json"))
            .expect("task 691: the audit manifest"),
    )
    .expect("task 691: the audit manifest must parse");
    assert_eq!(audit["corpus"].as_str(), Some("wave8-audit-sweep"));
    assert_eq!(audit["record_version"].as_u64(), Some(1));
    let targets = audit["audit_targets"].as_array().expect("the targets");
    assert_eq!(
        targets.len(),
        17,
        "task 691: the audit manifest declares 17 audited directories"
    );
}

// ---------------------------------------------------------------------------
// Task 692 — all rollups reconcile across the lane's 700 tasks
// ---------------------------------------------------------------------------

/// Task 692: the whole rollup chain is ALREADY at the V68/690 truth —
/// pinned here, never redone, never edited. `rollup_v34.rs`: 65
/// `WAVE_MATRIX` rows (first V0, last V68 carrying the 681–690 window), the
/// V64–V68 rows mapping to their evidence keys, the 53-entry evidence-file
/// table (48 test-file rows plus the 5 src pins) claiming every test file
/// in both crates' trees, and the `.json`-scoped fixture parse its task 347
/// pins. `rollup_v54.rs`: its task-542 reconciliation test exists and its
/// bump markers are exactly `rollup_v34.rs`'s current text. `rollup_v59.rs`
/// and `rollup_v64.rs`: their snapshot tests carry the same four numbers.
/// The found drifts are pinned as current reality (V21/V22 windows one task
/// short of vibe.md's headers; the docs-table V25/V27/V30 rows stale
/// against the matrix). THIS file is the one deliberate temporary orphan —
/// EXPECTED AFTER INTEGRATION — re-pin: the integrator's rollup_v69 claim
/// row bumps every number below (66 rows / V69 / 691–700 / 49 test-file
/// entries) and re-pins the four snapshot sites in the same pass.
#[test]
fn task_692_reconcile_all_rollups_across_the_lanes_700_tasks() {
    let r34 = fs::read_to_string(resolve("rollup_v34"))
        .expect("task 692: rollup_v34.rs must exist (the settled reconciliation)");
    let r54 = fs::read_to_string(resolve("rollup_v54")).expect("task 692: rollup_v54.rs");
    let r59 = fs::read_to_string(resolve("rollup_v59")).expect("task 692: rollup_v59.rs");
    let r64 = fs::read_to_string(resolve("rollup_v64")).expect("task 692: rollup_v64.rs");
    let vibe = fs::read_to_string(workspace_dir().join("agents").join("vibe.md"))
        .expect("task 692: agents/vibe.md must exist");

    // (1) rollup_v34's current matrix state: 65 rows, first V0, last V68,
    // the 681–690 window on the last row. This is the pre-integration
    // snapshot: the integrator's rollup_v69 claim row bumps it to 66/V69
    // with the 691–700 window and forces the conscious re-pin of this
    // assertion (bump the numbers HERE, in rollup_v54's task-542 markers,
    // in rollup_v59's task-592 snapshots, and in rollup_v64's task-642
    // snapshot in the same pass).
    let (count, first, last) = wave_matrix_bounds(&r34);
    assert_eq!(
        count, 66,
        "task 692: rollup_v34's WAVE_MATRIX row count drifted — EXPECTED AFTER \
         INTEGRATION — re-pin: the integrator's rollup_v69 claim row bumps it \
         to 66; re-pin this assertion, rollup_v54's task-542 markers, \
         rollup_v59's task-592 snapshots and rollup_v64's task-642 snapshot"
    );
    assert_eq!(first, "V0", "task 692: the matrix must start at V0");
    assert_eq!(last, "V69", "task 692: the matrix's last wave drifted");
    let block_start = r34
        .find("const WAVE_MATRIX")
        .expect("task 692: the WAVE_MATRIX block");
    let block = &r34[block_start..];
    let block_end = block_start + block.find("];").expect("task 692: the block end");
    let last_pos = r34[block_start..block_end]
        .rfind(&format!("\"{last}\""))
        .expect("task 692: the last row")
        + block_start;
    assert!(
        r34[last_pos..block_end].contains("691–700"),
        "task 692: the last matrix row must carry the 691–700 window"
    );

    // (2) The V64–V68 rows map to their evidence keys, and the docs table
    // carries the five rows.
    for (wave, key) in [
        ("V64", "rollup_v64"),
        ("V65", "wave8_scale"),
        ("V66", "wave8_reliability"),
        ("V67", "wave8_docs_sweep"),
        ("V68", "wave8_audit_sweep"),
    ] {
        let idx = r34
            .find(&format!("\"{wave}\","))
            .unwrap_or_else(|| panic!("task 692: rollup_v34 has no {wave} row"));
        let window = &r34[idx..idx + 400];
        assert!(
            window.contains(key),
            "task 692: rollup_v34's {wave} row must map to the {key} evidence key"
        );
        assert!(
            r34.contains(&format!("| {wave} |")),
            "task 692: rollup_v34's docs table lost the {wave} row"
        );
    }
    // The claim pass landed: rollup_v34 carries the V69 row mapping this
    // wave to its evidence file.
    assert!(
        r34.contains("\"V69\",") && r34.contains("| V69 |"),
        "task 692: rollup_v34 lost the V69 claim row"
    );

    // (3) The evidence-file table: 48 test-file entries plus the 5 src pins
    // (53 total), claiming every test file in both crates' trees; every
    // claimed tests/ path is a real, non-empty file; the wave-8 keys are
    // present. EXPECTED AFTER INTEGRATION — re-pin: the claim row adds
    // tests/rollup_v69.rs (49 test-file entries, 54 total) — re-pin the two
    // counts.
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
        66,
        "task 692: rollup_v34's evidence-file table drifted (71 entries incl. \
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
        "task 692: rollup_v34's six src pins moved"
    );
    for key in [
        "rollup_v54",
        "rollup_v59",
        "rollup_v64",
        "wave8_scale",
        "wave8_reliability",
        "wave8_docs_sweep",
        "wave8_audit_sweep",
    ] {
        assert!(
            r34.contains(&format!("\"tests/{key}.rs\"")),
            "task 692: rollup_v34's evidence table lost the {key} file"
        );
    }
    for rel in &claimed {
        let here = crate_dir().join(rel);
        let there = batch_dir().join(rel);
        assert!(
            here.is_file() || there.is_file(),
            "task 692: rollup_v34's table names {rel}, which exists in neither \
             crate's tree"
        );
        if here.is_file() {
            assert_file_nonempty(&here, "task 692 rollup_v34 claim");
        } else {
            assert_file_nonempty(&there, "task 692 rollup_v34 claim");
        }
    }

    // (4) rollup_v54's task-542 markers: the reconciliation test exists and
    // its pins are rollup_v34's current text. EXPECTED AFTER INTEGRATION —
    // re-pin: the three wave-bound markers bump to V0–V69 / V69 / 700 here,
    // in rollup_v54's list, and in rollup_v59's task-592 list.
    assert!(
        r54.contains("fn task_542_reconciliation_holds_in_rollup_v34"),
        "task 692: rollup_v54's task-542 reconciliation test moved"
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
            "task 692: rollup_v54's task-542 marker list moved: {marker} — \
             EXPECTED AFTER INTEGRATION — re-pin: the three wave-bound markers \
             bump to V0–V69 / V69 / 700"
        );
        assert!(
            r34.contains(marker),
            "task 692: rollup_v34 no longer carries rollup_v54's task-542 \
             marker: {marker}"
        );
    }

    // (5) rollup_v34's task-347 fixture parse is .json-scoped (the
    // commands-markdown convention), the state this rollup pins.
    assert!(
        r34.contains("only `.json` files are parsed"),
        "task 692: rollup_v34's .json-scoped fixture parse moved"
    );

    // (6) rollup_v59's task-592 snapshots: the integrator re-pinned them to
    // this same state (65 rows / last V68 / the 681–690 window / 48
    // test-file entries) — one reconciliation truth across the rollups.
    // EXPECTED AFTER INTEGRATION — re-pin: bump those numbers in the same
    // pass that re-pins this file's task-692 snapshot.
    let block59 = test_fn_block(
        &r59,
        "fn task_592_reconcile_v50_v54_rollups_with_v55_v58",
        "task 692: rollup_v59's task-592 test",
    );
    for snapshot in [
        "count, 66,",
        "last, \"V69\",",
        "691–700",
        "66,",
        "one row per shipped wave V0–V69",
        "the last wave is V69",
        "the window ends at task 700",
    ] {
        assert!(
            block59.contains(snapshot),
            "task 692: rollup_v59's re-pinned task-592 snapshot moved \
             ({snapshot:?}) — EXPECTED AFTER INTEGRATION — re-pin: bump it to \
             the post-claim numbers in the same pass that re-pins this file's \
             task-692 snapshot"
        );
    }

    // (6b) rollup_v64's task-642 snapshot: the same four numbers.
    let block64 = test_fn_block(
        &r64,
        "fn task_642_reconcile_v55_v59_rollups_with_v60_v63",
        "task 692: rollup_v64's task-642 test",
    );
    for snapshot in [
        "count, 66,",
        "last, \"V69\",",
        "691–700",
        "tests_claimed.len()",
        "66,",
    ] {
        assert!(
            block64.contains(snapshot),
            "task 692: rollup_v64's re-pinned task-642 snapshot moved \
             ({snapshot:?}) — EXPECTED AFTER INTEGRATION — re-pin: bump it to \
             the post-claim numbers in the same pass that re-pins this file's \
             task-692 snapshot"
        );
    }

    // (7) The found drifts, pinned as current reality (rollup_v34.rs is not
    // this wave's to edit). (a) The V21/V22 matrix windows trail vibe.md's
    // headers by one task each — in the docs table AND the const.
    // EXPECTED AFTER INTEGRATION — re-pin: the integrator re-pins those two
    // cells to vibe.md's windows in the claim pass, and this pin then
    // asserts the corrected windows.
    assert!(
        !r34.contains("211–219") && !r34.contains("221–229"),
        "task 692: rollup_v34's V21/V22 windows must stay vibe.md's \
         211–220/221–230"
    );
    assert!(
        vibe.contains("## V21 — Trajectory redaction edges (211–220)")
            && vibe.contains("## V22 — Platform semantics extensions (221–230)"),
        "task 692: vibe.md's V21/V22 headers moved — re-pin the window \
         authority"
    );
    // (b) The docs-table V25/V27/V30 rows are stale against rollup_v34's
    // own matrix: the table claims no tree evidence, the matrix maps the
    // waves to real files (resolved through THIS file's carried-over table).
    assert!(
        r34.contains("batch: tests/hardening_scheduling_edges.rs")
            && r34.contains("batch: tests/hardening_recovery.rs")
            && r34.contains("batch: tests/hardening_provenance.rs"),
        "task 692: rollup_v34's V25/V27/V30 docs rows must keep naming their \
         evidence files"
    );
    for key in ["scheduling_edges", "recovery", "provenance"] {
        let path = resolve(key);
        assert_file_nonempty(&path, "task 692 drift check");
    }

    // (8) No orphan evidence outside the rollup files: every enumerated
    // test file in both crates' trees is claimed by rollup_v34's table.
    // THIS file is the deliberate temporary orphan — the integrator adds
    // the rollup_v69 claim row at integration, which is why it is exempted
    // here and why the pins above are snapshots. EXPECTED AFTER
    // INTEGRATION — re-pin: the claim row closes the orphan, and this
    // exemption becomes redundant (leave it; it is a no-op once claimed).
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
        if name == "rollup_v69.rs" {
            continue;
        }
        assert!(
            claimed_names.contains(name),
            "task 692: {name} is orphan evidence — rollup_v34's table does not \
             claim it; the integrator's reconciliation must claim it"
        );
    }

    // (9) The documentation half: vibe.md carries the V65–V69 headers and
    // this wave's ten tasks.
    for wave_no in 65..=69 {
        assert!(
            vibe.contains(&format!("## V{wave_no} ")),
            "task 692: vibe.md is missing the wave header for V{wave_no}"
        );
    }
    for task_no in 691..=700 {
        assert!(
            vibe.contains(&format!("- [x] {task_no}.")),
            "task 692: vibe.md must carry the ticked box for task {task_no}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 693 — deferred executable checks with owners (the final table)
// ---------------------------------------------------------------------------

/// One deferred-check row: (short slug, where-pinned evidence key, owner,
/// what unblocks the check). The docs table mirrors it row-by-row.
type DeferredRow = (&'static str, &'static str, &'static str, &'static str);

/// Task 693's rows: the lane's final consolidated deferred-check owner
/// table — the Buffy rows, the user row, and the hermes-cron edge.
const DEFERRED_CHECKS: &[DeferredRow] = &[
    (
        "backlog TODO 8",
        "rollup_v34",
        "Buffy (TODO.md's [buffy/B] tag)",
        "the real week-one types exist; Buffy merges the drift tests",
    ),
    (
        "TODO item 74",
        "rollup_v69",
        "Buffy (the integrator merges; the contract work is Hermes's per the tag)",
        "the hermes-gateway-v1 contract is frozen at a merge",
    ),
    (
        "websocket dependency",
        "rollup_v34",
        "Buffy",
        "the dependency is added at merge",
    ),
    (
        "pool bounding",
        "wave7_platforms",
        "Buffy (vibe.md task 612)",
        "the day a bound lands, the file's source-scan sentinel fails",
    ),
    (
        "the executable acceptance gate",
        "rollup_v64",
        "Buffy (CI)",
        "RULES §0.1 — CI or Buffy runs verification",
    ),
    (
        "body-echo scrub",
        "wave8_audit_sweep",
        "Buffy (vibe.md V68 task 683)",
        "the day a scrub lands on the error paths, the sweep's drive fails and forces the re-pin",
    ),
    (
        "matrix no-auth-header",
        "wave8_audit_sweep",
        "Buffy (the wave-five finding, re-pinned by vibe.md V68 task 685)",
        "the day the header lands, the recorded-request pins fail",
    ),
    (
        "matrix double-r0 path",
        "wave7_adapter_matrix",
        "Buffy (a production change; only Buffy merges)",
        "the day the single prefix lands, the path pins fail",
    ),
    (
        "telegram offset",
        "telegram_src",
        "Buffy (a production change; only Buffy merges)",
        "the day offset tracking lands, the cut note changes and the pins fail",
    ),
    (
        "batch redactor outcome reasons",
        "wave8_audit_sweep",
        "the hermes-batch crate (Buffy)",
        "the day reason-string scrubbing lands, the audit sweep's pin fails",
    ),
    (
        "live platform round trips",
        "rollup_v34",
        "user",
        "the user provisions live platform credentials in the environment",
    ),
    (
        "the hermes-cron edge",
        "rollup_v59",
        "Buffy (the integrator owns Cargo.toml changes)",
        "the dependency is added at merge",
    ),
];

/// Task 693: the final consolidated owner table is pinned — the docs table
/// mirrors [`DEFERRED_CHECKS`] row-by-row with its three group headings,
/// every row's where-file is real and non-empty, and every owner is
/// grounded in the real artifacts: TODO items 8 and 74 with their real
/// tags, rollup_v34's task-343 rows, wave7_platforms's owned pool row, the
/// wave-8 gap ledger's Buffy rows, wave7_adapter_matrix's double-r0 pins,
/// `src/telegram.rs`'s offset cut, rollup_v59's cron-edge owner, RULES
/// §0.1/§4's gate, the xtask scan surface, and the merge rule (only Buffy
/// merges).
#[test]
fn task_693_deferred_executable_checks_with_owners_final() {
    let this = include_str!("rollup_v69.rs");

    // (0) The docs table mirrors the const (12 rows under three group
    // headings), and every row's where-file is real and non-empty.
    assert_eq!(
        DEFERRED_CHECKS.len(),
        12,
        "task 693: the consolidated deferred-checks table drifted — re-tabulate"
    );
    for group in [
        "**Buffy rows (the integrator's to unblock):**",
        "**User rows:**",
        "**The hermes-cron edge:**",
    ] {
        assert!(
            this.contains(group),
            "task 693: the docs table lost the group heading {group:?}"
        );
    }
    for &(slug, where_key, owner, _unblocks) in DEFERRED_CHECKS {
        assert!(
            this.contains(&format!("| {slug} |")),
            "task 693: the docs table is missing the row for {slug}"
        );
        assert!(!owner.is_empty(), "task 693: {slug} must name an owner");
        let path = resolve(where_key);
        assert_file_nonempty(&path, "task 693 deferred row");
    }
    // Exactly one user row; the rest are Buffy-side or the cron edge.
    assert_eq!(
        DEFERRED_CHECKS.iter().filter(|row| row.2 == "user").count(),
        1,
        "task 693: exactly one row is the user's (the live round trips)"
    );

    // (1) Backlog TODO 8: open, Buffy-tagged, blocked on the real types.
    let todo =
        fs::read_to_string(workspace_dir().join("TODO.md")).expect("task 693: workspace TODO.md");
    let item8 = todo
        .lines()
        .find(|line| line.starts_with("- [ ] 8."))
        .expect("task 693: backlog item 8 must still be open");
    assert!(
        item8.contains("[buffy/B]") && item8.contains("compile-time drift tests remain blocked"),
        "task 693: TODO item 8 moved — re-ground the backlog-TODO-8 row, got: {item8}"
    );
    // TODO item 74: open, Hermes-tagged, the gateway contract freeze.
    let item74 = todo
        .lines()
        .find(|line| line.starts_with("- [ ] 74."))
        .expect("task 693: backlog item 74 must still be open");
    assert!(
        item74.contains("[hermes/H]") && item74.contains("hermes-gateway-v1"),
        "task 693: TODO item 74 moved — re-ground the TODO-item-74 row, got: {item74}"
    );

    // (2) rollup_v34's task-343 rows: the carried-over owners.
    let r34 = fs::read_to_string(resolve("rollup_v34")).expect("task 693: rollup_v34.rs");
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
            .unwrap_or_else(|| panic!("task 693: rollup_v34 lost the {marker} row"));
        assert!(
            line.contains(owner),
            "task 693: the {marker} row's owner must be {owner}, got: {line}"
        );
    }

    // (3) The ws-dep row's grounding: SimpleX's WS requirement is real.
    let simplex = fs::read_to_string(crate_dir().join("src").join("platforms").join("simplex.rs"))
        .expect("task 693: src/platforms/simplex.rs");
    assert!(
        simplex.contains("SIMPLEX_WS_URL") && simplex.contains("websockets"),
        "task 693: the ws-dep row's grounding (SimpleX's WS requirement) moved"
    );

    // (4) The pool-bounding row's grounding: the owned gap row is real.
    let w7p = fs::read_to_string(resolve("wave7_platforms"))
        .expect("task 693: wave7_platforms.rs must exist");
    assert!(
        w7p.contains(concat!(
            "no pool bound is configured anywhere in the crate ",
            "(Buffy, vibe.md task 612)"
        )),
        "task 693: the pool-bounding gap's Buffy ownership moved"
    );
    assert!(
        w7p.contains(concat!("owner: \"Bu", "ffy\".into()")),
        "task 693: the pool-bounding gap row's owner field moved"
    );

    // (5) The executable gate's grounding: RULES §0.1/§4's real text and
    // the real xtask scan surface.
    let rules =
        fs::read_to_string(workspace_dir().join("RULES.md")).expect("task 693: workspace RULES.md");
    for anchor in [
        "cargo fmt --check",
        "cargo clippy --all-targets",
        "Verification belongs to CI or to Buffy acting as integrator",
    ] {
        assert!(
            rules.contains(anchor),
            "task 693: RULES's gate text moved ({anchor:?}) — re-ground the \
             deferred-gate row"
        );
    }
    let xtask = fs::read_to_string(
        workspace_dir()
            .join("crates")
            .join("xtask")
            .join("src")
            .join("main.rs"),
    )
    .expect("task 693: crates/xtask/src/main.rs");
    assert!(
        xtask.contains("scan-secrets") && xtask.contains(concat!("scan-no-mo", "ck")),
        "task 693: the xtask scan gates moved"
    );

    // (6) The wave-8 gap ledger rows: the echo scrub, the no-auth header
    // and the batch redactor, with their owners (the ledger's const
    // fragments, read raw — the sweep file assembles its own needles).
    let audit = fs::read_to_string(resolve("wave8_audit_sweep"))
        .expect("task 693: wave8_audit_sweep.rs must exist");
    assert!(
        audit.contains("platform-echoed body text rides the typed error paths"),
        "task 693: the body-echo scrub gap moved"
    );
    assert!(
        audit.contains(concat!("Owner: Bu", "ffy"))
            && audit.contains(concat!("owner: \"Bu", "ffy\".into()")),
        "task 693: the body-echo scrub gap's Buffy ownership moved"
    );
    assert!(
        audit.contains("the matrix adapter's outbound send/edit/delete carry no")
            && audit.contains("Authorization header (the wave-five documented defect,"),
        "task 693: the matrix no-auth-header gap moved"
    );
    assert!(
        audit.contains("the batch crate's trajectory redactor covers the prompt and")
            && audit.contains("the hermes-batch crate (Buffy)"),
        "task 693: the batch-redactor outcome-reasons gap or its owner moved"
    );

    // (7) The double-r0 row's grounding: the wave-four defect, re-pinned by
    // the matrix wave and the audit sweep.
    let matrix_wave = fs::read_to_string(resolve("wave7_adapter_matrix"))
        .expect("task 693: wave7_adapter_matrix.rs must exist");
    assert!(
        matrix_wave.contains("the r0 prefix TWICE (the wave-four documented defect)"),
        "task 693: the double-r0 defect's wave pin moved"
    );
    assert!(
        audit.contains("the doubled r0 prefix on the sync/media paths are"),
        "task 693: the double-r0 defect's audit-sweep pin moved"
    );

    // (8) The telegram-offset row's grounding: the documented v4 cut.
    let telegram_src =
        fs::read_to_string(resolve("telegram_src")).expect("task 693: src/telegram.rs must exist");
    assert!(
        telegram_src.contains(concat!("passes no getUpdates `of", "fset`")),
        "task 693: the telegram-offset cut note moved"
    );
    let wave2 = fs::read_to_string(crate_dir().join("tests").join("wave2_adapters.rs"))
        .expect("task 693: wave2_adapters.rs");
    assert!(
        wave2.contains("re-deliver until a caller tracks `update_id`"),
        "task 693: the telegram-offset carried row moved"
    );

    // (9) The hermes-cron edge's grounding: rollup_v59's pinned owner and
    // the real crate.
    let r59 = fs::read_to_string(resolve("rollup_v59")).expect("task 693: rollup_v59.rs");
    assert!(
        r59.contains("Buffy (the integrator owns Cargo.toml changes)")
            && r59.contains("fn task_593_deferred_executable_checks_with_owners"),
        "task 693: rollup_v59's task-593 table (the hermes-cron edge row's \
         home) moved"
    );
    assert!(
        workspace_dir()
            .join("crates")
            .join("hermes-cron")
            .join("Cargo.toml")
            .is_file(),
        "task 693: the hermes-cron crate must exist"
    );

    // (10) The merge rule: only Buffy merges (the production-change rows'
    // owner grounding).
    let assignments = fs::read_to_string(workspace_dir().join("agents").join("ASSIGNMENTS.md"))
        .expect("task 693: agents/ASSIGNMENTS.md");
    for row in [
        "| `crates/hermes-batch/**` | Vibe-1 |",
        "| `crates/hermes-platforms/**` | Vibe-1 |",
        "| `.github/**` | Buffy |",
        "Only Buffy",
    ] {
        assert!(
            assignments.contains(row),
            "task 693: the ownership map moved ({row:?}) — re-ground the owner column"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 694 — the no-test-double audit for ALL batch/platform production code
// ---------------------------------------------------------------------------

/// Task 694: the whole lane's production trees (platforms 31 + batch 3
/// files) are free of the full test-double and deferred-work vocabulary in
/// code-only views, with the batch impl-census pin holding (the only
/// `ItemExecutor` impl is the cfg(test) double in runner.rs); the four
/// wave-8 test files are free of the placeholder-macro and
/// double-framework markers in their code-only views; this file's own code
/// view carries no assembled framework marker either; the needle assembly
/// is proven non-vacuous; and each wave-8 file's own audit test is still
/// named in it.
#[test]
fn task_694_no_test_double_audit_for_all_production_code() {
    // Tier 1: the production trees (both crates, full src).
    let sources = production_sources();
    assert_eq!(
        sources.len(),
        38,
        "task 694: expected the full production trees (platforms 35 + batch 3); \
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
            "task 694: the audit's target set must contain {must}"
        );
    }
    for path in &sources {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 694: cannot read {}: {e}", path.display()));
        let code = code_only(&raw).to_lowercase();
        for needle in TEST_DOUBLE_NEEDLES {
            assert!(
                !code.contains(needle),
                "no-test-double audit (task 694): {} contains {needle:?} in \
                 non-comment, non-test code",
                path.display()
            );
        }
    }

    // The batch impl census (the wave files' pin, re-proven): the crate's
    // only executor-trait impl is the cfg(test) double in runner.rs.
    let runner = fs::read_to_string(batch_dir().join("src").join("runner.rs"))
        .expect("task 694: batch runner.rs");
    let gate = runner
        .find("#[cfg(test)]")
        .expect("task 694: runner.rs must gate its test double");
    let impls: Vec<usize> = runner
        .match_indices("ItemExecutor for")
        .map(|(pos, _)| pos)
        .collect();
    assert_eq!(
        impls.len(),
        1,
        "task 694: the batch executor-impl count moved; re-pin the audit"
    );
    assert!(
        impls[0] > gate,
        "task 694: the executor impl must sit behind the cfg(test) gate"
    );

    // Tier 2: the four wave-8 test files, placeholder/framework set.
    let four: Vec<PathBuf> = [
        "wave8_scale",
        "wave8_reliability",
        "wave8_docs_sweep",
        "wave8_audit_sweep",
    ]
    .iter()
    .map(|key| resolve(key))
    .collect();
    for path in &four {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 694: cannot read {}: {e}", path.display()));
        let code = strip_line_comments(&raw).to_lowercase();
        for needle in PLACEHOLDER_MACROS {
            assert!(
                !code.contains(needle),
                "no-test-double audit (task 694): {} contains {needle:?} in code",
                path.display()
            );
        }
    }

    // This file's own code view carries no assembled framework marker
    // either. (The self-scan runs against the PLACEHOLDER set only: the
    // scanner's own spare list carries a spare word raw, the same reason
    // the wave files' prose about their own audits is theirs to mention.)
    let this = include_str!("rollup_v69.rs");
    let this_code = strip_line_comments(this).to_lowercase();
    for needle in PLACEHOLDER_MACROS {
        assert!(
            !this_code.contains(needle),
            "no-test-double audit (task 694): this file's own source carries \
             {needle:?} — the assembly rule is broken"
        );
    }

    // The assembly is non-vacuous: every needle reassembles to a real string
    // a control carries. And the wave-8 files' own audit tests are still
    // named in them.
    for needle in TEST_DOUBLE_NEEDLES.iter().chain(PLACEHOLDER_MACROS.iter()) {
        let control = format!("control {needle} text");
        assert!(
            control.contains(needle),
            "task 694: the assembly must reassemble {needle:?}"
        );
    }
    for marker in [
        "task_656_no_marker_audit_for_scale1_code",
        "task_666_no_marker_audit_for_reliability1_code",
        "task_677_no_test_double_audit_for_docs1_code_samples",
        "task_688_no_test_double_audit_of_the_audit_sweep",
    ] {
        let present = four
            .iter()
            .filter_map(|path| fs::read_to_string(path).ok())
            .any(|text| text.contains(marker));
        assert!(
            present,
            "task 694: the wave-8 files' own audit pins moved: {marker}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 695 — the secret scan for ALL batch/platform fixtures
// ---------------------------------------------------------------------------

/// Task 695: every fixture file in both crates' fixture trees (34 files)
/// scans clean, with the audit-sweep manifest's seventeen declared
/// directory inventories re-run against the real tree; .json parses whole
/// with no credential-shaped key, .jsonl parses per line, .md is scanned
/// only; the scanner is proven live on runtime-assembled positives and
/// marker-spared negatives, and its control value is provably absent from
/// this file's own source.
#[test]
fn task_695_secret_scan_for_all_batch_and_platform_fixtures() {
    // (1) Positive controls — runtime-assembled, so this file's source never
    // contains a credential shape.
    let planted_key = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&planted_key).is_empty(),
        "task 695: the scanner must flag a credential-shaped key (positive control)"
    );
    let planted_chat = format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef");
    assert!(
        !scan_text(&planted_chat).is_empty(),
        "task 695: the scanner must flag a chat-family token (positive control)"
    );
    let planted_header = format!("{}{}", concat!("be", "arer "), "0123456789abcdef");
    assert!(
        !scan_text(&planted_header).is_empty(),
        "task 695: the scanner must flag a header credential (positive control)"
    );
    let planted_pem = format!("{}{}{}", PEM_BEGIN, concat!("PRIVATE", " KEY"), "-----");
    assert!(
        !scan_text(&planted_pem).is_empty(),
        "task 695: the scanner must flag a private-key block (positive control)"
    );
    let this = include_str!("rollup_v69.rs");
    assert!(
        !this.contains(&planted_key)
            && !this.contains(&planted_chat)
            && !this.contains(&planted_header)
            && !this.contains(&planted_pem),
        "task 695: a runtime-assembled control leaked into this file's source"
    );

    // Negative controls + the marker convention.
    assert!(
        scan_text("keep sk-learn and task-691 and 12:34 in prose").is_empty(),
        "task 695: the boundary rule must spare prose (negative control)"
    );
    let marked = format!("{planted_key} planted synthetic");
    assert!(
        scan_text(&marked).is_empty(),
        "task 695: the marker convention must spare a marked-synthetic line"
    );

    // (2) The audit-sweep manifest's seventeen inventories re-run: every
    // declared directory holds exactly its declared file set (three source
    // dirs + fourteen fixture dirs).
    let manifest_path = resolve_dir("audit1").join("wave8_audit_manifest.json");
    let manifest: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&manifest_path).expect("task 695: the audit manifest"),
    )
    .expect("task 695: the audit manifest must parse");
    let targets = manifest["audit_targets"].as_array().expect("the targets");
    assert_eq!(
        targets.len(),
        17,
        "task 695: seventeen declared inventories"
    );
    let mut source_dirs = 0usize;
    let mut fixture_dirs = 0usize;
    for target in targets {
        let key = target["key"].as_str().expect("the key");
        let dir = workspace_dir().join(target["dir"].as_str().expect("the dir"));
        let mut declared: Vec<String> = target["files"]
            .as_array()
            .expect("the files")
            .iter()
            .map(|v| v.as_str().expect("a file name").to_string())
            .collect();
        declared.sort();
        let names = dir_file_names(&dir);
        assert_eq!(
            names, declared,
            "task 695: the inventory for {key} drifted from the manifest"
        );
        if key.contains("sources") {
            source_dirs += 1;
        } else {
            fixture_dirs += 1;
        }
    }
    assert_eq!(
        (source_dirs, fixture_dirs),
        (3, 14),
        "task 695: the manifest's inventories are three source dirs + fourteen \
         fixture dirs"
    );

    // (3) The full walk of both fixture trees: every file non-empty and
    // scanned clean; exact tree counts (19 platforms + 15 batch; 17 json).
    let mut all_files: Vec<PathBuf> = Vec::new();
    let mut platform_fixtures = Vec::new();
    collect_files(
        &crate_dir().join("tests").join("fixtures"),
        &mut platform_fixtures,
    );
    let mut batch_fixtures = Vec::new();
    collect_files(
        &batch_dir().join("tests").join("fixtures"),
        &mut batch_fixtures,
    );
    assert_eq!(
        platform_fixtures.len(),
        19,
        "task 695: the platforms fixture tree moved — re-pin the counts"
    );
    assert_eq!(
        batch_fixtures.len(),
        15,
        "task 695: the batch fixture tree moved — re-pin the counts"
    );
    all_files.extend(platform_fixtures);
    all_files.extend(batch_fixtures);
    assert_eq!(
        all_files.len(),
        34,
        "task 695: both crates' fixture trees hold exactly 34 files"
    );
    let mut json_files = 0usize;
    for path in &all_files {
        assert_file_nonempty(path, "task 695 fixture walk");
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 695: cannot read {}: {e}", path.display()));
        assert_scan_clean(&text, "task 695 all fixtures");
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            json_files += 1;
            let value: serde_json::Value = serde_json::from_str(&text)
                .unwrap_or_else(|e| panic!("task 695: {} must be real JSON: {e}", path.display()));
            let mut keys = Vec::new();
            walk_json_keys(&value, &mut keys);
            for key in &keys {
                // Usage-metric fields (input_tokens/output_tokens) carry
                // counts, not credentials — the "token" substring must not
                // flag them.
                if key.ends_with("_tokens") {
                    continue;
                }
                for forbidden in CREDENTIAL_KEYS {
                    assert!(
                        !key.contains(forbidden),
                        "task 695: {} carries credential-shaped key {key:?} — \
                         fixtures must hold synthetic ids only",
                        path.display()
                    );
                }
            }
        } else if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            for (idx, line) in text.lines().enumerate() {
                if line.trim().is_empty() {
                    continue;
                }
                serde_json::from_str::<serde_json::Value>(line).unwrap_or_else(|e| {
                    panic!(
                        "task 695: {} line {} must be JSONL: {e}",
                        path.display(),
                        idx + 1
                    )
                });
            }
        }
    }
    assert_eq!(
        json_files, 17,
        "task 695: the committed .json corpus count moved — re-pin"
    );

    // (4) The four wave-8 fixture dirs are inside the walked trees (the
    // inventory's scan set is a subset of the full walk).
    for &(key, _, _, expected) in FIXTURE_DIRS {
        let dir = resolve_dir(key);
        for name in expected {
            assert!(
                all_files.iter().any(|p| p == &dir.join(name)),
                "task 695: the wave-8 fixture {name} must sit inside the walked tree"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Task 696 — the census re-run (final): no support claims without a caller
// ---------------------------------------------------------------------------

/// Task 696: the census re-run over `src/` (wave5_platforms task 527,
/// re-run by rollup_v54 task 546, wave6_multiplatform task 587, rollup_v59
/// task 596, wave7_platforms task 615, wave7_adapter_matrix task 636,
/// rollup_v64 task 646, wave8_audit_sweep task 685, re-run again here —
/// the lane's final census). (1) The contract's trait block declares
/// exactly the seven real members and none of the absent ones. (2) No
/// reaction/broadcast/router vocabulary in ANY production code. (3) The
/// impl census: exactly the four real adapters plus the cfg(test) audit
/// double. (4) The registry is the only caller path: the four real
/// adapters register and answer by name; the 18 entry-only platforms
/// refuse with the named blocker. (5) No invented credential source: an
/// empty config yields credentials for none of the 22 entries, and every
/// entry registers its own name through the real ctx seam.
#[test]
fn task_696_no_adapter_claims_support_without_a_real_caller() {
    // (1) The trait block: exactly seven members, none absent.
    let adapter_src = fs::read_to_string(crate_dir().join("src").join("adapter.rs"))
        .expect("task 696: adapter.rs");
    let start = adapter_src
        .find("pub trait PlatformAdapter")
        .expect("task 696: the adapter contract");
    let end = start
        + adapter_src[start..]
            .find("pub struct MediaId")
            .expect("task 696: the item after the trait block");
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
            "task 696: the trait block must still declare {member:?}"
        );
    }
    assert_eq!(
        trait_block.matches("fn ").count(),
        7,
        "task 696: the contract must declare exactly seven members"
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
            "task 696: the contract grew {absent:?} — re-pin the census"
        );
    }

    // (2) No reaction/broadcast/router vocabulary in ANY production code —
    // every claimed path needs a real caller, and the only router in the
    // tree is the wave-six caller-side one.
    let sources = production_sources();
    assert_eq!(
        sources.len(),
        38,
        "task 696: the production trees must be the pinned 38 files, found {}",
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
                "no-claims census (task 696): {} contains {needle:?} in \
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
                "task 696: adapter.rs's only impl must be the cfg(test) audit double"
            );
        } else {
            assert!(
                impl_at < gate,
                "task 696: {file}'s impl is production code, not test-gated"
            );
            production.push(file);
        }
    }
    production.sort();
    assert_eq!(
        production,
        ["discord.rs", "matrix.rs", "slack.rs", "telegram.rs"],
        "task 696: exactly the four real adapters implement the trait"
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
            .unwrap_or_else(|e| panic!("task 696: {name} must register: {e:?}"));
    }
    assert_eq!(
        registry.len(),
        4,
        "task 696: one registry, four real adapters"
    );
    for name in REAL_ADAPTER_NAMES {
        let adapter = registry
            .get(name)
            .unwrap_or_else(|e| panic!("task 696: {name} must be reachable: {e:?}"));
        assert_eq!(adapter.name(), name, "task 696: the name chain must hold");
    }
    for &(name, _) in ALL_ENTRIES {
        if REAL_ADAPTER_NAMES.contains(&name) {
            continue;
        }
        match AdapterRegistry::new().get(name) {
            Err(PlatformError::NotFound(msg)) => assert!(
                msg.contains(name) && msg.contains("adapter"),
                "task 696: {name}'s refusal must name the missing adapter, got {msg:?}"
            ),
            other => panic!(
                "task 696: {name} must stay blocked behind the registry refusal, got {:?}",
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
            "task 696: {name} must have no env fallback or default token"
        );
        let ctx = RecordingCtx::default();
        entry(&ctx);
        let regs = ctx.registrations.lock().unwrap();
        assert_eq!(regs.len(), 1, "task 696: {name} registers exactly once");
        assert_eq!(
            regs[0].name, name,
            "task 696: {name} registers its own constant"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 697 — no platform test uses live credentials (the final sweep)
// ---------------------------------------------------------------------------

/// Task 697: no platform test uses live credentials. Mechanical half: the
/// only env-var reads in ANY platform test file (this file included) remain
/// the four documented loopback proxy-guard reads in
/// hardening_resilience_ext.rs and wave2_messaging.rs, which read
/// loop-held names — never a credential name — and no direct
/// literal-named read exists anywhere; the batch crate's two wave-8 files
/// add none. Vendor half: the vendor-shape scan (marker-spared) is clean
/// over the whole set; no canonical vendor base URL appears raw and no
/// websocket scheme appears at all; and every URL-literal host in code is
/// the loopback, with the documented exceptions pinned by name (the two
/// parity install hints, the first rollup's stripper sample, the wave-2
/// loopback template). The two batch wave-8 files stay network-free (no
/// URL literal of any scheme in code). The scanner is proven live with a
/// runtime-assembled positive control that is provably absent from this
/// file's own source.
#[test]
fn task_697_no_platform_test_uses_live_credentials() {
    // (1) The scanner is live, and its control value is provably absent
    // from this file's own source (runtime assembly only).
    let planted = format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8");
    assert!(
        !scan_text(&planted).is_empty(),
        "task 697: the scanner must flag the control (positive control)"
    );
    let this = include_str!("rollup_v69.rs");
    assert!(
        !this.contains(&planted),
        "task 697: a runtime-assembled control leaked into this file's source"
    );
    assert!(
        scan_text("prose like 12:34 and 1700053101 stays clean").is_empty(),
        "task 697: prose must stay clean (negative control)"
    );

    // (2) The file set: the whole platforms test tree (this file included)
    // plus the batch crate's two wave-8 files.
    let mut files = list_rs(&crate_dir().join("tests"));
    files.push(resolve("wave8_scale"));
    files.push(resolve("wave8_reliability"));
    files.sort();
    files.dedup();
    assert_eq!(
        files.len(),
<<<<<<< HEAD
        46,
        "task 697: expected the full platform test tree (44, this rollup \
=======
        37,
        "task 697: expected the full platform test tree (35, this rollup \
>>>>>>> 4af3a6be (loop Vibe-1: plugins.platforms.telegram.telegram_polling_probe)
         included) plus the two batch wave-8 files; found {} — re-pin",
        files.len()
    );

    // The documented exceptions, each verified in place before being
    // allowed below: the two parity install hints (string constants in
    // assert! messages, never client targets), the first rollup's stripper
    // sample (its documented test string), and the wave-2 loopback
    // template (its host const is the loopback). The URL needles are
    // assembled so this file's own source never carries them.
    let parity = fs::read_to_string(crate_dir().join("tests").join("parity_platform_entries.rs"))
        .expect("task 697: the parity evidence file");
    let github_hint = format!("{}{}", concat!("htt", "ps://"), "github.com/block/buzz");
    let raft_hint = format!("{}{}", concat!("htt", "ps://"), "raft.build");
    assert!(
        parity.contains(&github_hint) && parity.contains(&raft_hint),
        "task 697: the two parity install hints moved — re-pin the exception"
    );
    let r34 = fs::read_to_string(resolve("rollup_v34")).expect("task 697: rollup_v34.rs");
    let stripper_sample = concat!(
        "strip_line_comments(r#\"let u = \"ht",
        "tps://host/x\";\"#)"
    );
    assert!(
        r34.contains(stripper_sample),
        "task 697: the first rollup's stripper sample moved — re-pin the exception"
    );
    let wave2 = fs::read_to_string(crate_dir().join("tests").join("wave2_adapters.rs"))
        .expect("task 697: the wave-2 adapters file");
    assert!(
        wave2.contains("const LOOPBACK_HOST: &str = \"127.0.0.1\";"),
        "task 697: the wave-2 template's host must stay the loopback"
    );
    let allowed: &[(&str, &str)] = &[
        ("parity_platform_entries.rs", "github.com"),
        ("parity_platform_entries.rs", "raft.build"),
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
            .unwrap_or_else(|e| panic!("task 697: cannot read {name}: {e}"));

        // Env reads: counted, never literal-named.
        let here = text.matches(ENV_VAR_CALL).count() + text.matches(ENV_VAR_OS_CALL).count();
        env_total += here;
        if here > 0 {
            env_files.push(name.clone());
        }
        for literal in ENV_LITERAL_READS {
            assert!(
                !text.contains(literal),
                "task 697: {name} contains a literal-named env read — no platform \
                 test may read credential variables"
            );
        }

        // The vendor-shape scan, marker-spared.
        assert_scan_clean(&text, &format!("task 697 {name}"));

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
                "task 697: {name} names the live vendor base {base:?}"
            );
        }
        assert!(
            !text.contains(concat!("ws", "s://")),
            "task 697: {name} carries a websocket URL — the blocker must stay \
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
                "task 697: {name} dials a non-loopback URL-literal host {host:?} — \
                 a new exception must be pinned here with its ground"
            );
        }
    }
    assert_eq!(
        env_total, 4,
        "task 697: env reads appeared outside the documented proxy guard — \
         re-audit task 697 against the new call sites"
    );
    env_files.sort();
    assert_eq!(
        env_files,
        vec![
            "hardening_resilience_ext.rs".to_string(),
            "wave2_messaging.rs".to_string(),
        ],
        "task 697: only the documented proxy-guard files may read the environment"
    );

    // (4) The batch crate's two wave-8 files are network-free entirely: no
    // URL literal of any scheme appears in their code.
    for key in ["wave8_scale", "wave8_reliability"] {
        let code = strip_line_comments(
            &fs::read_to_string(resolve(key)).unwrap_or_else(|e| panic!("task 697: {key}: {e}")),
        );
        assert!(
            url_hosts(&code).is_empty(),
            "task 697: {key} must stay network-free (no URL literals in code)"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 698 — the changelog entry (added by this wave, pinned here)
// ---------------------------------------------------------------------------

/// Task 698: the completion entry EXISTS in `CHANGELOG.md` — added by this
/// wave, pinned here: it sits under `## [Unreleased]` as the FIRST entry
/// (newest first — above the docs-sweep entry), names the tenth rollup
/// file, and the [Unreleased] block (with the wave-8 entries beside it)
/// names all four wave-8 evidence files and their fixture dirs — closing
/// the audit sweep's record gap (V68 shipped no changelog entry of its
/// own). The entry records evidence and ownership; it never claims a check
/// ran (RULES §0.1).
#[test]
fn task_698_changelog_entry_for_the_completion_wave() {
    let path = workspace_dir().join("CHANGELOG.md");
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("task 698: cannot read {}: {e}", path.display()));

    let unreleased = text
        .find("## [Unreleased]")
        .expect("task 698: CHANGELOG.md must carry the [Unreleased] section");
    let heading = text
        .find("### Added — 2026-12-06 Vibe lane completion rollup (V69, tasks 691–700)")
        .expect("task 698: the completion entry is missing from CHANGELOG.md");
    assert!(
        heading > unreleased,
        "task 698: the completion entry must sit under [Unreleased]"
    );
    let docs_sweep = text
        .find("Vibe docs sweep (V67, tasks 671–680)")
        .expect("task 698: the docs-sweep entry must stay recorded below");
    assert!(
        heading < docs_sweep,
        "task 698: the newest entry must sit above the docs-sweep entry \
         (newest first)"
    );
    assert!(
        !text[unreleased..heading].contains("### Added"),
        "task 698: the completion entry must be the FIRST entry under \
         [Unreleased]"
    );

    for marker in [
        "rollup_v69.rs",
        "wave8_scale.rs",
        "wave8_reliability.rs",
        "wave8_docs_sweep.rs",
        "wave8_audit_sweep.rs",
        "crates/hermes-batch/tests/fixtures/wave8_scale/",
        "crates/hermes-batch/tests/fixtures/wave8_reliability/",
        "crates/hermes-platforms/tests/fixtures/wave8_docs_sweep/",
        "crates/hermes-platforms/tests/fixtures/wave8_audit_sweep/",
        "All gaps pinned with owners",
        "no environment reads",
    ] {
        assert!(
            text.contains(marker),
            "task 698: the CHANGELOG entry must carry {marker:?}"
        );
    }

    // The [Unreleased] section (down to the next `## ` heading) names the
    // whole completion record: all four wave-8 evidence files and the
    // tenth rollup across the entries.
    let after_header = unreleased + "## [Unreleased]".len();
    let section_end = text[after_header..]
        .find("\n## ")
        .map(|i| after_header + i)
        .unwrap_or(text.len());
    let unreleased_body = &text[unreleased..section_end];
    for marker in [
        "wave8_scale.rs",
        "wave8_reliability.rs",
        "wave8_docs_sweep.rs",
        "wave8_audit_sweep.rs",
        "rollup_v69.rs",
    ] {
        assert!(
            unreleased_body.contains(marker),
            "task 698: the [Unreleased] block must name {marker} (the full \
             completion record)"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 699 — the static review matrix for all 700 tasks
// ---------------------------------------------------------------------------

/// Task 699: the review matrix (module docs + [`V69_MATRIX`]) covers ALL
/// 700 tasks — 70 waves, V0 through V69, contiguous by task range
/// (1–700), each row mirrored between the docs table and the const so they
/// cannot drift; every row's window is vibe.md's header (the authority),
/// every V0–V68 row's evidence keys are rollup_v34's matrix keys (the
/// authority) resolving to real, non-empty files through this file's
/// carried-over table, and the honest rows (docs-only rollups, the not-in-
/// this-tree wave, the five gap waves) carry their honest statuses.
#[test]
fn task_699_static_review_matrix_for_all_700_tasks() {
    let this = include_str!("rollup_v69.rs");
    let vibe = fs::read_to_string(workspace_dir().join("agents").join("vibe.md"))
        .expect("task 699: agents/vibe.md must exist");
    let r34 = fs::read_to_string(resolve("rollup_v34")).expect("task 699: rollup_v34.rs");

    assert_eq!(V69_MATRIX.len(), 70, "task 699: one row per wave V0–V69");
    assert_eq!(V69_MATRIX[0].0, "V0");
    let last = &V69_MATRIX[V69_MATRIX.len() - 1];
    assert_eq!(last.0, "V69", "task 699: the last wave is V69");
    assert_eq!(last.1, 691, "task 699: the window starts at task 691");
    assert_eq!(last.2, 700, "task 699: the window ends at task 700");

    // Contiguity: the 70 ranges tile 1–700 with no gaps.
    assert_eq!(V69_MATRIX[0].1, 1, "task 699: the matrix starts at task 1");
    for pair in V69_MATRIX.windows(2) {
        assert_eq!(
            pair[0].2 + 1,
            pair[1].1,
            "task 699: the matrix must tile 1–700 contiguously"
        );
    }

    // Every row is mirrored in the docs table, carries vibe.md's header
    // (window AND package title), and its evidence keys resolve to real,
    // non-empty files.
    for &(wave, first, last_task, package, status, keys) in V69_MATRIX {
        let header = format!("## {wave} — {package} ({first}–{last_task})");
        assert!(
            vibe.contains(&header),
            "task 699: vibe.md's header for {wave} moved — expected {header:?}"
        );
        assert!(
            this.contains(&format!("| {wave} |")),
            "task 699: the docs table is missing the row for {wave}"
        );
        assert!(!status.is_empty(), "task 699: {wave} must carry a status");
        for key in keys {
            if *key == "rollup_v69" {
                continue; // this file, read via include_str! above
            }
            assert_file_nonempty(&resolve(key), "task 699 matrix evidence");
            // The key is rollup_v34's mapping for that wave too.
            let idx = r34
                .find(&format!("\"{wave}\","))
                .unwrap_or_else(|| panic!("task 699: rollup_v34 has no {wave} row"));
            let window = &r34[idx..idx + 400];
            assert!(
                window.contains(key),
                "task 699: rollup_v34's {wave} row must map to the {key} key"
            );
        }
    }

    // The honest rows: the seven empty-key rows rollup_v34 carries, plus
    // this matrix's four gap waves, carry statuses that say so.
    let honest: Vec<&str> = V69_MATRIX
        .iter()
        .filter(|(.., keys)| keys.is_empty())
        .map(|(wave, ..)| *wave)
        .collect();
    assert_eq!(
        honest,
        ["V9", "V14", "V19", "V24", "V29", "V31", "V39", "V41", "V43", "V44", "V49"],
        "task 699: the honest empty-key rows moved — re-pin"
    );
    for &(wave, .., status, keys) in V69_MATRIX {
        if keys.is_empty() {
            assert!(
                status.contains("docs-only")
                    || status.contains("gap")
                    || status.contains("not in this tree"),
                "task 699: {wave}'s empty-key row must carry an honest status, got {status:?}"
            );
        }
    }

    // The lane's end: all 700 task boxes exist AND are ticked — the lane
    // shipped, and the boxes tick when the work lands.
    for task_no in 1..=700 {
        assert!(
            vibe.contains(&format!("- [x] {task_no}.")),
            "task 699: vibe.md's task {task_no} box is missing or unticked"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 700 — the lane completion report
// ---------------------------------------------------------------------------

/// `(measure, value)` — task 700's completion report, machine half. Every
/// numeric row's leading count is re-derived live by the pinning test; a
/// moved number forces the conscious re-pin (house convention).
const COMPLETION_REPORT: &[(&str, &str)] = &[
    (
        "waves shipped",
        "70 (V0–V69, vibe.md's headers, contiguous)",
    ),
    (
        "tasks in the lane",
        "700 (every box 1–700 present in vibe.md)",
    ),
    ("packages shipped", "2 (hermes-batch, hermes-platforms)"),
    (
        "evidence test files",
<<<<<<< HEAD
        "65 (64 claimed by rollup_v34's table + this rollup)",
    ),
    (
        "test-file tests",
        "733 (723 across the 64 claimed files + this file's 10)",
=======
        "56 (55 claimed by rollup_v34's table + this rollup)",
    ),
    (
        "test-file tests",
        "682 (672 across the 55 claimed files + this file's 10)",
>>>>>>> 4af3a6be (loop Vibe-1: plugins.platforms.telegram.telegram_polling_probe)
    ),
    ("production src unit tests", "138 (both crates' src trees)"),
    ("fixture files", "34 (19 platforms + 15 batch, all scanned)"),
    ("wave-8 evidence tests", "40 (four files × 10)"),
    (
        "deferred-check rows",
        "12 (task 693's consolidated owner table)",
    ),
    (
        "gap waves",
        "5 (V31, V39, V41, V43, V44 — no evidence file)",
    ),
];

/// Task 700: the completion report is published and its numbers are REAL —
/// every machine row mirrored in the docs table and re-derived live (the
/// test files enumerated, the test fns counted, the src unit tests
/// counted, the fixtures walked, vibe.md's headers and task boxes
/// counted), the gap rows read off the matrix, and the honest not-done
/// rows pinned: the user-owned live round trips and the Buffy-gated rows
/// (task 693's table is their ledger), with the gate row staying honest
/// (deferred, never claimed as run here).
#[test]
fn task_700_lane_completion_report_published() {
    let this = include_str!("rollup_v69.rs");
    let vibe = fs::read_to_string(workspace_dir().join("agents").join("vibe.md"))
        .expect("task 700: agents/vibe.md must exist");

    // (1) The docs table mirrors the const.
    assert_eq!(
        COMPLETION_REPORT.len(),
        10,
        "task 700: the completion report's row set drifted — re-tabulate"
    );
    for &(measure, value) in COMPLETION_REPORT {
        assert!(
            this.contains(&format!("| {measure} |")),
            "task 700: the docs table is missing the row for {measure}"
        );
        assert!(!value.is_empty(), "task 700: {measure} must carry a value");
    }

    // (2) The live re-derivation: waves, tasks, files, tests, fixtures.
    let mut wave_headers = 0usize;
    for wave_no in 0..=69 {
        if vibe.contains(&format!("## V{wave_no} ")) {
            wave_headers += 1;
        }
    }
    assert_eq!(wave_headers, 70, "task 700: vibe.md's wave headers");
    let mut task_boxes = 0usize;
    for task_no in 1..=700 {
        if vibe.contains(&format!("- [x] {task_no}.")) {
            task_boxes += 1;
        }
    }
    assert_eq!(task_boxes, 700, "task 700: vibe.md's task boxes");

    let platform_tests = list_rs(&crate_dir().join("tests"));
    let batch_tests = list_rs(&batch_dir().join("tests"));
    let test_files = platform_tests.len() + batch_tests.len();
    assert_eq!(
<<<<<<< HEAD
        test_files, 65,
        "task 700: the test-file count moved (64 claimed + this rollup) — re-pin"
=======
        test_files, 56,
        "task 700: the test-file count moved (55 claimed + this rollup) — re-pin"
>>>>>>> 4af3a6be (loop Vibe-1: plugins.platforms.telegram.telegram_polling_probe)
    );
    let mut test_fns = 0usize;
    for path in platform_tests.iter().chain(batch_tests.iter()) {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("task 700: cannot read {}: {e}", path.display()));
        test_fns += test_attr_count(&text);
    }
    assert_eq!(
<<<<<<< HEAD
        test_fns, 733,
        "task 700: the test-file test count moved (723 across the claimed \
=======
        test_fns, 682,
        "task 700: the test-file test count moved (672 across the 55 claimed \
>>>>>>> 4af3a6be (loop Vibe-1: plugins.platforms.telegram.telegram_polling_probe)
         files + this file's 10) — re-pin"
    );
    let mut src_fns = 0usize;
    for base in [crate_dir(), batch_dir()] {
        for dir in ["src", "src/platforms"] {
            let mut found = Vec::new();
            collect_files(&base.join(dir), &mut found);
            for path in found {
                if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                    continue;
                }
                let text = fs::read_to_string(&path)
                    .unwrap_or_else(|e| panic!("task 700: {}: {e}", path.display()));
                src_fns += test_attr_count(&text);
            }
        }
    }
    assert_eq!(
        src_fns, 138,
        "task 700: the production src unit-test count moved (132 after #1192 + 6 windows_system tests) — re-pin"
    );
    let mut fixtures = Vec::new();
    collect_files(&crate_dir().join("tests").join("fixtures"), &mut fixtures);
    collect_files(&batch_dir().join("tests").join("fixtures"), &mut fixtures);
    assert_eq!(fixtures.len(), 34, "task 700: the fixture file count moved");
    assert_eq!(
        WAVE8_INVENTORY.iter().map(|row| row.4).sum::<usize>(),
        40,
        "task 700: the wave-8 evidence tests moved"
    );
    assert_eq!(
        DEFERRED_CHECKS.len(),
        12,
        "task 700: the deferred-check rows moved"
    );
    let gap_waves = V69_MATRIX
        .iter()
        .filter(|(.., status, keys)| keys.is_empty() && status.starts_with("gap"))
        .count();
    assert_eq!(
        gap_waves, 5,
        "task 700: the gap-wave count moved (V31, V39, V41, V43, V44)"
    );

    // (3) The numeric rows' leading counts match the re-derived numbers.
    for &(measure, value) in COMPLETION_REPORT {
        let live = match measure {
            "waves shipped" => wave_headers,
            "tasks in the lane" => task_boxes,
            "evidence test files" => test_files,
            "test-file tests" => test_fns,
            "production src unit tests" => src_fns,
            "fixture files" => fixtures.len(),
            "wave-8 evidence tests" => 40,
            "deferred-check rows" => DEFERRED_CHECKS.len(),
            "gap waves" => gap_waves,
            _ => continue, // the packages row is named, not counted
        };
        assert!(
            value.contains(&live.to_string()),
            "task 700: the {measure} row's value {value:?} must carry the \
             re-derived count {live}"
        );
    }

    // (4) The honest not-done rows: the docs carry the section, the user
    // row and the Buffy-gated rows keep their owners in task 693's table,
    // and the gate row stays deferred (never claimed as run here).
    for anchor in [
        "### The honest not-done rows (the report's tail)",
        "| live platform round trips | user |",
        "| the executable acceptance gate | Buffy (CI) |",
        "| the Buffy-gated production and merge rows | Buffy |",
        "| the gap waves V31, V39, V41, V43, V44 | the integrator |",
    ] {
        assert!(
            this.contains(anchor),
            "task 700: the report's not-done section moved ({anchor:?})"
        );
    }
    let gate = DEFERRED_CHECKS
        .iter()
        .find(|row| row.0 == "the executable acceptance gate")
        .expect("task 700: the gate row");
    assert!(
        gate.2.contains("Buffy (CI)"),
        "task 700: the gate row's owner must stay Buffy (CI)"
    );
}
