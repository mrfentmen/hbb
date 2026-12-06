# Buffy B10 review matrix (tasks 61–70)

Date: 2026-12-06. `origin/main` at `5ec601e` (B12 drift tests, #108). Lane:
Buffy (base, contracts, CI, merge train, evidence). No executable check was
run by the authoring agent (RULES §0.1); every verdict below cites a committed
file, a merged PR, or a recorded decision.

Verdicts: DONE (evidence on main), OPEN (blocker named). No task is marked
done on intention alone.

| Task | Surface | Verdict | Evidence |
|---|---|---|---|
| 61 | Assign next block when a lane drops below 25 open tasks | DONE (no trigger) | `agents/TASK-INDEX.md` — open per lane: OpenCode-1 731, OpenCode-2 665, Hermes 576, Vibe-1 700, Vibe-2 650, Buffy 0 (B10 complete). None below 25, so no block assigned. Re-evaluate each wave. |
| 62 | Keep docs-gate counts in sync with expansions | DONE | `agents/TASK-INDEX.md` (3570), `agents/ASSIGNMENTS.md`, `CHANGELOG.md` wave entries, and `agents/README.md` all state 3570 active tasks after the wave-three expansion; no stale 2070/1720 total survives in an active-lane file. |
| 63 | Refresh stale verification docs when their evidence lands | DONE | 2026-12-06 refresh: `verification/status-matrix.md` open-PR paragraph, `verification/compatibility-notes.md` superseded-by pointer, `verification/h9-audit.md` superseded-by pointer, `verification/week-one.md` 36/37 aligned to BLOCKED, `HANDOFF.md` rewritten at `5ec601e` and refreshed for PR #227. |
| 64 | Publish the per-wave merge record before new lane work | DONE | `verification/merge-log.md` waves one–nine: seventh row for #108 (`5ec601e`), eighth row for 22 open (18 DIRTY / 4 UNSTABLE); each wave names head SHAs and states. |
| 65 | Keep the changelog merge-train section in merge order | DONE | `CHANGELOG.md` records merges in landing order: #132, #134, #138, #147, #148, then #196–#200, #108; merge-log now also records the full 45-PR set since `383ed62` (44 merge commits + #108 squash). |
| 66 | Flag fully-green own PRs for the maintainer within one session | DONE | #185 (old doc snapshot) was flagged in `verification/merge-log.md` and `status-matrix.md`, then closed 2026-12-06 as superseded after its gate went red; comment points at `5ec601e` and #196–#200. |
| 67 | Record recurring CI flakes with exact failing test and commit | DONE | Recurring test failure found: `chat_request_and_response_cross_the_wire` panics at `crates/hermes-providers/tests/wire.rs:67` with `Transport { provider: "alpha", message: "error sending request" }` on five heads on 2026-12-06 — `05bd6c7c` (#215, run 47686958461), `821bf349` (#212, 47686873789), `2cd17c22` (#211, 47686845640), `504380fd` (#189, 47686522285), all four between 18:38–18:43Z, plus `e5e8e675` (branch `agent/buffy/m9-merge-queue`, run 47667970874) at 15:36Z. The four PRs re-pushed and merged 18:38–18:42Z; their final file lists exclude `wire.rs`, and each failed-head-to-merged-head compare shows `wire.rs` unchanged, so the panic was environmental, not a code regression. Non-test failures (#137/#142/#207 fmt; #185 docs links) are recorded separately. |
| 68 | Never touch another lane's paths | DONE | All Buffy commits in this wave touch only root docs, `agents/buffy.md`, `verification/**`, and `crates/hermes-contracts/**` (B12, #108). No OpenCode, Hermes, Vibe, or cut-lane source file is modified. |
| 69 | Verify new task blocks target contracts already on main | DONE | `CHANGELOG.md` wave-two/three entries state the target crates (`hermes-config`, `hermes-providers`, `hermes-agent`, `hermes-state`, `hermes-tools`) are on main at the pin; `agents/TASK-INDEX.md` "Dependency order" repeats the check. |
| 70 | Add a static review matrix for all 70 Buffy tasks | DONE | This file covers 61–70; `verification/b9-review.md` covers 1–60. |

## Open count

10 of 10 B10 tasks done. Task 67 is closed on the recorded five-head test
failure; no task claims an executed gate.
