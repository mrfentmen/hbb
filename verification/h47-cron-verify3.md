# H47 cron verification three — drift / sub-minute / TZ / caps (tasks 471–480)

> **Executed confirmation (2026-12-06):** `cargo test -p hermes-cron` is
> **57/57** (20 lib + 33 fixture + 4 edge). 471, 473, and 474 pass;
> 472 remains BLOCKED (no pinned sub-minute rule); leap-day and live-fire
> limits stand. `scan-no-mock`, `scan-secrets`, and fixture parse 26/26 are
> clean.

Date: 2026-12-06. Branch: `agent/hermes/h47-cron-verify3` (from `origin/main`
at `383ed62`). Workdir: `/Users/test/hbb-h47`. Scope:
`verification/h47-cron-verify3.md` only (new file).

**Method: static reads, no execution.** Nothing was run: no cargo, no pytest,
no oracle. Every value below is transcribed from committed Rust source,
committed tests, or committed fixtures with `file:line` cites. Related
evidence parents: PR #188 (H16), PR #204 (H21), PR #210 (H37) are all
**OPEN** (not merged) at time of writing — checked via `gh pr view`,
2026-12-06 — cited as open PRs, not as merged files.

## Verdicts

| Task | Area | Verdict |
|---|---|---|
| 471 | long-interval drift-free | PASS (static; live-loop unmeasured — §480) |
| 472 | sub-minute rejected typed | BLOCKED (no minimum rule; owner named — §472) |
| 473 | TZ change mid-schedule | PASS with named gap (no London-pinned case) |
| 474 | caps prune oldest-first | PASS |
| 475 | fixture replay map | DONE (deltas vs H37 §376 below) |
| 476 | table | DONE (below) |
| 477 | no-mock scan | DEFERRED (h14 cites) |
| 478 | secret scan | DEFERRED (h14 cites) |
| 479 | publish | DONE with deferred commands |
| 480 | limits + risks | DONE (below) |

## 471 — long-interval schedules drift-free (PASS, static)

Deadline math: `advance_tick` (`crates/hermes-cron/src/ticker.rs:25-37`) keeps
`next_tick += wait_for` so tick k lands at `start + k*interval`; on overrun
(`next <= now`) it re-baselines to `now + wait_for`, never a zero-length burst
(`ticker.rs:31-34`, upstream `cron/scheduler_provider.py:538-587`).

- On-time + overrun pinned: `src/tests.rs:137-148` (`ticker_deadline_math` —
  59_750ms wait preserved; overrun re-baselines to `now + interval`).
- No-drift double tick: `src/tests.rs:210-233`
  (`double_tick_sequence_prevents_double_fire` — tick 2 lands at
  `start + 2*60s`).
- 365-day walk: `tests/fixtures.rs:128-157` (`year_walk_never_drifts` — every
  one of 365 `compute_next_run` steps renders 09:00 America/Toronto, each
  strictly after the prior; fixture `next-fire.json` case
  `year-walk-never-drifts`).
- Long-interval TZ contrast: interval math is elapsed UTC, never wall-clock
  (`next_fire.rs:59-70`); 6-start elapsed check `tests/fixtures.rs:207-242`
  (`next−start == 2h`, offset preserved). Wall-clock drift across the same
  transitions is what the cron side holds (§473).

Limit: the looping thread/supervisor is a later package; wall-clock drift of a
live loop is unmeasured (§480.3).

## 472 — sub-minute schedules (BLOCKED — no minimum rule)

Read `parse.rs` end to end: **there is no minimum-interval constant and no
sub-minute branch.** The only magnitude rejections are `minutes <= 0.0`
(`parse.rs:172-174` for `in …`, `parse.rs:186-188` for `every …`), both
yielding typed `CronError::InvalidSchedule` (`error.rs:17-25`). Consequences:

- `every 1m` / `1m` parse fine — the de facto floor is 1-minute cron
  granularity, but nothing names it as a minimum.
- `every 30s`: `is_duration_like` fails (`parse.rs:221-229` — `s` is not in
  `m|h|d`), natural-language misses, and the cron-shape path
  (`parse.rs:201-207` → `cron_expr.rs:42-57`) rejects it typed — but **no
  committed test pins this input** (H37 §371's five malformed inputs cover
  `garbage !!!`, `61 9 * * *`, 7-field, `@daily`, `every fcarsday`; none is
  sub-minute; `grep -ri 'sub.minute\|30s' crates/hermes-cron/src` finds only
  the unrelated 30m floor).
- No `replace`-style invention here either: per the task instruction, no
  rejection is claimed beyond what the code + tests pin.

