# B10 static review matrix — lane support (task 70)

Date: 2026-12-06. Lane: Buffy. Commit: `origin/main` `383ed62` + this
branch. No gate command was executed (RULES §0.1); every row is sourced
from files in this branch, merged commits, or `gh` reads of open PRs.
Status values: done (evidence on `main` or in this PR), pending (PR open),
open (owner action required).

## B10 — Lane support (61–70)

| Task | Status | Evidence |
|---|---|---|
| 61 | done | Open-box count 2026-12-06: Buffy 1891, Vibe-2 2500, O1 2471, O2 2453, Hermes 2350, Vibe-1 2500 — no lane below 25, no assignment triggered |
| 62 | done | `xtask docs` expects Buffy 2000 + five lanes 2500 = 14500 and TODO 80; lane headers match (verified `grep -c`) |
| 63 | done | `verification/status-matrix.md` open-PR paragraph refreshed to 62 open; merge log triage/re-run updated (this PR) |
| 64 | done | `verification/merge-log.md` wave record + O1/O2 + Hermes queue tables (this PR) |
| 65 | done | `CHANGELOG.md` #152–#177 entry corrected to the actual 20 merged PRs, in merge order (this PR) |
| 66 | done | #108 and #185 are CLEAN with three SUCCESS checks; flagged for maintainer in merge log; Buffy never self-merges |
| 67 | done | `chat_request_and_response_cross_the_wire` flake recorded with `wire.rs:67`, two runs, and passing re-run (this session) |
| 68 | done | `git diff --name-only origin/main...HEAD` touches only Buffy-owned `agents/**`, `verification/**`, root docs, `crates/xtask`; no lane file edited |
| 69 | done | New blocks cite contracts on `main`: `hermes-config`, `hermes-providers`, `hermes-state`, `hermes-tools`, `hermes-agent` prompt, `hermes-acp`, `hermes-cron`, `hermes-gateway` |
| 70 | done | This file |

## B0–B9 rollup

B0–B9 remain done: 59 boxes checked on `main`, B1-12 pending in PR #108.
The 61-box done total in `agents/buffy.md` before this block now rises to
109 done with B10 (tasks 61–70) ticked.
