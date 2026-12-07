# Changelog

All notable changes to `hbb` are recorded here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
Versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added — 2026-12-07 Turn wave consolidation (#245, #249)

- Consolidated the Vibe-2 turn lanes onto current `main`: W11 snapshots,
  W12 lifecycle outcomes, W16 transition edges, W30 loop wave two, and W33
  budget interrupt. `crates/hermes-agent/src/turn.rs` now carries the
  phase-transition guard, the full outcome set (`TurnLimit`,
  `ToolCallLimit`, `TokenLimit`, `Failed`, `ProviderTransportFailed`,
  `ToolFailed`, `ApprovalDenied`), deterministic rerun snapshots, budget
  precedence, the approval dispatch seam, and 58 module-level turn tests.
- `#250` restored the clippy gate for that consolidation: removed blank
  lines between doc comments and a needless borrow in a serde round-trip
  test. CI run `47757523533` is green on macOS, Ubuntu, and repo gates.

### Added — 2026-12-06 Vibe lane completion rollup (V69, tasks 691–700)

- Added the tenth rollup `crates/hermes-platforms/tests/rollup_v69.rs`
  (tasks 691–700) — the lane completion record for both crates' full
  700-task lane (V0–V69): the V65–V68 evidence inventory with exact test
  counts (40 across the four wave-8 files — batch scale hardening 1
  `crates/hermes-batch/tests/wave8_scale.rs` +
  `crates/hermes-batch/tests/fixtures/wave8_scale/`, batch reliability
  hardening 1 `crates/hermes-batch/tests/wave8_reliability.rs` +
  `crates/hermes-batch/tests/fixtures/wave8_reliability/`, the docs sweep
  `crates/hermes-platforms/tests/wave8_docs_sweep.rs` +
  `crates/hermes-platforms/tests/fixtures/wave8_docs_sweep/`, and the
  audit sweep `crates/hermes-platforms/tests/wave8_audit_sweep.rs` +
  `crates/hermes-platforms/tests/fixtures/wave8_audit_sweep/`, which had
  no changelog entry of its own — V68 carries no changelog task), the
  all-lane reconciliation pin (`tests/rollup_v34.rs` at its 65-row V68
  state with its 53-entry evidence table, `tests/rollup_v54.rs`'s
  task-542 markers, `tests/rollup_v59.rs`'s re-pinned task-592 snapshots
  and `tests/rollup_v64.rs`'s task-642 snapshot, with the found drifts
  recorded: rollup_v34's V21/V22 matrix windows trail vibe.md's headers
  by one task each and its V25/V27/V30 docs-table rows trail its own
  matrix), the final consolidated deferred-check owner table (the Buffy
  rows, the user-owned live round trips, the hermes-cron edge), the
  no-test-double audit over both crates' full production trees (34
  files), the secret scan over both crates' full fixture trees (31
  files, the audit-sweep manifest's inventories re-run), the final
  adapter-support census re-run, the final live-credentials sweep, this
  changelog pin, the 70-wave static review matrix over all 700 tasks
  (contiguous V0–V69, vibe.md's windows authoritative, the five gap
  waves carried honestly), and the lane completion report (packages
  shipped, tests shipped, gaps with owners, and the honest not-done
  rows: the live round trips the user owns and the Buffy-gated items).
  All gaps pinned with owners; no network beyond 127.0.0.1; no
  environment reads.

### Added — 2026-12-06 Vibe docs sweep (V67, tasks 671–680)

- Added the docs-sweep evidence, test-only, no production Rust:
  `crates/hermes-platforms/tests/wave8_docs_sweep.rs` +
  `crates/hermes-platforms/tests/fixtures/wave8_docs_sweep/` — the
  documentation deliverable over the real error types: every `BatchError`
  and `RunnerError` variant (hermes-batch, enumerated and fs-pinned — the
  crate is not a dependency of hermes-platforms, so the batch examples
  replay at the data level with source-pinned display formats) and every
  `PlatformError` variant (hermes-platforms, pinned by an exhaustive
  match) documented with meaning, caller-side recovery and retry guidance
  grounded in the crate's real `RetryPolicy` (5 attempts, 1 s base
  doubling to a 60 s cap), the real `DeadLetter` bound and the webhook
  verify window; per-platform adapter setup (constructor, default base,
  credential source, loopback construction) grounded in the real
  constructors and `load_credentials`, with the eighteen entry-only
  platforms pinned as registry refusals; the docs-1 runnable examples
  replayed through the real APIs from the committed corpus over
  127.0.0.1-only scripted listeners; the docs-sweep decision table
  snapshot; the no-live-credentials audit; the no-test-double audit for
  the docs-1 code samples; the fixture secret scan; and the published
  evidence record. All examples synthetic; no network beyond 127.0.0.1;
  no environment reads.

### Added — 2026-12-06 Vibe reliability hardening 1 (V66, tasks 661–670)

- Added the batch reliability hardening 1 evidence, test-only, no
  production Rust: `crates/hermes-batch/tests/wave8_reliability.rs` +
  `crates/hermes-batch/tests/fixtures/wave8_reliability/` (adapter
  reconnect storms debounced — the adapters' absent reconnect surface
  pinned through the fs channel (`hermes-platforms`: stateless REST plus a
  poll loop, one client per adapter, `RetryPolicy` unwired, the caller's
  attempt loop), the storm driven over the unroutable 127.0.0.1:1 seam
  with typed per-item transport failures and caller-side bounded pacing
  mirroring the pinned backoff curve, recovery on the next poll over a
  real scripted 127.0.0.1 seam with no state poisoned; batch worker
  crash/restart over the real `resume_completed` path with the
  dropped-mid-run simulation — Done prefix resumed from the checkpoint
  directory, failed and never-started items re-run exactly once, the
  failed checkpoint rewritten Done, completed checkpoints byte-identical;
  the reliability-1 fixture corpus replayed offline through the real
  loader, runner and atomic checkpoints; the reliability-1 decision table
  published and serde-pinned; the live-credentials audit over both
  reliability test trees with the two documented proxy guards pinned as
  the only env reads; the no-marker audit with the executor census; the
  secret scan over the reliability-1 fixtures; the documented limits and
  residual risks; the failure-mode taxonomy mapped typed over
  `BatchError`/`RunnerError` driven live and the five `PlatformError`
  variants fs-pinned with the caller-side retry classes; and the changelog
  entry pinned in place). All gaps pinned with owners; no network beyond
  127.0.0.1; no environment reads.

