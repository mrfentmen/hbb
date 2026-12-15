# H23 fixture lifecycle — tasks 231-240

Date: 2026-12-06. Branch: `agent/hermes/h23-lifecycle`, worktree
`/Users/test/hbb-h23`, cut from `origin/main` `383ed62` (PR #177 merge).
Machine: macOS 27.0.1, arm64. Pin: upstream
`a6d60eda2aa6d0bf59189a79647ca8e35600a141` (Hermes Agent v0.23.6) per
`upstream/PINNED` (`upstream_commit_date = 2026-12-01`, `pin_date = 2026-12-05`).

Precedents: H18 provenance audit + counts + freshness DRAFT
(`h18-ledger-audit.md:61-148`, tasks 182/184/185); wave-two re-audit
(`redaction-wave2.md`, merged PR #173) incl. deferred-scan pattern
(tasks 307/308); compat wave two (`compatibility-notes-wave2.md`, merged
PR #175). Parse gate: `verification/parse_all_fixtures.py` (stdlib only).
Wave-one redaction classes: `h0-h1.md` oracle evidence; class list
`status-matrix.md` rows 14-15 (api_key / bearer / cookie / query-cred /
temp-path / home-path / username).

## Task 231 — freshness dates per file

`git log --format=%ci -- <path>` (read-only) + in-file date lines.
Every fixture file below last committed **2026-12-05** (one-day-old tree).

| File | In-file date | Last git commit date |
|---|---|---|
| `fixtures/PROVENANCE.md` | Captured: 2026-12-05 | 2026-12-05 (`55851fb`) |
| `fixtures/prompt.json` | — (derived 2026-12-05 per PROVENANCE) | 2026-12-05 (`ac60abf`) |
| `fixtures/provider.json` | — | 2026-12-05 (`ac60abf`) |
| `fixtures/tool.json` | — | 2026-12-05 (`ac60abf`) |
| `fixtures/acp/PROVENANCE.md` | none (see 234) | 2026-12-05 (`8af6f8f`) |
| `fixtures/acp/ide-client-session.json` | — | 2026-12-05 (`8af6f8f`) |
| `fixtures/acp/permission-denied.json` | — | 2026-12-05 (`8af6f8f`) |
| `fixtures/cron/PROVENANCE.md` | Transcribed: 2026-12-05 | 2026-12-05 (`57fd34c`) |
| `fixtures/cron/` 7 JSON + 2 scripts | — | 2026-12-05 (`57fd34c`) |
| `fixtures/gateway/PROVENANCE.md` | none (see 234) | 2026-12-05 (`e9c4bb9`) |
| `fixtures/gateway/` 8 JSON | — | 2026-12-05 (`e9c4bb9`) |
| `upstream/PINNED` | `pin_date = 2026-12-05` | 2026-12-05 (`07f8e41` import) |

Fixture JSON files carry no in-file dates by design (deterministic content);
their freshness proxy is PROVENANCE date + git log date, both 2026-12-05.

## Task 232 — stale-fixture verdict

Rule: pin cited in surface PROVENANCE vs `upstream/PINNED`
`upstream_commit`. Match = fresh; mismatch = BLOCKED-stale with owner.
Nothing re-recorded (other lanes' files untouched).

| Surface | Pin cited | vs `a6d60ed…0141` | Verdict |
|---|---|---|---|
| root (`fixtures/PROVENANCE.md:3-4`) | `a6d60eda…0141` | match | fresh |
| acp (`acp/PROVENANCE.md:6-8`) | `a6d60eda…0141` | match | fresh |
| cron (`cron/PROVENANCE.md:3-4`) | `a6d60eda…0141` | match | fresh |
| gateway (`gateway/PROVENANCE.md:9-11`) | `a6d60eda…0141` | match | fresh |

**Verdict: all four surfaces fresh — zero BLOCKED-stale.** Pin has not moved
since capture (`PINNED` last touched by the `07f8e41` import; no pin change
in any later commit). If the pin moves, every surface below becomes stale by
definition until re-captured/re-transcribed (policy, task 233).

## Task 233 — refresh cadence (DRAFT for Buffy)

> **DRAFT — proposed cadence, Buffy to adopt or amend.**
>
> 1. Re-verify every fixture at each pin change (`upstream/PINNED`
>    `upstream_commit` moves → all four surfaces stale until re-captured
>    against the new pin; re-record pin + date in the surface PROVENANCE).
> 2. Re-verify oracle-derived fixtures (root `prompt/provider/tool.json`) at
>    each oracle run (`cargo run -p xtask -- oracle all`): re-run the parse
>    gate (`python3 verification/parse_all_fixtures.py`) and the redaction
>    scan, re-hash per the H18 task-184 table.
> 3. Transcribed surfaces (cron, acp, gateway) re-verify on pin change only —
>    oracle runs do not touch them — plus a date line added to acp/gateway
>    PROVENANCE (task 234 gaps) so the audit stops flagging them.
> 4. Staleness demotes evidence tier ("stale — re-verify before parity
>    claims"), never auto-fails a test (H18 task-185 rule 5, retained).

## Task 234 — provenance audit

Per file: pin present? date present? scope present? Gaps flagged, not fixed
(files belong to other lanes).

| File | Pin? | Date? | Scope? |
|---|---|---|---|
| `fixtures/PROVENANCE.md` | ✅ `a6d60eda…0141` | ✅ Captured: 2026-12-05 | ✅ per-fixture source table + pipeline + determinism + blocked |
| `fixtures/acp/PROVENANCE.md` | ✅ same pin | ❌ **no date** (unchanged since H18 task-182 flag) | ✅ file:line field tables + TBD policy |
| `fixtures/cron/PROVENANCE.md` | ✅ same pin | ✅ Transcribed: 2026-12-05 | ✅ per-fixture transcription table + TBD policy |
| `fixtures/gateway/PROVENANCE.md` | ✅ same pin | ❌ **no date** (unchanged since H18 task-182 flag) | ✅ per-fixture derivation table + synthetic-value statement |

Parse gate re-run this session: `python3 verification/parse_all_fixtures.py`
→ 20 JSON files checked, all parse OK, EXIT=0.

## Task 235 — per-surface counts with dates

Tree at `383ed62`, date 2026-12-06; all files last committed 2026-12-05.

| Surface | Files | JSON fixtures | Non-JSON |
|---|---|---:|---|
| root (`fixtures/*.json`) | 4 (incl. PROVENANCE.md) | 3 (`prompt`, `provider`, `tool`) | 0 |
| `fixtures/acp/` | 3 | 2 | 0 (+ PROVENANCE.md) |
| `fixtures/cron/` | 10 | 7 | 2 scripts (`local-job.sh`, `local-job.command.txt`) + PROVENANCE.md |
| `fixtures/gateway/` | 9 | 8 | 0 (+ PROVENANCE.md) |
| **Total** | **26** | **20** | **2 scripts + 4 PROVENANCE** |

Counts agree with the H18 task-184 table (20 JSON) and the parse gate (20/20).

## Task 236 — unrefreshable BLOCKED list

Values no re-run can produce; recorded BLOCKED, never silently dropped:

| Item | Blocker | Owner |
|---|---|---|
| `cron/leap-day.json` expected value | no upstream test pins Feb-29 (`cron/PROVENANCE.md:19`, value `TBD`) — untranscribable until upstream pins it | upstream suite |
| live streaming deltas | need a real provider turn (`fixtures/PROVENANCE.md:31-32`; `h0-h1.md:37-38`, H3 tasks 13-18) | live-evidence lane |
| live error-shape evidence | same — real provider turn required | live-evidence lane |

## Tasks 237/238 — scans DEFERRED

RULES §0.1 bars agent-run project tooling; precedent `redaction-wave2.md:131-163`
(tasks 307/308): cite last real runs + static equivalents, defer commands.

- Last real runs on this content (`h14-rollup.md:208-217`, @ `f5c2503`,
  merged as `07c0288`): `cargo run -q -p xtask -- scan-no-mock` → clean,
  EXIT=0; `cargo run -q -p xtask -- scan-secrets` → clean, EXIT=0.
- Fixture-focused evidence this wave: wave-two re-audit CLEAN on all 22
  files (merged PR #173); parse gate 20/20 this session (task 234).
- Deferred commands for integrator:
  `cargo run -q -p xtask -- scan-secrets`,
  `cargo run -q -p xtask -- scan-no-mock`.

## Task 239 — header

This file's header (top) is the task-239 header: date, branch, worktree,
base commit, machine, pin.

## Task 240 — rollup

| Task | Verdict | Evidence |
|---|---|---|
| 231 freshness dates | recorded — all files 2026-12-05 | PROVENANCE date lines + `git log --format=%ci` |
| 232 stale verdict | all fresh, zero BLOCKED-stale | pin match on all 4 surfaces |
| 233 cadence | DRAFT for Buffy | policy block above |
| 234 provenance audit | 2 gaps (acp, gateway dates — same as H18) | per-file table; parse gate 20/20 |
| 235 counts | recorded — 20 JSON / 26 files | matches H18 + parse gate |
| 236 unrefreshable | 3 BLOCKED items (leap-day TBD, 2 live-only) | PROVENANCE cites |
| 237/238 scans | DEFERRED with h14 cites | h14-rollup.md:208-217; wave-two precedent |
| 239 header | this file's header | — |
| 240 rollup | this table | — |