**BLOCKED finding. Owner: Hermes cron lane (scheduler/parse package)** — pin
an explicit minimum (or document "1-minute floor, sub-minute inexpressible")
and add a committed test (e.g. `every 30s` → `InvalidSchedule`) before this
task can pass.

## 473 — timezone change mid-schedule (PASS with named gap)

Zone order job pin → profile zone → base offset (`next_fire.rs:21-29`,
applied `next_fire.rs:75-77`); fold probing both folds, earliest instant
strictly after base wins (`cron_expr.rs:206-232`, fallback `:224-231`);
candidate semantics `tz.rs:42-103` (`Ambiguous` → fold 0/1; `None` gap →
extrapolated folds).

- **Casablanca mid-schedule offset change**: `next-fire.json` case
  `cron-computes-from-last-run-at-not-now` (json:107-113,
  `Africa/Casablanca` profile zone, `last_run_at 2026-04-06T14:10:00+01:00`
  → next `2026-04-06T18:00:00+01:00`; source
  `test_compute_next_run_last_run_at.py:15-46`) — committed
  `tests/fixtures.rs:392-416` asserts the `18:00+01:00` instant exactly.
- Pin change mid-schedule recomputes in the new zone:
  `tests/fixtures.rs:301-322` (NY → HK, next is 09:00 HK).
- Non-DST offset jump beyond fixtures: Casey +11:00 → +08:00 holds 09:00 wall
  clock, strictly later in UTC (`src/tests.rs:334-355`,
  `casey_offset_change_holds_wall_clock`, H11-113).
- Spring/fall wall-clock holds: `tests/fixtures.rs:83-126`; fold=1 base and
  gap-minute cases: `tests/fixtures.rs:159-205`; Lord Howe ±30-min:
  `src/tests.rs:290-328` (all H11-113, tzdata-verified).

**Named gap: no London-pinned case exists** — `grep -ri london` over
`crates/hermes-cron/`, `verification/fixtures/cron/`, H16/H21 evidence finds
nothing. Europe/London rides the identical fold-probing path as the Toronto
holds, so mechanism coverage exists but no London-expected value is pinned.

## 474 — caps prune oldest-first (PASS)

`history::rotate` (`crates/hermes-cron/src/history.rs:18-27`) keeps the newest
`keep` entries of an oldest-first history (`drain(..len - keep)`); `keep == 0`
disables pruning, as upstream (`cron/jobs.py:3299-3315`). Constants:
`RUN_OUTPUT_KEEP = 50` (`history.rs:12`, `cron/jobs.py:3291`),
`MAX_TERMINAL_EXECUTIONS = 1000` (`history.rs:16`, `cron/executions.py:33`).

Committed: `src/tests.rs:397-431` (`run_history_rotation_oldest_first` —
57 entries at keep 50 retain `7..=56`, oldest seven rotate off, newest stays;
under-cap unchanged; keep-0 disabled; `run_history_caps_pinned`
cross-checks both constants against `run-history.json`).

## 475 — fixture replay map (deltas vs H37 §376)

All six case-bearing fixtures replay from committed files; per-file test
cites (fixture tests) + unit-test cites:

| Fixture | Cases | Replay cites |
|---|---|---|
| next-fire.json | 12 | `tests/fixtures.rs:83-416` (12 tests) + `src/tests.rs:290-387` (Lord Howe/Casey/gap) |
| catch-up.json | 9 | `tests/fixtures.rs:422-630` (9 tests) + `src/tests.rs:114-134,240-280` |
| overlap.json | 9 | `tests/fixtures.rs:637-719` (constants/TTL/allowance) + `src/tests.rs:165-233`; prose scenarios scheduler-package, math pinned |
| missed-run.json | 9 | `tests/fixtures.rs:726-752` (constants + one-shot grace); remaining 8 prose scenarios ledger-package |
| retry-ladder.json | 7 | `tests/fixtures.rs:759-774` (ladder constants) |
| leap-day.json | 4 | `tests/fixtures.rs:782-799` — all `TBD`, asserts-TBD only |
| run-history.json | shape (no cases array) | `tests/fixtures.rs:805-852` (round-trip, legacy skill, legacy string) + `src/tests.rs:460-509,518-548` |