### Added — 2026-12-06 Vibe scale hardening 1 (V65, tasks 651–660)

- Added the batch scale hardening 1 evidence, test-only, no production Rust:
  `crates/hermes-batch/tests/wave8_scale.rs` +
  `crates/hermes-batch/tests/fixtures/wave8_scale/` (the scale-1 corpus: the
  deterministic 10k-item generation manifest and the commands markdown; the
  10k-job corpus itself is generated at test time from the manifest). A
  10k-item batch — exactly the crate's MAX_ITEMS cap — runs through the real
  runner and pages over the full result set with the stable index cursors
  (twenty pages of five hundred, boundaries exact, no loss, no duplication);
  a 10k-event trajectory rides the real capped write/read/replay path whole
  under the two-mebibyte cap with byte-size and timing assertions, with
  context compaction pinned absent from the batch crate and owned by the
  agent crate's compression module; the scale-1 fixtures replay offline
  without services; the scale-1 decision table is published and
  serde-pinned; the no-live-network audit covers the scale file and
  fixtures; the no-marker audit re-runs; the secret scan covers the scale-1
  fixtures; the scale-1 limits and residual risks are documented; the
  memory-cap reality is pinned as documented notes, not a runtime enforcer
  — MAX_ITEMS and MAX_TRAJECTORY_BYTES proven live at and one past their
  boundaries, the wave-five streaming one-slot pattern re-proven at scale,
  and the platform crate's bounded dead-letter store (V57) fs-pinned with
  its 1000-entry evict-oldest bound mirrored caller-side; and the changelog
  entry pinned in place. All gaps pinned with owners; no network, no
  environment reads.


### Added — 2026-12-06 Vibe wave-six hardening (V60–V63) and the ninth rollup (641–650)

- Added the ninth rollup `crates/hermes-platforms/tests/rollup_v64.rs`
  (tasks 641–650) — the rollup record for the four wave-seven evidence
  entries recorded below (batch hardening 7, platform hardening 6,
  messaging hardening 6, the adapter matrix), each with its fixture
  directory (`crates/hermes-batch/tests/fixtures/wave7/`,
  `crates/hermes-platforms/tests/fixtures/wave7_platforms/`,
  `crates/hermes-platforms/tests/fixtures/wave7_messaging/`,
  `crates/hermes-platforms/tests/fixtures/wave7_adapter/`): the V60–V63
  evidence inventory with exact test counts (40 across the four files),
  the V55–V59 reconciliation pin (`tests/rollup_v34.rs` at its 60-row V63
  state with its 48-entry evidence table, `tests/rollup_v54.rs`'s task-542
  markers, `tests/rollup_v59.rs`'s re-pinned task-592 snapshots), the
  deferred-check ledger with owners, the no-test-double audit over the
  wave-seven sources, the secret scan over the wave-seven fixture dirs,
  the adapter-support census re-run, the live-credentials audit, this
  changelog pin, the 601–650 review matrix, and the wave-six acceptance
  matrix (executable gate deferred, blockers Buffy-owned). All gaps pinned
  with owners; no network beyond 127.0.0.1; no environment reads.

### Added — 2026-12-06 Vibe batch hardening 7 (V60, tasks 601–610)

- Added the batch hardening 7 evidence, test-only, no production Rust:
  `crates/hermes-batch/tests/wave7_batch.rs` +
  `crates/hermes-batch/tests/fixtures/wave7/` (recurring schedules versioned
  as the caller-side schedule ledger — format version 1, unknown and missing
  versions rejected, the persisted schedule shape in `hermes-cron` pinned
  through the fs channel with its missing version field owned there;
  timezone-aware fire times with fixed-offset conversion caller-side and the
  real zone order, fold probing and cron fire computation fs-pinned to
  `hermes-cron`; the batch-7 fixture corpus replayed offline through the
  real loader, runner and atomic checkpoints; the batch-7 decision table
  published and serde-pinned; the gateway decoupling re-audited both
  directions; the no-marker audit re-run with the executor census; the
  secret scan over the batch-7 fixtures; the documented limits and residual
  risks; schedule edits re-baselining cleanly over the real runner; and the
  changelog entry pinned in place). All gaps pinned with owners; no network,
  no environment reads.

### Added — 2026-12-06 Vibe adapter matrix (V63, tasks 631–640)

- Added the adapter capability matrix evidence, test-only, no production
  Rust: `crates/hermes-platforms/tests/wave7_adapter_matrix.rs` +
  `crates/hermes-platforms/tests/fixtures/wave7_adapter/` (the adapter-3
  corpus: 24 recorded wire interactions across the four real adapters plus
  the commands markdown). The matrix covers all 22 platform entries — four
  real adapter rows (telegram, discord, matrix, slack) and 18 entry-only
  rows — across the send, receive, edit, delete, media, webhook-verification
  and rate-window columns, every cell stateful (wired / offline handle /
  blocked / absent / entry-only) and evidence-cited, every wired cell driven
  by a live caller over 127.0.0.1-only scripted listeners. The matrix
  platform's two documented defects are pinned live (outbound calls carry
  no Authorization header; the sync/media paths double the r0 prefix).
  All gaps pinned with owners; no network beyond 127.0.0.1; no environment
  reads.

