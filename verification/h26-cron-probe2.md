# H26 second cron probe wave — tasks 261-262 (Hermes lane)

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

## Commands

```bash
cargo fmt -p hermes-cron -- --check
cargo test -p hermes-cron --test h26_probe_edges
cargo test -p hermes-cron
cargo clippy -p hermes-cron --all-targets -- -D warnings
```

## Test pins

- `crates/hermes-cron/tests/h26_probe_edges.rs::retry_ladder_exhaustion_is_fixture_bounded`
- `crates/hermes-cron/tests/h26_probe_edges.rs::run_history_caps_and_page_boundary_are_fixture_bounded`

## Residual risks

- The ladder test proves the fixture is internally consistent and bounded; it
  cannot catch a runtime retry bug because there is no runtime.
- The history test proves cap/rotation math; it cannot prove a future API’s
  ordering or cursor semantics.
- `run-history.json` also carries job-record/ledger/metrics shapes; this
  package probes only the caps and page boundary, not those schemas.
