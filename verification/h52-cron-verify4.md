# H52 cron verification four — missed/order/disabled/edits (521–530)

Date: 2026-12-06. Lane: Hermes/Buffy. Branch:
`agent/buffy/h49-h53-483-532`. Source:
`crates/hermes-cron/src/{record,next_fire,grace,history}.rs`,
`crates/hermes-cron/src/tests.rs`, `tests/fixtures.rs`, and
`verification/fixtures/cron/*.json`.

Executed suite: `cargo test -p hermes-cron` is **57/57** (20 lib + 33
fixture + 4 edge). Findings are code facts at this tree.

## 521 — once-schedules outside grace marked missed: PARTIAL (no marker)

`next_fire::compute_next_run` returns `None` for a `once` schedule whose
stored instant is more than `ONESHOT_GRACE_SECONDS` (120s) from `now`
(`next_fire.rs:48-66`). Pinned by
`oneshot_beyond_grace_returns_none` (`tests/fixtures.rs:743-758`):
12:00 now vs 10:00 run_at is `None`; 10:01 is `Some`.

But "marked missed" is absent. `JobState` has only `Scheduled`, `Paused`,
`Completed`, and `Running` (`record.rs:31-37`); no `Missed` state, no
`missed_count`, no ledger row is written by this crate. The fixture
`missed-run.json` names a `missed×1` row, but the test only pins the
constant and the `None` result. The retire/ledger package that writes
the missed marker is not in this tree.

Verdict: PARTIAL — the due computation skips the stale one-shot, but the
persisted "missed" label is BLOCKED. Owner: Hermes cron scheduler
package.

## 522 — catch-up ordering oldest first: BLOCKED (no planner)

There is no multi-slot catch-up planner. `compute_next_run` returns one
`Option<(instant, offset)>` (`next_fire.rs:33-103`); `catch_up_allowed`
is a boolean admission check (`grace.rs:119-121`); `MAX_COUNTED_SLOTS`
is a bound constant, not an ordered queue. `run_history::rotate` keeps
history oldest-first (`history.rs:22-27`), which is unrelated to firing
order.

A search for a function returning multiple due slots finds none. The
scheduler package that would walk `(last_run_at, now]` oldest-first and
emit each fire is absent.

Verdict: BLOCKED. Owner: Hermes cron scheduler package; needs a planner
that yields due instants in ascending order and a test with at least
three missed slots.

## 523 — disabled jobs never fire in replays: PARTIAL (record gate only)

`JobRecord.enabled` defaults true and round-trips (`record.rs:62-64`).
`disabled_job_record_skips_scheduling_gate`
(`src/tests.rs:519-548`) constructs `enabled: false`, asserts the flag is
false, round-trips it, re-enables it, and asserts true. The comment names
the due-scan rule (`if not job.get("enabled", True): continue`) but the
due scan itself is not in this crate.

There is no scheduler loop or replay test that presents a disabled job
and asserts zero fires. The record-level gate is pinned; the
"never fire" behavior is not.

Verdict: PARTIAL — flag semantics pass, end-to-end replay BLOCKED. Owner:
Hermes cron scheduler package.

## 524 — schedule edits re-baseline next-fire: PASS (parse-level)

`genuine_expr_edit_reanchors_without_firing`
(`tests/fixtures.rs:368-394`) parses `0 4 * * *` and `30 4 * * *` as
different schedules, computes the edited schedule from a stored
`2026-09-02T04:00:00+00:00` base, asserts the result is not that stored
instant, and asserts it is strictly after `now`. The edited schedule
therefore re-anchors to its own 04:30 slot rather than replaying the old
04:00 fire.

The test comment is explicit that the due-scan expr-fingerprint check is
a later dispatch-package concern; this test pins the parse-level
invariant only. PASS with that named boundary.

## 525 — cron-4 fixtures replay from committed files: PASS

`python3 verification/parse_all_fixtures.py` parses all 26 JSON files.
All seven cron JSON fixtures have committed consumers:

| Fixture | Test reference |
|---|---|
| `catch-up.json` | `tests/fixtures.rs:424,445,463,486,500,536,557,587,619` |
| `leap-day.json` | `tests/fixtures.rs:784` (TBD cases pinned as TBD) |
| `missed-run.json` | `tests/fixtures.rs:728,744` |
| `next-fire.json` | `tests/fixtures.rs:86,108,131,163,188,211,246,274,303,329,369,396` |
| `overlap.json` | `tests/fixtures.rs:639,694`; `h26_probe_edges.rs:119` |
| `retry-ladder.json` | `tests/fixtures.rs:761`; `h26_probe_edges.rs:45` |
| `run-history.json` | `tests/fixtures.rs:807`; `h26_probe_edges.rs:201` |

The 57/57 suite exercises the fixture-backed cases. Leap-day remains
explicitly TBD upstream, not silently passed.

## 526 — cron-4 verification table

| Task | Surface | Verdict | Basis |
|---|---|---|---|
| 521 | once outside grace marked missed | PARTIAL | `next_fire.rs:48`; `fixtures.rs:743`; no `Missed` state |
| 522 | catch-up ordering oldest first | BLOCKED | one-slot API; no planner |
| 523 | disabled jobs never fire | PARTIAL | record flag only; no due scan |
| 524 | schedule edits re-baseline | PASS | `fixtures.rs:368` |
| 525 | fixtures replay | PASS | 7/7 referenced; 57/57 |
| 526 | this table | PUBLISHED | — |
| 527 | no-mock audit | PASS | clean, exit 0 |
| 528 | secret scan | PASS | clean, exit 0 |
| 529 | publish | PASS | commands below |
| 530 | limits | RECORDED | below |

## 527 — no-mock audit: PASS

```bash
cargo run -q -p xtask -- scan-no-mock
# no-mock scan: clean
```

No mock, stub, or fake-success path was added by this wave.

## 528 — secret scan: PASS

```bash
cargo run -q -p xtask -- scan-secrets
# secret scan: clean
cargo run -q -p xtask -- oracle-scan
# scan clean: no secrets in verification/fixtures
```

The cron fixtures use synthetic ids, prompts, and paths only.

## 529 — publish with exact commands: PASS

```bash
cargo test -p hermes-cron         # 57/57
cargo run -q -p xtask -- scan-no-mock
cargo run -q -p xtask -- scan-secrets
cargo run -q -p xtask -- oracle-scan
python3 verification/parse_all_fixtures.py
```

Deliverable is this evidence file; no crate code or fixture bytes were
changed by H52.

## 530 — limits and residual risks

1. No persisted missed marker, no ledger row, and no `Missed` state; 521
   is only the stale-one-shot `None`.
2. No ordered catch-up planner; a server with several missed slots cannot
   be proven oldest-first.
3. No scheduler due scan in this crate, so disabled-job "never fires" is
   a record-level assertion, not a replay.
4. Schedule edits re-baseline at the parse level; the dispatch
   fingerprint check remains a later package.
5. Leap-day cases are TBD upstream; the test deliberately asserts TBD,
   not a guessed value.
6. No live cron fire, wall-clock drift measurement, or sub-minute rule is
   in this wave; H47's 472 blocker stands.

## Provenance

- Executed: cron suite 57/57; scans; fixture parse 26/26.
- Read: `crates/hermes-cron/src/{record,next_fire,grace,history}.rs`,
  `src/tests.rs`, `tests/fixtures.rs`, `tests/h26_probe_edges.rs`,
  `verification/h47-cron-verify3.md`, `verification/cron-contract.md`.
- No live scheduler, no credentials, no invented fire records.
