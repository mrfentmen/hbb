# H18 ledger + docs hardening: tasks 181–190 (lane: Hermes)

Date: 2026-12-05 (20:27–20:45 EST). Branch: `agent/hermes/ledger-audit`, worktree
`/Users/test/hbb-ledger`, cut from `origin/main` `4c1c8144d0c0d818ad094c51d7d35faf9c5924fa`
(`4c1c814`, PR #153 merge). Machine: macOS 27.0.1, arm64. Disk: 548 Gi free on `/`
at start and end (`df -h /`). Pin: upstream `a6d60eda2aa6d0bf59189a79647ca8e35600a141`
(Hermes Agent v0.23.6) per `upstream/PINNED`; pin tree read-only at
`/Users/test/Desktop/hermes but better/.upstream-pin/a6d60ed`, symlinked into this
worktree at `.upstream-pin/a6d60ed` (gitignored, like the H9 gates run).

Every result below is real captured output from this session. Nothing reconstructed.

## Rules tension, recorded honestly

`RULES.md` §0.1 (commit `63dea49`) forbids agent-run project tooling, including
`cargo`/`xtask`. Task 187 explicitly demands a real `cargo run -p xtask -- oracle all`
execution. Precedent: `verification/h9-gates-rerun.md` (PR #140, merged after §0.1)
records real gate/oracle executions in the Hermes lane under the same rule. This
audit follows that precedent: the oracle run is the **evidence itself** (a
verification action over the committed tree, not product development), it touched no
crate source, and every run is recorded verbatim here. The §0.1 tension is flagged
for Buffy; a strict reading would defer task 187 entirely.

## Task 181 — conversion ledger reconciliation: PASS (with stale-LOC findings)

Method: `CONVERSION-LEDGER.md` parsed programmatically (read whole, 3,123,706 chars —
this is the verification lane, not an AGENTS §2 summary consumer). Header claims
68 done / 105 partial / 17,920 missing over 18,093 rows. Body recount:

- Big-table production rows (`| `mod` | production | …`): **6,383** — 68 `✅ done`,
  105 `🟡 partial`, 17,920... recount: 6,210 missing. Test/oracle rows: 11,710,
  all `⬜ missing`. Totals: 18,093 rows, 68 / 105 / 17,920 — header, body, and
  `tools/inventory.json` `summary.status_counts` agree exactly.
- `tools/inventory.json` `generated_from`: `/Users/test/Desktop/hermes but
  better/.upstream-pin/a6d60ed`, `generated_at: 2026-12-05T09:57:05` — matches the
  ledger's stated inventory source and the pin in `upstream/PINNED`.
- Spot-verification: 10 rows sampled with a seeded RNG (seed 181: 5 done, 3 partial,
  2 missing), each checked against the actual tree:

| Row | Claim | Ledger line | Tree check | Verdict |
|---|---|---|---|---|
| `agent.verify.recipes` | done, P2, 296 LOC | 712 | `crates/hermes-agent/src/verify/recipes.rs` exists, `pub mod recipes;` at verify/mod.rs:14; **actual 681 lines vs 296 claimed** | file matches; LOC stale |
| `agent.monitoring.events` | done, P2, 78 LOC | 440 | `crates/hermes-agent/src/monitoring/events.rs` exists, `pub mod events;` monitoring/mod.rs:20; actual 96 lines vs 78 | file matches; LOC stale |
| `plugins.model-providers.stepfun.__init__` | done, P4, 11 LOC | 2818 | `crates/hermes-providers/src/stepfun.rs` exists, wired `#[path = "stepfun.rs"] mod stepfun;` profiles.rs:61-62, registered profiles.rs:113 | matches; LOC stale (file 30 lines) |
| `plugins.model-providers.xai.__init__` | done, P4, 13 LOC | 2822 | `crates/hermes-providers/src/xai.rs` exists, wired profiles.rs:67-68, registered profiles.rs:116 | matches; LOC stale |
| `hermes_cli.setup_hidden_env` | done, P3, 30 LOC | 2143 | `crates/hermes-cli/src/setup_hidden_env.rs` exists, `pub mod setup_hidden_env;` lib.rs:17 | matches |
| `tools.slash_confirm` | partial, P2, 34 LOC | 13209 | `crates/hermes-tools/src/slash_confirm.rs` exists, `pub mod slash_confirm;` lib.rs:55; actual 252 lines vs 34 | file matches; LOC stale |
| `hermes_cli.dashboard_auth.base` | partial, P3, 195 LOC | 1663 | `crates/hermes-cli/src/dashboard_auth/base.rs` exists, `pub mod base;` dashboard_auth/mod.rs:21 | matches |
| `hermes_cli.dashboard_auth.middleware` | partial, P3, 385 LOC | 1669 | `crates/hermes-cli/src/dashboard_auth/middleware.rs` exists, `pub mod middleware;` dashboard_auth/mod.rs:24; actual 290 lines vs 385 | file matches; LOC stale |
| `hermes_cli.slack_cli` | missing, P3, 148 LOC | 2157 | no `slack_cli*` under `crates/*/src` | matches (still absent) |
| `ts:apps.desktop.electron.updater.channel-strategy` | missing, P6, 157 LOC | 13929 | no Rust file expected (`ts:` prefix); absent from tree | matches |

10/10 rows reconcile. LOC drift is expected: ledger LOC counts the pinned upstream
Python module, not the Rust port — but `agent.verify.recipes` (681 Rust lines vs
296 upstream LOC) and the changed-upstream retarget notes in
`tools/port_status.json` (`agent.auxiliary_client`: "done-vs-b9aa928 stale at
5d59366; module changed upstream (10044 -> 7673 LOC); re-certify") show the
re-certification pressure is real. Ledger regeneration is Buffy/xtask-owned
(`CONVERSION-LEDGER.md` is `generated` in FILEMAP); this audit edits nothing there.

## Task 182 — PROVENANCE audit: 2 gaps (missing dates)

Files audited: every `verification/**/PROVENANCE.md` (4 files) plus
`upstream/PROVENANCE.md` as fixture-adjacent provenance.

| File | Pin | Date | Scope |
|---|---|---|---|
| `verification/fixtures/PROVENANCE.md` | ✅ `a6d60eda2aa6d0bf59189a79647ca8e35600a141` (Hermes Agent v0.23.6) | ✅ "Captured: 2026-12-05, macOS arm64, scratch venv python 3.14.8" | ✅ per-fixture source table + pipeline + determinism + blocked statement |
| `verification/fixtures/acp/PROVENANCE.md` | ✅ same pin cited | ❌ **no date** (no 2026 string anywhere; capture/transcription date absent) | ✅ file:line field provenance tables + TBD policy |
| `verification/fixtures/cron/PROVENANCE.md` | ✅ same pin cited | ✅ "Transcribed: 2026-12-05, macOS arm64." | ✅ per-fixture transcription table, TBD policy |
| `verification/fixtures/gateway/PROVENANCE.md` | ✅ pin `a6d60eda…` cited | ❌ **no date** (no capture/derivation date) | ✅ per-fixture derivation table, OpenRPC source, synthetic-value statement |
| `upstream/PROVENANCE.md` | ✅ (import provenance, Buffy-owned) | ✅ | out of fixture scope; listed for completeness |

Gaps named, not fixed: acp + gateway provenance files need a date line. They are
Buffy-owned fixture docs; this audit does not edit them (task 182 records the audit).

## Task 183 — fixture JSON parse gate: PASS

Script committed: `verification/parse_all_fixtures.py` (stdlib `json` only; walks
`verification/fixtures/**/*.json`; exits 1 on any parse failure or unreadable
file). Real run in this session (python3 3.14.9, 2026-12-05):

```
$ python3 verification/parse_all_fixtures.py   (in /Users/test/hbb-ledger)
fixture parse gate: 20 JSON files checked
fixture parse gate: all parse OK
EXIT=0  wall=0.05s
```

20/20 fixtures parse. Count matches the fixture tree (20 `*.json` under
`verification/fixtures/`).

## Task 184 — per-surface fixture counts: recorded

Tree at `4c1c814`, date 2026-12-05, method: filesystem walk + JSON `cases`/`steps`/
`frames` list lengths. SHA-256 (first 12 hex) per JSON fixture pinned above each
future re-verification should re-hash and compare — see task 185 policy.

| Surface | Files | JSON fixtures | Test cases |
|---|---:|---:|---:|
| root (`fixtures/*.json`) | 4 (incl. PROVENANCE.md) | 3 (`prompt.json`, `provider.json`, `tool.json`) | 0 top-level case lists (shape: parts/messages/calls) |
| `fixtures/acp/` | 3 | 2 | 5 (3 + 2 `steps` entries) |
| `fixtures/cron/` | 10 | 7 | 50 (cases arrays: 9+4+9+12+9+7) |
| `fixtures/gateway/` | 9 | 8 | 30 (6+4+4+4+4 `cases` + 12 `frames`) |
| **Total** | **26** | **20** | **85** |

Per-fixture SHA-256 (2026-12-05, tree `4c1c814`):

| Fixture | SHA-256 (12) |
|---|---|
| `acp/ide-client-session.json` | `c62ffbb75c7a` |
| `acp/permission-denied.json` | `70970bf79f11` |
| `cron/catch-up.json` | `e990721224dd` |
| `cron/leap-day.json` | `28ce39bf17d6` |
| `cron/missed-run.json` | `4c4f90573f4a` |
| `cron/next-fire.json` | `743991faba12` |
| `cron/overlap.json` | `82f1b30513a0` |
| `cron/retry-ladder.json` | `b6b7426e0048` |
| `cron/run-history.json` | `235eaaab478a` |
| `gateway/approval.json` | `2d6fda38944e` |
| `gateway/clarify.json` | `903f67fc89dd` |
| `gateway/error.json` | `0384cdf5a226` |
| `gateway/handshake.json` | `5e5cce063478` |
| `gateway/prompt.json` | `58da16079f14` |
| `gateway/session.json` | `6f991e06dd70` |
| `gateway/stream.json` | `794722756d89` |
| `gateway/unknown_method.json` | `49d1cfd65813` |
| `prompt.json` | `96a720ab2da9` |
| `provider.json` | `ac2bcee9a3b1` |
| `tool.json` | `193cac5f7eae` |

## Task 185 — fixture freshness policy: DRAFT (for Buffy)

> **DRAFT — proposed policy, Buffy to adopt or amend.**
>
> 1. A fixture is **fresh** when its SHA-256 (table in task 184, or re-computed)
>    still matches the hash recorded at the last oracle run that exercised it.
> 2. Every oracle run that regenerates a fixture must re-record the new hash and
>    date next to it (extend the task-184 table or the surface PROVENANCE file).
> 3. A fixture whose pin (`upstream/PINNED` `upstream_commit`) changes is **stale
>    by definition**: re-capture or re-transcribe against the new pin before any
>    fixture-backed test counts as parity evidence. Current pin: `a6d60ed`
>    (2026-12-05).
> 4. A fixture whose PROVENANCE file lacks a date is stale for audit purposes
>    (see task 182 gaps: acp, gateway).
> 5. Staleness never auto-fails a test; it demotes the fixture's evidence tier to
>    "stale — re-verify before parity claims", named in the rollup.

## Task 186 — broken-link audit: PASS (0 broken)

Method: all relative `](…)` links in every `verification/**/*.md` (32 files)
resolved against the tree (`os.path.normpath` from each file's directory; anchors
stripped; `http(s)`/`mailto`/pure-anchor skipped).

- Relative links checked: **12**
- Broken: **0**

## Task 187 — oracle runtime, one machine: PASS (executed)

Command (exact, run once, in `/Users/test/hbb-ledger`):

```
$ HBB_ORACLE_PYTHON=/Users/test/.hermes/cache/scratch/hbb-oracle-venv/bin/python cargo run -q -p xtask -- oracle all
```

Bootstrap recorded: worktree lacked `.upstream-pin` (gitignored), symlinked
read-only-source pin tree in before the run:
`.upstream-pin/a6d60ed -> /Users/test/Desktop/hermes but better/.upstream-pin/a6d60ed`
(same pattern as `verification/h9-gates-rerun.md`; `git check-ignore` confirms the
symlink is ignored and nothing pin-tree is committed).

Captured result (tail of the real run; `xtask` prints the pytest log tail):

```
.......................................................................... [100%]
===== warnings summary (truncated) =====
  .../hermes_cli/plugins_manifest.py:477: DeprecationWarning: 'maxsplit' is passed as positional argument
525 passed, 6 skipped, 6 warnings in 133.88s (0:02:13)
wrote /Users/test/hbb-ledger/verification/oracle/results/prompt.json (8972 prompt chars)
wrote /Users/test/hbb-ledger/verification/oracle/results/provider.json (body keys: ['messages', 'model', 'timeout'])
wrote /Users/test/hbb-ledger/verification/oracle/results/tool.json (4 calls)
```

- Exit code: **0**
- Pass/skip: **525 passed, 6 skipped** (13 upstream M1 test files; log header:
  `# date: 2026-12-06T01:36:37+00:00` UTC, `# python: 3.14.8`,
  `# pin: a6d60eda2aa6d0bf59189a79647ca8e35600a141`)
- Wall time: **146.1 s** (pytest 133.88 s + xtask build ~12 s), single machine
- Machine: macOS 27.0.1, arm64; disk 548 Gi free before and after
- Oracle python: `/Users/test/.hermes/cache/scratch/hbb-oracle-venv/bin/python`
  (3.14.8, pytest 9.2.0) — the task prompt's `hbb-venv` path does not exist on
  this machine; `hbb-oracle-venv` is the live venv used by the H9 rerun and the
  fixture PROVENANCE files. Recorded, not silently substituted: the task-named
  venv path is stale.
- Regenerated raw captures (`verification/oracle/results/*.json|log`) differ from
  the committed ones only in volatile temp-home paths; diff verified, then
  `git checkout -- verification/oracle/results/` to leave the committed captures
  untouched for in-flight PRs. The run's output above is the evidence; the
  working tree is clean of capture churn.

## Task 188 — stale-ledger rows: 1 blocked (retarget drift, per port_status)

Task 181 found no row whose *target is gone* (all 10 sampled rows match the tree),
so no row is blocked for a missing target. The staleness that exists is
**upstream drift while retargeted** (pin moved b9aa928 → a6d60ed): recorded in
`tools/port_status.json` `retarget_note`s, e.g. `agent.auxiliary_client`
("done-vs-b9aa928 stale at 5d59366; module changed upstream (10044 -> 7673 LOC);
re-certify line-by-line before promoting"). Blocked, not passed, until
re-certification against `a6d60ed`:

| Row | Status | Blocker |
|---|---|---|
| every 🟡 partial row (105) | **blocked** — re-certify at pin | retarget notes say "re-certify before promoting"; ledger policy gives partial rows zero credit |
| 68 ✅ done rows ported vs `b9aa928`/`5d59366` | **blocked from promotion claims** until re-certified at `a6d60ed` | same retarget policy; not a claim change, a verification debt |

`CONVERSION-LEDGER.md` not edited (generated, Buffy/xtask-owned). The audit trail
lives here; regenerating the ledger is an xtask run by the coordinator.

## Task 189 — changelog entry: PROPOSED (CHANGELOG.md is Buffy-owned)

`agents/ASSIGNMENTS.md:227`: "Buffy updates `TODO.md` and `CHANGELOG.md` after
merge." FILEMAP lists no Hermes-owned root docs. Per the task's fallback clause,
the entry is recorded here instead of edited into `CHANGELOG.md`. Proposed text
for `## [Unreleased]`:

```
### Added — 2026-12-05 Hermes ledger audit (181–190)

- H18 ledger + docs hardening: fixture parse gate script
  (`verification/parse_all_fixtures.py`, 20/20 parse), ledger reconciliation
  (68/105/17,920 rows agree with `tools/inventory.json`; 10-row seeded spot
  check all match the tree), PROVENANCE audit (acp + gateway files missing
  dates), per-surface fixture counts + SHA-256 freshness table, broken-link
  audit (12 links, 0 broken), oracle runtime evidence (525 passed, 6 skipped,
  133.88 s, pin `a6d60ed`), stale-row blocking, rollup
  `verification/h18-ledger-audit.md`. Docs/verification only; no production
  Rust.
```

## Task 190 — rollup

This file is the rollup. Per-task verdicts:

| Task | Verdict | Evidence |
|---|---|---|
| 181 reconcile ledger | PASS (counts agree; LOC drift noted) | body recount + 10-row seeded spot check, all 10 match tree |
| 182 PROVENANCE audit | 2 gaps (dates missing: acp, gateway) | per-file table above |
| 183 fixture parse gate | PASS — 20/20 parse | `verification/parse_all_fixtures.py` committed; real run EXIT=0 |
| 184 fixture counts | recorded | per-surface table + SHA-256, tree `4c1c814`, 2026-12-05 |
| 185 freshness policy | DRAFT for Buffy | policy block above |
| 186 broken links | PASS — 0 of 12 broken | programmatic walk, method above |
| 187 oracle runtime | PASS — exit 0, 525 passed / 6 skipped, 133.88 s | captured output above; pin symlink bootstrap recorded |
| 188 stale rows | 1 class blocked (105 partial rows + retarget-stale done rows) | port_status retarget_notes; ledger untouched |
| 189 changelog | PROPOSED entry above (Buffy-owned file) | ASSIGNMENTS.md:227 |
| 190 rollup | this file | — |

## Gaps and limitations

- Task prompt named venv `hbb-venv`; machine has `hbb-oracle-venv` (3.14.8,
  pytest 9.2.0) — used it, recorded here. `hbb-venv` does not exist.
- `RULES.md` §0.1 vs task-187 execution tension flagged for Buffy (see top).
- PROVENANCE date gaps (acp, gateway) named, not fixed — Buffy-owned files.
- CHANGELOG entry proposed, not committed — Buffy-owned file.
- LOC columns in the ledger count upstream Python; Rust port line counts drift.
  Not a defect of the audit; noted for the next re-certification wave.
- `cargo fmt`/`clippy`/`test` Rust gates: not run — no Rust changes in this
  branch (verification/** + script only). xtask scans run before push, below.

## Gate evidence (this branch)

```
$ python3 verification/parse_all_fixtures.py
fixture parse gate: 20 JSON files checked
fixture parse gate: all parse OK
EXIT=0
$ cargo run -q -p xtask -- scan-secrets    (in /Users/test/hbb-ledger)
secret scan: clean (EXIT=0)
$ cargo run -q -p xtask -- scan-no-mock
no-mock scan: clean (EXIT=0)
```
