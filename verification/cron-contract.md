# H6 evidence — cron contract (tasks 61–70)

Date: 2026-12-05. Branch: `agent/hermes/h6-cron-contract` (from `origin/main` at `0b11f15`).
Machine: macOS arm64. Oracle: `a6d60eda2aa6d0bf59189a79647ca8e35600a141`
(Hermes Agent v0.23.6), pinned tree `.upstream-pin/a6d60ed` (read-only), per
`upstream/PINNED`.

**Execution disabled (RULES §0.1).** Nothing in this package was run: no
oracle, no pytest, no cargo, no cron runtime. Every expected value below is
transcribed from upstream source or upstream tests with `file:line` citations.
Anything the upstream suite does not pin is `TBD`. Every acceptance command is
recorded as "deferred — agent execution disabled".

## Verdicts

| Task | Area | Verdict | Named gap |
|---|---|---|---|
| 61 | job schema + schedule syntax | FROZEN | schema is upstream's dict/JSON shape; Rust `hermes-cron` crate does not exist yet (`git ls-tree origin/main crates/`) |
| 62 | timezone-aware next-fire | FROZEN (algorithm + expected outputs cited) | Rust port + its tests are task 62 implementation, later package; leap-day inputs have no upstream oracle (TBD) |
| 63 | scheduler loop drift behavior | FROZEN (documented) | Rust ticker not implemented; drift assertions not run |
| 64 | overlap policy | FROZEN (documented) | upstream has skip + queue + extra-fire, NO replace; Rust port pending |
| 65 | run-history persistence shape | FROZEN (schema + fields cited) | Rust `executions.db` equivalent pending; shape frozen from upstream SQL |
| 66 | failure retry budget | FROZEN (ladders cited) | Rust port pending; quota-hold interplay documented, not tested here |
| 67 | DST / leap-day / TZ-change fixtures | FROZEN for DST + TZ change; leap day TBD | no upstream Feb-29 test exists — expected values marked TBD, not invented |
| 68 | overlap + missed-run fixtures | FROZEN | fixtures transcribed, not executed |
| 69 | real local short-schedule job | BLOCKED | fixture + exact command written (`verification/fixtures/cron/local-job.sh`, `local-job.command.txt`); no cron runtime on main (`crates/` has no `hermes-cron`) — named blocker, execution "deferred — agent execution disabled" |
| 70 | this file | DONE | — |

## Detail

### 61 — cron job schema and schedule syntax (FROZEN)

Store: `~/.hermes/cron/jobs.json` per profile (`cron/jobs.py:2-3,95-99`:
`HERMES_DIR = get_hermes_home()`; `JOBS_FILE = CRON_DIR / "jobs.json"`; the
per-profile isolation comment `cron/jobs.py:87-94`). Run output:
`~/.hermes/cron/output/{job_id}/{timestamp}.md`, keep 50, mode 0600
(`cron/jobs.py:3291,3321-3332`). Full record example:
`website/docs/developer-guide/cron-internals.md:61-87`; machine-readable copy:
`verification/fixtures/cron/run-history.json`.

Authored fields (`cron/job_definition.py:14-18`, `JOB_DEFINITION_FIELDS`):
`name, prompt, skills, skill, model, provider, base_url, script, no_agent,
monitor_script, monitor_url, context_from, schedule, schedule_display, deliver,
origin, enabled_toolsets, workdir, attach_to_session, reasoning_effort,
failure_deliver, timezone, grace_minutes, catch_up, wrap_response`. The
scheduler owns `next_run_at`, `state`, `repeat.completed`, and the `last_*` run
fields (`cron/job_definition.py:1-5`). Optional keys are persisted only when
explicitly set — an absent key falls back to global config, never null
(`cron/jobs.py:1901-1911`). Lifecycle states: `scheduled | paused | completed |
running` (`website/docs/developer-guide/cron-internals.md:133-141`); legacy
single `skill` is promoted to `skills: [skill]` at load
(`website/docs/developer-guide/cron-internals.md:142-144`). `repeat` is
`{times, completed}`, `times: null` = forever; `'forever'/'once'/numeric`
strings coerce, `<= 0` → None (`cron/jobs.py:649-675`); a `once` schedule
defaults `repeat` to 1 (`cron/jobs.py:1829-1830`). Job id: 12 hex chars
(`cron/jobs.py:1833`).

