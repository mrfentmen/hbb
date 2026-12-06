# B9/B10 static review matrix — all 70 Buffy tasks (tasks 60 + 70)

Date: 2026-12-05. Lane: Buffy. No gate command was executed
(RULES §0.1); every row is sourced from commits merged to `main` or open
PRs with green CI. Status values: done (evidence on `main`), pending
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

## B1 — Contracts (7–12): done (12 pending merge)

| Task | Status | Evidence |
|---|---|---|
| 7 | done | `HermesHome`/`Profile`/`Config` on `main` |
| 8 | done | session/state contract on `main` |
| 9 | done | provider contract on `main` |
| 10 | done | `PromptInput` contract on `main` |
| 11 | done | tool/approval/event contracts on `main` |
| 12 | pending | `crates/hermes-contracts/tests/contract_drift.rs`, PR #108 green+CLEAN, awaiting maintainer merge |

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

## B10 — Lane support (61–70): open (this session)

| Task | Status | Evidence |
|---|---|---|
| 61 | open | evaluated 2026-12-06: working lanes O1 1971, O2 1953, H 1850, V1 2000, V2 2000 open — none below 25, no assignment triggered (Buffy 11 open is the support block itself) |
| 62 | open | docs-gate counts verified 2026-12-06: xtask expects Buffy 70 + 5×2000 = 10070, lane files match 1..N sequential |
| 63 | open | `verification/status-matrix.md` + `verification/merge-log.md` refreshed 2026-12-06 (Hermes #186–#190 queue, UNSTABLE/CONFLICTING triage) |
| 64 | open | per-wave merge record published in merge-log (CLEAN queue #171/#179–#182/#184/#186–#190/#108, #185 own-PR flagged) |
| 65 | open | `CHANGELOG.md` wave #152–#177 + wave-four 10070 entries verified in merge order |
| 66 | open | own PR #185 (Buffy roster +6500) green+CLEAN, flagged for maintainer — Buffy never merges own PR |
| 67 | open | recurring CI signal 2026-12-06: rust FAILURE both OS on #136/#137/#141/#142/#151/#166/#168/#169/#174/#178/#183; #191/#192 IN_PROGRESS; exact failing test per PR deferred to lane owners/CI |
| 68 | open | branch-name audit 2026-12-06: all 35 open branches match `agent/<name>/<pkg>-<slug>`, zero BAD; no active-lane path overlap |
| 69 | open | fresh boxes target contracts already on `main` (O2 pins, Hermes probes/matrices, Vibe-2 turn/approval edges); cut-lane paths frozen |
| 70 | open | this file (B10 extension) |

Totals: 59 done, 1 pending (#108), 10 open (61–70).

## Range index — tasks 1–370 (B39, 2026-12-06)

Detail lives in the per-block matrices; this index keeps the ranges in sync
with `agents/buffy.md`.

| Range | Matrix | Base |
|---|---|---|
| 1–60 | this file (B0–B9) | `3b044eb` |
| 61–70 | `b10-review.md` | `3b044eb` |
| 71–110 | `b11-b14-review.md` | `3b044eb` |
| 111–160 | `b15-b19-review.md` | `3b044eb` |
| 161–210 | `b20-b24-review.md` | `3b044eb` |
| 211–260 | `b25-b29-review.md` | `3b044eb` |
| 261–270 | `b30-review.md` | `3b044eb` |
| 271–280 | `b31-review.md` | `3b044eb` |
| 281–320 | `b32-b35-review.md` | `3b044eb` |
| 321–370 | `b36-b40-review.md` | `e46df33` |

Totals at `e46df33`: 443 lane boxes done, 14057 open, 14500 total.
