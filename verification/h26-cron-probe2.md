# H26 second cron probe wave — tasks 261-270 (Hermes lane)

Date: 2026-12-06. Lane: Hermes. Branch:
`agent/buffy/h25-260-h26-261-262`, cut from `origin/main` `5c06c48`.
Machine: Darwin arm64 (macOS 27.0.1). Upstream pin:
`a6d60eda2aa6d0bf59189a79647ca8e35600a141` per `cron-contract.md` and
`verification/fixtures/cron/PROVENANCE.md`.

## Scope

Fixture and pure-helper probes only. The cron scheduler/retry runtime is not
implemented at this pin (`hermes-cron` has scheduling math, record shapes, and
history rotation; no dispatch, claim, retry parking, or ledger). A fixture
probe is not a runtime pass, and the blocked items below stay blocked.

Test file: `crates/hermes-cron/tests/h26_probe_edges.rs`.

## Task 261 — retry-ladder exhaustion

`retry_ladder_exhaustion_is_fixture_bounded` asserts:

- pin `a6d60ed…`; model-unreachable ladder `[300, 900, 1800]`, exactly three
  rungs, no fourth, total under one hour;
- storage-busy ladder `[60, 300]`; `default_enabled: true`;
- all seven recorded cases exist by name (off-lattice weekly retry, schedule
  edit, `will_retry`, model-reset/one-shot, non-spend, storage-busy);
- the exhaustion case has four steps: attempts 1–3 use the three rungs, step 4
  says `ladder exhausted`, returns to the natural schedule, and clears retry
  state;
- one-shot reset and the “repeat budget never bumped twice” expectations are
  present.

Verdict: PASS (fixture contract). BLOCKED at runtime — no retry parking,
ladder application, or repeat-budget enforcement exists in `hermes-cron` yet.

## Task 262 — run-history pagination

`run_history_caps_and_page_boundary_are_fixture_bounded` asserts:

- `RUN_OUTPUT_KEEP = 50` and `MAX_TERMINAL_EXECUTIONS = 1000`, matching the
  fixture’s run-output and ledger pruning cites;
- 57 oldest-first outputs rotate to the newest 50: oldest entries `0..6` drop,
  `7..56` remain;
- a newest-first 20-entry page over the retained window starts at 56 and ends
  at 37;
- an exact-cap history is unchanged; `keep == 0` disables pruning.

Verdict: PASS (cap/rotation + page boundary over retained history).
BLOCKED for true offset/limit pagination: no history listing API (limit,
offset, cursor) exists at this pin. The page assertion is a deterministic slice
over the retained vector, not a production endpoint.

## Task 263 — overlapping-job policies

`overlap_policies_are_fixture_bounded` reads `fixtures/cron/overlap.json` and
asserts the frozen policy: skip, queue, and manual run-now as an extra fire;
`replace: none` (upstream has no replace). It pins the five constants
(`FIRE_CLAIM_TTL_SECONDS=300`, `FIRE_CLAIM_SKEW_SECONDS=60`,
`CLAIM_TTL_INACTIVITY_HEADROOM=3`, `INFLIGHT_MIN_ALLOWANCE_MINUTES=30`,
`TICKER_INTERVAL_SECONDS=60`), all nine cases by name, the claim boundary
(fresh at 300s, stale at 301s; future claims fresh only inside 60s), and the
in-flight allowance (`max(2 x cadence, 30m)`; 6h cadence -> 12h, weekly -> 4w).

Verdict: PASS (fixture + pure math). BLOCKED at runtime: no dispatch loop,
claim store, worker pool, or wedge-release path exists in `hermes-cron`.

## Task 264 — cron probe latency

Machine: Darwin arm64, macOS 27.0.1, rustc 1.99.1 (Homebrew). Date:
2026-12-06. Debug build, single test thread, `Instant` around 10,000 calls of
each pure helper. One sample; no threshold is asserted.

| Helper | Sample |
|---|---:|
| `advance_tick` | 197 ns/op |
| `rotate(57, 50)` | 784 ns/op |

Command:

```bash
cargo test -p hermes-cron --test h26_probe_edges cron_core_latency_is_recorded -- --nocapture --test-threads=1
```

This is pure-function throughput, not scheduler latency: no job dispatch,
claim I/O, or SQLite ledger exists to measure.

## Task 265 — extended cron coverage table

| Surface | Probe | Result |
|---|---|---|
| schedule parse (all kinds) | `fixtures.rs` schedule tests | PASS (existing) |
| next-fire / DST / pinned zones | `fixtures.rs` next-fire tests | PASS (existing) |
| grace and catch-up classification | `fixtures.rs` catch-up tests | PASS (existing) |
| ticker deadline + claim staleness | `fixtures.rs` ticker tests | PASS (existing) |
| overlap policy constants and nine cases | `h26_probe_edges.rs` (263) | PASS (fixture) |
| retry ladders / exhaustion | `h26_probe_edges.rs` (261) | PASS (fixture) |
| run-history caps / rotation | `h26_probe_edges.rs` (262) | PASS (helper) |
| run-history page boundary | `h26_probe_edges.rs` (262) | PASS (retained-vector slice) |
| job record round-trip | `fixtures.rs` + crate unit tests | PASS (existing) |
| latency sample | `h26_probe_edges.rs` (264) | RECORDED |

