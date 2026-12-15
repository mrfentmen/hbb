# H37 cron edge verification (tasks 371–380)

> **Executed confirmation (2026-12-06):**
> `verification/h33-h38-execution.md` supersedes every DEFERRED and
> test-gap verdict below with real run output.

Date: 2026-12-06. Branch: `agent/hermes/h37-cron-edges` (from `origin/main`).
Workdir: `/Users/test/hbb-h37`. Scope: `verification/h37-cron-edges.md` only.

**Method: static reads, no execution.** Nothing was run: no cargo, no pytest,
no oracle. Every value below is transcribed from committed Rust source,
committed tests, or committed fixtures with `file:line` cites. Related
evidence parents: PR #188 (H16) and PR #204 (H21) are both **OPEN** (not
merged) at time of writing — cited as open PRs, not as merged files.

## Verdicts

| Task | Area | Verdict |
|---|---|---|
| 371 | malformed schedule → typed errors | DONE (5 inputs, static) |
| 372 | next-fire across DST fold | DONE (fixture + fold-probing cite, static) |
| 373 | overlap skip/queue/replace | DONE (replace = named non-option, static) |
| 374 | missed-run classify on_time/late/catch_up | DONE (boundaries + fixture cites, static) |
| 375 | evidence commands on clean checkout | BLOCKED (needs execution; owner CI/Buffy) |
| 376 | edge table | DONE (below) |
| 377 | scans | DEFERRED (h14 cites) |
| 378 | scans | DEFERRED (h14 cites) |
| 379 | publish | DONE with deferred commands |
| 380 | limits + risks | DONE (below) |

## 371 — five malformed inputs → typed errors (DONE, static)

All parse failures surface as one typed variant:
`CronError::InvalidSchedule` (`crates/hermes-cron/src/error.rs:17-25`,
built by `invalid_schedule` at `error.rs:28-30`, carrying input + usage
text). There is no second parse-error variant; job-knob failures use
`CronError::InvalidJob` (`error.rs:22-24`), which none of these five hit.
Rejection sites: empty input (`parse.rs:160-162`); bad `in …`/`every …`
duration (`parse.rs:171-173,185-188`); natural-language miss
(`parse.rs:195-198` → `None`); cron-shape validate fail
(`parse.rs:201-207` → `cron_expr.rs:42-57`); bad ISO stamp
(`parse.rs:211-215` → `parse_once` `parse.rs:245-270`).

| # | Input | Why rejected | Committed test cite |
|---|---|---|---|
| 1 | `garbage !!!` | falls through every branch → `Err(InvalidSchedule)` (`parse.rs:217`) | `src/tests.rs:85-88` (`parse_schedule_all_kinds`) |
| 2 | `61 9 * * *` | minute 61 outside 0–59 (`cron_expr.rs:120-122`) | `src/tests.rs:110` (`cron_expr_matches_and_bounds`) |
| 3 | `0 9 * * * * *` | 7 fields, neither 5 nor 6 (`cron_expr.rs:44-49`) | `src/tests.rs:109` |
| 4 | `@daily` | `@` fails charset gate (`cron_expr.rs:50-57`); macros rejected (divergence, `lib.rs:18-21`) | `src/tests.rs:111` |
| 5 | `every fcarsday` | unknown weekday → `natural_to_cron` `None` (`parse.rs:114-131`); cron-shape validate fails | `src/tests.rs:60` (`natural_language_to_cron`, `is_none`) |

## 372 — next-fire across DST fold (DONE, static)

Fold probing: `cron_expr::next_in_zone` (`cron_expr.rs:206-232`) — each
candidate wall clock resolves through both folds (`tz.rs:42-103`
`Zone::candidates`: `Ambiguous(a,b)` → fold 0/1; `None` gap →
zoneinfo-extrapolated folds) and the earliest instant strictly after base
wins (`cron_expr.rs:214-223`); fold=1-base fallback at `:224-231`.
Interval contrast: elapsed UTC math, never wall-clock (`next_fire.rs:59-70`).