Mode invariants, both doors (`cron/jobs_invariants.py:21-43`):
`monitor_script` XOR `monitor_url`; monitor incompatible with `no_agent`;
`no_agent` requires `script`; `script` must be a FILE under
`HERMES_HOME/scripts/`, never a command line. Knob validation at both doors
(`cron/jobs_invariants.py:45-66`): `timezone` must be a resolvable IANA key or
absent (`cron/jobs_time.py:53-75`); `grace_minutes` whole minutes 0–1440, bools
rejected, `0` is a real value (`cron/jobs_time.py:78-116`), and only legal on
`kind == "cron"` schedules.

Schedule syntax — `parse_schedule` (`cron/jobs.py:791-864`), persisted as the
parsed dict, four kinds:

| Input | Parsed | Source |
|---|---|---|
| `30m` (bare duration) | `{"kind":"interval","minutes":30}` — recurring | `cron/jobs.py:841-855`; doc `website/docs/user-guide/features/cron.md:1324-1332` |
| `every 30m` / `every 2h` | interval | `cron/jobs.py:800-811`; `parse_duration` `cron/jobs.py:681-690` (`m/h/d`, bare unit = 1) |
| `every monday 9am`, `weekdays at 9am`, `monday, wednesday at 9am` | cron expr `{minute} {hour} * * {dow}` | `cron/jobs.py:738-771` (`_natural_every_to_cron`); weekday map `cron/jobs.py:695-710`; clock parser `cron/jobs.py:713-735` (`9am`, `9:30pm`, `14:00`, bare `7`, `noon`, `midnight`) |
| `0 9 * * *` (5–6 fields, `[A-Za-z\d\*\-,/]`) | `{"kind":"cron","expr":...}`, validated via croniter | `cron/jobs.py:813-818`, `_cron_schedule` `cron/jobs.py:774-784`; named months/weekdays allowed |
| ISO timestamp (`T` or `\d{4}-\d{2}-\d{2}`) | `{"kind":"once","run_at":iso}`; naive stamps made aware in the CONFIGURED zone at parse time | `cron/jobs.py:820-839` |
| `in 30m` / `in 2h` | one-shot by elapsed duration from now (UTC arithmetic) | `cron/jobs.py:843-853` |

Everything else: `ValueError` with the usage text (`cron/jobs.py:857-864`).
Croniter is a hard dependency for cron/natural schedules: missing package →
`ValueError` at parse, and compute paths return None with a logged warning
(`cron/jobs.py:65-82,774-779,1224-1231`).

### 62 — timezone-aware next-fire (FROZEN: algorithm + expected outputs)

`compute_next_run(schedule, last_run_at, *, timezone)` (`cron/jobs.py:1195-1262`):

- Zone resolution: **job pin → profile zone (`hermes_time.get_timezone()`) →
  base's own offset** (`cron/jobs.py:1207,1243`; doc
  `website/docs/developer-guide/cron-internals.md:35-55`). Profile zone =
  `HERMES_TIMEZONE` env else `timezone:` in `config.yaml`
  (`hermes_time.py:87-103,150-167`).
- `once`: returns the stored `run_at` only while `now` is within
  `ONESHOT_GRACE_SECONDS = 120` of it and it has not run; offset-less `run_at`
  is the job pin's wall clock (`cron/jobs.py:124,931-944`;
  `cron/jobs_time.py:107-126`).
- `interval`: `base_time` (aware `last_run_at`, else now) **+ minutes in UTC**,
  rendered back in the base's zone — elapsed duration, never wall-clock hours
  across DST (`cron/jobs.py:1211-1219`).