### Added — 2026-12-06 Vibe messaging hardening 6 (V62, tasks 621–630)

- Added the messaging-6 hardening evidence, test-only, no production Rust:
  `crates/hermes-platforms/tests/wave7_messaging.rs` +
  `crates/hermes-platforms/tests/fixtures/wave7_messaging/` (the recorded
  edit arc): ephemeral/expiring messages pinned absent with the real
  time-adjacent surfaces pinned live (the V23 scrub, the RetryPolicy
  backoff windows, the slack 300 s signature staleness window and the
  two-sided webhook replay window) and the expiring outbox composed
  caller-side over the real send path (task 621); pinned messages listed
  pinned absent with the typed anchor contract, the adapter-registry
  inventory and the caller-side pin book live (task 622); the messaging-6
  fixture arc committed and replayed through the real adapters' edit wire
  paths without network (task 623); the messaging-6 decision table
  published and pinned (tasks 624, 628); the no-live-network, no-replacement
  and secret scans over the whole platform tests tree, the messaging
  sources and the fixtures tree (tasks 625, 626 and 627); edit history
  preservation pinned absent with edit propagation re-pinned typed per
  adapter and the matrix m.replace relation pinned as the one
  server-side history-preserving shape (task 629); this entry added and
  pinned (task 630). All gaps pinned with owners; no network beyond
  127.0.0.1.

### Added — 2026-12-06 Vibe platform hardening 6 (V61, tasks 611–620)

- Added the platform-6 hardening evidence, test-only, no production Rust:
  `crates/hermes-platforms/tests/wave7_platforms.rs` +
  `crates/hermes-platforms/tests/fixtures/wave7_platforms/` (the recorded
  platform-6 wire corpus and its command notes): thread-safe client reuse
  pinned by concurrent send/receive through the shared adapters over
  loopback; the connection-pool reality pinned live (keep-alive reuse
  through one pooled connection per adapter client) with the bounding gap
  owned — no pool bound is configured anywhere in the crate (Buffy, vibe.md task 612);
  the platform-6 corpus replayed offline through the real wire paths; the
  platform-6 decision table, the no-claims audit, the no-replacement
  audit, the fixture secret scan, per-platform typed error mapping over
  the wire and the unroutable seam, and the limits and residual-risk
  docs. All gaps pinned with owners; no network beyond 127.0.0.1.


### Added — 2026-12-06 Vibe wave-five-b hardening (V55–V58) and the eighth rollup (591–600)

- Added the wave-six platform hardening evidence, test-only, no production
  Rust: webhook hardening 1
  (`crates/hermes-platforms/tests/wave6_webhooks.rs` +
  `crates/hermes-platforms/tests/fixtures/wave6_webhooks/`: webhook
  registration rotates the signing secret by hard cutover, delivery retries
  follow the real RetryPolicy curve into the bounded dead letter, signature
  verification is enforced on every webhook path, replay attacks are
  rejected by both layers, three recorded deliveries replay offline);
  receipts hardening 1 (`crates/hermes-platforms/tests/wave6_receipts.rs` +
  `crates/hermes-platforms/tests/fixtures/wave6/`: no per-message receipt
  surface exists — pinned; send receipts, metrics, the webhook gate and
  dead-letter accounting driven caller-side; out-of-order and gap detection
  over the real paths); multiplatform hardening 1
  (`crates/hermes-platforms/tests/wave6_multiplatform.rs` +
  `crates/hermes-platforms/tests/fixtures/wave6_multiplatform/`: a
  caller-side router over two real adapters, cross-platform forwarding
  redacted through the real scrub, independent per-platform caps from real
  429 bodies, outage isolation). All gaps pinned with owners; no network
  beyond 127.0.0.1.
- Added the eighth rollup `crates/hermes-platforms/tests/rollup_v59.rs`
  (tasks 591–600): the V55–V58 evidence inventory with test counts and the
  four wave-six fixture dirs, the V50–V54 reconciliation pin
  (`tests/rollup_v34.rs` at its 55-row V58 state, `tests/rollup_v54.rs`'s
  task-542 markers), the deferred-check ledger with owners, the
  no-test-double audit over the wave-six sources, the secret scan over the
  wave-five-b fixtures, the adapter-support census re-run, the
  live-credentials audit, the changelog pin, the 551–600 review matrix, and
  the wave-five-b acceptance matrix (executable gate deferred, blockers
  Buffy-owned).

### Added — 2026-12-06 Vibe wave five hardening (V50–V53) and the seventh rollup (541–550)

- Added the wave-five hardening evidence, test-only, no production Rust:
  `hermes-batch` batch hardening 5 (`crates/hermes-batch/tests/wave5_batch.rs`,
  dependency order, transactional groups, per-item retry policies, and
  dry-run pinned caller-side over the real runner, four gaps owned with
  build instructions) and trajectory hardening 5
  (`crates/hermes-batch/tests/wave5_trajectory.rs`, per-item cost
  attribution, streaming, redacted diffs, age-and-count retention);
  `hermes-platforms` platform hardening 5
  (`crates/hermes-platforms/tests/wave5_platforms.rs`, broadcast,
  edits, deletes, and reaction drops over the four real adapters) and
  messaging hardening 5 (`crates/hermes-platforms/tests/wave5_messaging.rs`,
  quoted-reply anchors, scan-hook boundaries, scheduled sends, quiet
  hours). All gaps pinned with owners; no network beyond 127.0.0.1.
- Added the wave-six batch evidence shipped in the same push
  (`crates/hermes-batch/tests/wave6_batch.rs` +
  `crates/hermes-batch/tests/fixtures/wave6/`: cron/webhook/approval
  triggers and SLA alerts caller-side over the runner's real deadlines,
  with the gap ledger).