| Fixture case (`next-fire.json`) | Timestamps | Assert (committed test) |
|---|---|---|
| `dst-spring-forward-holds-wall-clock` (json:8-15) | last `2026-03-07T09:00:00-05:00` → 09:00 EDT | `tests/fixtures.rs:83-104` hour/min == (9,0), offset −4h |
| `dst-fall-back-holds-wall-clock` (json:16-23) | last `2026-10-31T09:00:00-04:00` → 09:00 EST | `tests/fixtures.rs:106-126` (9,0), offset −5h |
| `fall-back-second-occurrence-is-strictly-future` (json:32-40) | last `2026-11-01T01:15:00-05:00` fold=1 → 01:30 strictly later | `tests/fixtures.rs:159-184` `next > base`, (1,30) |
| `every-minute-never-returns-past` (json:41-49) | last `2026-11-01T01:59:00-04:00` fold=0 | `tests/fixtures.rs:186-205` `next > base` |
| `interval-elapsed-duration-across-dst` (json:50-63) | 6 starts (Toronto ×3, Lord Howe ×2, UTC ×1) | `tests/fixtures.rs:207-242` `next−start == 2h`, offset preserved |

## 373 — overlap skip / queue / replace (DONE, static)

Policy summary pinned by `overlap.json:5` provenance: **skip** (running set
skipped, no dispatch); **queue** (claim only when worker starts); manual
run-now is an extra fire; **replace: none — not an upstream option**.
Constants: TTL 300 / skew 60 / headroom 3 / floor 30m / tick 60s
(`ticker.rs:7-16`; pinned `tests/fixtures.rs:637-660` against
`overlap.json:7-20`, sources `cron/constants.py:9,13,17`,
`cron/scheduler.py:637`, `cron/jobs.py:109`).

- **skip**: fresh claim inside TTL ⇒ same-job next tick skipped.
  Math `fire_claim_is_stale` (`ticker.rs:44-48`); cases
  `running-set-prevents-double-dispatch` (overlap.json:21-27,
  source `test_parallel_pool.py:14-46`) and
  `misfire-backstop-respects-fresh-external-claim` (overlap.json:34-39).
  Committed: `tests/fixtures.rs:662-686`, `src/tests.rs:165-205`
  (`overlap_prevention_claim_and_allowance_math`), `src/tests.rs:210-233`
  (`double_tick_sequence_prevents_double_fire`).
- **queue**: claim acquired only when worker starts
  (`claim-acquired-only-when-worker-starts`, overlap.json:28-33,
  `test_parallel_pool.py:48-90`); no queue-depth math in this crate —
  scheduler-package concern, named not invented.
