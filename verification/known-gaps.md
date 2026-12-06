# Known gaps — Hermes lane (task 93)

Date: 2026-12-06. Lane: Hermes (verification only). Commit context:
`main` at `383ed62` (Merge PR #177), refreshed by Buffy (B63). Rule: a gap
is recorded as a gap; no partial work is presented as done, and no blocked
task is counted as passed (RULES §0.1, h9-audit.md).

Closed since the pre-#105 edition: H4 contract evidence
(`verification/gateway-contract.md` + 8 fixtures, PR #107), H6 contract
evidence (`verification/cron-contract.md` + 9 fixtures, PR #105), ACP
fixture halves (`verification/acp-fixture-tests.md` + 2 fixtures, PR #99),
H9 changelog drafts (`verification/changelog-drafts.md`, PR #116), H11 cron
hardening 111–120 (PR #152), gateway server core 51–56 (PR #160), ACP
hardening 121–130 (PR #162), H14 rollup 141–150 (PR #167), H15 probes
151–153/155–160 (PR #177), H18 ledger audit 181–190 (PR #158), redaction
wave two 301–310 (PR #173), compat notes wave two 311–319 (PR #175),
week-one.md documentation for task 38 (PR #176), H9 gates re-run 97/98/100
(PR #140), and the H9 matrix refresh itself (PR #122).

## Gap index

| # | Gap | Tasks affected | Blocker | Unblocked by |
|---|---|---|---|---|
| 1 | No cron runtime crate (`crates/hermes-cron` absent) | 69, 87 | Contract frozen, no runtime to fire or measure | Hermes cron-runtime work (this lane's own merge); execution enabled for the firing run |
| 2 | No live ACP client session (crate exists since #145) | 80 | Runtime merged; no live client run | Enabled runner with a live ACP client |
| 3 | Gateway server partial (core 51–56 merged, #160) | 57–60, 84–86, 89, 90 | No live client; fixture probes only (#177); 3 contract deviations open (§316) | Gateway lane reconcile + live-client work |
| 4 | Live evidence runs (one-shot, permission flows, sessions, latency, fixtures, real ACP session) | 31–38, 80, 88 | No one-shot/permission server flow; no session write path; no latency targets | Hermes server work + H7/H8 latency targets; see `verification/live-rerun-checklist.md` |
| 5 | No performance measurements | 86–90 | No server runtime to measure; agent execution disabled (RULES §0.1) | Hermes lane + Hermes perf targets |
| 6 | `verification/live-evidence` / `verification/latency` absent | 31–38 | No runtime to produce them | Hermes H3 lane work |
| 7 | Tasks #97/#98/#100 — CLOSED via #140 | — | — | Done: `verification/h9-gates-rerun.md` |
| 8 | H1/H2 fixture TODOs (no `input_schema`/`tool_results` in H1; H2 json/latency fixture TODOs) | H1 fixture, H2 fixture gaps | Same | Hermes lane fixture work |
| 9 | ACP runtime halves of tasks 78–79 | 78, 79 (runtime half) | Fixture halves committed; runtime exists since #145, no live-client run yet | Live ACP client run |
| 10 | Final release entries for H9 task 95 | 95 (final form) | Drafts committed; no shipped surface released yet | First Hermes surface release |

## Gaps in detail

1. **No cron runtime.** The cron contract is frozen
   (`verification/cron-contract.md`, 9 fixtures) but no crate executes
   it: task 69 (a real local job firing on a short schedule) and jitter
   task 87 stay blocked until a runtime exists and an enabled agent runs it.
2. **No live ACP client session.** `crates/hermes-acp` now exists on
   `main` (#145) with hardening pins (#162), so tasks 72–77 are closed.
   Task 80 still waits on a real client session run with an enabled runner.
3. **Gateway server partial.** Server core 51–56 merged (#160); tasks
   57–60 (reconnect replay vs real client, real-client attach,
   binary-level frame tests) and the server-side H8 tasks (84–86, 89, 90)
   still wait on a live client. Fixture-server probes (#177) cover
   contract shapes only. Open contract deviations recorded in
   `verification/compatibility-notes-wave2.md` §316 (replay ring 1024 vs
   512 + byte caps; `latest_seq` semantics; id formats) — the gateway lane
   owns the reconcile.
4. **No live evidence.** Tasks 31–38, 80, 88 blocked on implementation +
   runtime + latency targets; `live-evidence.md` and `latency.md` remain
   absent. Nothing is counted as evidence from a session that has not run.
5. **No performance measurements.** Tasks 86–90 blocked on the runtime
   gap; no numbers invented (h9-audit.md, release-checklist.md).
6. **No live-evidence/latency dirs.** Hermes H3 lane work to produce them
   once a runtime exists.
7. **Tasks #97/#98/#100 — CLOSED.** Re-run on a clean clone + workspace
   recorded in `verification/h9-gates-rerun.md` (PR #140).
8. **H1/H2 fixture TODOs.** H1 fixture lacks `input_schema` and
   `tool_results`; H2 json/latency fixture TODOs are open; Hermes lane to
   resolve with its next fixture work.
9. **ACP runtime halves.** Tasks 78–79 read PASS (static, fixture half) in
   the status matrix; the executing halves wait on gap 2. The fixture
   files are the whole claim — no runtime implied.
10. **Final release entries.** Task 95 reads PASS (static, drafts);
    final per-release entries follow the first shipped Hermes surface.
