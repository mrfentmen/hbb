# B9 static review matrix — all 60 Buffy tasks (task 60)

Date: 2026-12-05. Lane: Buffy. No gate command was executed
(RULES §0.1); every row is sourced from commits merged to `main` or open
PRs with green CI. Counts in this file (1410 tasks, 92/530 = 17.4%) are the
2026-12-05 snapshot; current counts are in `agents/TASK-INDEX.md` (3570). Status values: done (evidence on `main`), pending
(done, PR open, awaiting maintainer merge), open.

## B0 — Base and retarget (1–6): done

| Task | Status | Evidence |
|---|---|---|
| 1 | done | parity base import, PR #22 (`f3f3897`) |
| 2 | done | `upstream/PINNED` (base `09c3003`, upstream `a6d60ed`) |
| 3 | done | `tools/inventory.json` regenerated |
| 4 | done | module/line-count diff vs `5d59366` |
| 5 | done | ledger retarget rows (`CONVERSION-LEDGER.md`) |
| 6 | done | oracle rerun pass/fail recorded |

## B1 — Contracts (7–12): done

| Task | Status | Evidence |
|---|---|---|
| 7 | done | `HermesHome`/`Profile`/`Config` on `main` |
| 8 | done | session/state contract on `main` |
| 9 | done | provider contract on `main` |
| 10 | done | `PromptInput` contract on `main` |
| 11 | done | tool/approval/event contracts on `main` |
| 12 | done | `crates/hermes-contracts/tests/contract_drift.rs`, merged #108 at `5ec601e` (repo gates + both rust jobs green) |

## B2 — CI and guardrails (13–18): done

| Task | Status | Evidence |
|---|---|---|
| 13 | done | `rust-toolchain.toml` on `main` |
| 14 | done | macOS + Linux CI (fmt, clippy `-D warnings`, tests) |
| 15 | done | secret scan gate |
| 16 | done | no-mock scan gate |
| 17 | done | docs gate (`xtask docs`; counts updated to 1410 in PR #70) |
| 18 | done | PR template (package, tasks, commands, results, gaps) |

## B3 — Merge train (19–24): done

| Task | Status | Evidence |
|---|---|---|
| 19 | done | merge order published (`agents/M1-KICKOFF.md`) |
| 20 | done | branch-name audits per wave |
| 21 | done | path-ownership rejections recorded (e.g. #21) |
| 22 | done | unverified-claim rejections recorded |
| 23 | done | `verification/merge-log.md` (13 waves, 46 lane PRs) |
| 24 | done | `TODO.md` one-owner-per-task |

## B4 — M0/M1 integration (25–30): done

| Task | Status | Evidence |
|---|---|---|
| 25 | done | M0 checklist pass |
| 26 | done | parity percentage published |
| 27 | done | `HANDOFF.md` M0 checkpoint |
| 28 | done | M1 kickoff issue #23 |
| 29 | done | fixed pin per milestone (`a6d60ed`) |
| 30 | done | `verification/m0.md` |

## B5 — Execution policy (31–35): done

| Task | Status | Evidence |
|---|---|---|
| 31 | done | RULES §0.1 on `main` |
| 32 | done | start prompts carry no-execution instructions |
| 33 | done | `AGENTS.md` entry contract |
| 34 | done | execution-disabled note in every lane file |
| 35 | done | "not run" PR-body field in use |

## B6 — Ledger and module audit (36–40): done

| Task | Status | Evidence |
|---|---|---|
| 36 | done | `utils` alias-to-package mapping |
| 37 | done | `utils.files`/`utils.git` evidence links |
| 38 | done | queued `path_safety`/`env`/`text`/`spill_safety`/`url_safety` |
| 39 | done | README ledger counts in sync |
| 40 | done | changelog entries per promoted module |

## B7 — Merge queue (41–45): done

| Task | Status | Evidence |
|---|---|---|
| 41 | done | one-PR-at-a-time policy |
| 42 | done | per-wave open-PR audits |
| 43 | done | no superseded PRs (recorded each wave) |
| 44 | done | branch cleanup defined |
| 45 | done | worktree cleanup: remove caches, never unmerged work |

## B8 — Release and verification (46–50): done

| Task | Status | Evidence |
|---|---|---|
| 46 | done | `TODO.md` counts (now 1410, PR #70) |
| 47 | done | `TASK-INDEX.md` + headers at 1410 (PR #70) |
| 48 | done | cache-cleanup evidence (repo 384M, `.upstream-pin` 362M pinned, no target/) |
| 49 | done | no-execution limitation recorded |
| 50 | done | M1 status published |

## B9 — Merge-train hardening (51–60): done

| Task | Status | Evidence |
|---|---|---|
| 51 | done | 13 waves merged same-session (46 lane PRs) |
| 52 | done | merge-log updated every wave |
| 53 | done | changelog entries in merge order |
| 54 | done | conflicts/failures/held recorded, never merged |
| 55 | done | own PRs (#70, #108, #122) flagged for maintainer |
| 56 | done | checkbox reconciles after waves (92/530 = 17.4% on 2026-12-05) |
| 57 | done | percentages published with counts and date |
| 58 | done | evaluated 2026-12-05: no lane below 25 open (Codex 100, Hermes 37, O1/O2/Vibe 100) — no assignment triggered |
| 59 | done | third expansion (260 tasks) independent, contracts on `main` |
| 60 | done | this file |

Totals: 60 done, 0 pending, 0 open.