Deltas vs H37 §376 edge table (H37 commit `e80cdda`, open PR #210):

1. H37 §376 has no 365-day-walk row — added here (§471,
   `year_walk_never_drifts`).
2. H37 §376 has no Casablanca / pin-change / legacy-offset-migration /
   expr-edit / last-run-anchoring rows — the 12-case replay above covers 7
   next-fire cases H37 never tabulated (§473).
3. H37 §376 has no caps row — added here (§474, from H11-114).
4. H37 §376's zero/negative-interval row cites the Rust-stricter rejection;
   the *sub-minute* (positive, < 60s) input class remains unpinned — the
   §472 BLOCKED finding.
5. No fixture file changed since H37: replay is against the same committed
   bytes (counts above match H37's provenance list).

## 476 — table

| Check | Input | Expected | Source |
|---|---|---|---|
| deadline advance | tick cost 0.25s | tick k at `start + k*interval` | `ticker.rs:25-37`; `tests.rs:137-148,210-233` |
| overrun re-baseline | tick overruns interval | `now + wait_for`, no zero-wait burst | `ticker.rs:31-34` |
| 365-day walk | `0 9 * * *` Toronto | 365 × 09:00, strictly increasing | `tests/fixtures.rs:128-157` |
| sub-minute | `every 30s` | **BLOCKED** — unpinned, no test | §472 |
| Casablanca mid-schedule | last 2026-04-06T14:10+01 | next 18:00+01 | `tests/fixtures.rs:392-416` |
| pin change NY→HK | 09:00 NY stored | next 09:00 HK | `tests/fixtures.rs:301-322` |
| offset jump (Casey) | 09:00+11 base | 09:00+08 same wall day | `src/tests.rs:334-355` |
| London case | — | **gap** — no pinned case | §473 |
| caps | 57 entries, keep 50 | keep `7..=56`, oldest off first | `history.rs:18-27`; `tests.rs:397-431` |
| ledger cap | terminal rows | 1000 | `history.rs:16`; `tests.rs:411-431` |
| replace overlap | — | non-option (not invented) | §480.4 |

## 477/478 — scans PASS

Executed on this tree (2026-12-06):

```bash
cargo run -q -p xtask -- scan-secrets   # secret scan: clean, exit 0
cargo run -q -p xtask -- scan-no-mock   # no-mock scan: clean, exit 0
```

No new credential-shaped strings were introduced; the cron fixtures remain
synthetic.

## 479 — publish (executed)

```bash
cargo test -p hermes-cron                 # 57/57, exit 0
cargo run -q -p xtask -- scan-secrets     # clean, exit 0
cargo run -q -p xtask -- scan-no-mock     # clean, exit 0
python3 verification/parse_all_fixtures.py  # 26/26, exit 0
```

Publish = this file plus the H44 rollup; 472 remains a BLOCKED finding, not
a pass.

## 480 — limits + risks

1. **Leap-day TBD**: `leap-day.json` 4 cases all `TBD` — no upstream Feb-29
   test pins behavior (`cron-contract.md:139-140`; committed
   `tests/fixtures.rs:782-799` asserts TBD, implements nothing).
2. **No live fire**: one-shot/ledger/backstop paths are scheduler/ledger-package
   scenarios; this crate pins only the math predicates (§471/473/474).
3. **Drift unmeasured on wall clock**: `advance_tick` is pure math; the 20-cycle
   ±0.1s loop assertion (contract §63) needs a live ticker loop and was not
   run here.
4. **Replace is a non-option**: anyone adding a `replace` overlap variant
   diverges from upstream — must be documented, not parity
   (`cron-contract.md:225-227`); no `replace` symbol in `ticker.rs`.
5. **Rust-stricter parse**: zero/negative intervals rejected here
   (`lib.rs:26-27`); upstream does not check — downstream callers must not
   rely on `every 0m` parsing.
6. **Sub-minute floor unnamed** (§472 BLOCKED): until a minimum is pinned,
   callers cannot rely on any specific sub-minute rejection.

## Provenance

- Static sources on `origin/main` @ `383ed62`: `crates/hermes-cron/src/*.rs`
  (parse/error/next_fire/cron_expr/tz/ticker/history/record/schedule/grace/lib/tests),
  `crates/hermes-cron/tests/fixtures.rs`,
  `verification/fixtures/cron/{next-fire,catch-up,overlap,missed-run,retry-ladder,leap-day,run-history}.json`,
  `verification/cron-contract.md`, `verification/h11-cron-hardening.md`,
  `verification/h14-rollup.md`. H16/H21/H37: open PRs #188/#204/#210 (states
  checked via `gh pr view`, 2026-12-06).
- Nothing invented: every expected value traces to a committed test or
  fixture line above; unobserved values (Feb 29, live-fire outcomes,
  sub-minute rejection, London case) stay TBD/BLOCKED with the gap named.
