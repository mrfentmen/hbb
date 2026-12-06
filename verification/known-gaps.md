# Known gaps — Hermes lane

Date: 2026-12-06. Lane: Hermes (verification only), refreshed by Buffy
(B15/B16, tasks 121–130). Commit context: `main` at `383ed62` (Merge PR
#177) + this branch. Rule: a gap is recorded as a gap; no partial work is
presented as done, and no blocked task is counted as passed (RULES §0.1,
`h9-audit.md`).

## Closed since the pre-#105 edition

H4 contract evidence (`verification/gateway-contract.md` + 8 fixtures, PR
#107), H6 contract evidence (`verification/cron-contract.md` + 9 fixtures,
PR #105), ACP fixture halves (`verification/acp-fixture-tests.md` + 2
fixtures, PR #99), H9 changelog drafts (`verification/changelog-drafts.md`,
PR #116), H11 cron hardening 111–120 (PR #152), gateway server core 51–56
(PR #160), ACP hardening 121–130 (PR #162), H14 rollup 141–150 (PR #167),
H15 probes 151–153/155–160 (PR #177), H18 ledger audit 181–190 (PR #158),
redaction wave two 301–310 (PR #173), compat notes wave two 311–319 (PR
#175), week-one documentation task 38 (PR #176), H9 gates re-run 97/98/100
(PR #140), H9 matrix refresh (PR #122).

**Gap 1 (cron runtime) is closed here:** `crates/hermes-cron` exists on
`main` with the schedule/next-fire core (PR #138) and hardening (PR #152).
Task 69 stays blocked only because no enabled agent may fire a live job
(RULES §0.1), not because the crate is absent.

## Gap index

| # | Gap | Tasks affected | Status | Blocker / clearing evidence |
|---|---|---|---|---|
| 1 | Cron runtime | 69, 87 | **CLOSED** | `hermes-cron` #138 + #152; live firing still deferred by §0.1 |
| 2 | No live ACP client session (crate since #145) | 80, 88 | OPEN | #187 H17 evidence is open, not merged; no live client run |
| 3 | Gateway live client and replay ring (core #160) | 57–60, 84–86, 89, 90 | OPEN | #186 replay-cap fix open; #177 probes are fixture-only; live client absent |
| 4 | Live evidence runs (one-shot, permission flows, sessions, latency) | 31–37, 80, 88 | OPEN | #176 is documentation/checklist, not a live run; no credentials |
| 5 | No performance measurements | 86–90 | OPEN | runtimes exist; no measured run; numbers never invented |
| 6 | `verification/live-evidence` / `verification/latency` absent | 31–38 | OPEN | depends on gap 4 |
| 7 | Tasks #97/#98/#100 | — | **CLOSED** | `verification/h9-gates-rerun.md`, PR #140 |
| 8 | H1 prompt fixture lacks `input_schema`/`tool_results` | H1 fixture | OPEN | `verification/fixtures/prompt.json` still lacks both keys; H2 has no open TODO markers |
| 9 | ACP runtime halves of 78–79 | 78, 79 runtime half | OPEN | fixture halves merged; live session blocked by gap 2 |
| 10 | Final release entries for H9 task 95 | 95 final form | OPEN | drafts merged; first shipped Hermes surface pending |

## Reconciliation with status-matrix BLOCKED rows (task 121)

| Matrix block | Tasks | Gap |
|---|---|---|
| H3 live evidence | 31–37 | 4 |
| H5 gateway server | 57–60 | 3 |
| H6 cron | 69 | 1 (runtime exists; live run disabled) |
| H7 ACP | 80 | 2 |
| H8 security/perf | 84–86, 89, 90 | 3 + 5 |
| H8 security/perf | 87 | 1 + 5 |
| H8 security/perf | 88 | 2 + 5 |

No BLOCKED row is missing a gap, and no gap is closed by fixture-only
evidence where a runtime is required (task 127).

## Gaps in detail

1. **Cron runtime — CLOSED.** Contract frozen (PR #105), crate core merged
   (PR #138), hardening merged (PR #152). Task 69's live firing remains
   deferred by RULES §0.1; that is an execution gate, not a missing crate.
2. **No live ACP client session.** `crates/hermes-acp` exists (#145) with
   hardening pins (#162), so 72–77 are closed. Task 80 still waits on a real
   client run; H17 evidence #187 is open and carries no live session.
3. **Gateway live client and replay ring.** Server core 51–56 merged
   (#160); tasks 57–60 and server-side H8 tasks 84–86/89/90 still wait on a
   live client. Fixture probes (#177) cover shapes only. The §316 replay
   deviation (ring size and byte caps) is addressed by open PR #186; it is
   not closed until that PR merges.
4. **No live evidence.** Tasks 31–37, 80, 88 are blocked on implementation,
   runtime, and credentials. `live-evidence.md` and `latency.md` remain
   absent. PR #176 recorded a checklist and week-one documentation, not a
   live turn; nothing is counted from a session that has not run.
5. **No performance measurements.** Tasks 86–90 blocked on measured runs;
   no numbers invented (`h9-audit.md`, `release-checklist.md`).
6. **No live-evidence/latency dirs.** Still absent; Hermes H3 work.
7. **Tasks #97/#98/#100 — CLOSED.** Clean-clone rerun in
   `verification/h9-gates-rerun.md` (PR #140).
8. **H1/H2 fixture TODOs.** H1 prompt fixture lacks `input_schema` and
   `tool_results`; that row stays open. The H2 json/latency TODO note no
   longer appears in `verification/h2.md`, so it is removed from this index.
9. **ACP runtime halves.** Tasks 78–79 are PASS (static, fixture half); the
   executing halves wait on gap 2. The fixture files are the whole claim.
10. **Final release entries.** Task 95 is PASS (static, drafts); final
    per-release entries follow the first shipped Hermes surface.