- `cron`: `base_time` = parsed `last_run_at` **else now** — a restart must not
  re-anchor the schedule (`cron/jobs.py:1211-1212`; test
  `tests/cron/test_compute_next_run_last_run_at.py:15-46`: last run Apr 6
  14:10, now Apr 10 22:00 ⇒ next Apr 6 **18:00**, stale scan fast-forwards
  from there). The base is rendered as the **configured zone's naive wall
  clock** into croniter (croniter works in the start's UTC offset, not the
  zone), then the zone is re-attached — this is what holds 09:00 across DST
  (`cron/jobs.py:1232-1245`). The re-attached naive wall clock resolves a
  repeated autumn hour to `fold=0`, so a base inside the second occurrence
  would get a "next" in the past; the fix tries **both folds of each candidate
  and returns the earliest instant strictly after the base** (`cron/jobs.py:1246-1261`).
- Every caller that advances `next_run_at` must pass the job pin — the advance
  sites, the claim path, resume/re-arm, recovery paths, quota/unreachable
  planners (`cron/jobs.py:1198-1202`; `cron/AGENTS.md` "A pinned `timezone`
  owns the whole path"). One missed site = burst re-run or skipped slot.
- Due-scan normalization: `_evaluate_due_job` normalizes the stored instant
  into the JOB's pin zone and **skips `_repair_timezone_shifted_cron` for
  pinned jobs** — that repair is for profile-zone jobs, and on a pinned job its
  wall-clock predicate reads a due occurrence as future and re-anchors past it
  (`cron/jobs.py:3160-3186,2977-2999`; doc
  `website/docs/developer-guide/cron-internals.md:43-50`).
- Zone change on edit: a zone change moves every wall-clock occurrence like an
  expr change — the stored instant is recomputed, `pending_slot` dropped
  (`cron/job_definition.py:37-46`; test
  `tests/cron/test_per_job_timezone.py:180-190`).

Expected outputs (upstream test assertions, transcribed to
`verification/fixtures/cron/next-fire.json`): 09:00 America/Toronto holds on
2026-03-08 (spring) and 2026-11-01 (fall) and for a 365-day walk
(`tests/cron/test_compute_next_run_dst.py:39-57`); `30 1 * * *` from
01:15 fold=1 returns a strictly-later instant at 01:30
(`test_compute_next_run_dst.py:59-71`); `* * * * *` from the last EDT minute
never returns the past (`:72-78`); `every 2h` preserves elapsed duration and
offset across Toronto and Lord Howe transitions
(`tests/cron/test_duration_dst.py:19-45`); a NY-pinned job stays due and keeps
its own instant under an LA profile (`tests/cron/test_per_job_timezone.py:77-112`);
legacy `+00:00` rows fire once and re-anchor to `+02:00`
(`tests/cron/test_cron_timezone_migration_catchup.py:63-99`).

**Leap day: no upstream test pins Feb 29** — `verification/fixtures/cron/leap-day.json`
records `TBD` for every case. The gap is named, not filled.

Rust next-fire implementation + tests: **not started** (no `hermes-cron`
crate). Task 62's freeze is the algorithm + expected outputs above; the port
lands in the cron implementation package.

### 63 — scheduler loop drift behavior (FROZEN: documented as implemented)

- Tick cadence: the gateway ticks every **60s** from a background thread
  (`cron/scheduler.py:1-3` docstring; `TICKER_INTERVAL_SECONDS = 60`,
  `cron/jobs.py:107-109`; doc `website/docs/user-guide/features/cron.md:441`).
- **No drift accumulation: the sleep is to a deadline, not for a duration.**
  Both ticker loops keep `next_tick += wait_for` (wait_for = interval while
  healthy) and sleep `max(0, next_tick - now)`, so tick k lands at
  `start + k*interval` regardless of tick cost; when a tick overruns the
  interval (or the host slept), `next_tick` **re-baselines to `now + wait_for`**
  instead of firing a burst of zero-length waits
  (`cron/scheduler_provider.py:538-587`, re-anchor comment `:583-586`;
  `website/docs/developer-guide/…` behavior pinned by
  `tests/cron/test_cron_ticker_loop.py` and
  `tests/cron/test_cron_ticker_drift.py:61-79`: 20 cycles with 0.25s tick cost
  stay within 0.1s of `cycles*interval`; an overrun is followed by normal
  interval waits, not zero-length ones).
- Per-tick admission: `.tick.lock` file lock keeps one tick at a time
  (`cron/scheduler.py:1-3,3965-4001`; contention skips silently, real OSError
  re-raised). Stale-code yield gate before the lock
  (`cron/scheduler_tick.py:57-63`). ESTOP and drain gates skip dispatch
  (`cron/scheduler_tick.py:86-97`).
- Tick order (`cron/scheduler_tick.py:117-186`): housekeeping/recovery →
  `get_due_jobs()` → advance `next_run_at` for recurring jobs **before any
  execution** (at-most-once; `_advance_or_drop_recurring`) → parallel pool
  dispatch → per-future bookkeeping. "Already running — skipping" on the
  in-flight guard (`cron/scheduler.py:4160-4162`).
- Liveness: `ticker_heartbeat` touched every loop, success marker only on a
  clean tick; EMFILE backoff doubles per fd-exhaustion failure, capped at 15s
  (`cron/scheduler_provider.py:570-580`; `_backoff_wait_seconds`,
  `_EMFILE_BACKOFF_MAX_SECONDS = 15`). A crashed ticker thread is respawned by
  the supervisor (`cron/scheduler_thread.py:41-53`).
- Cadence math for staleness checks: `_schedule_cadence_seconds` measures the
  gap between the next two occurrences, cached per expr
  (`cron/jobs.py:1034-1065`).
- Rust ticker: not implemented; the drift assertions above are the contract it
  must satisfy. Not run (execution disabled).

### 64 — overlap policy (FROZEN: skip + queue + extra-fire; NO replace)

Upstream defines **skip** and **queue**; **replace does not exist** — a run-now
while a run is in flight is refused or queued as its own extra fire, never a
replacement of the in-flight run.

- **Skip (same job, same tick):** a job already in the per-profile running set
  is skipped on the next tick — `Job '<x>' already running — skipping`
  (`cron/scheduler.py:4160-4162`; `tests/cron/test_parallel_pool.py:14-46`).
  Cross-process: a fresh `fire_claim` (`TTL 300s`, `cron/constants.py:9`) makes
  `claim_job_for_fire` lose (`cron/jobs.py:2715-2716`); a claim stamped in the
  future (clock skew) is stale, not eternally fresh
  (`tests/cron/test_ticker_stall.py` TestFutureDatedClaims).
- **Queue (dispatch):** the durable fire claim is acquired only when the worker
  actually starts, so a queued lease cannot expire first
  (`cron/scheduler.py:4089-4093`; `tests/cron/test_parallel_pool.py:48-90`).
  Delivery of a queued send rides `cron/delivery_queue.py` with at-most-once
  row claims (`website/docs/developer-guide/cron-internals.md:105-131`).
- **Manual run-now = extra fire, never replace:** `trigger_job`/Run-now leaves
  the pending scheduled occurrence and `repeat` budget alone; the claim stamps
  `fire_claim.extra_slot` and restores `next_run_at` in the same save
  (`cron/extra_fire.py:1-15,48-54`; `mark_job_run` settles without bumping
  completed — `cron/jobs.py:2506-2507`). A slot that passes while the extra
  fire runs is dropped for recurring jobs, taken at once for one-shots
  (`cron/extra_fire.py:81-96`).
- **Finite one-shots: at-most-times, not at-least-once.** `claim_dispatch`
  bumps and persists `repeat.completed` BEFORE the side effect; a tick dying
  mid-run cannot re-fire it (`cron/jobs.py:2538-2593`).
- **Wedge recovery:** an in-flight claim older than `max(2 × cadence, 30m
  floor)` with no live future — or whose own ledger row is terminal — is
  force-released, logged, and the job re-dispatches on the next tick without a
  restart (`cron/scheduler.py:1025-1031`; floor
  `_INFLIGHT_MIN_ALLOWANCE_MINUTES = 30.0` `:637`;
  `tests/cron/test_inflight_stale_guard.py:209-340`). The release never spends
  a finite repeat budget (`tests/cron/test_inflight_stale_guard.py:291-303`).
  Claims are released under the registering profile's key
  (`tests/cron/test_cron_multiplex_inflight_release.py:23-58`).
- **Redelivery fence:** an external fire naming a slot a run already took (or
  that is in flight) is refused (`cron/occurrences.py:58-89`;
  `cron/jobs.py:2734`).
- Fixtures: `verification/fixtures/cron/overlap.json` (9 cases, cited).
- Rust policy enum (skip/queue/replace) is the implementation package's job;
  upstream `replace` semantics do not exist, so a Rust `replace` variant would
  be a divergence to document, not parity.

### 65 — run-history persistence shape (FROZEN)

Two layers, both per profile:

1. **Job record** (jobs.json): `last_run_at`, `last_status`, `last_error`,
   `last_delivery_error`, `last_delivery_unverified`, `last_failure` (sticky
   `{at, detail}`), `failure_streak`, `last_dispatch`
   (`{scheduled_at, dispatched_at, lateness_seconds, kind}`), plus `repeat`.
   Status literals and derivation: `cron/jobs.py:2360-2396`; dispatch stamp
   written by the due scan `cron/jobs.py:3214-3233`; literals table
   `website/docs/developer-guide/cron-internals.md:89-104` (incl.
   `delivery_queued` transitional + write-back table `:105-131`); operator
   cancel is not a failure (`cron/jobs.py:2373`). Errors are sanitized before
   persisting (`cron/jobs.py:2374,2390-2391` via
   `cron/jobs_error_text.sanitize_persisted_error`).
2. **Execution ledger** (`~/.hermes/cron/executions.db`, SQLite):
   `cron/executions.py:69-100` — columns `id, job_id, source, process_id, pid,
   process_started_at, status CHECK IN (claimed, running, completed, failed,
   unknown, cancelled, missed), handoff_pending, handoff_started_at,
   claimed_at, started_at, finished_at, error` + `delivery_outcome,
   scheduled_instant, progress_at` (added columns `:101-118`). Lifecycle
   `claimed → running → one immutable terminal`; write-once terminal update
   `cron/executions.py:354-387`; `missed ×N` rows book skipped occurrences as
   ONE row with `error = "missed ×N (detail)"` and the first skipped slot as
   `scheduled_instant` (`cron/executions.py:389-412`; doc
   `website/docs/user-guide/features/cron.md:1295-1298`); terminal history
   pruned to 1000 (`cron/executions.py:33`); abandoned attempts become
   `unknown` only when the owner is provably gone or silent past
   `max(3 × HERMES_CRON_TIMEOUT, script timeout, 7200)`
   (`cron/executions.py:502+`; doc `:498-529`).

**Duration fields:** the ledger stores `claimed_at` / `started_at` /
`finished_at` (ISO text) — duration is **derived**, never a stored column.
Metrics emit `duration_bucket` over `started..finished`
(`hermes_cli/observability/shared_metrics_gateway.py` `record_cron_finish`;
buckets `lt_30s | 30s_to_2m | 2m_to_5m | 5m_to_15m | gte_10m`,
`hermes_cli/observability/shared_metrics_contract.py` `_DURATION_THRESHOLDS`).
The per-fire usage audit line stores `duration_ms` directly
(`cron/scheduler.py:2410-2430`). Inactivity (not wall-clock) cap for agent
runs: `HERMES_CRON_TIMEOUT`, default 600s, 0 = unlimited
(`cron/scheduler.py:1176-1187`); pre-run scripts: `HERMES_CRON_SCRIPT_TIMEOUT`
/ `cron.script_timeout_seconds`, default 3600s
(`cron/scheduler.py:1370`; `website/docs/user-guide/features/cron.md:1037-1047`).
Machine-readable copy: `verification/fixtures/cron/run-history.json`.

### 66 — failure retry budget (FROZEN)

Three distinct mechanisms; generic failures have **no** automatic retry — only
proven-side-effect-free transient classes get a bounded ladder:

- **Unreachable-model ladder** (`cron/unreachable_retry.py`): recurring jobs
  only, run failed with a transient network/DNS error **before any model
  call** (`session_api_calls == 0`, `:75-83`): re-run after **5, 15, 30
  minutes** (`RETRY_DELAYS_SECONDS = (300, 900, 1800)`, `:37`); the pending
  retry is parked on the job as `unreachable_retry = {attempt, at, expr,
  cause}` (`:56`, `:212-248`); any run past the transient gate resets it
  (`:187`); the rung never fires past the schedule's own next occurrence
  (`:148-166`); ladder re-runs do not spend repeat budget (`ladder_rung`,
  `cron/jobs.py:2418-2423`); one-shots never enter the ladder (`:29-31`);
  while pending, the interim failure notice is suppressed; config
  `cron.retry_unreachable` default ON (`:59-72`). Pinned by
  `tests/cron/test_unreachable_retry.py:31-175` and the doc
  `website/docs/user-guide/features/cron.md:548-587`.
- **Storage-busy ladder**: locked-store turn failure before any tool ran:
  **1 and 5 minutes** (`STORAGE_BUSY_RETRY_DELAYS_SECONDS = (60, 300)`,
  `:38-43`); detection requires `failure_reason ==
  "session_persistation_failed"`-class `session_persistence_failed:locked` with
  `tool_calls_attempted` unset (`:85-99`).
- **Quota hold** (`cron/quota_hold.py`): the provider says how long it stays
  closed (`retry after Ns` on a rate-limited AuthError, `:39-59`); the job is
  parked (`quota_hold_until`) through the window instead of re-firing into it;
  one off-lattice recovery fire only for sparse schedules (≥ half a cadence
  period past the boundary, `:93-111`); the hold is cleared by any run that
  reaches the model; one-shots not held. Doc:
  `website/docs/user-guide/features/cron.md:588-607`.
- **Budget bounds:** the ladder is the budget — after the last rung the job
  waits for its natural schedule and the notice goes out
  (`tests/cron/test_unreachable_retry.py:55-59`); a `will_retry` predictor
  mirrors `plan_retry` exactly (`:83-119`); expression fingerprints keep a
  hand-edited schedule from inheriting a parked retry (`:192-201`).
- Fixtures: `verification/fixtures/cron/retry-ladder.json` (7 cases, cited).
- Rust port: pending (no `hermes-cron`). Not run.

### 67 — edge-case fixtures (FROZEN for DST/TZ-change; leap day TBD)

`verification/fixtures/cron/next-fire.json` — 12 cases, each citing its
upstream test `file:line`: spring-forward, fall-back, 365-day walk, fold=1
base, every-minute, interval elapsed across 6 zone/transition starts, pinned
job due in its own zone, two pinned jobs, pin change, legacy-offset migration
catch-up, expr-edit re-anchor, last-run-at anchoring.
`verification/fixtures/cron/catch-up.json` — 9 grace/catch-up cases.
`verification/fixtures/cron/leap-day.json` — **4 cases, all `TBD`**: upstream
has no Feb-29 test (grep over the pinned tree found none); inventing values
would violate the no-unobserved-values rule. Named gap.
Provenance for all: `verification/fixtures/cron/PROVENANCE.md`.
Rust-side tests are the implementation package's job; fixtures are the
expected-value contract. Not executed (execution disabled).

### 68 — overlap + missed-run fixtures (FROZEN)

`verification/fixtures/cron/overlap.json` — 9 cases: running-set skip,
claim-when-worker-starts, backstop CAS fence, in-flight allowance bounds,
live-future protection, pending-sentinel wedge, forced release without repeat
spend, wedged-job re-fire, multiplex key release.
`verification/fixtures/cron/missed-run.json` — 9 cases: pending-slot
restore-fires-once (crash in the advance→claim window), fired-slot never
replayed, one-shot retire with `missed ×1` row, backstop one-shot grace,
recurring backstop fire, grace bounds, grace-zero disable, builtin no-op,
ESTOP. Sources: `tests/cron/test_missed_window_catchup.py:84-115`,
`test_misfire_backstop_oneshot_grace.py:66-99`, `test_misfire_catchup.py:68-192`,
`test_catchup_policy.py:10-41`, `cron/occurrences.py:88-137`,
`cron/missed_runs.py`. The missed-occurrence contract prose:
`website/docs/developer-guide/cron-internals.md:170-238`. Not executed.

### 69 — real local short-schedule job (BLOCKED)

Fixture written: `verification/fixtures/cron/local-job.sh` (append-per-fire
script, upstream's own no-agent fixture shape,
`tests/cron/test_missed_window_catchup.py:63-66`). Exact command recorded as
evidence text: `verification/fixtures/cron/local-job.command.txt` (upstream
`hermes cron tick` / `create_job(schedule="every 2m", no_agent=True)`; hbb
`hbb cron …` form marked TBD until the CLI lane's cron surface exists).

**Named blocker: no cron runtime exists on main** — `git ls-tree origin/main
crates/` lists 17 crates, none named `hermes-cron` (ownership reserved:
`agents/ASSIGNMENTS.md` assigns `crates/hermes-cron/**` to Hermes, "Scheduler,
later"). Execution: **deferred — agent execution disabled** (RULES §0.1).
This is a blocker, not a pass.

### 70 — this file

Published as `verification/cron-contract.md`, table + Detail format per
`verification/h2.md`. Provenance: oracle pin
`a6d60eda2aa6d0bf59189a79647ca8e35600a141` (Hermes Agent v0.23.6) per
`upstream/PINNED`; all citations resolve inside `.upstream-pin/a6d60ed` plus
the pinned docs tree; fixture provenance in
`verification/fixtures/cron/PROVENANCE.md`.

## Provenance

- Oracle: Hermes Agent `a6d60eda2aa6d0bf59189a79647ca8e35600a141` (v0.23.6),
  pinned read-only at `.upstream-pin/a6d60ed`; base
  `09c3003d752259d860d6c975c53c11e7b8f71021` (`upstream/PINNED`).
- Method: transcription of upstream source/tests/docs with `file:line`
  citations. Zero execution: no cargo, no pytest, no oracle, no interpreter
  (RULES §0.1). No expected value in this package was computed by the agent;
  every unobserved value is `TBD` with the gap named.
- Fixtures: `verification/fixtures/cron/{PROVENANCE.md, next-fire.json,
  catch-up.json, overlap.json, missed-run.json, retry-ladder.json,
  leap-day.json, run-history.json, local-job.sh, local-job.command.txt}`.
- Secret scan: no credential-shaped strings in any file (verified before
  commit; the scan gate itself is a Buffy/xtask command — **not run here**).

## Gates

All gates **not run (agent execution disabled)**: `cargo fmt --check`,
`cargo clippy`, `cargo test`, `cargo run -q -p -xtask -- docs/scan-secrets/
scan-no-mock`, oracle runs, `hermes cron tick`. Docs-only change + JSON/shell
fixtures: consistency checked by review, not by the docs gate.

## Gaps (summary)

1. No `hermes-cron` crate on main — tasks 62–66 have contracts and expected
   values, no Rust runtime; task 69 cannot execute (named blocker).
2. Leap-day (Feb 29) behavior unpinned upstream — fixtures `TBD`.
3. `replace` overlap semantics do not exist upstream; a Rust `replace` variant
   would be a documented divergence.
4. `last_dispatch`/ledger examples are shape citations, not captured bytes — a
   byte-level fixture needs an oracle run (disabled).
5. hbb-side CLI command surface for cron is TBD (CLI lane owns `hermes-cli`).
