# H16 cron runtime evidence — static subset (tasks 162, 164–170; 161+163 BLOCKED)

Date: 2026-12-06. Lane: Hermes (verification only). Branch:
`agent/hermes/h16-cron-evidence` (from `origin/main` @ `383ed62`).
Machine: macOS arm64. Work ONLY in `/Users/test/hbb-h16`.
Touch ONLY this file: `verification/h16-cron-evidence.md`.
No crate / agents / CHANGELOG edits. No execution (static read only).

Sources (all on main, read): `verification/cron-contract.md` (§61–70),
`verification/fixtures/cron/*.json` + `PROVENANCE.md`,
`crates/hermes-cron/src/*.rs` (`grace.rs`, `ticker.rs`, `history.rs`,
`record.rs`, `error.rs`, `schedule.rs`, `parse.rs`, `next_fire.rs`),
`verification/h8-cron-log-audit.md`, `verification/h8-gateway-log-audit.md`,
`verification/h11-cron-hardening.md` (merged, PR #152),
`crates/hermes-gateway/src/server/mod.rs` (auth section only),
`verification/h14-rollup.md` (deferred-scan branch point).

## 161 — real cron job schedule/trigger cycle: BLOCKED

No live scheduler run exists on main. The `hermes-cron` crate on main is
pure scheduling math only (no threads, no dispatch, no I/O —
`crates/hermes-cron/src/lib.rs:5-15`); there is no job-firing runtime to
attach a firing job to. Same blocker as H6 task 69
(`verification/cron-contract.md:343-356`: "no cron runtime exists on
main", execution "deferred — agent execution disabled").

What a firing job needs (owner: CI/Buffy):
- a fresh firing job with machine + date recorded at fire time;
- exact deferred command shape (from `local-job.command.txt` /
  `cron-contract.md:345-350`): upstream `hermes cron tick` /
  `create_job(schedule="every 2m", no_agent=True)` with the
  `verification/fixtures/cron/local-job.sh` append-per-fire shape;
  hbb `hbb cron …` form TBD until the CLI lane's cron surface exists.
- Unblock condition: hermes-cron scheduler/dispatch package merged, then
  one recorded run (fires == 1, ledger row, output file).

## 162 — missed-tick + catch-up behavior from fixtures

Classification engine (all static, read not run):
`compute_grace_seconds` `crates/hermes-cron/src/grace.rs:38-45`
(`max(override*60,120)` else `max(120,min(period/2,7200))`);
`classify_dispatch_lateness` `grace.rs:83-92` (|late| ≤ 300 on_time,
≤ grace late, else catch_up); `catch_up_allowed` `grace.rs:99-100`
(catch_up_missed off still admits fires within grace).
Rust tests pinning the boundaries: `src/tests.rs:241-270`
(`catchup_classification_across_boundaries`,
`catchup_grace_override_moves_boundary`) + fixture integration
`tests/fixtures.rs:423-636`.

### catch-up.json (per-case)

| Fixture case | Classify expectation | Cite |
|---|---|---|
| hourly-45min-late-computed-window-is-catch-up | late=2700s > grace 1800s → CatchUp, fires | `grace.rs:83-92`; `tests/fixtures.rs:423` |
| override-widens-window-same-run-only-late | grace_minutes 120 → grace 7200s; 2700s → Late, fires | `grace.rs:38-45`; `tests/fixtures.rs:444` |
| zero-grace-plus-catch-up-disabled-skips | grace 0 floors to 120s compute but persisted 0 + catch_up_missed false → 1h-late skipped, next re-anchored | `grace.rs:38-45,99-100`; `tests/fixtures.rs:462` |
| zero-grace-still-fires-on-time-tick | 20s late ≤ 300s tolerance → OnTime, fires | `grace.rs:83-92`; `tests/fixtures.rs:485` |
| explicit-grace-zero-skips-real-miss-even-with-default-catch-up | 1h late, grace 0 → skipped, next = next-day 09:00 | `grace.rs:99-100`; `tests/fixtures.rs:499` |
| stored-zero-round-trips-floored | stored 0 → computed 120s; stored 45 → 2700s | `grace.rs:38-45`; `tests/fixtures.rs:535` |
| grace-refused-on-non-cron-schedule | `grace_minutes` on interval → `InvalidJob` ("grace_minutes only applies to cron") | `grace.rs:62-79`; `error.rs:22-24`; `tests/fixtures.rs:556` |
| global-catch-up-missed-off-skips-stale-keeps-grace-and-manual | stale (4h) skipped when off, grace (30s) + manual fire | `grace.rs:99-100`; `tests/fixtures.rs:586` |
| uncomputable-next-still-catches-up | no computable next → stays due (run-once fallback) | `tests/fixtures.rs:618`; contract §68 |

### missed-run.json (per-case; Rust-side: constants pinned, restore path NOT implemented)

| Fixture case | Classify expectation | Cite |
|---|---|---|
| slot-lost-before-dispatch-fires-once-after-restart | pending_slot restored → fires once, then cleared | Upstream `tests/cron/test_missed_window_catchup.py:84-104` via `missed-run.json:17-26`; Rust: NO restore path — BLOCKED (see 166) |
| fired-slot-is-not-replayed-after-restart | fires stays 1, no pending_slot | Same file `:106-115`; Rust: not implemented — BLOCKED |
| stale-reminder-oneshot-skipped-unless-opted-in | one-shot past 120s grace retires, `missed ×1` row, never fires (catch_up:true fires once) | `next_fire.rs:45-58` (`ONESHOT_GRACE_SECONDS` `next_fire.rs:19`); `tests/fixtures.rs:743` pins beyond-grace → None |
| recurring-overdue-still-fires-through-the-backstop | 2h-overdue recurring dispatches | Upstream `test_misfire_backstop_oneshot_grace.py:82-89`; Rust: no backstop — BLOCKED |
| grace-window-bounds-the-backstop | 5m overdue vs 10m grace → 0 fires (scheduler's own retry owns it) | `grace.rs:99-100` (window math only); sweep itself BLOCKED |
| grace-zero-disables-the-backstop | 10h overdue, grace 0 → 0 fires | Same; sweep BLOCKED |
| builtin-provider-backstop-is-a-noop | in-process ticker self-heals → sweep 0 | BLOCKED (no ticker loop in Rust) |
| catch-up-on-runs-late-once-off-skips | trio → see catch-up.json table above | `grace.rs:83-100` |
| estop-silences-the-backstop-until-resume-catches-up | ESTOP → 0 fires, next_run_at untouched; resume → 1 fire | BLOCKED (no ESTOP gate in Rust) |

Constants cross-check (static): `ONESHOT_GRACE_SECONDS = 120`
(`next_fire.rs:19` = upstream `cron/jobs.py:124`);
`MAX_COUNTED_SLOTS = 1000` (`lib.rs:60-63` = `cron/missed_runs.py:22`);
`tests/fixtures.rs:727` (`missed_run_constants_pinned`).

## 163 — cron health endpoint responses: BLOCKED

No health-endpoint harness exists on main. The missing seam: there is no
`/health` (or heartbeat-file reader) in `hermes-cron` — `lib.rs:5-15`
scopes v1 to pure math with "no I/O" deliberately excluded, and no
`server/` or health module exists under `crates/hermes-cron/src/`.
Upstream's liveness signals (heartbeat/success marker files,
`cron/jobs.py:105-106` `TICKER_HEARTBEAT_FILE`/`TICKER_SUCCESS_FILE`;
`contract §63`) have no Rust reader, and no HTTP listener exists for cron.

Owner: Hermes (scheduler package). Unblock condition: a health seam lands
(heartbeat-file probe or HTTP `/health`) plus a harness that records
response bytes with machine + date. Nothing recorded here; no values
invented.

## 164 — cron-vs-gateway auth compare

**Cron: no network auth surface — scheduler-internal.**
The cron store is local files (`~/.hermes/cron/jobs.json`,
`executions.db`, run-output `.md` keep 50 mode 0600 —
`run-history.json` "store" section; `history.rs:10-16` caps).
Job records carry no credential fields (`record.rs:37-79`: id/name/
prompt/schedule/repeat/state/enabled/timezone/grace/catch_up/run
instants/skills + flattened unknowns — no token/secret field).
Contract §61 pins file paths + per-profile isolation
(`cron-contract.md:33-36`); `h8-cron-log-audit.md:13-30` pins the ledger
stores status/timestamps/sanitized-bounded error text only, never
payloads/credentials. There is no listener, no header, no token check
anywhere in `crates/hermes-cron/src/` (grep: zero `auth|bearer|token`
hits outside a parse-comment about "token without at"; `h11 §115`
audit: 0 log macros, 0 secret-shaped formats in product code).

**Gateway: bearer token, fail-closed.**
`crates/hermes-gateway/src/server/mod.rs:227-232` (`AuthConfig.token:
Option<String>`; None = auth impossible); `:235-242` (`from_env` reads
`GATEWAY_TOKEN`, missing/empty → None); `:244-262`
(`authorize_bearer`: None token ⇒ always denied; header must carry
`Bearer ` prefix; constant-time compare); `:325-327`
(`ServerCore::authorize_bearer` exposes it for the TCP transport).

| Dimension | Cron (hermes-cron) | Gateway (ServerCore) |
|---|---|---|
| Surface | none — local files only | TCP wire, per-connection bearer check |
| Credential | none exists | `GATEWAY_TOKEN` env (`mod.rs:236-242`) |
| Missing credential | n/a (no check) | fail-closed: every connection denied (`mod.rs:244-248`) |
| Wrong credential | n/a | denied (constant-time mismatch → false, `:255-262`) |
| Secret handling in store/logs | ledger stores no secrets; error text scrubbed + bounded 2000 chars (h8-cron-log-audit) | decrypted secret never formatted into error/log (h8-gateway-log-audit: `crypto.rs:63` static message) |
| What the code proves | absence (no auth path to audit) | explicit `authorize_bearer` gate (`mod.rs:325-327`) |

## 165 — cleanup-on-delete semantics

Grounded (static reads):

- Per-job run-output rotation: `history::rotate` (`history.rs:22-27`)
  keeps the newest `keep` of an oldest-first history; `keep == 0`
  disables pruning (upstream `_prune_job_output` sorts newest-first,
  deletes `files[keep:]`, `cron/jobs.py:3299-3315`). Cap constant
  `RUN_OUTPUT_KEEP = 50` (`history.rs:10-11` = `_CRON_OUTPUT_DEFAULT_KEEP`,
  `cron/jobs.py:3291`). Test: `src/tests.rs:398-410`
  (`run_history_rotation_oldest_first`: 57 entries → oldest seven drop,
  newest stays; under-cap unchanged; keep-0 disabled).
- Ledger terminal cap: `MAX_TERMINAL_EXECUTIONS = 1000`
  (`history.rs:14-16` = `cron/executions.py:33`); cross-checked against
  the fixture in `src/tests.rs:412-436` (`run_history_caps_pinned`).
- Missed-slot count cap: `MAX_COUNTED_SLOTS = 1000` (`lib.rs:60-63` =
  `cron/missed_runs.py:22`).
- Record shape relevant to delete: `JobRecord.extra` flattened unknowns
  survive a round-trip (`record.rs:76-78`; test
  `job_record_persistence_round_trip` `src/tests.rs:461-517` keeps
  `origin`); `state`/`enabled`/`repeat` defaults (`record.rs:50-55`).

What delete preserves vs frees — BLOCKED (ungrounded, honestly marked):
no `delete_job`/`remove_job`/retention path exists in
`crates/hermes-cron/src/` (grep over the crate: zero delete/remove hits
outside `_prune`/`files[keep:]` comments). Ungrounded and therefore
BLOCKED: whether deleting a job removes its `jobs.json` row only or also
its `output/{job_id}/` directory; whether ledger `executions.db` rows for
the job are deleted, anonymized, or retained under the 1000-row cap;
whether `pending_slot`/`unreachable_retry`/`quota_hold_until` parked
state is cleared or orphaned; whether delete of a `running` job is refused
or force-released. Owner: Hermes (scheduler package — the delete path
lands with dispatch/ledger I/O, out of v1 scope per `lib.rs:14-15`).

## 166 — unprobed-paths BLOCKED list

Every cron path below has no test or fixture evidence in `hermes-cron`
(unit `src/tests.rs` + integration `tests/fixtures.rs` cover: parse all
kinds, cron DST/fold/interval math, grace classify/allow, ticker deadline
+ claim-stale + inflight-allowance math, history rotate + caps pinned,
record round-trip + legacy skill + legacy string field, disabled-flag
carriage, leap-day TBD cases). All of the following are BLOCKED, not
passed:

1. Scheduler tick loop + `.tick.lock` admission (contract §63) — no loop in Rust.
2. Due-scan advance-then-claim window (`_advance_or_drop_recurring`, pending_slot restore) — missed-run restore cases unprobed in Rust.
3. Missed-run backstop sweep (`fire_overdue_jobs`, CAS fence, grace-zero disable, builtin no-op, ESTOP silence) — no sweep code.
4. Unreachable-model retry ladder planner (`plan_retry`/`ladder_rung`, 5/15/30m rungs, spend-neutral, expr fingerprint, one-shot exclusion).
5. Storage-busy ladder (1/5m rungs, locked-store detection).
6. Quota-hold parking (`quota_hold_until`, off-lattice single recovery fire, sparse-schedule rule).
7. Overlap dispatch policy (running-set skip in a real pool, claim-when-worker-starts, multiplex key release, forced release without repeat spend, wedged re-fire) — only the TTL/allowance math is tested.
8. Manual run-now / extra fire (`extra_slot` stamp, repeat-budget non-spend).
9. Repeat-budget spend + finite one-shot at-most-times (`claim_dispatch` bump-before-effect).
10. ESTOP + drain gates.
11. Delivery queue (at-most-once row claims, write-back `delivery_queued → delivered|ok`).
12. Job delete / retention (see 165 BLOCKED).
13. Heartbeat/success-marker files + EMFILE backoff + supervisor respawn.
14. Legacy UTC-offset migration + expr-edit re-anchor (fixture-cited upstream, no Rust path).
15. Leap-day: all four `leap-day.json` cases TBD upstream AND unprobed in Rust (`tests/fixtures.rs:783` only asserts TBD).
16. Log/redaction behavior of future scheduler logging (h11 §115 residual risk: audit must repeat once log sites exist).
17. Real job firing (161) and health responses (163) — covered above.

## 167/178-style audits — DEFERRED (not run)

Both xtask scans recorded as DEFERRED; nothing executed in this package
(docs-only change + JSON reads). Branch-point clean cites from
`verification/h14-rollup.md` (same commands, `origin/main` @ `f5c2503`):

```bash
cargo run -q -p xtask -- scan-no-mock   # h14: "no-mock scan: clean", EXIT_NO_MOCK=0 (h14-rollup.md:107-121)
cargo run -q -p xtask -- scan-secrets    # h14: "secret scan: clean", EXIT_SECRETS=0 (h14-rollup.md:122-134)
```

Scope note: the scanners cover `crates/**/*.rs` (`todo!|unimplemented!`
+ `panic!("not implemented…")`; tracked-`.env` + `git grep` secret
patterns — `h14-rollup.md:116-117,127-128`). Task 178 is the ACP-fixture
scan; recorded here in the same DEFERRED shape per the H16 work order: the
cron evidence file adds no fixtures (zero new JSON), so there is nothing
new to scan; the rerun belongs to CI/Buffy at merge time.

## 169 — failure-mode matrix

| Failure mode | Behavior (frozen reference) | Contract / test cite |
|---|---|---|
| Unreachable-model retry ladder | recurring-only, pre-first-model-call transient → re-run at +5m/+15m/+30m (`RETRY_DELAYS_SECONDS`), parked as `unreachable_retry={attempt,at,expr,cause}`; any past-gate run resets; rung never past natural next; re-runs spend no repeat budget; one-shots excluded | `cron-contract.md:279-291` (`cron/unreachable_retry.py:29-83,148-248`); `retry-ladder.json` "ladder-advances-then-exhausts" (`tests/cron/test_unreachable_retry.py:31-59`), "will-retry-mirrors-plan-retry" (`:83-119`), "ladder-re-runs-do-not-spend-repeat-budget" (`:136-175`); Rust: constants only — planner BLOCKED (166.4) |
| Storage-busy retry | locked-store turn failure pre-tool → +1m/+5m (`STORAGE_BUSY_RETRY_DELAYS_SECONDS=(60,300)`); needs `session_persistence_failed:locked` + `tool_calls_attempted` unset | `cron-contract.md:292-296` (`unreachable_retry.py:38-43,85-99`); `retry-ladder.json` "storage-busy-ladder-is-shorter"; Rust: BLOCKED (166.5) |
| Quota hold | provider `retry after Ns` parks job (`quota_hold_until`); single off-lattice recovery fire for sparse schedules (≥ half-cadence past boundary); cleared by any model-reaching run; one-shots not held | `cron-contract.md:297-303` (`cron/quota_hold.py:39-111`); doc `features/cron.md:588-607`; Rust: BLOCKED (166.6) |
| Overlap skip | same-tick re-fire skipped ("already running — skipping"); cross-process fresh-claim CAS loss; future-dated claim stale-not-fresh; claim acquired at worker start | `cron-contract.md:190-200` (`scheduler.py:4160-4162,4089-4093`); `overlap.json` running-set/claim/CAS cases; Rust math: `ticker.rs:44-54` (`fire_claim_is_stale`), `:52-54` allowance; tests `tests.rs:166-239`; full policy BLOCKED (166.7) |
| Wedged-claim release | in-flight older than `max(2×cadence,30m)` with no live future (or terminal ledger row) force-released + logged, re-dispatches next tick; never spends repeat budget; released under registering profile key | `cron-contract.md:212-220` (`scheduler.py:637,1025-1031`; `test_inflight_stale_guard.py:209-340`; multiplex `:23-58`); Rust math: `ticker.rs:59-65` (`inflight_is_stale`), tests `tests.rs:439-459`; latch BLOCKED (166.7) |
| Disabled job | `enabled:false` never reaches next-fire math (due-scan `continue`); flag survives round-trip; re-enable restores computation; enabled+paused contradiction self-disables | `h11-cron-hardening.md:159-168` (task 118 PASS); `record.rs:54-55`; test `tests.rs:519-548` (`disabled_job_record_skips_scheduling_gate`); upstream `cron/jobs.py:3259,2912-2916` |

## 170 — rollup verdict table + gaps

| Task | Area | Verdict |
|---|---|---|
| 161 | real schedule/trigger cycle | BLOCKED (no firing runtime; owner CI/Buffy; §161) |
| 162 | missed-tick + catch-up fixtures | PASS-STATIC (per-case tables above; restore/sweep paths marked BLOCKED where Rust has no path) |
| 163 | health endpoint responses | BLOCKED (no seam; §163) |
| 164 | cron-vs-gateway auth compare | DONE (table §164; cron = no surface, gateway = bearer fail-closed) |
| 165 | cleanup on delete | PARTIAL (rotation/caps grounded; delete preserve/free BLOCKED) |
| 166 | unprobed-paths list | DONE (17-item BLOCKED list above) |
| 167 | no-mock audit (cron evidence) | DEFERRED (CI/Buffy; h14 branch-point clean) |
| 168 | secret scan (cron fixtures) | DEFERRED (CI/Buffy; h14 branch-point clean; zero new fixtures in this file) |
| 169 | failure-mode matrix | DONE-STATIC (6 modes with cites; 3 planners BLOCKED in Rust) |
| 170 | this file | DONE |

Gaps (nothing invented): 161 needs a firing runtime + dated run;
163 needs a health seam; 165-delete, 166.2–166.6/166.8–166.14, and the
169 planner rows need the scheduler/dispatch package (out of v1 scope,
`lib.rs:14-15`); leap-day needs an upstream pin or an explicit own-pin
decision; 167/168 reruns belong to CI/Buffy at merge.

## Provenance

- Static read only. No cargo, no pytest, no oracle, no interpreter run
  for this file (scans DEFERRED per work order, §167/178-style).
- Fixture provenance: `verification/fixtures/cron/PROVENANCE.md` (oracle
  `a6d60ed`, transcribed-not-executed).
- H11 hardening: `verification/h11-cron-hardening.md` (merged, PR #152).
- H14 branch point: `verification/h14-rollup.md:107-134,150-183`
  (scans clean @ `f5c2503`; task matrix).
- Gateway auth: `crates/hermes-gateway/src/server/mod.rs:227-262,325-327`.
- Rust cites resolve against this worktree (`agent/hermes/h16-cron-evidence`
  @ `383ed62` + crate from PR #152 lineage): `grace.rs:38-100`,
  `ticker.rs:7-65`, `history.rs:10-27`, `record.rs:37-121`,
  `next_fire.rs:19,36-86`, `error.rs:16-30`, `lib.rs:5-63`.