- Added the seventh rollup `crates/hermes-platforms/tests/rollup_v54.rs`
  (tasks 541–550): the V50–V53 evidence inventory with test counts, the
  V45–V49 reconciliation pin against `tests/rollup_v34.rs`, the
  deferred-check ledger with owners, the no-test-double and secret scans
  over the wave sources and fixtures, the adapter-support census re-run,
  the changelog pin, the 501–550 review matrix, and the wave-five
  acceptance matrix (executable gate deferred, blockers Buffy-owned).
- Reconciled `crates/hermes-platforms/tests/rollup_v34.rs` with the
  V45–V55 evidence files (task-342/349 pins, docs table, V49 docs-only
  row).
### Added — 2026-12-06 (H49–H53 verification four, tasks 483–532)

- Closed the ACP-3 tail, seventh rollup, oracle wave four, gateway-4,
  cron-4, and ACP-4 progress/cancel checks. The lane is now 399 checked
  / 301 unchecked.
- Re-ran the committed 13-file oracle at pin `a6d60ed`: 525 passed, 6
  skipped, exit 0. Pinned all six skip reasons: 4 Windows-only, 1
  macOS-only, 1 missing release stamp.
- Recorded a real capture-determinism finding: repeated capture+redact
  runs produce identical redacted fixtures, but the regenerated prompt
  fixture differs from the committed one in the conversation date and
  host Python-toolchain probe. The fixture was not re-captured.
- Added H51/H52 findings: gateway has no retained queue, concurrent
  prompts, server-request emission, or history pagination; cron has no
  persisted missed marker, ordered catch-up planner, or disabled-job due
  scan. Findings are recorded as blocked, not passed.
- Verified ACP progress order (task 124) and single-outcome cancellation
  (tasks 77/127); true multi-threaded cancel races remain unconstructible.

### Added — 2026-12-06 (H45–H48 verification closeout, tasks 451–482)

- Closed the compatibility, gateway-3, cron-3, and ACP batch/memory
  verification tasks. H45 records adapter versions and the skew matrix;
  H46 records the missing queued-retention/backpressure/expiry features;
  H47 records drift, DST, history caps, and the unpinned sub-minute rule;
  H48 records the absence of JSON-RPC batch support and the unbounded
  output buffer.
- Corrected the stale replay-cap claim: `REPLAY_BUFFER_MAX` is 512 on the
  current tree and matches contract §45.
- Re-ran gateway (19/19), cron (57/57), ACP (73/73), no-mock (clean),
  secret (clean), redaction audit (28 files), and fixture parse (26/26).

### Added — 2026-12-06 (H43/H44 closeout, tasks 433–450)

- ACP `session/request_permission` now redacts command arguments and
  secret-shaped values before serialization; the command name and argument
  count stay for approval. 73/73 ACP tests pass.
- Added `verification/h44-rollup.md`: H40–H43 evidence index,
  reconciliation with H35–H39, deferred-check owners, clean-clone
  citation, 26-fixture inventory, and 401–450 acceptance matrices.
- Re-ran no-mock (`clean`), secret (`clean`), and fixture parse (26/26).

### Added — 2026-12-06 (H39–H43 verification closeout)

- Closed 50 Hermes verification tasks (383–432): the ACP edge tail, fifth
  rollup, oracle wave three, gateway-2, cron-2, and ACP-2.
- Oracle wave three ran twice on pin `a6d60ed` with Python 3.14.8 / pytest
  9.2.0: 525 passed, 6 skipped, exit 0 both times. Per-module counts
  reconcile to 525/6, and a clean clone at `1f69000` with a copied pin
  also passes 525/6.
- Fixed oracle capture to run from a neutral temp directory, so the prompt
  `context` slot no longer snapshots host git state. Two post-fix captures
  are byte-identical in `stable`, `volatile`, `context`, `tool`, and
  `provider` after temp-path normalization.
- Added gateway tests for history ordering and for loading `stream.json`
  and `error.json`; `server_core` is 19/19 and the 412/415 gaps are closed.
- Recorded clean runs: cron 57/57, ACP 72/72, gateway 19/19, fixture parse
  26/26, redaction 28 files, and `scan-no-mock`/`scan-secrets`/
  `oracle-scan` all exit 0. Lane is 299 checked / 401 unchecked.

### Added — 2026-12-06 (H33–H38 verification closeout)

- Closed 50 Hermes verification tasks (333–382): ACP/oracle failure modes,
  the fourth rollup, the oracle compatibility wave, and gateway/cron/ACP
  edge verification.
- Ran the oracle on pin `a6d60ed` with Python 3.14.8: 525 passed, 6
  skipped, exit 0. A bare clean clone still exits 2 with the typed
  missing-pin preflight, recorded as blocked rather than passed.
- Added gateway tests for typed `4000` `CONTRACT_VIOLATION` and `4001`
  `SESSION_NOT_FOUND`; `server_core` is 17/17 and all five contract error
  modes now have assertions.
- Recorded clean runs: cron 57/57 from a clean clone, ACP 72/72, gateway
  17/17, fixture parse 26/26, redaction 28 files, and
  `scan-no-mock`/`scan-secrets`/`oracle-scan`/`docs` all exit 0.
- Added `verification/h35-oracle-compat.md` and
  `verification/h33-h38-execution.md`; fixture inventory is now 26 JSON /
  111 cases (+6 files / +20 cases).

### Added — 2026-12-06 (H29 verification wave)

- Added `verification/h29-rollup.md`: H25-H28 evidence rollup, H0-H24
  reconciliation, deferred-check ownership, a 26-fixture parse inventory, and
  a 350-task range-level static review matrix.
- Added `verification/h30-oracle-failure.md`: exact Python 3.14.x oracle pin,
  missing-pin and wrong-version unit tests, a seven-case preflight fixture,
  and gateway/cron failure-mode tables. Clean-clone oracle and cron runtime
  dispatch remain blocked and are not counted as passes.

### Added — 2026-12-06 (ledger automation, H28)

