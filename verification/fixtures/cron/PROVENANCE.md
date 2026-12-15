# Cron fixture provenance — tasks 62/64/66/67/68

Oracle: Hermes Agent `a6d60eda2aa6d0bf59189a79647ca8e35600a141`
(Hermes Agent v0.23.6), per `upstream/PINNED`. Base: `09c3003d752259d860d6c975c53c11e7b8f71021`.
Transcribed: 2026-12-05, macOS arm64.

These fixtures are **transcribed, not executed**: every expected value is copied
from an upstream test assertion or upstream doc line, cited `file:line` inline.
No oracle run, no venv, no interpreter (execution disabled, RULES §0.1).
Fields the upstream suite does not pin are marked `TBD`, never invented.

| Fixture | Covers | Source of expected values |
|---|---|---|
| `next-fire.json` | DST spring/fall/fold, year walk, interval elapsed, per-job TZ pin, migration catch-up | `tests/cron/test_compute_next_run_dst.py`, `test_duration_dst.py`, `test_per_job_timezone.py`, `test_cron_timezone_migration_catchup.py`, `test_compute_next_run_last_run_at.py` |
| `catch-up.json` | grace window classification + skip | `cron/jobs.py` `_classify_dispatch_lateness` / `_compute_grace_seconds`, `tests/cron/test_catchup_policy.py`, `test_per_job_timezone.py` |
| `overlap.json` | running-set skip, claim-queue, misfire backstop CAS, stale in-flight force-release | `tests/cron/test_parallel_pool.py`, `test_misfire_catchup.py`, `test_inflight_stale_guard.py` |
| `missed-run.json` | pending-slot restore, fired-slot no-replay, one-shot retire, ESTOP sweep | `tests/cron/test_missed_window_catchup.py`, `test_misfire_backstop_oneshot_grace.py`, `test_catchup_policy.py`, `test_misfire_catchup.py` |
| `retry-ladder.json` | bounded re-run ladders + reset rules | `cron/unreachable_retry.py`, `tests/cron/test_unreachable_retry.py` |
| `leap-day.json` | Feb-29 schedule | no upstream test pins it — expected value `TBD` |
| `run-history.json` | run records, statuses, durations, retention | `cron/executions.py`, `website/docs/developer-guide/cron-internals.md`, `hermes_cli/observability/shared_metrics_contract.py` |
| `local-job.sh` + `local-job.command.txt` | task 69 real local job | upstream CLI surface, `website/docs/user-guide/features/cron.md` |

Schedule dicts mirror the persisted store shape
(`website/docs/developer-guide/cron-internals.md:61-87`): `schedule` is the
parsed dict, timestamps are the ISO strings upstream asserts verbatim (offset
and fold included).
