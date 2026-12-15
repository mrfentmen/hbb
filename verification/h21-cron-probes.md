# H21 cron probe hardening — trigger/catch-up/overlap/ladder (tasks 211–220)

Date: 2026-12-06. Branch: `agent/hermes/h21-cron-probes` (from `origin/main`
at `383ed62`). Machine: macOS arm64. Lane: Hermes.

**Execution disabled (RULES §0.1).** All four probes below are NEW stdlib
scripts, committed UNRUN. Every expected value is transcribed from
`verification/fixtures/cron/*.json` and `verification/cron-contract.md`
(§61–70) with file cites; nothing invented. Exact run commands recorded as
"deferred — agent execution disabled". Static Rust reads (no execution):
`crates/hermes-cron/src/parse.rs`, `next_fire.rs`, `grace.rs`, `ticker.rs`,
`history.rs`, `record.rs`.

## Per-probe verdicts (211–214, all UNRUN)

| Task | Probe | Verdict | Fixture source |
|---|---|---|---|
| 211 | schedule-trigger: `verification/probes/cron_probe_211_schedule_trigger.py` drives all 12 next-fire.json cases, asserts 09:00 wall-clock holds (spring/fall/365-walk), fold strictly-future, interval elapsed-duration, pinned-zone due | UNRUN (static review clean) | `fixtures/cron/next-fire.json`, contract §62 (`cron/jobs.py:1195-1262`) |
| 212 | missed-tick catch-up: `cron_probe_212_missed_catchup.py` classifies 9 catch-up.json + 9 missed-run.json cases (grace 120/7200/300; hourly 45min-late → catch_up; 120m override → late; zero floors at 120) | UNRUN (static review clean) | `fixtures/cron/catch-up.json`, `missed-run.json`, contract §68 (`cron/jobs.py:947-980`) |
| 213 | overlap-policy: `cron_probe_213_overlap_policy.py` asserts 9 overlap.json skip/claim cases; TTL fresh@300/stale@301, 60s skew; replace stated absent | UNRUN (static review clean) | `fixtures/cron/overlap.json`, contract §64 (`cron/scheduler.py:4089-4093,4160-4162`) |
| 214 | retry-ladder bounded: `cron_probe_214_retry_ladder.py` asserts 7 retry-ladder.json cases; rungs (300,900,1800)/(60,300), ≤4 iterations, reset + non-spend rules | UNRUN (static review clean) | `fixtures/cron/retry-ladder.json`, contract §66 (`cron/unreachable_retry.py:37-99`) |

Deferred commands (one per probe, not run):

```bash
python3 verification/probes/cron_probe_211_schedule_trigger.py
python3 verification/probes/cron_probe_212_missed_catchup.py
python3 verification/probes/cron_probe_213_overlap_policy.py
python3 verification/probes/cron_probe_214_retry_ladder.py
```

## Task 215 — coverage table

| Contract | Covered by | Notes |
|---|---|---|
| §61 schema/schedule syntax | static read `parse.rs`/`record.rs` only | parse-shape probe out of 211–214 scope |
| §62 timezone-aware next-fire | probe 211 (12/12 fixture cases) | leap-day excluded (TBD below) |
| §63 ticker drift | constants only (probe 213: 60s tick) | 20-cycle/0.1s drift assertion unprobed — needs live ticker |
| §64 overlap policy | probe 213 (9/9 cases) | `replace` correctly absent |
| §65 run-history shape | static read `history.rs`/`record.rs` only | ledger write path unprobed (H11 pinned caps only) |
| §66 retry budget | probe 214 (7/7 cases) | quota-hold timing unprobed (no ladder math) |
| §67 DST/TZ fixtures | probe 211 (next-fire half) | leap-day 4/4 TBD |
| §68 overlap + missed-run fixtures | probes 212 + 213 (18/18 cases) | — |
| §69 real local job | BLOCKED (see 216) | `fixtures/cron/local-job.sh` + `local-job.command.txt` exist |
| §70 this file | DONE | — |

## Task 216 — unprobed list (BLOCKED, named gaps)

1. Leap-day: `fixtures/cron/leap-day.json` 4/4 cases `TBD` — no upstream
   Feb-29 test pins a value (contract §67); inventing one would violate the
   no-unobserved-values rule. Blocker: upstream pins a case or an explicit
   own-pin decision.
2. Live fire (task 69): no cron runtime dispatches a real job on this branch;
   fixture + exact command in `fixtures/cron/local-job.command.txt`.
   Blocker: `hermes-cron` dispatch/CLI runtime + execution enabled.
3. Ticker drift measurement (§63: 20 cycles ±0.1s, overrun re-baseline) —
   needs a live ticker loop; static math only here.
4. Run-history ledger write path (§65: SQLite `executions.db` lifecycle,
   `missed ×N` rows, 1000-row prune) — shape frozen, bytes unobserved.
5. Quota-hold parking (§66: `retry after Ns`, sparse-schedule recovery fire) —
   timing behavior, no probe in this package.

## Tasks 217/218 — scans DEFERRED

Not run (agent execution disabled). Prior-tree reference, same scanner scope:
`verification/h14-rollup.md:211-216` records `cargo run -q -p xtask --
scan-no-mock` → "no-mock scan: clean" EXIT 0 and `scan-secrets` → "secret
scan: clean" EXIT 0 at `f5c2503`. New files add no production code (probe
harnesses under `verification/probes/`, `cron_probe_` prefix) and no
credential material (fixtures carry the oracle pin only). Deferred commands:

```bash
cargo run -q -p xtask -- scan-no-mock
cargo run -q -p xtask -- scan-secrets
```

## Task 220 — rollup

4/4 probes committed UNRUN, static review clean, expectations cited to
fixtures/contract with no invented values. Coverage: §62/§64/§66/§68 fully
driven (46 fixture cases across 4 scripts); §61/§63/§65 static-read only;
§67 leap-day TBD; §69 BLOCKED on runtime. Scans deferred with h14 cites.
No-mock statement: probes are stdlib harnesses asserting frozen fixtures;
no production code touched, no test doubles.
