# H42 cron verification two — restart/budgets/DST/replay (tasks 421–430)

> **Executed confirmation (2026-12-06):**
> `verification/h39-h43-execution.md` supersedes the DEFERRED rows below.
> `cargo test -p hermes-cron` is 57/57; 421–425 pass, including both DST
> cases and committed-fixture replay; `scan-no-mock` and `scan-secrets`
> are clean. Leap-day TBD, live fire, drift, and retry application remain
> open limits.

Date: 2026-12-06. Branch: `agent/hermes/h42-cron-verify2` (from `origin/main` @ `383ed62`).
Machine: macOS arm64. Work ONLY in `/Users/test/hbb-h42`.
Touch ONLY this file: `verification/h42-cron-verify2.md`. No crate edits.

Sources (all on main, static reads): `crates/hermes-cron/src/*.rs`
(`history.rs`, `ticker.rs`, `grace.rs`, `next_fire.rs`, `cron_expr.rs`,
`tz.rs`, `record.rs`, `tests.rs`), `crates/hermes-cron/tests/fixtures.rs`,
`verification/fixtures/cron/*.json`, `verification/cron-contract.md`
(§62–69), `verification/h16-cron-evidence.md` (open PR #188),
`verification/h21-cron-probes.md` (open PR #204).

Committed Rust suite shape at write time: 20 lib + 33 fixture tests
(`crates/hermes-cron/src/tests.rs`, `tests/fixtures.rs`) — cited, not run
(§0.1: execution belongs to CI; the suite is green on main per the merged
PRs' CI runs).

## 421 — history survives restart (PASS)

- Rotation engine: `history::rotate` keeps the newest `keep` entries,
  `keep == 0` disables pruning (`history.rs:22-27`).
  Pinned by `run_history_rotation_oldest_first` (`tests.rs:397-409`:
  57 entries → newest 50, oldest seven rotate off) and
  `run_history_caps_pinned` (`tests.rs:411-431`: ledger cap 1000,
  run-output keep 50, both asserted against `run-history.json`).
- Persistence round-trip: `job_record_persistence_round_trip`
  (`tests.rs:460-509`) writes a full `JobRecord` to a tempfile
  (`tempfile::tempdir`, `:462-463`), reads it back, asserts equality
  (`:491`) with `next_run_at`, `grace_minutes: 45`, timezone surviving
  (`:492-497`).
- Restart recompute, no double-fire: the loaded record's schedule
  fingerprint must still match the stored expr (`:498-508`); next-fire
  math re-anchors on `base` = parsed `last_run_at` else `now`
  (`next_fire.rs:31-35`), so a restart recomputes the same slot instead
  of firing twice. The claim gate itself is the scheduler package's.

## 422 — retry budgets cap attempts (PASS, bounds pinned; ladder port pending)

- Ladders (upstream `cron/unreachable_retry.py:37-43`, transcribed):
  model-unreachable `(300, 900, 1800)`s, storage-busy `(60, 300)`s
  (`retry-ladder.json:7-17`; doc `cron.md:548-589` cited at `:17`).
- Bounded-budget rules (`retry-ladder.json:19-67`, 7 cases): run 4 with
  the ladder exhausted returns to the natural schedule and clears retry
  state (`ladder-advances-then-exhausts`); `will_retry` mirrors
  `plan_retry` (`will-retry-mirrors-plan-retry`); expr fingerprint denies
  a parked retry after a hand edit
  (`schedule-edit-during-a-parked-retry-reanchors-without-firing`);
  reaching the model resets; one-shots never enter; rungs never spend
  repeat budget.
- Rust-side pins: `retry_ladder_constants_pinned`
  (`tests/fixtures.rs:759-774`) asserts both ladders against the fixture.
  Backstop bounds in `ticker.rs`: claim TTL 300s + 60s skew
  (`:8-16`, `:44-48`), in-flight stale allowance `max(2 × cadence, 30m)`
  (`:50-65`). Contract: §66 FROZEN, Rust retry port pending.
- Verdict: budgets are bounded by construction (3 rungs / 2 rungs, then
  natural schedule + notice). No unbounded retry exists in the pinned
  math. PASS on bounds; ladder *application* remains the retry package's.

## 423 — spring-forward skips the missing hour (PASS)

- Fixture: `next-fire.json` `dst-spring-forward-holds-wall-clock`
  (`:8-15`, upstream `test_compute_next_run_dst.py:39-45`): 09:00 Toronto
  2026-03-07 EST → next 09:00 EDT, wall clock held across the transition.
- Gap case: `spring_gap_minute_never_fires_in_gap` (`tests.rs:357-387`):
  02:15 on 2026-03-08 (inside the 02:00→03:00 gap) never fires in the gap —
  strictly-later instant, <25h out, no backlog burst.
- Mechanism: fold probing — each candidate wall clock resolves through
  both folds, earliest instant strictly after `base` wins
  (`cron_expr.rs:203-232`, upstream `cron/jobs.py:1246-1261`); gap times
  get zoneinfo-extrapolated folds (`tz.rs:63-101`). Rust test
  `dst_spring_forward_holds_wall_clock` (`tests/fixtures.rs:85-104`)
  asserts 09:00 + offset flip EST→EDT.

## 424 — fall-back fires once per intent (PASS)

- Fixture: `next-fire.json` `fall-back-second-occurrence-is-strictly-future`
  (`:32-40`, upstream `test_compute_next_run_dst.py:59-71`): base
  01:15 fold=1 → next strictly-later instant at wall (01, 30).
- Rust test `fall_back_second_occurrence_is_strictly_future`
  (`tests/fixtures.rs:159-184`) asserts `next > base` AND wall (1, 30).
- Mechanism: both-folds-or-step — when both folds land at/below base
  (fold=1 base inside the repeated hour), step to the next occurrence
  after the candidate (`cron_expr.rs:224-231`). One fire per intent, never
  a replay of the already-taken occurrence. Companion:
  `every_minute_never_returns_past` (`:186-205`) and the 365-day walk
  (`year_walk_never_drifts`, `:128-157`, all 365 at 09:00 Toronto).

## 425 — fixtures replay from committed files (PASS)

Every replay test reads the committed JSON (`FIXTURE_DIR =
crates/hermes-cron/../../verification/fixtures/cron`,
`tests/fixtures.rs:20-25`); no inline copies, nothing invented.

| Fixture | Cases | Replay tests (`tests/fixtures.rs`, `src/tests.rs`) |
|---|---|---|
| `next-fire.json` | 12 | `dst_spring_forward_holds_wall_clock` :85, `dst_fall_back_holds_wall_clock` :107, `year_walk_never_drifts` :130, `fall_back_second_occurrence_is_strictly_future` :162, `every_minute_never_returns_past` :187, `interval_elapsed_duration_across_dst` :210, `pinned_zone_job_fires_on_its_own_clock` :245, `two_pinned_jobs_each_their_own_nine_am` :273, `pin_change_recomputes_instant_in_new_zone` :302, `legacy_utc_offset_row_still_fires` :328, `genuine_expr_edit_reanchors_without_firing` :368, `cron_computes_from_last_run_at_not_now` :395; lib: `spring_gap_minute_never_fires_in_gap` (`tests.rs:362`) |
| `catch-up.json` | 9 | `hourly_45min_late_computed_window_is_catch_up` :423, `override_widens_window_same_run_only_late` :444, `zero_grace_plus_catch_up_disabled_skips` :462, `zero_grace_still_fires_on_time_tick` :485, `explicit_grace_zero_skips_real_miss_even_with_default_catch_up` :499, `stored_zero_round_trips_floored` :535, `grace_refused_on_non_cron_schedule` :556, `global_catch_up_missed_off_skips_stale_keeps_grace_and_manual` :586, `uncomputable_next_still_catches_up` :618 |
| `overlap.json` | 9 | `overlap_constants_pinned` :639, `inflight_allowance_at_least_two_intervals` :693 (+ lib `claim_ttl_expiry_releases_slot` `tests.rs:439`, `double_tick_sequence_prevents_double_fire`) |
| `missed-run.json` | 9 | `missed_run_constants_pinned` :727, `oneshot_beyond_grace_returns_none` :743 |
| `retry-ladder.json` | 7 | `retry_ladder_constants_pinned` :760 (application rules pinned as fixture `expected`, port pending per §66) |
| `run-history.json` | shape | `job_record_round_trip` :806, lib `run_history_rotation_oldest_first` (`tests.rs:398`), `run_history_caps_pinned` (`:412`), `job_record_persistence_round_trip` (`:461`) |
| `leap-day.json` | 4, all TBD | `leap_day_cases_are_tbd` :783 — asserts every `expected` still starts with `TBD` (see 430) |

Committed suite shape (cited, not run — §0.1): 20 lib + 33 fixture tests.

## 426 — verdict table

| Task | Claim | Verdict | Evidence |
|---|---|---|---|
| 421 | history survives restart | PASS | rotation `history.rs:22-27` + tempfile round-trip `tests.rs:460-509`; recompute-no-double-fire `:498-508`, `next_fire.rs:31-35` |
| 422 | retry budgets cap attempts | PASS (bounds; port pending) | ladders `retry-ladder.json:7-17`; 7 bounded cases `:19-67`; Rust pin `fixtures.rs:759-774`; backstop `ticker.rs:44-65`; contract §66 |
| 423 | spring-forward skips missing hour | PASS | fixture `next-fire.json:8-15`; gap test `tests.rs:357-387`; fold probe `cron_expr.rs:203-232`, `tz.rs:63-101` |
| 424 | fall-back fires once per intent | PASS | fold-1 case `next-fire.json:32-40`; test `fixtures.rs:159-184`; both-folds-or-step `cron_expr.rs:224-231` |
| 425 | fixtures replay from committed files | PASS | map above; committed suite shape (20 lib + 33 fixture, cited not run) |
| 427 | no-mock scan | DEFERRED | h14 branch point below |
| 428 | secret scan | DEFERRED | h14 branch point below |
| 429 | publish | DONE (this file; commands below, not run here) | — |
| 430 | limits | RECORDED | leap-day TBD, live fire BLOCKED, drift unmeasured |

## 427/428 — scans DEFERRED (h14 branch point)

Not run in this task (verification-only lane, no new Rust code to scan —
this task touches only this `.md` file). Branch point:
`verification/h14-rollup.md` task 143 deferred-checks table (`:50-70`)
owns deferred checks with lanes + unblock conditions; the scan commands
and clean baselines are tasks 146–147 (`:112-134`:
`cargo run -q -p xtask -- scan-no-mock` / `scan-secrets`, clean at
`f5c2503`). Re-run both on the merge commit before landing; H6 rows
(`:62-64`) already record cron runtime/drift checks as deferred.

## 429 — publish (deferred commands, not run here)

```bash
git push -u origin agent/hermes/h42-cron-verify2
gh pr create --title 'H42 cron verification two: restart/budgets/DST/replay (tasks 421-430)' \
  --body 'Verification only: verification/h42-cron-verify2.md. No crate edits. Suite cited, not run (§0.1; CI decides).'
```

No merge (lane rule).

## 430 — limits (not verified here)

- **Leap day TBD:** `leap-day.json` all 4 cases `TBD` — no upstream Feb-29
  test pins values (contract §67; `PROVENANCE.md:19`; h14 task-143 row).
  `leap_day_cases_are_tbd` (`fixtures.rs:782-799`) fails loudly if an
  expected value appears without an implementation. Nothing invented.
- **Live fire BLOCKED:** no firing runtime on main — same blocker as
  contract §69 and H16 task 161 (open PR #188): `hermes-cron` is pure
  scheduling math (`lib.rs:5-15`), no threads/dispatch/I/O. Unblock:
  scheduler package merged + one recorded run.
- **Drift unmeasured:** ticker deadline math (`ticker.rs:25-37`,
  `advance_tick`) is unit-pinned, but the 20-cycle / 0.1s drift
  assertions (contract §63, `test_cron_ticker_drift.py:61-79`) need a
  running ticker — deferred per h14 (`h14-rollup.md:64`).
- **Retry application unrun:** ladder *bounds* pinned; rung *behavior*
  (park/reset/fingerprint) lives in the retry package, probed UNRUN in
  H21 (open PR #204, probe 214).
