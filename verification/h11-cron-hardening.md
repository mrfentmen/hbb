# H11 evidence — cron hardening (tasks 111–120)

Date: 2026-12-05. Machine: macOS arm64, cargo 1.99.1 (Homebrew), Rust stable.
Worktree: `/Users/test/hbb-cronhard`, branch `agent/hermes/cron-hardening`,
based on `origin/main` at `07e33f3` (merge of PR #145).
Crate: `crates/hermes-cron` — **not on main**; the crate was brought in by
cherry-picking `origin/agent/hermes/cron-core` commit `1fdd6b0` (PR #138) as
the first commit of this branch (`cb526f3`), so the hardening work builds on
it. PR #138 remains open and unmerged; no conflict resolution was needed
(the cherry-pick applied clean).

Baseline before this package: 41 tests (8 unit + 33 fixture), all green.
After: **53 tests (20 unit + 33 fixture), all green.**

## Verdicts

| Task | Area | Verdict | Evidence |
|---|---|---|---|
| 111 | overlap prevention math | PASS | `overlap_prevention_claim_and_allowance_math`, `double_tick_sequence_prevents_double_fire` |
| 112 | missed-run catch-up classification | PASS | `catchup_classification_across_boundaries`, `catchup_grace_override_moves_boundary` |
| 113 | TZ transitions beyond fixtures | PASS | `lord_howe_half_hour_dst_holds_wall_clock`, `casey_offset_change_holds_wall_clock`, `spring_gap_minute_never_fires_in_gap` |
| 114 | run-history rotation/caps | PASS (cap was missing — added) | `run_history_rotation_oldest_first`, `run_history_caps_pinned`; new `history.rs` |
| 115 | log/secret leakage audit | PASS (clean) | Audit section below |
| 116 | claim TTL expiry / stuck-slot release | PASS | `claim_ttl_expiry_releases_slot` |
| 117 | restart persistence round-trip | PASS | `job_record_persistence_round_trip` (tempfile) |
| 118 | disabled-job semantics | PASS (flag exists) | `disabled_job_record_skips_scheduling_gate`; no gap |
| 119 | snapshot schema table | DONE | Table below |
| 120 | this file | DONE | — |

No real bugs in the pre-existing crate were found by the new tests; the one
product change is the missing history-cap module (task 114), which is
additive. Existing tests: 0 changed, 0 weakened, 0 deleted.

## Per-task detail

### 111 — overlap prevention (PASS)

Tested the claim/allowance helpers in `ticker.rs` against `overlap.json`
constants (`fire_claim_ttl_seconds` 300, `fire_claim_skew_seconds` 60,
`inflight_min_allowance_minutes` 30.0; upstream `cron/constants.py:9,13,17`,
`cron/scheduler.py:637`):

- `fire_claim_is_stale`: boundary exact — age 300s fresh, 301s stale;
  future-dated claims fresh within the 60s skew, stale beyond (not
  eternally fresh; `test_ticker_stall.py` TestFutureDatedClaims parity).
- `inflight_allowance_seconds`: `max(2×cadence, 30m floor)` — 10m cadence →
  1800s floor, 21m cadence → 2520s (2×cadence), 16m → 1920s.
- Simulated double-tick: with the deadline ticker (`advance_tick`), tick 2
  lands at `start + 2×60s` (no drift); a claim stamped at tick 1 is still
  fresh at tick 2 → the same job is skipped, not double-fired. An hour-old
  claim is stale → slot releasable. Force-release boundary pinned:
  `inflight_is_stale` exactly at the allowance (not stale) vs +1s (stale).
- The release latch itself (forced-release bookkeeping, repeat-budget
  non-spend) is the scheduler package's (contract §64); the math tested
  here is what that latch consumes.

### 112 — missed-run catch-up (PASS)

`classify_dispatch_lateness` boundaries (catch-up.json, `cron/jobs.py:973-980`):
|late| ≤ 300 → OnTime (300 exact), ≤ grace → Late (301, 1800 exact), >
grace → CatchUp (1801, 2700 — the fixture's hourly-45min case), negative
lateness classified on |late|. Default hourly grace 1800s.
`catch_up_allowed` with catch-up disabled: within grace (300, 1800) fires,
beyond (1801) skips; enabled admits everything. Override moves the
boundary: grace_minutes 120 → 7200s makes a 1h-late fire Late, 7201 skips.

### 113 — timezone transitions beyond the fixtures (PASS)

All expected values verified against local tzdata (zoneinfo) before
encoding:

- **Lord Howe ±30-min DST** (`Australia/Lord_Howe`, 30-min offset):
  `0 9 * * *` across both 2026 transitions holds 09:00 wall clock —
  2026-04-05 (+11:00 → +10:30, 30-min fall-back) and 2026-10-04 (+10:30 →
  +11:00, 30-min spring-forward). Asserts the returned offset literal.
- **Zone-offset change, no DST flag**: Antarctica/Casey 2020-03-08
  +11:00 → +08:00. From a 09:00+11 base the next occurrence is
  09:00+08 the same wall day, strictly later in UTC. Wall-clock invariant
  holds across a non-DST offset jump.
- **Spring-forward gap**: America/Toronto `15 2 * * *` across
  2026-03-08 (02:00→03:00 skipped): the resolved instant is strictly after
  base, within one day (no backlog burst), and renders as the 02:15 slot
  through the returned fold offset (zoneinfo/chrono gap extrapolation —
  no instant in the zone renders as the skipped wall time; the fold-offset
  render is the contract's candidate semantics, `cron/jobs.py:1246-1261`).

Fixture-adjacent cases (09:00 Toronto spring/fall, 365-day walk, fold=1
base, Lord Howe/Casey interval elapsed) were already pinned by the 33
fixture tests; these three extend beyond them.

### 114 — run-history rotation/caps (PASS; cap added)

The pre-existing crate had **no cap implementation** (only the
`MAX_COUNTED_SLOTS` missed-slot constant). Added `history.rs`, additive:

- `RUN_OUTPUT_KEEP = 50` — `_CRON_OUTPUT_DEFAULT_KEEP`
  (`cron/jobs.py:3291`), per-job run-output `.md` files.
- `MAX_TERMINAL_EXECUTIONS = 1000` — terminal ledger rows per profile
  (`cron/executions.py:33`).
- `rotate(history, keep)` — keeps the newest `keep` entries of an
  oldest-first history, oldest rotate off first (upstream
  `_prune_job_output` sorts newest-first and deletes `files[keep:]`,
  `cron/jobs.py:3299-3315`); `keep == 0` disables pruning, as upstream.

Tests: 57-entry history at keep 50 keeps entries 7..=56 (oldest seven
rotate off, newest stays), under-cap unchanged, keep-0 disabled.
`run_history_caps_pinned` cross-checks both constants against
`verification/fixtures/cron/run-history.json` citations.

### 115 — log/secret leakage audit (PASS — clean)

Static audit over `crates/hermes-cron/src/**` (all 11 modules + tests):

- Logging macros (`log::info!/warn!/error!/debug!/trace!`): **0 hits** in
  product code (grep over `log!|println!|eprintln!|dbg!|tracing|info!|warn!|error!|debug!|trace!`:
  no matches outside comments). The crate takes `log` as a dependency but
  the v1 scheduling core is pure math — nothing logs yet.
- `Debug` formatting of schedule payloads (`{:?}` on `JobRecord`/
  `Schedule`): 0 hits in product code; `#[derive(Debug)]` exists but no
  product path formats a record into a log/string.
- Secret-shaped data: grep over `secret|credential|password|token` in src
  — 1 comment hit ("token without \"at\"" — a parse comment, not a
  secret). No schedule payload, prompt, delivery target
  (`telegram:-100…`-shaped chat ids from the run-history fixture), or
  credential-shaped string is formatted anywhere in product code.
- Repo gates confirm: `cargo run -q -p xtask -- scan-secrets` →
  "secret scan: clean"; `-- scan-no-mock` → "no-mock scan: clean";
  `-- docs` → "docs gate: clean".
- Residual risk named: once the scheduler package adds logging, this audit
  must be repeated against the new log sites (the due-scan, claim, and
  delivery paths carry prompts and delivery targets).

### 116 — timeout/forced termination (PASS)

Claim-TTL math (`fire_claim_is_stale`, TTL 300s): held at exactly 300s,
releasable from 301s; a future-dated (skewed) stuck claim releases as soon
as the wall clock is more than 60s short of the stamp and holds while
within 60s. A stuck slot therefore never double-fires inside TTL + skew
and never wedges forever past it. The repeat-budget non-spend latch is the
scheduler package's (named at 111).

### 117 — scheduler restart persistence round-trip (PASS)

`job_record_persistence_round_trip`: a fully-populated `JobRecord`
(schedule cron expr, `repeat {times, completed}`, `state`, `enabled`,
`timezone`, `grace_minutes`, `catch_up`, `next_run_at`, `last_run_at`,
`skills`, unknown-key `origin`) is serialized to a temp file (tempfile
dev-dependency, workspace-available) and deserialized byte-equal
(`assert_eq!(back, rec)`); `next_run_at`, `grace_minutes`, and the
schedule (expr fingerprint: kind + expr) survive. Restart recompute parity:
the loaded record's schedule parses to the same `Schedule` and the
fingerprint compare (`cron` + `0 9 * * *`) is what keeps a hand-edited
schedule from inheriting a parked retry/recovery fire (upstream
`unreachable_retry.is_retry_fire:195-199`, `quota_hold.is_recovery_fire:73-84`
— expression equality, not a hash). "Recomputes without double-fire" beyond
the claim gate is the scheduler package's advance→claim window (contract
§68 missed-run fixtures already pin the restore-fires-once case).

### 118 — disabled-job semantics (PASS — flag exists, no gap)

`JobRecord.enabled` exists per the contract (run-history.json example
`"enabled": true`; upstream `cron/scheduler.py` due scan
`if not job.get("enabled", True): continue`, `cron/jobs.py:3259`; an
enabled+paused contradiction self-disables, `:2912-2916`). Tests pin:
a disabled record carries the flag the due scan honours (never reaches
next-fire math), the flag survives a serde round-trip explicitly, and
re-enabling restores normal next-fire computation. No field was invented;
no gap to record.

### 119 — JobRecord snapshot schema (contract §61/§65)

Persisted shape of `JobRecord` (`crates/hermes-cron/src/record.rs`;
frozen: `website/docs/developer-guide/cron-internals.md:61-87`,
machine-readable `verification/fixtures/cron/run-history.json`):

| Field | Type (serde) | Source / cite |
|---|---|---|
| `id` | `String` (required) — 12 hex chars | `cron/jobs.py:1833` |
| `name` | `String` (default `""`) | `cron/job_definition.py:14-18` |
| `prompt` | `String` (default `""`) | `cron/job_definition.py:14-18` |
| `schedule` | `ScheduleField` = `Schedule` (`{"kind":"interval"\|"cron"\|"once", …}`) or legacy raw string | `cron/jobs.py:791-864`; untagged enum accepts both |
| `repeat` | `Option<Repeat>`; `Repeat { times: Option<i64> (null=forever), completed: i64 }`; strings coerce, ≤0 → None | `cron/jobs.py:649-675` |
| `state` | `JobState` snake_case enum: `scheduled\|paused\|completed\|running` (default `scheduled`) | docs `cron-internals.md:133-141` |
| `enabled` | `bool` (default `true`) | run-history.json example; due-scan gate `cron/jobs.py:3259` |
| `timezone` | `Option<String>` (IANA key; absent → profile zone), skipped when None | `cron/jobs.py:1207,1243` |
| `grace_minutes` | `Option<i64>` whole minutes 0–1440, cron-kind only, skipped when None | `cron/jobs_time.py:78-116`; `jobs_invariants.py:45-66` |
| `catch_up` | `Option<bool>`, skipped when None; absent → global config, never null | `cron/jobs.py:1901-1911` |
| `next_run_at` | `Option<String>` ISO instant (scheduler-owned) | `cron/job_definition.py:1-5` |
| `last_run_at` | `Option<String>` ISO instant | `cron/job_definition.py:1-5` |
| `skill` | `Option<String>` legacy single, promoted into `skills` at load | docs `cron-internals.md:142-144` |
| `skills` | `Option<Vec<String>>` | `JOB_DEFINITION_FIELDS` |
| *(unknown keys)* | `serde(flatten)` map — survive a round-trip | run-history.json example (`created_at`, `model`, `deliver`, …) |

Not typed in the Rust scheduling slice (persisted upstream, owned by the
later run-history package): `last_status`, `last_error`, `last_failure`,
`last_delivery_error`, `last_delivery_unverified`, `failure_streak`,
`last_dispatch` — shape frozen in run-history.json
(`job_status_literals`, `failure_fields`); they pass through the flatten
map today. This table is the task-119 deliverable.

## Gates (all run in /Users/test/hbb-cronhard)

| Gate | Result |
|---|---|
| `cargo fmt --check` | clean |
| `cargo clippy --all-targets -- -D warnings` | clean |
| `cargo test -p hermes-cron` | 20 unit + 33 fixture = 53 passed, 0 failed |
| `cargo run -q -p xtask -- scan-secrets` | secret scan: clean |
| `cargo run -q -p xtask -- scan-no-mock` | no-mock scan: clean |
| `cargo run -q -p xtask -- docs` | docs gate: clean |
| disk `df -h /` start | 548Gi available (926Gi total, 3% used) |
| disk end | 547Gi available (post-build, pre-clean); `cargo clean` run after commit prep |

`cargo clean` run after commit prep.

## Gaps (named, not filled)

1. Scheduler/dispatch/ledger packages do not exist yet — overlap release
   latch, due-scan advance→claim window, ledger writes are pinned as math/
   schema here, not as behavior (same scoping as the cron-core PR #138).
2. Leap-day fixture cases remain upstream `TBD` (cron-contract.md gap 2).
3. Lord Howe/Casey expected values verified against local tzdata (macOS
   zoneinfo), not the pinned oracle tree — no oracle run exists for them
   (matches the contract's leap-day situation: no upstream test pins them).
4. Task 115 audit must be repeated when the scheduler package introduces
   logging.