- **replace**: does NOT exist upstream — recorded as named constraint per
  `cron-contract.md:184-227` ("a Rust `replace` variant would be a
  divergence"). No `replace` symbol in `ticker.rs` or `overlap.json`.
- **allowance math**: `inflight_allowance_seconds = max(2×cadence, 30m)`
  (`ticker.rs:52-54`); wedge predicate `inflight_is_stale` (`ticker.rs:59-65`).
  Cases: `inflight-allowance-at-least-two-intervals` (overlap.json:40-45,
  `test_inflight_stale_guard.py:212-242`) committed
  `tests/fixtures.rs:688-719`; wedged/pending/multiplex cases
  (overlap.json:46-76) are scheduler-package scenarios, math pinned only.

## 374 — missed-run classify on_time / late / catch_up (DONE, static)

Boundaries (`grace.rs:83-92` `_classify_dispatch_lateness`): `|late| ≤ 300`
→ on_time; `≤ grace` → late; `> grace` → catch_up. Grace compute
(`grace.rs:38-45`): override `max(mins×60, 120)` else
`max(120, min(period/2, 7200))`; constants 120/7200/300
(`grace.rs:7-11`, `catch-up.json:7-18`). Admission
(`grace.rs:99-101`): off ⇒ only within-grace fires.
Committed boundary tests: `src/tests.rs:114-134`
(`grace_compute_and_classify`: 300 on_time, 301 late, 1800 late,
1801 catch_up, −500 late), `src/tests.rs:240-280`
(`catchup_classification_across_boundaries/grace_override`).

| Fixture case | late vs grace | Kind (committed cite) |
|---|---|---|
| `hourly-45min-late…` (catch-up.json:19-30) | 2700 > 1800 default | catch_up, fires (`tests/fixtures.rs:422-441`) |
| `override-widens-window…` (catch-up.json:31-41) | 2700 ≤ 7200 (120m override) | late (`tests/fixtures.rs:443-456`) |
| `zero-grace-plus-catch-up-disabled-skips` (catch-up.json:42-52) | 3600 > floored 120 | skipped when off (`tests/fixtures.rs:458-482`) |
| `zero-grace-still-fires-on-time-tick` (catch-up.json:53-62) | 20 ≤ 300 tolerance | on_time, due (`tests/fixtures.rs:484-496`) |
| `explicit-grace-zero-skips-real-miss…` (catch-up.json:63-72) | 3600 > 120 | catch_up; next anchors 2026-10-23 09:00 NY (`tests/fixtures.rs:498-532`) |
| `stored-zero-round-trips-floored` (catch-up.json:73-79) | 0→120, 45→2700 | (`tests/fixtures.rs:534-553`) |
| `grace-refused-on-non-cron-schedule` (catch-up.json:80-86) | n/a (`InvalidJob`) | (`tests/fixtures.rs:555-579`; `grace.rs:58-79`) |
| `global-catch-up-…` (catch-up.json:87-97) | 14400 stale / 30 grace | off skips stale only (`tests/fixtures.rs:581-611`) |
| `uncomputable-next-still-catches-up` (catch-up.json:98-102) | None ⇒ due | Feb-30 never matches (`tests/fixtures.rs:613-630`) |
| missed-run `stale-reminder-oneshot…` (missed-run.json:32-38) | past 120s one-shot grace | `None`, retired (`tests/fixtures.rs:739-752`; `next_fire.rs:43-58`, `ONESHOT_GRACE_SECONDS` `next_fire.rs:19`) |

## 375 — evidence commands on clean checkout (BLOCKED)

**BLOCKED — needs execution; not run here.** Owner: CI / Buffy; deferred
command below. Fixture + command text already exist from H6 (not re-created):
`verification/fixtures/cron/local-job.sh`,
`verification/fixtures/cron/local-job.command.txt` (task-69 evidence;
`cron-contract.md:343-356`). Deferred clean-checkout command (needs a cron
runtime; not executed):

```bash
git worktree list && cargo test -p hermes-cron && cargo fmt --check
```

## 376 — edge table

| Edge | Input | Expected | Source |
|---|---|---|---|
| empty schedule | `""` | `InvalidSchedule` + usage | `parse.rs:160-162`; `error.rs:10-14` |
| non-schedule text | `garbage !!!` | `InvalidSchedule` | `parse.rs:217`; `tests.rs:85-88` |
| minute out of range | `61 9 * * *` | `InvalidSchedule` | `cron_expr.rs:120-122`; `tests.rs:110` |
| 7-field expr | `0 9 * * * * *` | `InvalidSchedule` | `cron_expr.rs:44-49`; `tests.rs:109` |
| macro | `@daily` | `InvalidSchedule` (macros rejected) | `cron_expr.rs:50-57`; `lib.rs:18-21`; `tests.rs:111` |
| unknown weekday | `every fcarsday` | `InvalidSchedule` | `parse.rs:114-131`; `tests.rs:60` |
| zero/negative interval | `every 0m` | `InvalidSchedule` (Rust-stricter, `lib.rs:26-27`) | `parse.rs:171-173,185-188` |
| spring-forward wall hold | 09:00 2026-03-07 EST | 09:00 EDT next | §372; `tests/fixtures.rs:83-104` |
| fall-back wall hold | 09:00 2026-10-31 EDT | 09:00 EST next | §372; `tests/fixtures.rs:106-126` |
| fold=1 base | 01:15 fold=1 | 01:30 strictly later | §372; `tests/fixtures.rs:159-184` |
| every-minute at fold edge | 01:59 fold=0 | strictly later | §372; `tests/fixtures.rs:186-205` |
| interval across DST | 6 starts | +2h elapsed, offset kept | §372; `tests/fixtures.rs:207-242` |
| running-set double tick | claim fresh | skip, no double fire | §373; `tests.rs:210-233` |
| future-dated claim | +61s skew | stale, not eternally fresh | `ticker.rs:44-48`; `tests.rs:173-176` |
| wedge | 6h claim, 10m cadence | released past allowance | `ticker.rs:59-65`; `tests/fixtures.rs:710-719` |
| hourly 45m late, default grace | 2700 > 1800 | catch_up | §374; `tests/fixtures.rs:422-441` |
| same + 120m override | 2700 ≤ 7200 | late | §374; `tests/fixtures.rs:443-456` |
| grace on interval | `grace_minutes` + `every 5m` | `InvalidJob` | `grace.rs:58-79`; `tests/fixtures.rs:555-579` |
| one-shot past grace | 2h past run_at | `None` (retire path = ledger pkg) | `next_fire.rs:43-58`; `tests/fixtures.rs:739-752` |
| Feb 29 | leap-day.json 4 cases | **TBD** (no upstream pin) | §380 |

## 377/378 — scans (DEFERRED)

DEFERRED with h14 cites — secret scan and no-mock scan are Buffy/xtask
commands, not run here (static-only session): `scan-secrets` gate
(`h14-rollup.md:122-134`, "Clean at `f5c2503`", `secret-scan: allow`
marker per `h9-audit.md:9-24`); `scan-no-mock` gate
(`h14-rollup.md:50-52,112,197-220`, deferred/not-run table). No new
credential-shaped strings introduced (single markdown file). Deferred:

```bash
cargo run -q -p xtask -- scan-secrets
cargo run -q -p xtask -- scan-no-mock
```

## 379 — publish (DONE with deferred commands)

Publish = this file on branch `agent/hermes/h37-cron-edges`, PR opened, no
merge (per task). Deferred (needs execution / network): `cargo fmt --check`,
`cargo clippy`, `cargo test -p hermes-cron`, secret/no-mock scans (§377/378).

## 380 — limits + risks

1. **Leap-day TBD**: `leap-day.json` 4 cases all `TBD` — no upstream Feb-29
   test pins behavior (`cron-contract.md:139-140`; committed
   `tests/fixtures.rs:782-799` asserts TBD, implements nothing).
2. **No live fire**: one-shot/ledger/backstop paths (`missed-run.json`
   crash-window, ESTOP, multiplex release) are scheduler/ledger-package
   scenarios; this crate pins only the math predicates (§373–374).
3. **Drift**: deadline ticker (`ticker.rs:25-37` `advance_tick`) is pure math;
   the looping thread/supervisor is a later package (contract §63).
4. **Replace divergence risk**: anyone adding a `replace` overlap variant
   diverges from upstream — must be documented, not parity
   (`cron-contract.md:225-227`).
5. **Rust-stricter parse**: zero/negative intervals rejected here
   (`lib.rs:26-27`); upstream does not check — downstream callers must not
   rely on `every 0m` parsing.
6. **Naive-stamp zone fallback**: no configured zone ⇒ UTC (`parse.rs:266-267`);
   upstream uses server-local — noted divergence (`lib.rs:22-25`).

## Provenance

- Static sources on `origin/main`: `crates/hermes-cron/src/*.rs`
  (parse/error/next_fire/grace/ticker/history/record/schedule/cron_expr/tz/lib/tests),
  `crates/hermes-cron/tests/fixtures.rs`,
  `verification/fixtures/cron/{next-fire,overlap,catch-up,missed-run}.json`,
  `verification/cron-contract.md`, `verification/h14-rollup.md`.
  H16/H21: open PRs #188/#204 (states checked via `gh pr view`, 2026-12-06).
- Nothing invented: every expected value traces to a committed test or
  fixture line above; unobserved values (Feb 29, live-fire outcomes) stay
  TBD/BLOCKED with the gap named.