- Added `cargo run -q -p xtask -- ledger --refresh`, which regenerates the
  inventory from the pinned tree and then the conversion ledger in one
  command, refusing a missing `.upstream-pin/a6d60ed`.
- Added `verification/probes/ledger_audit.py` and a hash snapshot at
  `verification/fixtures/ledger/summary.json`. The audit verifies 18,093
  ledger rows, the 68/105/17,920 counts, eight real crate paths, and blocks
  32 stale `port_status` keys that no longer exist in the inventory.

### Fixed — 2026-12-06 (lockfile integrity)

- Added the missing `hermes-contracts` workspace package to `Cargo.lock`
  (13 lines, no version changes). CI now passes `--locked` to Clippy, Tests,
  and all repo-gate `cargo run` commands, so a stale lock fails the job.

### Fixed — 2026-12-06 (CI loopback proxy guard)

- The CI `Tests` step now adds `127.0.0.1,localhost` to the inherited
  `NO_PROXY`/`no_proxy`, so loopback wire tests bypass any ambient proxy.
  Under a forced dead proxy, 3/3 `hermes-providers` wire tests failed without
  loopback bypass and passed 3/3 with it.

### Merged — 2026-12-06 (B12 contract drift, #108)

- Merged #108 (`5ec601e`): `hermes-contracts` gains compile-time drift
  tests for the eight frozen interfaces, so a shape change fails the build
  instead of drifting silently. CI: repo gates, rust macOS, rust Ubuntu all
  pass on the landed head.

### Added — 2026-12-05 Hermes fifth block (301–350)

- Added 50 verification-only tasks to Hermes (H30 redaction audit wave
  two, H31 compatibility notes wave two, H32 oracle harness hardening, H33
  failure-mode matrices, H34 rollup); no production Rust. Active backlog:
  1820 tasks.

### Added — 2026-12-05 OpenCode-1 fifth block (351–400)

- Added 50 tasks to OpenCode-1 (O1Z terminal capabilities, O1AA read-ahead
  cache, O1AB write journal, O1AC search filters, O1AD rollup) at the lane's
  request; all target local-tool paths already on `main`. Active backlog:
  1770 tasks.

### Changed — 2026-12-05 Codex cut, Vibe-2 stands up

- Cut the Codex lane: 300 tasks archived as INACTIVE in `agents/codex.md`
  (history preserved). Loop/turn/event/approval/dispatch ownership moves to
  the new Vibe-2 lane (`agents/vibe-2.md`, 300 tasks W0–W29); W0–W5 re-cut
  the six conflicted Codex PRs against current `main`.
- Topped Hermes to 300 tasks (H25–H29 second probe waves, fixture
  lifecycle, ledger automation). OpenCode-1/2 and Vibe-1 already carry 350
  each and were left untouched. Active backlog: 1720 tasks; archived: 420.

### Added — 2026-12-05 fourth task expansion, all active lanes

- Added 50 independent tasks to Codex (251–300, C25–C29), Hermes (201–250,
  H20–H24), OpenCode-1 (301–350, O1U–O1Y), OpenCode-2 (301–350, O2U–O2Y),
  and Vibe (301–350, V30–V34), plus Buffy B10 (61–70, lane support).
  Active backlog: 1670 tasks.
- No new task waits on another active lane; all target contracts already on
  `main`. Execution stays disabled: static work only, CI verifies.

### Added — 2026-12-05 third task expansion, all active lanes

- Added 50 independent tasks to Codex (201–250, C20–C24: budget, dispatch,
  approval, cancellation edges), Hermes (151–200, H15–H19: gateway/cron/ACP
  runtime probes, ledger hardening), OpenCode-1 (251–300, O1P–O1T),
  OpenCode-2 (251–300, O2P–O2T), and Vibe (251–300, V25–V29), plus Buffy
  B9 (51–60, merge-train hardening). Active backlog: 1410 tasks.
- No new task waits on another active lane; all target contracts already on
  `main`. Execution stays disabled: static work only, CI verifies.

### Added — 2026-12-05 harness gap-analysis survey

- Added `research/harness-gap-analysis.md`: 28-capability survey of Claude
  Code, Codex CLI, OpenCode, Cursor, Aider, and others against Hermes.
  Survey only; implementation is deferred to the end of the backlog.

### Added — 2026-12-05 Codex, Hermes, OpenCode, and Vibe expanded again

- Added 50 independent tasks to each of Codex (151–200, C15–C19), Hermes
  (101–150, H10–H14), OpenCode-1 (201–250, O1K–O1O), OpenCode-2 (201–250,
  O2K–O2O), and Vibe (201–250, V20–V24). Active backlog: 1150 tasks.
  New blocks cover loop cancel/budget/event-schema edges, gateway/cron/ACP
  hardening, local-tool and registry/MCP deep edges, and batch/platform
  durability with explicit blocked-unless-unblocked adapter rules.
- No new task waits on another active lane; all target contracts already on
  `main`. Execution stays disabled: static work only, CI verifies.

### Changed — 2026-12-05 merge train, active lanes

- Merged 16 PRs into `main`: Codex #64, #72, #85, and #89; OpenCode-2 #77
  and #79; OpenCode-1 #76, #78, #80, and #83; Hermes #81, #82, #84, #86,
  and #88; Vibe #87. Every merged PR had green repo-gate, macOS, and
  Ubuntu checks.
- Merged Codex #90 (event wire docs) and OpenCode-2 #91 (dispatch
  validation) once their CI went green: 18 lane PRs merged total.
- Merged OpenCode-2 #92 and #93, Hermes #95, and OpenCode-1 #98: 22 lane
  PRs merged total.
- OpenCode-1 #94 (O1K terminal edges) landed after its macOS check was fixed:
  23 lane PRs merged total.