## Task 266 — still-unprobed cron paths blocked

Not counted as coverage:

1. Any actual fire/dispatch loop (`tick`, worker pool, run-now) — no runtime.
2. Durable fire-claim acquisition and cross-process CAS — no claim store.
3. Retry parking, ladder application, quota hold, repeat-budget enforcement.
4. SQLite execution ledger and per-job run-output files — no DB/file I/O.
5. Offset/limit/cursor history API — no listing endpoint.
6. Live cron job firing and jitter — task 69 blocker remains.
7. Wedge recovery and multiplex claim release — fixture cites only.

## Task 267 — no-mock audit for cron probe code

`verification/probes/probe_no_mock_audit.py` scans every probe script
(including `cron_probe_213_overlap_policy.py`) for mock frameworks and
placeholder markers. Result: 19 files scanned, `clean mock framework`,
`clean placeholder marker`, exit 0. Rust probe code is covered by
`cargo run --locked -q -p xtask -- scan-no-mock` (clean).

## Task 268 — secret scan for cron fixtures

`python3 verification/probes/redaction-audit.py` covers all committed
fixtures. Result: 23 files scanned, every hard class clean, exit 0. The three
soft path hits are synthetic values in gateway/ACP fixtures, not cron and not
credentials. `cargo run --locked -q -p xtask -- scan-secrets` is clean.

## Task 269 — probe pin and upstream paths

Package base: `3f22082` (PR #237 merge candidate; parent `5c06c48`).
Upstream pin: `a6d60eda2aa6d0bf59189a79647ca8e35600a141` (Hermes Agent
v0.23.6), matching `cron-contract.md` and `fixtures/cron/PROVENANCE.md`.

| Artifact | Contract cite | Upstream path |
|---|---|---|
| `crates/hermes-cron/tests/h26_probe_edges.rs` | §61-§66 | `cron/jobs.py`, `cron/constants.py`, `cron/scheduler.py`, `cron/executions.py`, `cron/unreachable_retry.py` |
| `verification/fixtures/cron/overlap.json` | §64 | `cron/scheduler.py:1025-1031,4089-4093,4160-4162`; `cron/constants.py:9,13,17`; `tests/cron/test_parallel_pool.py`, `test_inflight_stale_guard.py`, `test_cron_multiplex_inflight_release.py` |
| `verification/fixtures/cron/retry-ladder.json` | §66 | `cron/unreachable_retry.py:29-99,148-248`; `tests/cron/test_unreachable_retry.py` |
| `verification/fixtures/cron/run-history.json` | §65 | `cron/jobs.py:3291`; `cron/executions.py:33` |
| `verification/probes/probe_no_mock_audit.py` | RULES §0.1 | probe-only scan |

## Task 270 — second cron probe rollup

| Task | Verdict | Evidence |
|---|---|---|
| 261 retry-ladder exhaustion | PASS (fixture) / BLOCKED (runtime) | 3 rungs, 7 cases |
| 262 run-history pagination | PASS (cap/rotation) / BLOCKED (offset API) | 50/1000 caps, 57->50, page 56..37 |
| 263 overlapping policies | PASS (fixture + math) / BLOCKED (runtime) | 9 cases, no replace, claim boundaries |
| 264 cron latency | RECORDED | 197 ns/op, 784 ns/op; machine/date above |
| 265 coverage table | PASS | every surface classified |
| 266 unprobed blocked | PASS | 7 blocked paths named |
| 267 no-mock audit | PASS | 19 probe files, clean |
| 268 secret scan | PASS | 23 fixtures, hard classes clean |
| 269 pin/paths | PASS | pin and five artifacts cited |
| 270 rollup | PASS | this table |

Package verdict: 10/10 tasks complete. Seven runtime paths remain blocked
and are not counted as passes.

## Commands

```bash
cargo fmt -p hermes-cron -- --check
cargo test -p hermes-cron --test h26_probe_edges
cargo test -p hermes-cron
cargo clippy -p hermes-cron --all-targets -- -D warnings
```

## Test pins

- `crates/hermes-cron/tests/h26_probe_edges.rs::retry_ladder_exhaustion_is_fixture_bounded`
- `crates/hermes-cron/tests/h26_probe_edges.rs::overlap_policies_are_fixture_bounded`
- `crates/hermes-cron/tests/h26_probe_edges.rs::run_history_caps_and_page_boundary_are_fixture_bounded`
- `crates/hermes-cron/tests/h26_probe_edges.rs::cron_core_latency_is_recorded`

## Residual risks

- The ladder test proves the fixture is internally consistent and bounded; it
  cannot catch a runtime retry bug because there is no runtime.
- The history test proves cap/rotation math; it cannot prove a future API’s
  ordering or cursor semantics.
- `run-history.json` also carries job-record/ledger/metrics shapes; this
  package probes only the caps and page boundary, not those schemas.
- The overlap test proves the fixture and claim/allowance math; it cannot
  catch a dispatch or CAS race because neither runtime exists.
- The latency sample is a debug-build pure-function record, not a scheduler
  benchmark; it makes no performance claim.