- Merged Codex #96 and #101, OpenCode-2 #97, Hermes #99, and OpenCode-1
  #100: 28 lane PRs merged total. Codex #102 and #103 conflict with merged
  #101 and need owner rebases; Hermes #104 still awaits CI.
- Merged Hermes #104 (H9 status matrix) and #105 (H6 cron contract): 30
  lane PRs merged total. Codex #102 and #103 stay green-but-conflicting and
  need owner rebases; OpenCode-1 #106 reports no checks and needs a CI +
  rebase check.
- Merged Hermes #107 (H4 gateway protocol contract from pinned OpenRPC,
  fixtures, pytest): 31 lane PRs merged total.
- Merged Codex #109 (C1.16 turn transitions), #110 (C1.17 provider
  failure), and #111 (C1.18 tool failure): 34 lane PRs merged total.
- Merged OpenCode-2 #112 (O29 evidence) and OpenCode-1 #106 (O1N guards):
  36 lane PRs merged total.
- Merged Codex #113 (C1.19 redacted turn snapshot): 37 lane PRs merged
  total.
- Merged Codex #114 (C1.20 lifecycle), Hermes #116 (H9 #95 changelog
  drafts), and Codex #117 (C2.21 chat request builder): 40 lane PRs merged
  total.
- Merged Vibe #115 (V3 platform contract, macOS fixed by owner),
  OpenCode-1 #118 (O1N guard follow-up), OpenCode-2 #120 (O22 snapshots),
  and Codex #121 (C2.22-26 stream events): 44 lane PRs merged total.
  Buffy #70 (roster expansion) and #108 (B12 drift tests) are fully green
  and await maintainer merge.
- Merged Codex #123 (C2.27-30 stream rejection) and OpenCode-1 #124 (O1R
  edit conflicts): 46 lane PRs merged total. Buffy #122 (H9 matrix refresh)
  is fully green and awaits maintainer merge.
- Merged OpenCode-1 #125 (O1Q read consistency): 47 lane PRs merged
  total. OpenCode-1 #126 (O1S scale) hit the known macOS `wire.rs`
  localhost flake; owner re-run will confirm.
- Merged OpenCode-1 #127 (O1Q write conflict edge): 48 lane PRs merged
  total.
- Merged Codex #128 (C4 turn budgets): 49 lane PRs merged total.
  OpenCode-2 #129 fails the fmt gate (long assert lines); owner runs
  `rustfmt` and pushes.
- Merged OpenCode-1 #126 (O1S scale, flake confirmed on re-run) and Codex
  #130 (C5 approval contract): 51 lane PRs merged total.
- Merged OpenCode-2 #129 (O2G/O2M registry edges, fmt fixed by Buffy) and  Hermes #131 (ACP contract-types crate): 53 lane PRs merged total.
  OpenCode-2 #132/#133 had fmt-only failures, also fixed by Buffy; merge on
green.
- Merged OpenCode-2 #133 (web-fetch pins), OpenCode-1 #135 (todo
  reorder) + #139 (terminal limits doc), and Hermes #140 (H9 gates re-run
  97/98/100, task 39 flipped with evidence): 57 lane PRs merged total.
- Left Codex #69, #71, #73, and #75 open: all touch
  `hermes-agent/src/event.rs` and conflict with merged #64/#72, so the owner
  must rebase. Left Rowan #66 and Lapis #74 open but unmerged: those lanes
  are cut and their paths are frozen. Buffy PR #70 stays open: the
  integrator does not merge its own PR.

### Removed — 2026-12-05 Lyra, Rowan, and Lapis cut from the active roster

- Cut Lyra (30 tasks), Rowan (30), and Lapis (60) from active coordination.
  Active backlog is now 900 tasks: Buffy 50, Codex 150, Hermes 100, and 200
each for OpenCode-1, OpenCode-2, and Vibe.
- Preserved the inactive lane files and Lapis's 50 checked tasks for history.
  Inactive paths are frozen; no active lane may edit them unless Buffy
  reactivates the lane.
- Marked TODO sections B–E and H plus J79 as CUT. Active milestone target is
  now 39 tasks.

### Added — 2026-12-05 OpenCode and Vibe lanes expanded to 200

- Added 50 independent tasks to OpenCode-1 (151–200), OpenCode-2 (151–200),
  and Vibe (151–200). Total work orders: 1020. New blocks cover terminal
  lifecycle, filesystem edges, search, todo/session state, guard/evidence,
  schema validation, registry lifecycle, toolsets, MCP transport limits,
  later tools, batch scheduling, trajectory durability, platform semantics,
  adapter resilience, and release evidence.
- No new task waits on another lane; all target contracts already on `main`.

### Added — 2026-12-05 verification closeout

- Added `verification/utils-alias-map.md`: the `utils` ledger key is a
  historical package alias for `hermes-utils`, not a module; `utils.files` and
  `utils.git` evidence is linked from the ledger source, and the next queue is
  `path_safety`, `env`, `text`, `spill_safety`, `url_safety`.
- Added `verification/merge-queue.md`: audited open PRs #70, #66, #64, and #69;
  all three required checks are green and all are mergeable. #64 and #69 are
  independent, so neither is superseded; they merge sequentially. Added
  branch-cleanup and cache-only worktree-cleanup policy.
- Added `verification/cache-cleanup.md`: main tree is 383 MB with no `target/`
  or Python caches and 551 GiB free. Two worktree `target/` caches total 4.1 GB
  and were left in place because a cargo test was active; no source removed.
- Added `verification/m1-status.md`: M1 is not complete; pin `a6d60ed`, ledger
  68/18,093 (0.38% strict; 1.07% production), and no live no-Python turn yet.
- `verification/README.md` now records the no-execution evidence limitation:
  agents write the test and mark it deferred; CI or Buffy runs it.

### Changed — 2026-12-05 870-task lanes and execution-disabled agents

- Added 220 independent tasks: 50 each to Codex, OpenCode-1, OpenCode-2, and
  Vibe (101–150), and 20 to Buffy (31–50). Total work orders: 870. All new
  tasks target contracts already on `main`; no lane waits on another branch.
- Agent sessions no longer run project code. `RULES.md` §0.1 forbids `cargo`,
  tests, scripts, binaries, package managers, oracle/fixture servers, and repo
  gates; CI or Buffy runs verification. Every start prompt and lane file now
  says to re-read `RULES.md` at the start of every task and marks executable
  checks deferred.

### Changed — 2026-12-05 merge train and utils.files

- Merged O26 skills (#58), O27 web/browser tools (#61), O24 stdio
  process-group shutdown (#62), and the previously unopened O24
  output/permission branch (#63) onto `main`.
- Ported the remaining `utils.files` surface to `hermes-utils::files`: BLAKE2b
  cache digests, racy-mtime keys, exclusive publish, age-based sweeps,
  read-only tree removal, and the cached YAML reader. Atomic writers are
  reused, not duplicated. Evidence: `verification/utils-alias-map.md`.
- Ledger: **67 of 18,093 rows done** (0.37% strict; 1.05% production).

### Added — 2026-12-05 utils.git

- Ported `utils.git::run_git`: timeout-bounded argv execution, closed stdin,
  lossy UTF-8 capture, environment replacement, and non-zero exits returned
  as data. Five tests. Evidence: `verification/utils-alias-map.md`.
- Ledger: **68 of 18,093 rows done** (0.38% strict; 1.07% production).

### Changed — 2026-12-05 remaining Python/shell tooling ported to Rust

- Ported inventory, ledger, oracle runner, fixture redaction, leak scan, and
  the three fixture captures to `crates/xtask`; the MCP stdio/HTTP fixtures are
  now the Rust `mcp_fixture` test binary.
- Removed every tracked `.py`/`.sh` file. The oracle capture still executes the
  pinned upstream Python tree by design (that tree is the reference under
  test); the harness invoking it is Rust.

### Changed — 2026-12-05 Rust gates and 650-task lanes

- Replaced the Python/shell repo gates with `crates/xtask`: `docs`,
  `scan-secrets`, and `scan-no-mock`. CI now runs the Rust gates.
- Removed one-off Python generators and the legacy hook/GitHub-metadata
  scripts; their generated artifacts remain committed.
- Expanded Codex, OpenCode-1, OpenCode-2, Hermes, and Vibe to 100 independent
  tasks each. Total work orders: 650. Expanded lanes use contracts already on
  `main` and do not block each other.
- `tools/README.md` records the Rust tooling surface and the oracle boundary.

### Changed — 2026-12-05 Sub-agent delegation

- Start prompts and rules now limit sub-agents to the OpenCode-1, OpenCode-2,
  Hermes, Codex, and Vibe lanes. Every sub-agent gets its own branch and a
  non-overlapping task-ID range; the lane owner reviews and opens the PR.

### Decided — 2026-12-05 Python plugin compatibility

- Python `register(ctx)` plugins are a documented gap through M4. The only
  future path is an opt-in M5 sidecar speaking upstream protocol v1; native ABI
  is rejected. Decision and evidence:
  `research/option-b/plugin-compatibility.md`.
- Closed the M0 checklist on base, retarget, contracts, CI, and ledger. The one
  post-M0 gap is B1-12 compile-time contract tests, which stay open until the
  real config/session/provider/event/approval/tool types land. No placeholders
  were added.

### Fixed — 2026-12-05 clippy gate restored

- Cleared every clippy warning in the imported workspace and restored
  `cargo clippy --workspace --all-targets -- -D warnings` in CI for macOS and
  Ubuntu.
- Grouped oversized public signatures into `CookieAttrs`, `SearchFilterSet`,
  `AuxiliaryRouting`, `OnePasswordCacheOptions`, and `EventFilter`; removed two
  dead encrypted-cache parameters from the Bitwarden fetch path. All callers and
  tests were updated.
- Removed dead test helpers, unused imports/constants, and field-reassignment
  patterns. No blanket allow was added. Evidence: `verification/b2-clippy.md`.

### Fixed — 2026-12-05 CI portability and merge-train audit

- Made the UTC fallback test assert the host's actual local offset instead of
  assuming a non-UTC machine, so macOS and Linux CI agree.
- Made the verify-runner readiness test take a free port and allow a 60s window
  instead of hard-coding port 8123 and 30s; slow CI runners no longer fail a
  readiness path that succeeds.
- Corrected the M0 clippy inventory to 28 unique lane-owned sites (the older 47
  counted duplicate targets) and reproduced the logging oracle failure under
  Python 3.14.8 as well as 3.15.2.
- Audited open PRs #11–#21 against the imported tree. All predate the base
  import; #11–#20 need rebases into the existing `hermes-tools` crate and #21
  targets the removed `hb-cli` scaffold. Decisions are in
  `verification/merge-log.md` and the M1 issue #23.

### Added — 2026-12-05 base import and retarget

- Imported `1deat0r/hermes-agent-rust` at `09c3003` with its MIT license,
  `NOTICE`, provenance, 14 crates, inventory tooling, and oracle fixtures.
- Pinned upstream Hermes Agent v0.23.6 at `a6d60ed` in `upstream/PINNED` and
  exported that exact git tree for inventory generation.
- Retargeted the ledger: 18,093 modules, 4,158,815 lines, 66 done (0.36% strict;
  1.03% production). 126 done rows were demoted: 96 LOC drifts and 30 modules
  absent at the new pin. `hermes_logging` stays partial on a red oracle test.
- Added `rust-toolchain.toml`, macOS/Linux CI for fmt and tests, a secret scan,
  a no-mock scan, a docs gate, and a PR evidence template.
- Added `research/option-b/retarget.md`, `research/option-b/contracts.md`,
  `HANDOFF.md`, `verification/m0.md`, and `verification/merge-log.md`.

### Changed — 2026-12-05 Option B pivot

- Product scope changed from a Rust gateway client to a full Rust Hermes Agent
  runtime. The Python agent is now a test oracle, not a runtime dependency.
- Selected `1deat0r/hermes-agent-rust` (MIT) as the parity base and retargeted
  the target from its `5d59366` pin to the installed Hermes v0.23.6 at
  `a6d60ed`.
- Replaced `SPEC.md`, `PLAN.md`, `TODO.md`, `RULES.md`, `FILEMAP.md`, and
  `AGENTS.md` with the full-runtime contract, architecture, 80-task backlog,
  data-compatibility rules, and new ownership map.
- Added `research/option-b/base-decision.md` with the base/license comparison
  and rejected alternatives.
- Added `research/option-b/week-one.md`: one real no-Python vertical slice,
  the critical path, and the realistic limits of a week of parallel work.
- Added `agents/ASSIGNMENTS.md`: non-overlapping lanes for Buffy, Lyra, Rowan,
  Codex, two OpenCode agents, Hermes, and Vibe.
- Marked the old client-only work orders and CLI requirements as historical
  references.
- Added granular work orders for all lanes in `agents/`, split
  OpenCode into local tools and registry/toolsets/MCP, and indexed 300 tasks in
  `agents/TASK-INDEX.md`.
- Split the merged provider and prompt/context work out of Lyra and Rowan into
  a new lane, Lapis. Nine lanes, 300 tasks: Lyra 30, Rowan 30, Lapis 60.
- Added a standalone no-mock-code rule to `RULES.md`: fake success, stubs,
  `todo!()`, fixture-backed production paths, and “wire later” branches are
  rejected.
- Added a mandatory session-start rule: every agent must load and use the
  `ponytail` and `caveman` skills before reading or changing code.
- Added a mandatory gateway-MCP rule: use the configured tool-capable `gateway`
  server, not the later `hermes-gateway-v1` server or a substitute.
- Added short new-chat prompts for all nine lanes; the working copy now lives
  on the user's Desktop outside this repo.

### Added

- Deep `SPEC.md` product contract for a shared backend with a default CLI and
  an opt-in TUI: requirement IDs, lifecycle flows, protocol obligations,
  interface switching, command surface, UI states, testing matrix, milestones,
  and per-task ownership.
- `FILEMAP.md` with every planned source file, owner, purpose, and package.
- `research/frontend/harness-survey.md`: Codex, Claude Code, Gemini CLI,
  OpenCode, Crush, and Hermes frontend survey with sources.
- `research/frontend/gaps.md`: adopt/match/research/reject triage.
- `research/frontend/investigation-backlog.md`: I1–I20 open frontend questions.
- Integrator work order `agents/buffy.md` for spec control, PR gating, live
  conformance, security, performance, release, harness research, frontend
  parity, and acceptance sign-off.
- `verification/` workspace for reproducible merge, security, performance, and
  acceptance evidence.
- Parallel work orders for Lyra (backend/protocol/config), Rowan
  (CLI/TUI/ops/release), and Buffy (integrator), with no overlapping file
  ownership.
- Crate skeletons for `hb-core`, `hb-protocol`, `hb-rpc`, `hb-tui`, and
  `hb-compat` so each agent has an exclusive workspace path.
- Root `AGENTS.md` entry point for repository agents.

### Changed (historical client plan)

- Product scope: CLI is the default; TUI is an opt-in second frontend selected
  by `--tui`, `HB_INTERFACE`, or `display.interface`, with `--cli` as the
  override. Both share one session and protocol client.
- `TODO.md` expanded to 70 tasks, including TUI shell, rendering, overlays,
  productivity, switching, and frontend research.
- `RULES.md` now covers both interfaces: CLI no alternate screen; TUI opt-in,
  TTY-only, and always restores the terminal.
- `agents/README.md` assigns `research/frontend/**`, `FILEMAP.md`, and shared
  docs to Buffy, and adds the frontend integration order.
- `PLAN.md` profile and session notes now match the verified contract.
- The repository is public.

## [0.1.0] - 2026-12-05

### Added

- Cargo workspace with the `hb` binary.
- Offline `hb doctor` and `hb config path`.
- Release profile: LTO, one codegen unit, abort on panic, strip symbols.
- Project research corpus: CLI help, subcommands, config keys, environment
  names, database tables/schema, documentation index, provider, toolset, and
  platform inventories.
- Full-system plan and 50-task backlog.

### Known limitations

- `hb chat` and the gateway client are not implemented.
- Neither CLI nor TUI chat exists.
- No model call, live chat, approval flow, or reconnect test has run.
- Remote gateway auth/TLS and performance baselines are unverified.

## Wave-two expansion — 2070 active tasks

- Merged #132 (O2F/O2L schema hardening), #134 (O2C/O2I MCP transport),
  #138 (Hermes cron core), #147 (O1U todo workflow), #148 (O1V guard
  composition); ticked 32 proven boxes (O1 301–305/310–314/320,
  O2 102/151–154/157–158/181–187/212–214/216/232/234, H69).
- +250 open boxes: O1 O1AE–O1AI (401–450), O2 O2Z–O2AD (351–400),
  Hermes H35–H39 (351–400),  Vibe-1 V35–V39 (351–400), Vibe-2 W30–W34
  (301–350). All independent, same-file batchable, max 3 per PR.

## Wave-three expansion — 3570 active tasks

- +300 boxes per lane (+1500 total): O1 O1AJ–O1BM (451–750), O2 O2AE–O2BH
  (401–700), Hermes H40–H69 (401–700), Vibe-1 V40–V69 (401–700),
  Vibe-2 W35–W64 (351–650). Lowest-open-first, same-file batchable,
  max 3 per PR; headers, TASK-INDEX, ASSIGNMENTS, and the docs gate
  updated in lockstep.
